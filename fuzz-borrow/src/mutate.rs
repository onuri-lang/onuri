//! Mutation of the generated collection functions (kept from #186; ADR-0045 decision 4).
//!
//! The source-level fuzzer never produces a wrong generator: every program it writes calls the
//! std collections as lowering emits them. This module makes the wrong generators. It takes a
//! program, changes the IR of one generated function (a collection method, drop glue, a text
//! function) the way a wrong generator would, and asks whether the mutant is caught. Two
//! judges:
//!
//! - [`mutate_model`] (`oir-fuzz-borrow mutate --model`): the mutant runs every case of a
//!   driver's suite (`crate::model`) and is killed when one disagrees with the reference
//!   model. This is the teeth of the validation of ADR-0045: a mutant that changes what a
//!   program can observe and survives is a hole in the validation.
//! - [`mutate_source`]: on a source program, does the IR check reject the mutant, and does
//!   it fault at run time under the debug checks and the loan tracker (§11.4)? RFC-0013 has
//!   no static length rule in v0, so "accepted and faults" ([`Stats::holes`]) is expected
//!   here; the numbers say what the run-time oracle of `interp::dbg` sees by itself.
//!
//! The mutations, each between a length load and an access it may bound:
//!
//! - [`Kind::ShrinkStore`]: store zero to the header field the length was loaded from;
//! - [`Kind::ShrinkCall`]: call the collection's own `truncate(self, 0)`;
//! - [`Kind::HoistLoad`]: move a length load out of its block to the end of the entry block
//!   (the length is read once, as `truncate` did before #71);
//! - [`Kind::DropReload`]: delete a second load of a header field and use the first one;
//! - [`Kind::StoreAfterCall`]: move a store to a header field behind a later call of its block
//!   (the length is lowered after the destructor ran, not before).
//!
//!
//! Review round 2 of #186 added the kinds its eight holes were made of, and the plain mutation
//! operators that have nothing to do with a length loan:
//!
//! - [`Kind::WrongField`]: a header integer loaded from another integer field of the same
//!   header (the capacity for the length);
//! - [`Kind::GrowCall`]: a call of the collection's own `grow(self, 64, false)`, which
//!   reallocates, in place of the shrinking call;
//! - [`Kind::LaunderSlot`], [`Kind::LaunderNot`], [`Kind::DetourBase`], [`Kind::CapCheck`]:
//!   the shrinking call, and the next access of its block rewritten so that it means the same
//!   but is harder to follow: its index read back from a stack slot, its index as
//!   `not(not(i))`, its base one `elem.addr …, 0` step away, a `bounds.check` of its index
//!   against the capacity put before it;
//! - [`Kind::DropStore`]: a store to a header field deleted (the length is never lowered);
//! - [`Kind::DropCopy`]: a write of an element deleted (a `copy.bytes`, or a `store` through
//!   an `elem.addr`);
//! - [`Kind::ConstBump`]: a constant one made zero or two (an off-by-one index or loop start);
//! - [`Kind::DropCheck`]: a `bounds.check` deleted;
//! - [`Kind::FlipCmp`]: `<` made `<=` and `>` made `>=` (a loop that runs one round more).
//!
//! **What a campaign shows.** Per kind: the mutants made, and how many each judge caught.
//! The first version of this module claimed "every mutant that faults is rejected" for the
//! static rule of #186; two reviews showed the rule did not hold it (ADR-0045, "The record of
//! ADR-0036"), and the claim is now the model's: every mutant that changes behaviour is killed.

use std::collections::{HashMap, HashSet};

use onuri_interp::front::{Candidate, borrowck, loans, ref_params};
use onuri_interp::ir::{Func, Inst, Lit, Module, Op, Term, Ty};

use crate::{Rng, Verdict};

/// What a mutation does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    ShrinkStore,
    ShrinkCall,
    HoistLoad,
    DropReload,
    StoreAfterCall,
    WrongField,
    GrowCall,
    LaunderSlot,
    LaunderNot,
    DetourBase,
    CapCheck,
    DropStore,
    DropCopy,
    ConstBump,
    DropCheck,
    FlipCmp,
}

impl Kind {
    pub const ALL: [Kind; 16] = [
        Kind::ShrinkStore,
        Kind::ShrinkCall,
        Kind::HoistLoad,
        Kind::DropReload,
        Kind::StoreAfterCall,
        Kind::WrongField,
        Kind::GrowCall,
        Kind::LaunderSlot,
        Kind::LaunderNot,
        Kind::DetourBase,
        Kind::CapCheck,
        Kind::DropStore,
        Kind::DropCopy,
        Kind::ConstBump,
        Kind::DropCheck,
        Kind::FlipCmp,
    ];
    /// The kinds of the first version: each is an edit between a length load and an access.
    pub const LENGTH: [Kind; 5] = [
        Kind::ShrinkStore,
        Kind::ShrinkCall,
        Kind::HoistLoad,
        Kind::DropReload,
        Kind::StoreAfterCall,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Kind::ShrinkStore => "shrink_store",
            Kind::ShrinkCall => "shrink_call",
            Kind::HoistLoad => "hoist_load",
            Kind::DropReload => "drop_reload",
            Kind::StoreAfterCall => "store_after_call",
            Kind::WrongField => "wrong_field",
            Kind::GrowCall => "grow_call",
            Kind::LaunderSlot => "launder_slot",
            Kind::LaunderNot => "launder_not",
            Kind::DetourBase => "detour_base",
            Kind::CapCheck => "cap_check",
            Kind::DropStore => "drop_store",
            Kind::DropCopy => "drop_copy",
            Kind::ConstBump => "const_bump",
            Kind::DropCheck => "drop_check",
            Kind::FlipCmp => "flip_cmp",
        }
    }
}

/// One place where one mutation applies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Site {
    pub func: String,
    pub kind: Kind,
    /// The header load (block, instruction) the mutation is about; for
    /// [`Kind::StoreAfterCall`] the store.
    pub load: (usize, usize),
    /// Where the mutation goes: the instruction it is inserted before (`ShrinkStore`,
    /// `ShrinkCall`, `GrowCall` and the four laundered shrinks), the first load
    /// (`DropReload`), the call (`StoreAfterCall`). For `WrongField` the first number is the
    /// field loaded instead, for `ConstBump` the new constant; the other kinds change the
    /// instruction `load` names and leave this alone.
    pub at: (usize, usize),
}

impl Site {
    pub fn describe(&self) -> String {
        format!(
            "{} in {}: load at {:?}, applied at {:?}",
            self.kind.name(),
            self.func,
            self.load,
            self.at
        )
    }
}

