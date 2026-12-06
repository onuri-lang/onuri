//! Mutation of the generated collection functions (RFC-0013 §5.9, ADR-0036; review of #186).
//!
//! The source-level fuzzer never produces a wrong generator: every program it writes calls the
//! std collections as lowering emits them, so on generated programs §5.9's rule is never the
//! only one that fires, and a hole in it stays invisible. This module makes the wrong
//! generators. It takes a program both checkers accept and that runs clean, changes the IR of
//! one generated function (a collection method, drop glue, a text function) the way a wrong
//! generator would, and asks two questions of the mutant: does the IR check reject it, and
//! does it fault at run time under the debug checks and the loan tracker (§11.4)?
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
//! **The claim a campaign checks:** every mutant that faults at run time is rejected by the IR
//! check. A mutant that is accepted and faults is a hole ([`Stats::holes`]).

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
}

impl Kind {
    pub const ALL: [Kind; 5] = [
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
    /// `ShrinkCall`), the first load (`DropReload`), the call (`StoreAfterCall`).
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
                    for kind in [Kind::ShrinkStore, Kind::ShrinkCall] {
                        out.push(Site {
                            func: f.name.clone(),
                            kind,
                            load: l,
                            at: p,
                        });
                    }
                }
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
                let Op::Store(p, _) = &i.op else { continue };
                if !matches!(d.get(p.as_str()), Some(Op::FieldAddr(h, _)) if header_of(f, &d, h).is_some())
                {
                    continue;
                }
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
    let Some(f) = m.fns.iter_mut().find(|f| f.name == site.func) else {
        return false;
    };
    let loads = header_loads(f);
    let (lb, lk) = site.load;
    let line = f.blocks[lb].insts.get(lk).map_or(0, |i| i.line);
    match site.kind {
        Kind::ShrinkStore | Kind::ShrinkCall => {
            let Some((_, _, h, field)) = loads.iter().find(|(b, k, ..)| (*b, *k) == site.load)
            else {
                return false;
            };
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
            let (b, k) = site.at;
            f.blocks[b].insts.splice(k..k, new);
            true
        }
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
    /// Mutants by kind: (mutants, rejected, faults).
    pub kinds: std::collections::BTreeMap<&'static str, (u64, u64, u64)>,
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
            .map(|(k, (n, r, x))| {
                format!("{k:?}: {{\"mutants\": {n}, \"rejected\": {r}, \"faults\": {x}}}")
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
    let mut all = sites(&base.module);
    let mut rng = Rng::new(seed ^ 0x6d75_7461_7465);
    while all.len() > per {
        let k = rng.below(all.len());
        all.swap_remove(k);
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