/// Whether `name` is a function the std generators emit: a collection method, drop glue, or
/// a function of the text library.
pub fn generated(name: &str) -> bool {
    [
        "@Vec<",
        "@FixedVec<",
        "@Map<",
        "@FixedMap<",
        "@FixedString<",
        "@Ring<",
        "@drop.",
        "@text.",
    ]
    .iter()
    .any(|p| name.starts_with(p))
}

/// A header pointer as a path from a parameter of the function: the parameter and the fields
/// taken from it by `field.addr` alone. It can be computed again anywhere in the function.
type Header = (String, Vec<u32>);

fn defs(f: &Func) -> HashMap<&str, &Op> {
    f.blocks
        .iter()
        .flat_map(|b| &b.insts)
        .filter_map(|i| Some((i.dest.as_deref()?, &i.op)))
        .collect()
}

/// `p` as a field path from a parameter.
fn header_of(f: &Func, defs: &HashMap<&str, &Op>, p: &str) -> Option<Header> {
    let mut fields = Vec::new();
    let mut cur = p;
    loop {
        if f.params.iter().any(|(n, _)| n == cur) {
            fields.reverse();
            return Some((cur.to_string(), fields));
        }
        match defs.get(cur)? {
            Op::FieldAddr(q, k) => {
                fields.push(*k);
                cur = q;
            }
            _ => return None,
        }
    }
}

/// The integer loads of `f` from a field of a header reached from a parameter by fields alone
/// (the length, the capacity and the like): (block, instruction, header, field).
fn header_loads(f: &Func) -> Vec<(usize, usize, Header, u32)> {
    let d = defs(f);
    // A value used as a pointer is no length.
    let mut ptr_use: HashSet<&str> = HashSet::new();
    for i in f.blocks.iter().flat_map(|b| &b.insts) {
        match &i.op {
            Op::Load(p) | Op::FieldAddr(p, _) | Op::ElemAddr(p, _) | Op::HeapFree(p) => {
                ptr_use.insert(p);
            }
            Op::Store(p, _) => {
                ptr_use.insert(p);
            }
            Op::CopyBytes(a, b, _) => {
                ptr_use.insert(a);
                ptr_use.insert(b);
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    for (bi, b) in f.blocks.iter().enumerate() {
        for (k, i) in b.insts.iter().enumerate() {
            let (Op::Load(p), Some(dest)) = (&i.op, &i.dest) else {
                continue;
            };
            let Some(Op::FieldAddr(h, field)) = d.get(p.as_str()) else {
                continue;
            };
            if ptr_use.contains(dest.as_str()) {
                continue;
            }
            if let Some(h) = header_of(f, &d, h) {
                out.push((bi, k, h, *field));
            }
        }
    }
    out
}

/// The type a header path leads to from its parameter.
fn header_ty<'a>(f: &'a Func, h: &Header) -> Option<&'a Ty> {
    let mut t = &f.params.iter().find(|(n, _)| *n == h.0)?.1;
    if let Ty::Ptr { pointee, .. } = t {
        t = pointee.as_ref();
    }
    for k in &h.1 {
        match t {
            Ty::Struct(_, fs) => t = fs.get(*k as usize)?,
            _ => return None,
        }
    }
    Some(t)
}

/// The other fields of the header of the load `l` that hold an integer of the same type.
fn other_int_fields(
    f: &Func,
    loads: &[(usize, usize, Header, u32)],
    l: (usize, usize),
) -> Vec<u32> {
    let Some((_, _, h, field)) = loads.iter().find(|(b, k, ..)| (*b, *k) == l) else {
        return Vec::new();
    };
    let Some(Ty::Struct(_, fs)) = header_ty(f, h) else {
        return Vec::new();
    };
    let Some(want @ Ty::Int { .. }) = fs.get(*field as usize) else {
        return Vec::new();
    };
    (0..fs.len() as u32)
        .filter(|k| k != field && &fs[*k as usize] == want)
        .collect()
}

fn successors(f: &Func, b: usize) -> Vec<usize> {
    let labels: Vec<&String> = match &f.blocks[b].term {
        Term::Br(l, _) => vec![l],
        Term::CondBr(_, (a, _), (c, _)) => vec![a, c],
        Term::Switch(_, (d, _), cases) => std::iter::once(d)
            .chain(cases.iter().map(|(_, (l, _))| l))
            .collect(),
        Term::Ret(_) | Term::Trap(_) => Vec::new(),
    };
    labels
        .into_iter()
        .filter_map(|l| f.blocks.iter().position(|x| x.label == *l))
        .collect()
}

/// The blocks reached from block `b` by one or more edges.
fn reach(f: &Func, b: usize) -> HashSet<usize> {
    let (mut seen, mut work) = (HashSet::new(), successors(f, b));
    while let Some(x) = work.pop() {
        if seen.insert(x) {
            work.extend(successors(f, x));
        }
    }
    seen
}

/// Every mutation site of the generated functions of `m`.
pub fn sites(m: &Module) -> Vec<Site> {
    let mut out = Vec::new();
    for f in m.fns.iter().filter(|f| generated(&f.name)) {
        let loads = header_loads(f);
        let d = defs(f);
        let accesses: Vec<(usize, usize)> = f
            .blocks
            .iter()
            .enumerate()
            .flat_map(|(bi, b)| {
                b.insts
                    .iter()
                    .enumerate()
                    .filter(|(_, i)| matches!(i.op, Op::ElemAddr(..)))
                    .map(move |(k, _)| (bi, k))
            })
            .collect();
        let reaches: Vec<HashSet<usize>> = (0..f.blocks.len()).map(|b| reach(f, b)).collect();
        // (block, instruction) is after `a` and before `c` on some path.
        let between = |a: (usize, usize), p: (usize, usize), c: (usize, usize)| {
            let after = |x: (usize, usize), y: (usize, usize)| {
                (x.0 == y.0 && y.1 > x.1) || reaches[x.0].contains(&y.0)
            };
            // `p` is the instruction the mutation goes before: after the load, and the access
            // at or after it.
            after(a, p) && (p == c || after(p, c))
        };
        for (lb, lk, _, _) in &loads {
            let l = (*lb, *lk);
            for (bi, b) in f.blocks.iter().enumerate() {
                for (k, inst) in b.insts.iter().enumerate() {
                    let p = (bi, k);
                    if matches!(inst.op, Op::StackAlloc(_))
                        || !accesses.iter().any(|e| between(l, p, *e))
                    {
                        continue;
                    }
                    for kind in [
                        Kind::ShrinkStore,
                        Kind::ShrinkCall,
                        Kind::GrowCall,
                        Kind::LaunderSlot,
                        Kind::LaunderNot,
                        Kind::DetourBase,
                        Kind::CapCheck,
                    ] {
                        // The laundered kinds rewrite the next access of the block.
                        let rewrites =
                            !matches!(kind, Kind::ShrinkStore | Kind::ShrinkCall | Kind::GrowCall);
                        if rewrites
                            && !b.insts[k..]
                                .iter()
                                .any(|i| matches!(i.op, Op::ElemAddr(..)))
                        {
                            continue;
                        }
                        out.push(Site {
                            func: f.name.clone(),
                            kind,
                            load: l,
                            at: p,
                        });
                    }
                }
            }
            for other in other_int_fields(f, &loads, l) {
                out.push(Site {
                    func: f.name.clone(),
                    kind: Kind::WrongField,
                    load: l,
                    at: (other as usize, 0),
                });
            }
            if *lb != 0 {
                out.push(Site {
                    func: f.name.clone(),
                    kind: Kind::HoistLoad,
                    load: l,
                    at: (0, f.blocks[0].insts.len()),
                });
            }
        }
        for (i, (b1, k1, h1, f1)) in loads.iter().enumerate() {
            for (b2, k2, h2, f2) in &loads[i + 1..] {
                // An earlier block may not dominate: such a mutant is ill-formed and is
                // counted as invalid.
                let first_dominates = b1 < b2 || (b1 == b2 && k1 < k2);
                if h1 == h2 && f1 == f2 && first_dominates {
                    out.push(Site {
                        func: f.name.clone(),
                        kind: Kind::DropReload,
                        load: (*b2, *k2),
                        at: (*b1, *k1),
                    });
                }
            }
        }
        for (bi, b) in f.blocks.iter().enumerate() {
            for (k, i) in b.insts.iter().enumerate() {
                let one = |kind, at| Site {
                    func: f.name.clone(),
                    kind,
                    load: (bi, k),
                    at,
                };
                match &i.op {
                    Op::CopyBytes(..) => out.push(one(Kind::DropCopy, (0, 0))),
                    Op::Store(p, _) if matches!(d.get(p.as_str()), Some(Op::ElemAddr(..))) => {
                        out.push(one(Kind::DropCopy, (0, 0)))
                    }
                    Op::BoundsCheck(..) => out.push(one(Kind::DropCheck, (0, 0))),
                    Op::Cmp(onuri_interp::ir::CmpOp::Lt | onuri_interp::ir::CmpOp::Gt, ..) => {
                        out.push(one(Kind::FlipCmp, (0, 0)))
                    }
                    Op::Const(Ty::Int { bits: 32, .. }, Lit::Int(1)) => {
                        out.push(one(Kind::ConstBump, (0, 0)));
                        out.push(one(Kind::ConstBump, (2, 0)));
                    }
                    _ => {}
                }
                let Op::Store(p, _) = &i.op else { continue };
                if !matches!(d.get(p.as_str()), Some(Op::FieldAddr(h, _)) if header_of(f, &d, h).is_some())
                {
                    continue;
                }
                out.push(one(Kind::DropStore, (0, 0)));
                for (c, j) in b.insts.iter().enumerate().skip(k + 1) {
                    if matches!(j.op, Op::Call(..)) {
                        out.push(Site {
                            func: f.name.clone(),
                            kind: Kind::StoreAfterCall,
                            load: (bi, k),
                            at: (bi, c),
                        });
                    }
                }
            }
        }
    }
    out
}

fn inst(dest: Option<String>, op: Op, line: usize) -> Inst {
    Inst { dest, op, line }
}

/// The instructions that compute the address of field `field` of the header `h` again, and
/// the name of that address. `n` makes the names fresh.
fn field_again(h: &Header, field: u32, n: usize, line: usize) -> (Vec<Inst>, String) {
    let mut out = Vec::new();
    let mut cur = h.0.clone();
    for (j, k) in h.1.iter().chain([&field]).enumerate() {
        let name = format!("%mut.{n}.f{j}");
        out.push(inst(
            Some(name.clone()),
            Op::FieldAddr(cur.clone(), *k),
            line,
        ));
        cur = name;
    }
    (out, cur)
}

/// The header pointer `h` computed again.
fn header_again(h: &Header, n: usize, line: usize) -> (Vec<Inst>, String) {
    let mut out = Vec::new();
    let mut cur = h.0.clone();
    for (j, k) in h.1.iter().enumerate() {
        let name = format!("%mut.{n}.h{j}");
        out.push(inst(
            Some(name.clone()),
            Op::FieldAddr(cur.clone(), *k),
            line,
        ));
        cur = name;
    }
    (out, cur)
}

fn u32t() -> Ty {
    Ty::Int {
        signed: false,
        bits: 32,
    }
}

/// Apply `site` to `m`. `false` when it does not apply (the function has no `truncate`, …);
/// the module is then unchanged. The result may still be ill-formed IR (a moved value that no
/// longer dominates a use): the caller checks it.
pub fn apply(m: &mut Module, site: &Site) -> bool {
    let truncate = site
        .func
        .rsplit_once('.')
        .map(|(c, _)| format!("{c}.truncate"))
        .filter(|_| !site.func.starts_with("@drop."))
        .or_else(|| {
            site.func
                .strip_prefix("@drop.")
                .map(|c| format!("@{c}.truncate"))
        })
        .filter(|t| m.func(t).is_some_and(|g| g.params.len() == 2));
    let grow = truncate
        .as_ref()
        .map(|t| t.replace(".truncate", ".grow"))
        .filter(|t| m.func(t).is_some_and(|g| g.params.len() == 3));
    let Some(f) = m.fns.iter_mut().find(|f| f.name == site.func) else {
        return false;
    };
    let loads = header_loads(f);
    let (lb, lk) = site.load;
    let line = f.blocks[lb].insts.get(lk).map_or(0, |i| i.line);
    match site.kind {
        Kind::ShrinkStore
        | Kind::ShrinkCall
        | Kind::GrowCall
        | Kind::LaunderSlot
        | Kind::LaunderNot
        | Kind::DetourBase
        | Kind::CapCheck => {
            let Some((_, _, h, field)) = loads.iter().find(|(b, k, ..)| (*b, *k) == site.load)
            else {
                return false;
            };
            let (b, k) = site.at;
            // The laundered kinds: the next access of the block, rewritten first (it is at or
            // after the place the call goes, so the call's position stays).
            if !matches!(
                site.kind,
                Kind::ShrinkStore | Kind::ShrinkCall | Kind::GrowCall
            ) {
                let Some(e) = (k..f.blocks[b].insts.len())
                    .find(|j| matches!(f.blocks[b].insts[*j].op, Op::ElemAddr(..)))
                else {
                    return false;
                };
                let Op::ElemAddr(base, idx) = f.blocks[b].insts[e].op.clone() else {
                    unreachable!()
                };
                let n = |s: &str| format!("%mut.1.{s}");
                let mut pre = Vec::new();
                let (mut nb, mut ni) = (base.clone(), idx.clone());
                match site.kind {
                    Kind::LaunderSlot => {
                        f.blocks[0]
                            .insts
                            .insert(0, inst(Some(n("s")), Op::StackAlloc(u32t()), line));
                        pre.push(inst(None, Op::Store(n("s"), idx), line));
                        pre.push(inst(Some(n("i")), Op::Load(n("s")), line));
                        ni = n("i");
                    }
                    Kind::LaunderNot => {
                        pre.push(inst(Some(n("a")), Op::Not(idx), line));
                        pre.push(inst(Some(n("i")), Op::Not(n("a")), line));
                        ni = n("i");
                    }
                    Kind::DetourBase => {
                        pre.push(inst(Some(n("z")), Op::Const(u32t(), Lit::Int(0)), line));
                        pre.push(inst(Some(n("d")), Op::ElemAddr(base, n("z")), line));
                        nb = n("d");
                    }
                    _ => {
                        // The capacity: field 2 of a `Vec`'s header.
                        let Some(Ty::Struct(_, fs)) = header_ty(f, h) else {
                            return false;
                        };
                        if !matches!(fs.get(2), Some(Ty::Int { bits: 32, .. })) {
                            return false;
                        }
                        let (is, p) = field_again(h, 2, 1, line);
                        pre.extend(is);
                        pre.push(inst(Some(n("c")), Op::Load(p), line));
                        pre.push(inst(None, Op::BoundsCheck(idx, n("c")), line));
                    }
                }
                // The slot's `stack.alloc` moved every instruction of block 0 down by one.
                let e = e + usize::from(site.kind == Kind::LaunderSlot && b == 0);
                f.blocks[b].insts[e].op = Op::ElemAddr(nb, ni);
                f.blocks[b].insts.splice(e..e, pre);
            }
            let k = k + usize::from(site.kind == Kind::LaunderSlot && b == 0);
            let site_at = (b, k);
            let zero = "%mut.0.z".to_string();
            let mut new = vec![inst(
                Some(zero.clone()),
                Op::Const(u32t(), Lit::Int(0)),
                line,
            )];
            if site.kind == Kind::ShrinkStore {
                let (is, p) = field_again(h, *field, 0, line);
                new.extend(is);
                new.push(inst(None, Op::Store(p, zero), line));
            } else if site.kind == Kind::GrowCall {
                let Some(g) = grow else { return false };
                if !h.1.is_empty() {
                    return false;
                }
                new = vec![
                    inst(Some(zero.clone()), Op::Const(u32t(), Lit::Int(64)), line),
                    inst(
                        Some("%mut.0.f".into()),
                        Op::Const(Ty::Bool, Lit::Bool(false)),
                        line,
                    ),
                    inst(
                        Some("%mut.0.g".into()),
                        Op::Call(g, vec![h.0.clone(), zero, "%mut.0.f".into()]),
                        line,
                    ),
                ];
            } else {
                let Some(t) = truncate else { return false };
                // `truncate` takes the collection: for a `Map`'s entries the header one field
                // in is a `Vec` of another type, so only a parameter itself is passed.
                if !h.1.is_empty() {
                    return false;
                }
                let (is, p) = header_again(h, 0, line);
                new.extend(is);
                new.push(inst(None, Op::Call(t, vec![p, zero]), line));
            }
            let (b, k) = site_at;
            f.blocks[b].insts.splice(k..k, new);
            true
        }
        Kind::WrongField => {
            let Some(Op::Load(p)) = f.blocks[lb].insts.get(lk).map(|i| i.op.clone()) else {
                return false;
            };
            for i in f.blocks.iter_mut().flat_map(|b| &mut b.insts) {
                if i.dest.as_deref() == Some(p.as_str())
                    && let Op::FieldAddr(_, k) = &mut i.op
                {
                    *k = site.at.0 as u32;
                    return true;
                }
            }
            false
        }
        Kind::DropStore | Kind::DropCopy | Kind::DropCheck => {
            if lk >= f.blocks[lb].insts.len() {
                return false;
            }
            f.blocks[lb].insts.remove(lk);
            true
        }
        Kind::ConstBump => match f.blocks[lb].insts.get_mut(lk).map(|i| &mut i.op) {
            Some(Op::Const(_, v @ Lit::Int(1))) => {
                *v = Lit::Int(site.at.0 as i128);
                true
            }
            _ => false,
        },
        Kind::FlipCmp => match f.blocks[lb].insts.get_mut(lk).map(|i| &mut i.op) {
            Some(Op::Cmp(c, ..)) => {
                use onuri_interp::ir::CmpOp;
                *c = match c {
                    CmpOp::Lt => CmpOp::Le,
                    CmpOp::Gt => CmpOp::Ge,
                    _ => return false,
                };
                true
            }
            _ => false,
        },
        Kind::HoistLoad => {
            let Some((_, _, h, field)) = loads.iter().find(|(b, k, ..)| (*b, *k) == site.load)
            else {
                return false;
            };
            let mut ld = f.blocks[lb].insts.remove(lk);
            let (mut is, p) = field_again(h, *field, 0, line);
            ld.op = Op::Load(p);
            is.push(ld);
            f.blocks[0].insts.extend(is);
            true
        }
        Kind::DropReload => {
            let (b1, k1) = site.at;
            let (Some(first), Some(second)) = (
                f.blocks[b1].insts.get(k1).and_then(|i| i.dest.clone()),
                f.blocks[lb].insts.get(lk).and_then(|i| i.dest.clone()),
            ) else {
                return false;
            };
            f.blocks[lb].insts.remove(lk);
            for b in &mut f.blocks {
                for i in &mut b.insts {
                    for o in onuri_interp::check::operands_mut(&mut i.op) {
                        if *o == second {
                            o.clone_from(&first);
                        }
                    }
                }
                let ops: Vec<&mut String> = match &mut b.term {
                    Term::Br(_, a) => a.iter_mut().collect(),
                    Term::CondBr(c, (_, a), (_, d)) => std::iter::once(c)
                        .chain(a.iter_mut())
                        .chain(d.iter_mut())
                        .collect(),
                    Term::Switch(c, (_, a), cases) => std::iter::once(c)
                        .chain(a.iter_mut())
                        .chain(cases.iter_mut().flat_map(|(_, (_, a))| a.iter_mut()))
                        .collect(),
                    Term::Ret(r) => r.iter_mut().collect(),
                    Term::Trap(_) => Vec::new(),
                };
                for o in ops {
                    if *o == second {
                        o.clone_from(&first);
                    }
                }
            }
            true
        }
        Kind::StoreAfterCall => {
            let (b, c) = site.at;
            if b != lb || c <= lk || c >= f.blocks[b].insts.len() {
                return false;
            }
            let st = f.blocks[b].insts.remove(lk);
            f.blocks[b].insts.insert(c, st);
            true
        }
    }
}

/// What a campaign counted. `rejected` and `accepted` are verdicts of the IR check on a
/// well-formed mutant; `fault` and `clean` are its run under the debug checks and the loan
/// tracker.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Stats {
    /// Programs offered, and those used as a base (both checkers accept, the run is clean).
    pub programs: u64,
    pub bases: u64,
    /// Well-formed mutants.
    pub mutants: u64,
    /// Mutants that are not well-formed IR (not counted in `mutants`).
    pub invalid: u64,
    pub rejected_fault: u64,
    pub rejected_clean: u64,
    pub accepted_clean: u64,
    /// Accepted by the IR check and a fault at run time.
    pub holes: u64,
    /// Runs that ended in an internal failure of the interpreter (neither clean nor a fault).
    pub internal: u64,
    /// Rejected mutants by the rule of their first error.
    pub rules: std::collections::BTreeMap<String, u64>,
    /// Mutants by kind: (mutants, rejected, faults, accepted and fault).
    pub kinds: std::collections::BTreeMap<&'static str, (u64, u64, u64, u64)>,
}

impl Stats {
    pub fn add(&mut self, o: &Stats) {
        self.programs += o.programs;
        self.bases += o.bases;
        self.mutants += o.mutants;
        self.invalid += o.invalid;
        self.rejected_fault += o.rejected_fault;
        self.rejected_clean += o.rejected_clean;
        self.accepted_clean += o.accepted_clean;
        self.holes += o.holes;
        self.internal += o.internal;
        for (k, v) in &o.rules {
            *self.rules.entry(k.clone()).or_default() += v;
        }
        for (k, v) in &o.kinds {
            let e = self.kinds.entry(k).or_default();
            e.0 += v.0;
            e.1 += v.1;
            e.2 += v.2;
            e.3 += v.3;
        }
    }
    pub fn rejected(&self) -> u64 {
        self.rejected_fault + self.rejected_clean
    }
    pub fn to_json(&self) -> String {
        let rules: Vec<String> = self
            .rules
            .iter()
            .map(|(k, v)| format!("{k:?}: {v}"))
            .collect();
        let kinds: Vec<String> = self
            .kinds
            .iter()
            .map(|(k, (n, r, x, h))| {
                format!(
                    "{k:?}: {{\"mutants\": {n}, \"rejected\": {r}, \"faults\": {x}, \"accepted_and_clean\": {}, \"accepted_and_fault_holes\": {h}}}",
                    n - r - h
                )
            })
            .collect();
        format!(
            "{{\"programs\": {}, \"bases\": {}, \"mutants\": {}, \"invalid\": {}, \"rejected\": {}, \"rejected_and_fault\": {}, \"rejected_and_clean\": {}, \"accepted_and_clean\": {}, \"accepted_and_fault_holes\": {}, \"internal\": {}, \"rules\": {{{}}}, \"kinds\": {{{}}}}}",
            self.programs,
            self.bases,
            self.mutants,
            self.invalid,
            self.rejected(),
            self.rejected_fault,
            self.rejected_clean,
            self.accepted_clean,
            self.holes,
            self.internal,
            rules.join(", "),
            kinds.join(", ")
        )
    }
}

/// A mutant the IR check accepts that faults at run time.
#[derive(Debug, Clone)]
pub struct Hole {
    pub site: Site,
    pub diag: String,
    /// The mutated function.
    pub ir: String,
}

/// Mutate the generated functions of `src` at up to `per` sites chosen by `seed` (all sites
/// when there are no more than `per`), and judge each mutant.
pub fn mutate_source(src: &str, seed: u64, per: usize) -> (Stats, Vec<Hole>) {
    mutate_source_kinds(src, seed, per, &Kind::ALL)
}

/// [`mutate_source`] with the mutations of `kinds` only. The sites are taken kind by kind in
/// turn, so a kind with few sites is not crowded out by one with many.
pub fn mutate_source_kinds(src: &str, seed: u64, per: usize, kinds: &[Kind]) -> (Stats, Vec<Hole>) {
    let mut st = Stats {
        programs: 1,
        ..Stats::default()
    };
    let mut holes = Vec::new();
    let lib = crate::is_library(src);
    let sh = borrowck::shadow(src, Candidate::A, lib);
    let (Ok(()), Some(ir), Some(base)) = (&sh.old, &sh.ir, &sh.marked) else {
        return (st, holes);
    };
    if !ir.is_empty() {
        return (st, holes);
    }
    let Ok(checks) = ref_params(src) else {
        return (st, holes);
    };
    if crate::run_marked(base, checks.clone(), src) != Verdict::Clean {
        return (st, holes);
    }
    st.bases = 1;
    let mut rng = Rng::new(seed ^ 0x6d75_7461_7465);
    let mut by_kind: Vec<Vec<Site>> = kinds.iter().map(|_| Vec::new()).collect();
    for s in sites(&base.module) {
        if let Some(k) = kinds.iter().position(|k| *k == s.kind) {
            by_kind[k].push(s);
        }
    }
    let mut all = Vec::new();
    while all.len() < per && by_kind.iter().any(|v| !v.is_empty()) {
        for v in &mut by_kind {
            if !v.is_empty() && all.len() < per {
                let k = rng.below(v.len());
                all.push(v.swap_remove(k));
            }
        }
    }
    for site in all {
        let mut mk = base.clone();
        if !apply(&mut mk.module, &site) {
            continue;
        }
        if onuri_interp::check::check(&mk.module).is_err() {
            st.invalid += 1;
            continue;
        }
        st.mutants += 1;
        let errs = loans::check(&mk);
        let run = crate::run_marked(&mk, checks.clone(), src);
        let fault = match &run {
            Verdict::Hole { .. } => true,
            Verdict::Internal { .. } => {
                st.internal += 1;
                false
            }
            _ => false,
        };
        let kind = st.kinds.entry(site.kind.name()).or_default();
        kind.0 += 1;
        kind.1 += u64::from(!errs.is_empty());
        kind.2 += u64::from(fault);
        kind.3 += u64::from(errs.is_empty() && fault);
        match (errs.first(), fault) {
            (Some(d), _) => {
                *st.rules.entry(crate::rule_of(d)).or_default() += 1;
                if fault {
                    st.rejected_fault += 1;
                } else {
                    st.rejected_clean += 1;
                }
            }
            (None, false) => st.accepted_clean += 1,
            (None, true) => {
                st.holes += 1;
                let Verdict::Hole { diag, .. } = run else {
                    unreachable!()
                };
                holes.push(Hole {
                    ir: mk
                        .module
                        .func(&site.func)
                        .map(onuri_interp::ir::print::func)
                        .unwrap_or_default(),
                    site,
                    diag,
                });
            }
        }
    }
    (st, holes)
}

/// Apply a hand-written edit script to `m` (the holes of the reviews of #186 are kept as such
/// scripts in `fuzz-borrow/tests/data/holes`). Block and instruction numbers are those of the
/// function as the generator emitted it, so a script lists its edits from the back of a block
/// to the front. Lines:
///
/// - `fn @name`: the function the next edits change;
/// - `clone @a => @b`: a copy of `@a` named `@b`, which the next edits change;
/// - `del B K [N]`: delete `N` (default 1) instructions of block `B` from instruction `K`;
/// - `ins B K` and indented IR lines: insert them before instruction `K` of block `B`;
/// - `term B` and one indented IR line: the new terminator of block `B`;
/// - `newblock` and indented IR lines (a label first): blocks added at the end;
/// - `callee B K @g`: instruction `K` of block `B` calls `@g` instead.
///
/// Gives the functions it changed. The result may be ill-formed IR; the caller checks it.
pub fn apply_script(m: &mut Module, script: &str) -> Result<Vec<String>, String> {
    fn snippet(lines: &[&str]) -> Result<Vec<onuri_interp::ir::Block>, String> {
        let has_label = lines.iter().any(|l| l.trim_start().starts_with('^'));
        let has_term = lines.last().is_some_and(|l| {
            let t = l.trim_start();
            ["br ", "ret", "cond_br", "trap", "switch"]
                .iter()
                .any(|p| t.starts_with(p))
        });
        let mut s = String::from("onuri.ir 0\nfn @x() -> unit {\n");
        if !has_label {
            s.push_str("^e:\n");
        }
        for l in lines {
            s.push_str(l);
            s.push('\n');
        }
        if !has_term {
            s.push_str("  ret\n");
        }
        s.push_str("}\n");
        match onuri_interp::parse::parse(&s) {
            Ok(m) => Ok(m.fns[0].blocks.clone()),
            Err(d) => Err(format!("edit script: {}\n{s}", d.to_json())),
        }
    }
    let lines: Vec<&str> = script.lines().collect();
    let mut cur: Option<String> = None;
    let mut touched = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let l = lines[i];
        i += 1;
        if l.trim().is_empty() || l.starts_with('#') {
            continue;
        }
        let from = i;
        while i < lines.len() && (lines[i].starts_with(' ') || lines[i].starts_with('\t')) {
            i += 1;
        }
        let body = &lines[from..i];
        let w: Vec<&str> = l.split_whitespace().collect();
        let num = |k: usize| -> Result<usize, String> {
            w.get(k)
                .and_then(|x| x.parse().ok())
                .ok_or_else(|| format!("edit script: a number is missing in `{l}`"))
        };
        match w[0] {
            "fn" => {
                let name = l[3..].trim().to_string();
                if m.func(&name).is_none() {
                    return Err(format!("edit script: no function {name}"));
                }
                touched.push(name.clone());
                cur = Some(name);
            }
            "clone" => {
                let (a, b) = l[6..]
                    .split_once(" => ")
                    .ok_or_else(|| format!("edit script: `{l}`"))?;
                let mut f = m
                    .func(a.trim())
                    .ok_or_else(|| format!("edit script: no function {a}"))?
                    .clone();
                f.name = b.trim().to_string();
                m.fns.push(f);
                touched.push(b.trim().to_string());
                cur = Some(b.trim().to_string());
            }
            d => {
                let name = cur.clone().ok_or("edit script: `fn` comes first")?;
                let f = m
                    .fns
                    .iter_mut()
                    .find(|f| f.name == name)
                    .ok_or("edit script: the function is gone")?;
                let b = num(1).unwrap_or(0);
                if d != "newblock" && b >= f.blocks.len() {
                    return Err(format!("edit script: no block {b} in {name}"));
                }
                match d {
                    "del" => {
                        let (k, n) = (num(2)?, num(3).unwrap_or(1));
                        if k + n > f.blocks[b].insts.len() {
                            return Err(format!("edit script: `{l}` is past the block's end"));
                        }
                        f.blocks[b].insts.drain(k..k + n);
                    }
                    "ins" => {
                        let k = num(2)?.min(f.blocks[b].insts.len());
                        let line = f.blocks[b]
                            .insts
                            .get(k)
                            .or(f.blocks[b].insts.last())
                            .map_or(0, |x| x.line);
                        let new: Vec<Inst> = snippet(body)?[0]
                            .insts
                            .iter()
                            .cloned()
                            .map(|mut x| {
                                x.line = line;
                                x
                            })
                            .collect();
                        f.blocks[b].insts.splice(k..k, new);
                    }
                    "term" => f.blocks[b].term = snippet(body)?[0].term.clone(),
                    "newblock" => f.blocks.extend(snippet(body)?),
                    "callee" => {
                        let k = num(2)?;
                        match (f.blocks[b].insts.get_mut(k).map(|i| &mut i.op), w.get(3)) {
                            (Some(Op::Call(c, _)), Some(g)) => *c = g.to_string(),
                            _ => return Err(format!("edit script: `{l}` names no call")),
                        }
                    }
                    x => return Err(format!("edit script: unknown line `{x}`")),
                }
            }
        }
    }
    Ok(touched)
}

/// What the IR check and a run say about one module: the rule of each error, and the run's
/// verdict under the debug checks and the loan tracker.
pub fn judge(mk: &borrowck::Marked, src: &str) -> Result<(Vec<String>, Verdict), String> {
    onuri_interp::check::check(&mk.module).map_err(|e| e[0].to_json())?;
    let checks = ref_params(src).map_err(|d| d.to_json())?;
    let errs = loans::check(mk).iter().map(crate::rule_of).collect();
    Ok((errs, crate::run_marked(mk, checks, src)))
}

/// A stable hash of a function's text (FNV-1a, 64 bits, as 12 hex digits): it keys a
/// survivor to the function text it was made from, so a listed survivor is not matched by a
/// mutant of a changed generator at the same position.
pub fn text_hash(text: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in text.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{:012x}", h >> 16)
}

/// A mutant no case of any driver with its function text kills.
#[derive(Debug, Clone)]
pub struct Survivor {
    /// The drawing family's driver with that text whose name sorts first (the key's).
    pub named: String,
    /// The drivers that have the mutated function's text, the drawing family's first.
    pub drivers: Vec<String>,
    pub site: Site,
    /// [`text_hash`] of the function as generated.
    pub hash: String,
    /// What the mutation changed, then the mutant.
    pub ir: String,
}

impl Survivor {
    /// How `tests/data/model/survivors.txt` names it: [`Survivor::named`], the mutation, the
    /// hash of the function text.
    pub fn key(&self) -> String {
        format!("{} | {} | {}", self.named, self.site.describe(), self.hash)
    }
}

/// What the reference model says of the mutants of the drivers (`crate::model`, ADR-0045).
#[derive(Debug, Clone, Default)]
pub struct ModelStats {
    /// Well-formed mutants run.
    pub mutants: u64,
    /// Draws that were not well-formed IR (each is replaced by another draw), by kind.
    pub invalid: u64,
    pub invalid_kinds: std::collections::BTreeMap<&'static str, u64>,
    /// Mutants on which some case of the suite disagrees with the model.
    pub killed: u64,
    /// Of those, the mutants that only a driver of another family killed (a path dead in the
    /// family the mutant was drawn from, live in another with the same function text).
    pub killed_elsewhere: u64,
    /// By kind: (mutants, killed).
    pub kinds: std::collections::BTreeMap<&'static str, (u64, u64)>,
    /// By mutated function (its name with the type arguments of the drawing driver):
    /// (mutants, killed).
    pub funcs: std::collections::BTreeMap<String, (u64, u64)>,
    pub survivors: Vec<Survivor>,
    /// Survivors that were listed as read and were not run again ([`mutate_model_known`]).
    pub known: u64,
    /// Each killed mutant: the driver whose suite killed it (the first that did, the drawing
    /// family's cheapest drivers first), and the mutation.
    pub kills: Vec<(String, String)>,
}

impl ModelStats {
    pub fn add(&mut self, o: ModelStats) {
        self.mutants += o.mutants;
        self.invalid += o.invalid;
        self.killed += o.killed;
        self.killed_elsewhere += o.killed_elsewhere;
        self.known += o.known;
        for (k, v) in o.invalid_kinds {
            *self.invalid_kinds.entry(k).or_default() += v;
        }
        for (k, v) in o.kinds {
            let e = self.kinds.entry(k).or_default();
            e.0 += v.0;
            e.1 += v.1;
        }
        for (k, v) in o.funcs {
            let e = self.funcs.entry(k).or_default();
            e.0 += v.0;
            e.1 += v.1;
        }
        self.survivors.extend(o.survivors);
        self.kills.extend(o.kills);
    }
    pub fn to_json(&self) -> String {
        let table = |m: &std::collections::BTreeMap<String, (u64, u64)>| {
            m.iter()
                .map(|(k, (n, x))| {
                    format!(
                        "{k:?}: {{\"mutants\": {n}, \"killed\": {x}, \"survived\": {}}}",
                        n - x
                    )
                })
                .collect::<Vec<_>>()
                .join(", ")
        };
        let kinds = self
            .kinds
            .iter()
            .map(|(k, v)| (k.to_string(), *v))
            .collect();
        let invalid: Vec<String> = self
            .invalid_kinds
            .iter()
            .map(|(k, n)| format!("{k:?}: {n}"))
            .collect();
        format!(
            "{{\"mutants\": {}, \"killed\": {}, \"killed_elsewhere\": {}, \"survived\": {}, \"known_not_rerun\": {}, \"ill_formed_draws\": {}, \"ill_formed_by_kind\": {{{}}}, \"kinds\": {{{}}}, \"functions\": {{{}}}}}",
            self.mutants,
            self.killed,
            self.killed_elsewhere,
            self.survivors.len(),
            self.known,
            self.invalid,
            invalid.join(", "),
            table(&kinds),
            table(&self.funcs)
        )
    }
}

/// The function name with its type arguments made generic (`@Vec<u32>.grow` and
/// `@Vec<Conn>.grow` are both `Vec.grow`), for the per-function table.
fn func_class(name: &str) -> String {
    let mut out = String::new();
    let mut depth = 0;
    for ch in name.trim_start_matches('@').chars() {
        match ch {
            '<' => depth += 1,
            '>' => depth -= 1,
            c if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out
}

/// Mutate the generated functions of the families of drivers (one collection kind with one
/// element class, in its growth modes and limits, as locals and as globals): from each family,
/// up to `per` well-formed mutants, taken kind by kind in turn and chosen by `seed` plus the
/// family's index (a draw that is not well-formed IR is counted and replaced). A mutant is a
/// function's IR with one change; it is run on the suite of **every** driver of every family
/// that has that very function (the same text), and it is killed when some case of one of
/// them disagrees with the reference model. So a change on a path one driver never takes (the
/// copy loop of the inner vectors of `Vec<Vec<u32>>`, which is the outer one of `Vec<u32>`)
/// is judged by the drivers that take it. A mutant drawn by two families is run once.
pub fn mutate_model(
    families: &[Vec<(crate::model::Driver, crate::model::Suite)>],
    seed: u64,
    per: usize,
    kinds: &[Kind],
    threads: usize,
) -> ModelStats {
    mutate_model_known(families, seed, per, kinds, threads, &HashSet::new())
}

/// [`mutate_model`], except that a drawn mutant whose [`Survivor::key`] is in `known` (read,
/// and listed with its reason) is not run again: it is counted in
/// [`ModelStats::known`] and reported as a survivor as it is. The key holds the hash of
/// the function text, so a changed generator makes new keys, which are run.
pub fn mutate_model_known(
    families: &[Vec<(crate::model::Driver, crate::model::Suite)>],
    seed: u64,
    per: usize,
    kinds: &[Kind],
    threads: usize,
    known: &HashSet<String>,
) -> ModelStats {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let text = |m: &Module, f: &str| m.func(f).map(onuri_interp::ir::print::func);
    // Every driver that has a function text, by that text.
    let mut holders: HashMap<String, Vec<(usize, usize)>> = HashMap::new();
    for (fi, fam) in families.iter().enumerate() {
        for (di, (d, _)) in fam.iter().enumerate() {
            let live = reachable(&d.module);
            for f in &d.module.fns {
                if generated(&f.name) && live.contains(f.name.as_str()) {
                    holders
                        .entry(onuri_interp::ir::print::func(f))
                        .or_default()
                        .push((fi, di));
                }
            }
        }
    }
    let mut st = ModelStats::default();
    // The draws: (site, function text, drawing family).
    let mut all: Vec<(Site, String, usize)> = Vec::new();
    let mut seen: HashSet<(String, String)> = HashSet::new();
    for (fi, fam) in families.iter().enumerate() {
        let mut rng = Rng::new((seed + fi as u64) ^ 0x006d_6f64_656c);
        let mut index: HashSet<(String, String)> = HashSet::new();
        let mut by_kind: Vec<Vec<(Site, String, usize)>> =
            kinds.iter().map(|_| Vec::new()).collect();
        for (di, (d, _)) in fam.iter().enumerate() {
            // Only the functions the driver can reach: a mutant of one it never calls (the
            // text library is in every module) cannot be killed and says nothing.
            let live = reachable(&d.module);
            for s in sites(&d.module) {
                if !live.contains(s.func.as_str()) || !kinds.contains(&s.kind) {
                    continue;
                }
                let t = text(&d.module, &s.func).unwrap_or_default();
                if index.insert((t.clone(), s.describe())) {
                    let k = kinds.iter().position(|k| *k == s.kind).unwrap();
                    by_kind[k].push((s, t, di));
                }
            }
        }
        let mut taken = 0;
        while taken < per && by_kind.iter().any(|v| !v.is_empty()) {
            for v in &mut by_kind {
                if v.is_empty() || taken >= per {
                    continue;
                }
                let k = rng.below(v.len());
                let (site, t, di) = v.swap_remove(k);
                let mut m = fam[di].0.module.clone();
                if !apply(&mut m, &site) || onuri_interp::check::check(&m).is_err() {
                    st.invalid += 1;
                    *st.invalid_kinds.entry(site.kind.name()).or_default() += 1;
                    continue;
                }
                taken += 1;
                if seen.insert((t.clone(), site.describe())) {
                    all.push((site, t, fi));
                }
            }
        }
    }
    // Judge every mutant on every driver with its text (the workers run the loan tracker as
    // the caller's thread does).
    let tracker = crate::model::tracker();
    let next = AtomicUsize::new(0);
    let results = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..threads.max(1) {
            std::thread::Builder::new()
                .stack_size(256 << 20)
                .spawn_scoped(s, || {
                    crate::model::set_tracker(tracker);
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        let Some((site, t, from)) = all.get(i) else {
                            break;
                        };
                        if i.is_multiple_of(250) && std::env::var_os("MUTATE_PROGRESS").is_some() {
                            eprintln!("mutant {i} of {}", all.len());
                        }
                        let mut drivers = holders.get(t).cloned().unwrap_or_default();
                        // The drawing family first.
                        drivers.sort_by_key(|(fi, _)| *fi != *from);
                        let mut killer = None;
                        let mut ir = String::new();
                        // The key names the drawing family's driver whose name sorts first
                        // (not the cheapest suite, which moves when a suite changes).
                        let first = drivers
                            .iter()
                            .filter(|(fi, _)| fi == from)
                            .map(|(fi, di)| families[*fi][*di].0.cfg.name())
                            .min()
                            .unwrap_or_default();
                        let key = format!("{first} | {} | {}", site.describe(), text_hash(t));
                        let skip = known.contains(&key);
                        for (fi, di) in drivers.iter().filter(|_| !skip) {
                            let (d, suite) = &families[*fi][*di];
                            let mut m = d.module.clone();
                            if !apply(&mut m, site) || onuri_interp::check::check(&m).is_err() {
                                continue;
                            }
                            if crate::model::validate(suite, &m, d).is_some() {
                                killer = Some((*fi, d.cfg.name()));
                                break;
                            }
                            if ir.is_empty() {
                                // What the mutation changed, line by line, then the mutant.
                                let new = text(&m, &site.func).unwrap_or_default();
                                for l in t.lines().filter(|l| !new.lines().any(|n| n == *l)) {
                                    ir.push_str(&format!("// - {}\n", l.trim()));
                                }
                                for l in new.lines().filter(|l| !t.lines().any(|o| o == *l)) {
                                    ir.push_str(&format!("// + {}\n", l.trim()));
                                }
                                ir.push_str(&new);
                            }
                        }
                        let names: Vec<String> = drivers
                            .iter()
                            .map(|(fi, di)| families[*fi][*di].0.cfg.name())
                            .collect();
                        results.lock().unwrap().push((
                            i,
                            killer.map(|(k, name)| (k != *from, name)),
                            names,
                            ir,
                            skip,
                            first,
                        ));
                    }
                })
                .unwrap();
        }
    });
    let mut results = results.into_inner().unwrap();
    results.sort_by_key(|r| r.0);
    for (i, killed, drivers, ir, skipped, named) in results {
        let (site, t, _) = &all[i];
        st.mutants += 1;
        st.known += u64::from(skipped);
        let kind = st.kinds.entry(site.kind.name()).or_default();
        kind.0 += 1;
        let func = st.funcs.entry(func_class(&site.func)).or_default();
        func.0 += 1;
        match killed {
            Some((elsewhere, by)) => {
                st.kills
                    .push((by, format!("{} | {}", site.describe(), text_hash(t))));
                st.killed += 1;
                st.killed_elsewhere += u64::from(elsewhere);
                st.kinds.get_mut(site.kind.name()).unwrap().1 += 1;
                st.funcs.get_mut(&func_class(&site.func)).unwrap().1 += 1;
            }
            None => st.survivors.push(Survivor {
                named,
                drivers,
                site: site.clone(),
                hash: text_hash(t),
                ir,
            }),
        }
    }
    st
}

/// The functions of `m` reachable from its entry through calls and function addresses.
fn reachable(m: &Module) -> HashSet<&str> {
    let mut seen: HashSet<&str> = HashSet::new();
    let mut work: Vec<&str> = m
        .fns
        .iter()
        .filter(|f| f.name == "@main")
        .map(|f| f.name.as_str())
        .collect();
    while let Some(n) = work.pop() {
        if !seen.insert(n) {
            continue;
        }
        let Some(f) = m.func(n) else { continue };
        for i in f.blocks.iter().flat_map(|b| &b.insts) {
            match &i.op {
                Op::Call(c, _) => work.push(c.as_str()),
                op => {
                    // A function named as an operand (its address is taken).
                    for o in onuri_interp::check::operands(op) {
                        if o.starts_with('@') && m.func(o).is_some() {
                            work.push(o);
                        }
                    }
                }
            }
        }
    }
    seen
}
