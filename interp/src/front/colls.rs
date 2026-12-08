//! RFC-0007 std collections (ADR-0005: A1 + F3 + R2 + G-b): `Vec<T>`, `Map<K, V>`,
//! `FixedVec<T, N>`, `FixedMap<K, V, N>` and `Ring<T, N>`.
//!
//! G-b, minimal: only these std types are generic, and user code only instantiates them. Each
//! instance is monomorphized here, in the frontend: its layout is an IR `struct` and its methods
//! are IR functions generated for its element type (`@Vec<u32>.push`). Unused ones are pruned,
//! so a program that names no heap type contains no `heap.*` instruction and links no
//! allocator (E1).

use std::cell::RefCell;
use std::collections::{BTreeMap, HashSet};

use super::{
    Fx, R, ResInfo, builtin_enum_ty, check_member, class_of, drop_glue, err, holds_view, is_copy,
    payload_offset, ptr_to, resource, ty_name, u32t, variants_of, view_field,
};
use crate::front::parse::{Expr, ExprKind, Stmt, TyExpr};
use crate::ir::{self, BinOp, CmpOp, Inst, Op, Overflow, Term, Ty};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Kind {
    Vec,
    Map,
    FixedVec,
    FixedMap,
    Ring,
    /// `FixedString<N>`: a `FixedVec<u8, N>` layout that always holds valid UTF-8 (RFC-0006).
    FixedString,
}

/// One collection instance.
#[derive(Clone, Debug)]
pub(super) struct Coll {
    pub kind: Kind,
    /// `Vec<u32>`: the IR struct name and the prefix of its functions.
    pub name: String,
    pub ty: Ty,
    /// The element: `T`, or `Entry<K, V>` for the maps.
    pub elem: Ty,
    pub key: Ty,
    pub val: Ty,
    /// The capacity `N` of a fixed type.
    pub n: u64,
}

impl Coll {
    pub fn heap(&self) -> bool {
        matches!(self.kind, Kind::Vec | Kind::Map)
    }
    /// Its functions may be called from `no_heap` code: a fixed type whose elements' destructors
    /// are `no_heap` too.
    fn no_heap(&self) -> bool {
        !self.heap() && resource(&self.name).is_some_and(|i| i.glue_no_heap)
    }
    pub fn is_map(&self) -> bool {
        matches!(self.kind, Kind::Map | Kind::FixedMap)
    }
    /// A function of this instance.
    pub fn f(&self, m: &str) -> String {
        format!("@{}.{m}", self.name)
    }
    /// The element store: the instance itself, or the `Vec`/`FixedVec` of a map's entries.
    pub fn store(&self) -> Coll {
        match self.kind {
            Kind::Map => coll(&format!("Vec<{}>", ty_name(&self.elem))).expect("registered"),
            Kind::FixedMap => {
                coll(&format!("FixedVec<{}, {}>", ty_name(&self.elem), self.n)).expect("registered")
            }
            _ => self.clone(),
        }
    }
    fn glue(&self) -> Option<String> {
        resource(&self.name).and_then(|i| i.glue)
    }
}

thread_local! {
    static COLLS: RefCell<BTreeMap<String, Coll>> = const { RefCell::new(BTreeMap::new()) };
    // Some seeded `Map` is built (`Map::new()`, a global `Map`): `rebuild` reads the seed at
    // the first index allocation. A module whose maps are all unseeded imports no seed.
    static SEEDED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub(super) fn coll(name: &str) -> Option<Coll> {
    COLLS.with(|c| c.borrow().get(name).cloned())
}

/// A seeded `Map` exists in the module (see `SEEDED`).
pub(super) fn mark_seeded() {
    SEEDED.with(|s| s.set(true));
}

pub(super) fn coll_of(t: &Ty) -> Option<Coll> {
    match t {
        Ty::Struct(n, _) => coll(n),
        _ => None,
    }
}

/// Start a module: forget the instances of the previous one and register `AllocError`.
pub(super) fn reset() {
    COLLS.with(|c| c.borrow_mut().clear());
    SEEDED.with(|s| s.set(false));
    register(
        "AllocError",
        Ty::Struct("AllocError".into(), Vec::new()),
        Vec::new(),
        None,
        true,
        true,
    );
}

fn register(
    name: &str,
    ty: Ty,
    fields: Vec<String>,
    glue: Option<String>,
    no_heap: bool,
    copy: bool,
) {
    let info = ResInfo {
        ty,
        fields,
        drop: None,
        glue,
        glue_no_heap: no_heap,
        copy,
        variants: None,
        from: Vec::new(),
    };
    super::RESOURCES.with(|r| r.borrow_mut().insert(name.to_string(), info));
}

fn glue_of(t: &Ty) -> Option<(String, bool)> {
    match t {
        Ty::Struct(n, _) => resource(n).and_then(|i| i.glue.map(|g| (g, i.glue_no_heap))),
        _ => None,
    }
}

/// `Key` (RFC-0007 4.6): a closed, compiler-known bound. Integers, `bool`, and plain structs and
/// arrays of them; never a float. (`char`, `&str`, `String` and `&[u8]` join with RFC-0006;
/// enum keys wait for a tag-aware hash.)
fn key_check(t: &Ty) -> Result<(), String> {
    match t {
        Ty::Int { .. } | Ty::Bool => Ok(()),
        Ty::Float { .. } => Err(format!(
            "{} is not `Key`: floats are never map keys (NaN != NaN); convert to an integer key",
            ty_name(t)
        )),
        Ty::Array(e, _) => key_check(e),
        Ty::Struct(n, fs) if is_copy(t) && variants_of(t).is_none() && !n.contains('<') => {
            fs.iter().try_for_each(key_check)
        }
        _ => Err(format!(
            "{} is not `Key`: keys are integers, `bool`, or plain structs of them",
            ty_name(t)
        )),
    }
}

/// An element type a collection can hold.
fn elem_check(t: &Ty, what: &str, line: usize) -> R<()> {
    // RFC-0011: the generated methods step element pointers over memory, which the verifier
    // does not allow where a function pointer lies (ADR-0022). Until they index from the
    // buffer's base (issue #147), function pointers are not collection elements.
    if t.has_fnptr() {
        return Err(crate::Diag::new(
            "type",
            line,
            format!(
                "{what}: a function pointer (or a value that holds one) is not a collection element in v0"
            ),
        )
        .with("rule", "fnptr_in_collection")
        .with(
            "fix",
            "keep the pointers in a fixed array `[fn(…) -> R; N]` or a struct field (support is tracked in issue #147)",
        ));
    }
    let bad = match t {
        Ty::Unit => Some("`()`"),
        Ty::Array(..) => Some("arrays (wrap the array in a struct)"),
        Ty::Ptr { .. } if class_of(t).is_some() => Some("class objects"),
        Ty::Ptr { .. } => Some("raw pointers"),
        // A buffer of zero-sized elements has no addresses to tell them apart.
        _ if t.size() == Some(0) => Some("zero-sized structs (a struct with no fields)"),
        _ if holds_view(t) || view_field(t).is_some() => Some("values that hold a view"),
        _ => None,
    };
    match bad {
        Some(b) => Err(err(
            line,
            format!("{what}: {b} are not supported as elements in v0"),
        )),
        None => check_member(t, what, line),
    }
}

/// `Vec<T>`, `Map<K, V>`, `FixedVec<T, N>`, `FixedMap<K, V, N>`, `Ring<T, N>`: register the
/// instance (layout, drop glue and the `Option`/`Result` types of its methods) and give its type.
pub(super) fn std_ty(g: &str, args: &[TyExpr], n: Option<u64>, line: usize) -> R<Ty> {
    let want = |k: usize, fixed: bool, form: &str| -> R<()> {
        if args.len() != k || n.is_some() != fixed {
            return Err(err(line, format!("write `{form}`")));
        }
        if fixed && n == Some(0) {
            return Err(err(
                line,
                format!("`{g}` needs a capacity `N` of at least 1"),
            ));
        }
        // Lengths and indices are `u32`, and capacities stay below 2^31 like heap buffers.
        if fixed && n.is_some_and(|n| n > 1 << 31) {
            return Err(err(
                line,
                format!("`{g}` holds at most 2^31 elements: `N` must be at most 2^31"),
            ));
        }
        Ok(())
    };
    if !super::CAND_A.with(|c| c.get()) {
        return Err(err(line, format!("`{g}` is candidate A only in v0")));
    }
    let tys: Vec<Ty> = args
        .iter()
        .map(|t| super::ir_ty(t, line))
        .collect::<R<_>>()?;
    match g {
        "Vec" => {
            want(1, false, "Vec<T>")?;
            vec_ty(&tys[0], line)
        }
        "FixedVec" => {
            want(1, true, "FixedVec<T, N>")?;
            fixed_vec_ty(&tys[0], n.unwrap(), line)
        }
        "Map" | "FixedMap" => {
            let fixed = g == "FixedMap";
            want(
                2,
                fixed,
                if fixed {
                    "FixedMap<K, V, N>"
                } else {
                    "Map<K, V>"
                },
            )?;
            map_ty(&tys[0], &tys[1], fixed.then(|| n.unwrap()), line)
        }
        "Ring" => {
            want(1, true, "Ring<T, N>")?;
            let (t, n) = (&tys[0], n.unwrap());
            if !matches!(t, Ty::Int { .. }) {
                return Err(err(
                    line,
                    "`Ring<T, N>` holds integers in v0 (its slots are atomic)",
                ));
            }
            if !n.is_power_of_two() || n > 1 << 31 {
                return Err(err(line, "`Ring<T, N>` needs a power-of-two `N`"));
            }
            let name = format!("Ring<{}, {n}>", ty_name(t));
            builtin_enum_ty("Option", vec![t.clone()]);
            builtin_enum_ty("Result", vec![Ty::Unit, t.clone()]);
            let ty = Ty::Struct(
                name.clone(),
                vec![Ty::Array(Box::new(t.clone()), n), u32t(), u32t()],
            );
            add(Kind::Ring, &name, &ty, t, Ty::Unit, Ty::Unit, n, None, true);
            Ok(ty)
        }
        "FixedString" => {
            want(0, true, "FixedString<N>")?;
            let n = n.unwrap();
            if n > 1 << 31 {
                return Err(err(line, "`FixedString<N>` holds at most 2^31 bytes"));
            }
            let name = format!("FixedString<{n}>");
            let u8t = Ty::Int {
                signed: false,
                bits: 8,
            };
            builtin_enum_ty("Result", vec![Ty::Unit, Ty::Unit]);
            let ty = Ty::Struct(
                name.clone(),
                vec![Ty::Array(Box::new(u8t.clone()), n), u32t()],
            );
            add(
                Kind::FixedString,
                &name,
                &ty,
                &u8t,
                Ty::Unit,
                Ty::Unit,
                n,
                None,
                true,
            );
            Ok(ty)
        }
        _ => unreachable!("listed in STD_TYPES"),
    }
}

#[allow(clippy::too_many_arguments)]
fn add(
    kind: Kind,
    name: &str,
    ty: &Ty,
    elem: &Ty,
    key: Ty,
    val: Ty,
    n: u64,
    glue: Option<String>,
    no_heap: bool,
) {
    if coll(name).is_none() {
        register(name, ty.clone(), Vec::new(), glue, no_heap, false);
        let c = Coll {
            kind,
            name: name.to_string(),
            ty: ty.clone(),
            elem: elem.clone(),
            key,
            val,
            n,
        };
        COLLS.with(|m| m.borrow_mut().insert(name.to_string(), c));
    }
}

fn vec_ty(t: &Ty, line: usize) -> R<Ty> {
    elem_check(t, "`Vec` element", line)?;
    let name = format!("Vec<{}>", ty_name(t));
    let ty = Ty::Struct(name.clone(), vec![ptr_to(t.clone()), u32t(), u32t()]);
    if coll(&name).is_none() {
        let alloc_err = resource("AllocError").unwrap().ty;
        builtin_enum_ty("Option", vec![t.clone()]);
        builtin_enum_ty("Result", vec![Ty::Unit, alloc_err.clone()]);
        add(
            Kind::Vec,
            &name,
            &ty,
            t,
            Ty::Unit,
            Ty::Unit,
            0,
            Some(format!("@drop.{name}")),
            false,
        );
        builtin_enum_ty("Result", vec![ty.clone(), alloc_err]);
    }
    Ok(ty)
}

fn fixed_vec_ty(t: &Ty, n: u64, line: usize) -> R<Ty> {
    elem_check(t, "`FixedVec` element", line)?;
    let name = format!("FixedVec<{}, {n}>", ty_name(t));
    let ty = Ty::Struct(
        name.clone(),
        vec![Ty::Array(Box::new(t.clone()), n), u32t()],
    );
    if coll(&name).is_none() {
        builtin_enum_ty("Option", vec![t.clone()]);
        builtin_enum_ty("Result", vec![Ty::Unit, t.clone()]);
        let (glue, no_heap) = match glue_of(t) {
            Some((_, nh)) => (Some(format!("@drop.{name}")), nh),
            None => (None, true),
        };
        add(
            Kind::FixedVec,
            &name,
            &ty,
            t,
            Ty::Unit,
            Ty::Unit,
            n,
            glue,
            no_heap,
        );
    }
    Ok(ty)
}

fn map_ty(k: &Ty, v: &Ty, n: Option<u64>, line: usize) -> R<Ty> {
    key_check(k).map_err(|m| err(line, m))?;
    elem_check(v, "map value", line)?;
    let entry = format!("Entry<{}, {}>", ty_name(k), ty_name(v));
    let et = Ty::Struct(entry.clone(), vec![k.clone(), v.clone()]);
    if resource(&entry).is_none() {
        let (glue, no_heap) = match glue_of(v) {
            Some((_, nh)) => (Some(format!("@drop.{entry}")), nh),
            None => (None, true),
        };
        register(
            &entry,
            et.clone(),
            vec!["key".into(), "value".into()],
            glue,
            no_heap,
            is_copy(v),
        );
    }
    builtin_enum_ty("Option", vec![v.clone()]);
    let opt = builtin_enum_ty("Option", vec![v.clone()]);
    let (name, ty, kind, glue, no_heap) = match n {
        None => {
            let store = vec_ty(&et, line)?;
            let alloc_err = resource("AllocError").unwrap().ty;
            builtin_enum_ty("Result", vec![opt, alloc_err]);
            let name = format!("Map<{}, {}>", ty_name(k), ty_name(v));
            let ty = Ty::Struct(
                name.clone(),
                vec![
                    store,
                    ptr_to(u32t()),
                    u32t(),
                    Ty::Int {
                        signed: false,
                        bits: 64,
                    },
                    // `unseeded`: 0 for `Map::new()`, whose seed is read when the index table
                    // is first allocated (RFC-0012 §4.7.1), so an empty map is all zero.
                    u32t(),
                ],
            );
            let g = Some(format!("@drop.{name}"));
            (name, ty, Kind::Map, g, false)
        }
        Some(n) => {
            let store = fixed_vec_ty(&et, n, line)?;
            builtin_enum_ty("Result", vec![opt, et.clone()]);
            let name = format!("FixedMap<{}, {}, {n}>", ty_name(k), ty_name(v));
            let ty = Ty::Struct(name.clone(), vec![store]);
            let (g, nh) = match glue_of(&et) {
                Some((_, nh)) => (Some(format!("@drop.{name}")), nh),
                None => (None, true),
            };
            (name, ty, Kind::FixedMap, g, nh)
        }
    };
    add(
        kind,
        &name,
        &ty,
        &et,
        k.clone(),
        v.clone(),
        n.unwrap_or(0),
        glue,
        no_heap,
    );
    Ok(ty)
}

// ---------------------------------------------------------------- IR builder

/// A small IR function builder for the generated methods.
struct B {
    blocks: Vec<ir::Block>,
    label: String,
    insts: Vec<Inst>,
    n: usize,
    allocs: Vec<Inst>,
}

fn u64t() -> Ty {
    Ty::Int {
        signed: false,
        bits: 64,
    }
}

fn opt_payload(t: &Ty) -> u32 {
    payload_offset(&variants_of(t).unwrap(), 0)
}
fn err_payload(t: &Ty) -> u32 {
    payload_offset(&variants_of(t).unwrap(), 1)
}

impl B {
    fn new() -> B {
        B {
            blocks: Vec::new(),
            label: "entry".into(),
            insts: Vec::new(),
            n: 0,
            allocs: Vec::new(),
        }
    }
    fn op(&mut self, op: Op) -> String {
        self.n += 1;
        let d = format!("%v{}", self.n);
        self.insts.push(Inst {
            dest: Some(d.clone()),
            op,
            line: 0,
        });
        d
    }
    fn void(&mut self, op: Op) {
        self.insts.push(Inst {
            dest: None,
            op,
            line: 0,
        });
    }
    fn k(&mut self, t: Ty, v: i128) -> String {
        self.op(Op::Const(t, ir::Lit::Int(v)))
    }
    fn u(&mut self, v: i128) -> String {
        self.k(u32t(), v)
    }
    fn slot(&mut self, t: Ty) -> String {
        self.n += 1;
        let d = format!("%s{}", self.n);
        self.allocs.push(Inst {
            dest: Some(d.clone()),
            op: Op::StackAlloc(t),
            line: 0,
        });
        d
    }
    fn lbl(&mut self) -> String {
        self.n += 1;
        format!("b{}", self.n)
    }
    /// End the current block with `term` and continue in `next`.
    fn end(&mut self, term: Term, next: &str) {
        let insts = std::mem::take(&mut self.insts);
        let label = std::mem::replace(&mut self.label, next.to_string());
        self.blocks.push(ir::Block {
            label,
            params: Vec::new(),
            insts,
            term,
            term_line: 0,
        });
    }
    fn ret(&mut self, v: Option<String>) {
        let next = self.lbl();
        self.end(Term::Ret(v), &next);
    }
    fn br(&mut self, to: &str, next: &str) {
        self.end(Term::Br(to.into(), vec![]), next);
    }
    fn cond(&mut self, c: String, t: &str, f: &str, next: &str) {
        self.end(
            Term::CondBr(c, (t.into(), vec![]), (f.into(), vec![])),
            next,
        );
    }
    fn if_(&mut self, c: String, then: impl FnOnce(&mut B)) {
        let (t, j) = (self.lbl(), self.lbl());
        self.cond(c, &t, &j, &t);
        then(self);
        self.br(&j, &j);
    }
    fn if_else(&mut self, c: String, then: impl FnOnce(&mut B), els: impl FnOnce(&mut B)) {
        let (t, e, j) = (self.lbl(), self.lbl(), self.lbl());
        self.cond(c, &t, &e, &t);
        then(self);
        self.br(&j, &e);
        els(self);
        self.br(&j, &j);
    }
    /// `for j in lo..hi` (or downward from `hi - 1` to `lo` when `rev`).
    fn range(&mut self, lo: &str, hi: &str, rev: bool, body: impl FnOnce(&mut B, String)) {
        let ctr = self.slot(u32t());
        let (head, bl, exit) = (self.lbl(), self.lbl(), self.lbl());
        self.void(Op::Store(ctr.clone(), if rev { hi } else { lo }.into()));
        self.br(&head, &head);
        let c = self.op(Op::Load(ctr.clone()));
        let more = if rev {
            self.op(Op::Cmp(CmpOp::Gt, c.clone(), lo.into()))
        } else {
            self.op(Op::Cmp(CmpOp::Lt, c.clone(), hi.into()))
        };
        self.cond(more, &bl, &exit, &bl);
        let one = self.u(1);
        let j = if rev {
            let j = self.op(Op::Bin(BinOp::Sub, Some(Overflow::Wrap), c, one));
            self.void(Op::Store(ctr.clone(), j.clone()));
            j
        } else {
            let n = self.op(Op::Bin(BinOp::Add, Some(Overflow::Wrap), c.clone(), one));
            self.void(Op::Store(ctr.clone(), n));
            c
        };
        body(self, j);
        self.br(&head, &exit);
    }
    fn fa(&mut self, p: &str, k: u32) -> String {
        self.op(Op::FieldAddr(p.into(), k))
    }
    fn load_f(&mut self, p: &str, k: u32) -> String {
        let a = self.fa(p, k);
        self.op(Op::Load(a))
    }
    fn store_f(&mut self, p: &str, k: u32, v: String) {
        let a = self.fa(p, k);
        self.void(Op::Store(a, v));
    }
    fn tag(&mut self, p: &str, k: i128) {
        let v = self.u(k);
        self.store_f(p, 0, v);
    }
    fn bin(&mut self, o: BinOp, a: &str, b: &str) -> String {
        let ovf = match o {
            BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem => Some(Overflow::Trap),
            _ => None,
        };
        self.op(Op::Bin(o, ovf, a.into(), b.into()))
    }
    fn cmp(&mut self, c: CmpOp, a: &str, b: &str) -> String {
        self.op(Op::Cmp(c, a.into(), b.into()))
    }
    /// Move (or copy) a value of type `t` from `src` to `dst`.
    fn mv(&mut self, dst: &str, src: &str, t: &Ty) {
        if matches!(t, Ty::Struct(..)) {
            let n = self.u(crate::interp::slots(t) as i128);
            self.void(Op::CopyBytes(dst.into(), src.into(), n));
        } else {
            let v = self.op(Op::Load(src.into()));
            self.void(Op::Store(dst.into(), v));
        }
    }
    /// A heap buffer of `n` `t`s. When `try_` (an `i1` value) is true, a failed allocation
    /// returns `false` from the function being built (`heap.try_alloc_n`); otherwise it traps
    /// (`heap.alloc_n`, F3).
    fn alloc_buf(&mut self, t: &Ty, n: &str, try_: &str) -> String {
        let at = self.slot(ptr_to(t.clone()));
        let (t1, t2, n1, n2, a1, a2) = (
            t.clone(),
            t.clone(),
            n.to_string(),
            n.to_string(),
            at.clone(),
            at.clone(),
        );
        self.if_else(
            try_.into(),
            move |b| {
                let ok = b.op(Op::HeapTryAllocN(t1, n1, a1));
                let bad = b.op(Op::Not(ok));
                b.if_(bad, |b| {
                    let no = b.op(Op::Const(Ty::Bool, ir::Lit::Bool(false)));
                    b.ret(Some(no));
                });
            },
            move |b| {
                let p = b.op(Op::HeapAllocN(t2, n2));
                b.void(Op::Store(a2, p));
            },
        );
        self.op(Op::Load(at))
    }
    fn drop_at(&mut self, p: &str, t: &Ty) {
        if let Some((g, _)) = glue_of(t) {
            self.void(Op::Call(g, vec![p.into()]));
        }
    }
    fn trap(&mut self) {
        let next = self.lbl();
        self.end(Term::Trap(None), &next);
    }
    fn finish(mut self, name: String, params: Vec<(&str, Ty)>, ret: Ty, no_heap: bool) -> ir::Func {
        let last = if ret == Ty::Unit {
            Term::Ret(None)
        } else {
            Term::Trap(None)
        };
        self.end(last, "");
        let allocs = std::mem::take(&mut self.allocs);
        self.blocks[0].insts.splice(0..0, allocs);
        ir::Func {
            name,
            params: params
                .into_iter()
                .map(|(n, t)| (n.to_string(), t))
                .collect(),
            ret,
            attrs: ir::Attrs {
                no_heap,
                ..Default::default()
            },
            blocks: self.blocks,
            line: 0,
        }
    }

    // Element stores: a `Vec` (heap buffer) or a `FixedVec` (inline array).
    fn len(&mut self, s: &str) -> String {
        self.load_f(s, 1)
    }
    fn elem(&mut self, sc: &Coll, s: &str, i: &str) -> String {
        let base = if sc.kind == Kind::Vec {
            self.load_f(s, 0)
        } else {
            self.fa(s, 0)
        };
        self.op(Op::ElemAddr(base, i.into()))
    }

    /// The scalar slots of the value of type `t` at `p`, loaded (for hashing and comparing keys).
    fn scalars(&mut self, p: &str, t: &Ty, out: &mut Vec<(String, Ty)>) {
        match t {
            Ty::Struct(_, fs) => {
                for (k, f) in fs.iter().enumerate() {
                    let q = self.fa(p, k as u32);
                    self.scalars(&q, f, out);
                }
            }
            Ty::Array(e, n) => {
                for j in 0..*n {
                    let i = self.u(j as i128);
                    let q = self.op(Op::ElemAddr(p.into(), i));
                    self.scalars(&q, e, out);
                }
            }
            t => out.push((self.op(Op::Load(p.into())), t.clone())),
        }
    }
    fn key_eq(&mut self, a: &str, b: &str, t: &Ty) -> String {
        let (mut xs, mut ys) = (Vec::new(), Vec::new());
        self.scalars(a, t, &mut xs);
        self.scalars(b, t, &mut ys);
        let mut acc = self.op(Op::Const(Ty::Bool, ir::Lit::Bool(true)));
        for ((x, _), (y, _)) in xs.iter().zip(&ys) {
            let e = self.cmp(CmpOp::Eq, x, y);
            acc = self.bin(BinOp::And, &acc, &e);
        }
        acc
    }
}

// ---------------------------------------------------------------- generated functions

/// The largest capacity of a heap buffer of `t`: its bytes stay below 2^31, so sizes are the
/// same on 32-bit targets (and `len + 1` never overflows `u32`).
fn max_cap(t: &Ty) -> i128 {
    // A test's injected limit (`borrowck::test_only_max_cap`, ADR-0045).
    if let Some(n) = super::borrowck::max_cap_override() {
        return n as i128;
    }
    (((1u64 << 31) - 1) / t.size().unwrap_or(1).max(1)) as i128
}

/// `@Vec<T>.grow(v, need, try) -> bool`: make room for `need` elements (capacity doubles). Too
/// large or a failed allocation: `false` if `try` (`heap.try_alloc_n`; the vector is unchanged),
/// else trap (F3).
fn vec_grow(c: &Coll) -> ir::Func {
    let t = &c.elem;
    let mut b = B::new();
    let cap = b.load_f("%v", 2);
    let fits = b.cmp(CmpOp::Le, "%need", &cap);
    let (yes, more) = (b.lbl(), b.lbl());
    b.cond(fits, &yes, &more, &yes);
    let tr = b.op(Op::Const(Ty::Bool, ir::Lit::Bool(true)));
    b.ret(Some(tr));
    b.label = more;
    let maxc = b.u(max_cap(t));
    let big = b.cmp(CmpOp::Gt, "%need", &maxc);
    b.if_(big, |b| {
        let (f, tr) = (b.lbl(), b.lbl());
        b.cond("%try".into(), &f, &tr, &f);
        let no = b.op(Op::Const(Ty::Bool, ir::Lit::Bool(false)));
        b.ret(Some(no));
        b.label = tr;
        b.trap();
    });
    let nc = b.slot(u32t());
    b.void(Op::Store(nc.clone(), "%need".into()));
    let dbl = b.bin(BinOp::Add, &cap, &cap);
    let four = b.u(4);
    // RFC-0013 §11.4's test mode grows to exactly `need`, so every growth reallocates.
    let cands = if super::borrowck::tight_growth() {
        Vec::new()
    } else {
        vec![dbl, four]
    };
    for cand in cands {
        let cur = b.op(Op::Load(nc.clone()));
        let gt = b.cmp(CmpOp::Gt, &cand, &cur);
        let nc2 = nc.clone();
        b.if_(gt, move |b| b.void(Op::Store(nc2, cand)));
    }
    let cur = b.op(Op::Load(nc.clone()));
    let over = b.cmp(CmpOp::Gt, &cur, &maxc);
    let nc2 = nc.clone();
    b.if_(over, move |b| b.void(Op::Store(nc2, maxc)));
    let newc = b.op(Op::Load(nc));
    let buf = b.alloc_buf(t, &newc, "%try");
    let zero = b.u(0);
    let had = b.cmp(CmpOp::Ne, &cap, &zero);
    let (t2, buf2) = (t.clone(), buf.clone());
    b.if_(had, move |b| {
        let old = b.load_f("%v", 0);
        let len = b.len("%v");
        let z = b.u(0);
        b.range(&z, &len, false, |b, j| {
            let d = b.op(Op::ElemAddr(buf2.clone(), j.clone()));
            let s = b.op(Op::ElemAddr(old.clone(), j));
            b.mv(&d, &s, &t2);
        });
        b.void(Op::HeapFree(old));
    });
    b.store_f("%v", 0, buf);
    b.store_f("%v", 2, newc);
    let tr = b.op(Op::Const(Ty::Bool, ir::Lit::Bool(true)));
    b.ret(Some(tr));
    b.finish(
        c.f("grow"),
        vec![
            ("%v", ptr_to(c.ty.clone())),
            ("%need", u32t()),
            ("%try", Ty::Bool),
        ],
        Ty::Bool,
        false,
    )
}

/// `len + add` elements, or `false`/trap when that is past `max_cap`.
fn vec_reserve(c: &Coll) -> ir::Func {
    let mut b = B::new();
    let len = b.len("%v");
    let maxc = b.u(max_cap(&c.elem));
    let room = b.bin(BinOp::Sub, &maxc, &len);
    let big = b.cmp(CmpOp::Gt, "%add", &room);
    b.if_(big, |b| {
        let (f, tr) = (b.lbl(), b.lbl());
        b.cond("%try".into(), &f, &tr, &f);
        let no = b.op(Op::Const(Ty::Bool, ir::Lit::Bool(false)));
        b.ret(Some(no));
        b.label = tr;
        b.trap();
    });
    let need = b.bin(BinOp::Add, &len, "%add");
    let ok = b.op(Op::Call(
        c.f("grow"),
        vec!["%v".into(), need, "%try".into()],
    ));
    b.ret(Some(ok));
    b.finish(
        c.f("reserve"),
        vec![
            ("%v", ptr_to(c.ty.clone())),
            ("%add", u32t()),
            ("%try", Ty::Bool),
        ],
        Ty::Bool,
        false,
    )
}

/// `push` (Vec: grows, traps on failure; FixedVec: `Err(x)` when full) and `try_push` (Vec:
/// `false` on failure, after dropping `x`).
fn push(c: &Coll, try_: bool) -> ir::Func {
    let t = &c.elem;
    let mut b = B::new();
    let len = b.len("%v");
    let one = b.u(1);
    let len1 = b.bin(BinOp::Add, &len, &one);
    let mut params = vec![("%v", ptr_to(c.ty.clone())), ("%x", ptr_to(t.clone()))];
    let mut ret = Ty::Unit;
    if c.kind == Kind::Vec {
        let tr = b.op(Op::Const(Ty::Bool, ir::Lit::Bool(try_)));
        let ok = b.op(Op::Call(c.f("grow"), vec!["%v".into(), len1.clone(), tr]));
        if try_ {
            ret = Ty::Bool;
            let bad = b.op(Op::Not(ok));
            let t2 = t.clone();
            b.if_(bad, move |b| {
                b.drop_at("%x", &t2);
                let no = b.op(Op::Const(Ty::Bool, ir::Lit::Bool(false)));
                b.ret(Some(no));
            });
        }
    } else {
        let rt = super::builtin_enum_ty("Result", vec![Ty::Unit, t.clone()]);
        params.push(("%out", ptr_to(rt.clone())));
        let n = b.u(c.n as i128);
        let full = b.cmp(CmpOp::Eq, &len, &n);
        let (t2, e) = (t.clone(), err_payload(&rt));
        b.if_(full, move |b| {
            let p = b.fa("%out", e);
            b.mv(&p, "%x", &t2);
            b.tag("%out", 1);
            b.ret(None);
        });
        b.tag("%out", 0);
    }
    let p = b.elem(c, "%v", &len);
    b.mv(&p, "%x", t);
    b.store_f("%v", 1, len1);
    let r = try_.then(|| b.op(Op::Const(Ty::Bool, ir::Lit::Bool(true))));
    b.ret(r);
    let name = if try_ { "try_push" } else { "push" };
    b.finish(c.f(name), params, ret, c.no_heap())
}

/// `pop(out: Option<T>)`.
fn pop(c: &Coll) -> ir::Func {
    let t = &c.elem;
    let ot = super::builtin_enum_ty("Option", vec![t.clone()]);
    let mut b = B::new();
    let len = b.len("%v");
    let z = b.u(0);
    let empty = b.cmp(CmpOp::Eq, &len, &z);
    let (c2, t2, op) = (c.clone(), t.clone(), opt_payload(&ot));
    b.if_else(
        empty,
        |b| b.tag("%out", 1),
        move |b| {
            let one = b.u(1);
            let n = b.bin(BinOp::Sub, &len, &one);
            b.store_f("%v", 1, n.clone());
            let p = b.elem(&c2, "%v", &n);
            let d = b.fa("%out", op);
            b.mv(&d, &p, &t2);
            b.tag("%out", 0);
        },
    );
    b.finish(
        c.f("pop"),
        vec![("%v", ptr_to(c.ty.clone())), ("%out", ptr_to(ot))],
        Ty::Unit,
        c.no_heap(),
    )
}

/// `get(i, out: Option<T>)`: a copy of element `i` (plain elements only).
fn get(c: &Coll) -> ir::Func {
    let t = &c.elem;
    let ot = super::builtin_enum_ty("Option", vec![t.clone()]);
    let mut b = B::new();
    let len = b.len("%v");
    let ok = b.cmp(CmpOp::Lt, "%i", &len);
    let (c2, t2, op) = (c.clone(), t.clone(), opt_payload(&ot));
    b.if_else(
        ok,
        move |b| {
            let p = b.elem(&c2, "%v", "%i");
            let d = b.fa("%out", op);
            b.mv(&d, &p, &t2);
            b.tag("%out", 0);
        },
        |b| b.tag("%out", 1),
    );
    b.finish(
        c.f("get"),
        vec![
            ("%v", ptr_to(c.ty.clone())),
            ("%i", u32t()),
            ("%out", ptr_to(ot)),
        ],
        Ty::Unit,
        c.no_heap(),
    )
}

/// `insert(i, x)`: shift `i..len` up by one (Vec grows; FixedVec gives `Err(x)` when full).
fn insert(c: &Coll) -> ir::Func {
    let t = &c.elem;
    let mut b = B::new();
    let len = b.len("%v");
    let one = b.u(1);
    let len1 = b.bin(BinOp::Add, &len, &one);
    b.void(Op::BoundsCheck("%i".into(), len1.clone()));
    let mut params = vec![
        ("%v", ptr_to(c.ty.clone())),
        ("%i", u32t()),
        ("%x", ptr_to(t.clone())),
    ];
    if c.kind == Kind::Vec {
        let f = b.op(Op::Const(Ty::Bool, ir::Lit::Bool(false)));
        b.op(Op::Call(c.f("grow"), vec!["%v".into(), len1.clone(), f]));
    } else {
        let rt = super::builtin_enum_ty("Result", vec![Ty::Unit, t.clone()]);
        params.push(("%out", ptr_to(rt.clone())));
        let n = b.u(c.n as i128);
        let full = b.cmp(CmpOp::Eq, &len, &n);
        let (t2, e) = (t.clone(), err_payload(&rt));
        b.if_(full, move |b| {
            let p = b.fa("%out", e);
            b.mv(&p, "%x", &t2);
            b.tag("%out", 1);
            b.ret(None);
        });
        b.tag("%out", 0);
    }
    let (c2, t2) = (c.clone(), t.clone());
    b.range("%i", &len, true, move |b, j| {
        let one = b.u(1);
        let j1 = b.bin(BinOp::Add, &j, &one);
        let d = b.elem(&c2, "%v", &j1);
        let s = b.elem(&c2, "%v", &j);
        b.mv(&d, &s, &t2);
    });
    let p = b.elem(c, "%v", "%i");
    b.mv(&p, "%x", t);
    b.store_f("%v", 1, len1);
    b.finish(c.f("insert"), params, Ty::Unit, c.no_heap())
}

/// `remove(i, out: T)` (order kept) or `swap_remove(i, out: T)` (the last element fills the hole).
fn remove(c: &Coll, swap: bool) -> ir::Func {
    let t = &c.elem;
    let mut b = B::new();
    let len = b.len("%v");
    b.void(Op::BoundsCheck("%i".into(), len.clone()));
    let p = b.elem(c, "%v", "%i");
    b.mv("%out", &p, t);
    let one = b.u(1);
    let last = b.bin(BinOp::Sub, &len, &one);
    let (c2, t2) = (c.clone(), t.clone());
    if swap {
        let moved = b.cmp(CmpOp::Ne, "%i", &last);
        let l2 = last.clone();
        b.if_(moved, move |b| {
            let s = b.elem(&c2, "%v", &l2);
            b.mv(&p, &s, &t2);
        });
    } else {
        let from = b.bin(BinOp::Add, "%i", &one);
        b.range(&from, &len, false, move |b, j| {
            let one = b.u(1);
            let j0 = b.bin(BinOp::Sub, &j, &one);
            let d = b.elem(&c2, "%v", &j0);
            let s = b.elem(&c2, "%v", &j);
            b.mv(&d, &s, &t2);
        });
    }
    b.store_f("%v", 1, last);
    b.finish(
        c.f(if swap { "swap_remove" } else { "remove" }),
        vec![
            ("%v", ptr_to(c.ty.clone())),
            ("%i", u32t()),
            ("%out", ptr_to(t.clone())),
        ],
        Ty::Unit,
        c.no_heap(),
    )
}

/// `swap(i, j)`: exchange elements `i` and `j` in place (both bounds-checked). With no
/// references into collection storage in stage 1 (RFC-0007 section 11), this is how elements
/// that are not plain data are reordered.
fn swap(c: &Coll) -> ir::Func {
    let t = &c.elem;
    let mut b = B::new();
    let len = b.len("%v");
    b.void(Op::BoundsCheck("%i".into(), len.clone()));
    b.void(Op::BoundsCheck("%j".into(), len));
    let tmp = b.slot(t.clone());
    let differ = b.cmp(CmpOp::Ne, "%i", "%j");
    let (t2, c2) = (t.clone(), c.clone());
    b.if_(differ, move |b| {
        let p = b.elem(&c2, "%v", "%i");
        b.mv(&tmp, &p, &t2);
        let q = b.elem(&c2, "%v", "%j");
        b.mv(&p, &q, &t2);
        // `j`'s address again: no element pointer is live across the write through another
        // one (RFC-0013 §5.5; indices are not distinguished, §5.1).
        let q = b.elem(&c2, "%v", "%j");
        b.mv(&q, &tmp, &t2);
    });
    b.finish(
        c.f("swap"),
        vec![("%v", ptr_to(c.ty.clone())), ("%i", u32t()), ("%j", u32t())],
        Ty::Unit,
        c.no_heap(),
    )
}

/// `truncate(n)`: drop elements `n..len` (`clear` is `truncate(0)`). With a destructor, the
/// elements go from the back, one at a time, like repeated `pop`: the length is lowered and the
/// element moved out before its destructor runs. A destructor that reaches the same collection
/// (a `global` one, in `critical`) therefore sees only elements not yet dropped, and each element
/// is dropped exactly once. The length is read again after every drop, so elements a destructor
/// pushes past `n` are dropped too: when `truncate` returns, the length is at most `n`.
fn truncate(c: &Coll) -> ir::Func {
    let t = &c.elem;
    let mut b = B::new();
    if glue_of(t).is_some() {
        let tmp = b.slot(t.clone());
        let (head, body, exit) = (b.lbl(), b.lbl(), b.lbl());
        b.br(&head, &head);
        let len = b.len("%v");
        let more = b.cmp(CmpOp::Lt, "%n", &len);
        b.cond(more, &body, &exit, &body);
        let one = b.u(1);
        let last = b.bin(BinOp::Sub, &len, &one);
        b.store_f("%v", 1, last.clone());
        let p = b.elem(c, "%v", &last);
        b.mv(&tmp, &p, t);
        b.drop_at(&tmp, t);
        b.br(&head, &exit);
    } else {
        let len = b.len("%v");
        let less = b.cmp(CmpOp::Lt, "%n", &len);
        b.if_(less, move |b| b.store_f("%v", 1, "%n".into()));
    }
    b.finish(
        c.f("truncate"),
        vec![("%v", ptr_to(c.ty.clone())), ("%n", u32t())],
        Ty::Unit,
        c.no_heap(),
    )
}

/// `@drop.Vec<T>` / `@drop.FixedVec<T, N>`: drop the elements in index order, then free the buffer.
fn vec_drop(c: &Coll) -> ir::Func {
    let t = &c.elem;
    let mut b = B::new();
    let (c2, t2) = (c.clone(), t.clone());
    let body = move |b: &mut B| {
        if glue_of(&t2).is_some() {
            let len = b.len("%v");
            let z = b.u(0);
            b.range(&z, &len, false, |b, j| {
                let p = b.elem(&c2, "%v", &j);
                b.drop_at(&p, &t2);
            });
        }
        if c2.kind == Kind::Vec {
            let buf = b.load_f("%v", 0);
            b.void(Op::HeapFree(buf));
        }
    };
    if c.kind == Kind::Vec {
        let cap = b.load_f("%v", 2);
        let z = b.u(0);
        let had = b.cmp(CmpOp::Ne, &cap, &z);
        b.if_(had, body);
    } else {
        body(&mut b);
    }
    b.finish(
        format!("@drop.{}", c.name),
        vec![("%v", ptr_to(c.ty.clone()))],
        Ty::Unit,
        c.no_heap(),
    )
}

/// `@Vec<T>.try_with_capacity(n, out: Result<Vec<T>, AllocError>)`.
fn vec_try_with_capacity(c: &Coll) -> ir::Func {
    let alloc_err = resource("AllocError").unwrap().ty;
    let rt = builtin_enum_ty("Result", vec![c.ty.clone(), alloc_err]);
    let mut b = B::new();
    let vp = b.fa("%out", opt_payload(&rt));
    let z = b.u(0);
    b.store_f(&vp, 1, z.clone());
    b.store_f(&vp, 2, z);
    let tr = b.op(Op::Const(Ty::Bool, ir::Lit::Bool(true)));
    let ok = b.op(Op::Call(c.f("reserve"), vec![vp, "%n".into(), tr]));
    b.if_else(ok, |b| b.tag("%out", 0), |b| b.tag("%out", 1));
    b.finish(
        c.f("try_with_capacity"),
        vec![("%n", u32t()), ("%out", ptr_to(rt))],
        Ty::Unit,
        false,
    )
}

// ---- maps

/// SipHash-1-3 (keyed by the map's seed) over the key's scalar slots, each widened to 64 bits.
fn map_hash(c: &Coll) -> ir::Func {
    let mut b = B::new();
    let seed = b.load_f("%m", 3);
    let k = |b: &mut B, v: u64| b.k(u64t(), v as i128);
    let mix = k(&mut b, 0x9e37_79b9_7f4a_7c15);
    let k1 = b.bin(BinOp::Xor, &seed, &mix);
    let mut v = [
        (seed.clone(), 0x736f_6d65_7073_6575u64),
        (k1.clone(), 0x646f_7261_6e64_6f6du64),
        (seed, 0x6c79_6765_6e65_7261u64),
        (k1, 0x7465_6462_7974_6573u64),
    ]
    .map(|(x, c)| {
        let c = k(&mut b, c);
        b.bin(BinOp::Xor, &x, &c)
    });
    let rotl = |b: &mut B, x: &str, r: u64| {
        let (a, bb) = (k(b, r), k(b, 64 - r));
        let l = b.bin(BinOp::Shl, x, &a);
        let h = b.bin(BinOp::Shr, x, &bb);
        b.bin(BinOp::Or, &l, &h)
    };
    let add = |b: &mut B, x: &str, y: &str| {
        b.op(Op::Bin(
            BinOp::Add,
            Some(Overflow::Wrap),
            x.into(),
            y.into(),
        ))
    };
    let round = |b: &mut B, v: &mut [String; 4]| {
        v[0] = add(b, &v[0], &v[1]);
        v[1] = rotl(b, &v[1], 13);
        v[1] = b.bin(BinOp::Xor, &v[1], &v[0]);
        v[0] = rotl(b, &v[0], 32);
        v[2] = add(b, &v[2], &v[3]);
        v[3] = rotl(b, &v[3], 16);
        v[3] = b.bin(BinOp::Xor, &v[3], &v[2]);
        v[0] = add(b, &v[0], &v[3]);
        v[3] = rotl(b, &v[3], 21);
        v[3] = b.bin(BinOp::Xor, &v[3], &v[0]);
        v[2] = add(b, &v[2], &v[1]);
        v[1] = rotl(b, &v[1], 17);
        v[1] = b.bin(BinOp::Xor, &v[1], &v[2]);
        v[2] = rotl(b, &v[2], 32);
    };
    let mut xs = Vec::new();
    b.scalars("%k", &c.key, &mut xs);
    let n = xs.len();
    for (x, t) in xs {
        let m = match t {
            Ty::Int {
                bits: 64,
                signed: false,
            } => x,
            _ => b.op(Op::Zext(u64t(), x)),
        };
        v[3] = b.bin(BinOp::Xor, &v[3], &m);
        round(&mut b, &mut v);
        v[0] = b.bin(BinOp::Xor, &v[0], &m);
    }
    let len = k(&mut b, (n as u64 * 8) << 56);
    v[3] = b.bin(BinOp::Xor, &v[3], &len);
    round(&mut b, &mut v);
    v[0] = b.bin(BinOp::Xor, &v[0], &len);
    let ff = k(&mut b, 0xff);
    v[2] = b.bin(BinOp::Xor, &v[2], &ff);
    for _ in 0..3 {
        round(&mut b, &mut v);
    }
    let a = b.bin(BinOp::Xor, &v[0], &v[1]);
    let a = b.bin(BinOp::Xor, &a, &v[2]);
    let a = b.bin(BinOp::Xor, &a, &v[3]);
    b.ret(Some(a));
    b.finish(
        c.f("hash"),
        vec![("%m", ptr_to(c.ty.clone())), ("%k", ptr_to(c.key.clone()))],
        u64t(),
        false,
    )
}

/// The first table slot of the probe sequence of the key at `k`: (slot slot, mask, table).
fn probe_start(b: &mut B, c: &Coll, k: &str) -> (String, String, String) {
    let tcap = b.load_f("%m", 2);
    let one = b.u(1);
    let mask = b.bin(BinOp::Sub, &tcap, &one);
    let h = b.op(Op::Call(c.f("hash"), vec!["%m".into(), k.into()]));
    let h = b.op(Op::Trunc(u32t(), h));
    let h = b.bin(BinOp::And, &h, &mask);
    let pos = b.slot(u32t());
    b.void(Op::Store(pos.clone(), h));
    let tab = b.load_f("%m", 1);
    (pos, mask, tab)
}

/// `find(k) -> u32`: the entry index + 1, or 0. Map: linear probing in the index table (at most
/// half full). FixedMap: a scan of the entries, at most `N` comparisons (E5).
fn map_find(c: &Coll) -> ir::Func {
    let sc = c.store();
    let mut b = B::new();
    let s = b.fa("%m", 0);
    if c.kind == Kind::FixedMap {
        let len = b.len(&s);
        let ctr = b.slot(u32t());
        let z = b.u(0);
        b.void(Op::Store(ctr.clone(), z));
        let (head, body, out) = (b.lbl(), b.lbl(), b.lbl());
        b.br(&head, &head);
        let j = b.op(Op::Load(ctr.clone()));
        let more = b.cmp(CmpOp::Lt, &j, &len);
        b.cond(more, &body, &out, &body);
        let e = b.elem(&sc, &s, &j);
        let kp = b.fa(&e, 0);
        let eq = b.key_eq(&kp, "%k", &c.key);
        let one = b.u(1);
        let j1 = b.bin(BinOp::Add, &j, &one);
        b.void(Op::Store(ctr, j1.clone()));
        let (hit, next) = (b.lbl(), b.lbl());
        b.cond(eq, &hit, &next, &hit);
        b.ret(Some(j1));
        b.label = next;
        b.br(&head, &out);
        let z = b.u(0);
        b.ret(Some(z));
    } else {
        let tcap = b.load_f("%m", 2);
        let z = b.u(0);
        let none = b.cmp(CmpOp::Eq, &tcap, &z);
        b.if_(none, |b| {
            let z = b.u(0);
            b.ret(Some(z));
        });
        let (pos, mask, tab) = probe_start(&mut b, c, "%k");
        let head = b.lbl();
        b.br(&head, &head);
        let p = b.op(Op::Load(pos.clone()));
        let ep = b.op(Op::ElemAddr(tab, p.clone()));
        let e = b.op(Op::Load(ep));
        let z = b.u(0);
        let empty = b.cmp(CmpOp::Eq, &e, &z);
        b.if_(empty, |b| {
            let z = b.u(0);
            b.ret(Some(z));
        });
        let one = b.u(1);
        let i = b.bin(BinOp::Sub, &e, &one);
        let entry = b.elem(&sc, &s, &i);
        let kp = b.fa(&entry, 0);
        let eq = b.key_eq(&kp, "%k", &c.key);
        b.if_(eq, |b| b.ret(Some(e)));
        let one = b.u(1);
        let n = b.bin(BinOp::Add, &p, &one);
        let n = b.bin(BinOp::And, &n, &mask);
        b.void(Op::Store(pos, n));
        let next = b.lbl();
        b.br(&head, &next);
    }
    b.finish(
        c.f("find"),
        vec![("%m", ptr_to(c.ty.clone())), ("%k", ptr_to(c.key.clone()))],
        u32t(),
        c.no_heap(),
    )
}

/// `place(idx)`: put entry index + 1 `%idx` into the first free slot of the probe sequence of
/// that entry's key.
fn map_place(c: &Coll) -> ir::Func {
    let mut b = B::new();
    // The key is read from the entry itself: a caller that passed a pointer into the entries
    // beside `%m` would lend the map twice (RFC-0013 §5.5, "Within one call").
    let s = b.fa("%m", 0);
    let one = b.u(1);
    let i = b.bin(BinOp::Sub, "%idx", &one);
    let e = b.elem(&c.store(), &s, &i);
    let k = b.fa(&e, 0);
    let (pos, mask, tab) = probe_start(&mut b, c, &k);
    let head = b.lbl();
    b.br(&head, &head);
    let p = b.op(Op::Load(pos.clone()));
    let ep = b.op(Op::ElemAddr(tab, p.clone()));
    let e = b.op(Op::Load(ep.clone()));
    let z = b.u(0);
    let empty = b.cmp(CmpOp::Eq, &e, &z);
    b.if_(empty, |b| {
        b.void(Op::Store(ep, "%idx".into()));
        b.ret(None);
    });
    let one = b.u(1);
    let n = b.bin(BinOp::Add, &p, &one);
    let n = b.bin(BinOp::And, &n, &mask);
    b.void(Op::Store(pos, n));
    let next = b.lbl();
    b.br(&head, &next);
    b.finish(
        c.f("place"),
        vec![("%m", ptr_to(c.ty.clone())), ("%idx", u32t())],
        Ty::Unit,
        false,
    )
}

/// `rebuild(nt)`: a fresh index table of `nt` slots (a power of two), filled from the entries.
fn map_rebuild(c: &Coll) -> ir::Func {
    let mut b = B::new();
    let old = b.load_f("%m", 2);
    let same = b.cmp(CmpOp::Eq, &old, "%nt");
    // RFC-0013 §11.4's test mode: a rebuild always moves the index table, also to one of the
    // same size, so the old table is freed.
    let keep = if super::borrowck::tight_growth() {
        b.op(Op::Const(Ty::Bool, ir::Lit::Bool(true)))
    } else {
        b.op(Op::Not(same))
    };
    b.if_(keep, |b| {
        // The new table first: on failure (`try`) the map is unchanged.
        let t = b.alloc_buf(&u32t(), "%nt", "%try");
        let z = b.u(0);
        let had = b.cmp(CmpOp::Ne, &old, &z);
        b.if_(had, |b| {
            let t = b.load_f("%m", 1);
            b.void(Op::HeapFree(t));
        });
        // The first table of a seeded map: read its seed now (RFC-0012 §4.7.1). The map has
        // no entries yet, so no key was hashed with the old seed.
        if SEEDED.with(|s| s.get()) {
            let first = b.cmp(CmpOp::Eq, &old, &z);
            let u = b.load_f("%m", 4);
            let seeded = b.cmp(CmpOp::Eq, &u, &z);
            let read = b.op(Op::Bin(BinOp::And, None, first, seeded));
            b.if_(read, |b| {
                let seed = b.op(Op::CallExtern("@rand_seed".into(), Vec::new()));
                b.store_f("%m", 3, seed);
            });
        }
        b.store_f("%m", 1, t);
        b.store_f("%m", 2, "%nt".into());
    });
    let tab = b.load_f("%m", 1);
    let z = b.u(0);
    b.range(&z, "%nt", false, |b, j| {
        let p = b.op(Op::ElemAddr(tab, j));
        let z = b.u(0);
        b.void(Op::Store(p, z));
    });
    let s = b.fa("%m", 0);
    let len = b.len(&s);
    let z = b.u(0);
    let f = c.f("place");
    b.range(&z, &len, false, move |b, j| {
        let one = b.u(1);
        let j1 = b.bin(BinOp::Add, &j, &one);
        b.void(Op::Call(f, vec!["%m".into(), j1]));
    });
    let tr = b.op(Op::Const(Ty::Bool, ir::Lit::Bool(true)));
    b.ret(Some(tr));
    b.finish(
        c.f("rebuild"),
        vec![
            ("%m", ptr_to(c.ty.clone())),
            ("%nt", u32t()),
            ("%try", Ty::Bool),
        ],
        Ty::Bool,
        false,
    )
}

/// `reserve_total(need, try) -> bool`: room for `need` entries and a table at most half full.
fn map_reserve(c: &Coll) -> ir::Func {
    let sc = c.store();
    let mut b = B::new();
    let s = b.fa("%m", 0);
    let ok = b.op(Op::Call(
        sc.f("grow"),
        vec![s, "%need".into(), "%try".into()],
    ));
    let bad = b.op(Op::Not(ok));
    b.if_(bad, |b| {
        let no = b.op(Op::Const(Ty::Bool, ir::Lit::Bool(false)));
        b.ret(Some(no));
    });
    let tcap = b.load_f("%m", 2);
    let need2 = b.bin(BinOp::Add, "%need", "%need");
    // RFC-0013 §11.4's test mode: every growth of the map rebuilds (and so reallocates) the
    // index table, as every growth of a `Vec` reallocates its buffer, so a pointer kept into
    // the table across a growth is a use after free. The table is still a power of two of at
    // least twice the entries.
    let small = if super::borrowck::tight_growth() {
        let len = {
            let s = b.fa("%m", 0);
            b.len(&s)
        };
        b.cmp(CmpOp::Gt, "%need", &len)
    } else {
        b.cmp(CmpOp::Gt, &need2, &tcap)
    };
    let f = c.f("rebuild");
    b.if_(small, move |b| {
        let t = b.slot(u32t());
        let eight = b.u(8);
        b.void(Op::Store(t.clone(), eight));
        let (head, body, out) = (b.lbl(), b.lbl(), b.lbl());
        b.br(&head, &head);
        let cur = b.op(Op::Load(t.clone()));
        let lt = b.cmp(CmpOp::Lt, &cur, &need2);
        b.cond(lt, &body, &out, &body);
        let two = b.u(2);
        let d = b.bin(BinOp::Mul, &cur, &two);
        b.void(Op::Store(t.clone(), d));
        b.br(&head, &out);
        let nt = b.op(Op::Load(t));
        let ok = b.op(Op::Call(f, vec!["%m".into(), nt, "%try".into()]));
        let bad = b.op(Op::Not(ok));
        b.if_(bad, |b| {
            let no = b.op(Op::Const(Ty::Bool, ir::Lit::Bool(false)));
            b.ret(Some(no));
        });
    });
    let tr = b.op(Op::Const(Ty::Bool, ir::Lit::Bool(true)));
    b.ret(Some(tr));
    b.finish(
        c.f("reserve_total"),
        vec![
            ("%m", ptr_to(c.ty.clone())),
            ("%need", u32t()),
            ("%try", Ty::Bool),
        ],
        Ty::Bool,
        false,
    )
}

/// `@Map<K, V>.reserve(m, add, try) -> bool`: room for `add` more entries. Like `Vec::reserve`,
/// `len + add` is compared against the size limit first, so a huge `add` gives `false` (or the
/// trap) instead of overflowing `u32`.
fn map_reserve_add(c: &Coll) -> ir::Func {
    let sc = c.store();
    let mut b = B::new();
    let s = b.fa("%m", 0);
    let len = b.len(&s);
    let maxc = b.u(max_cap(&sc.elem));
    let room = b.bin(BinOp::Sub, &maxc, &len);
    let big = b.cmp(CmpOp::Gt, "%add", &room);
    b.if_(big, |b| {
        let (f, tr) = (b.lbl(), b.lbl());
        b.cond("%try".into(), &f, &tr, &f);
        let no = b.op(Op::Const(Ty::Bool, ir::Lit::Bool(false)));
        b.ret(Some(no));
        b.label = tr;
        b.trap();
    });
    let need = b.bin(BinOp::Add, &len, "%add");
    let ok = b.op(Op::Call(
        c.f("reserve_total"),
        vec!["%m".into(), need, "%try".into()],
    ));
    b.ret(Some(ok));
    b.finish(
        c.f("reserve"),
        vec![
            ("%m", ptr_to(c.ty.clone())),
            ("%add", u32t()),
            ("%try", Ty::Bool),
        ],
        Ty::Bool,
        false,
    )
}

/// `insert(k, v, out)`. Map: `out: Option<V>` (the old value), grows (traps on failure).
/// FixedMap: `out: Result<Option<V>, Entry<K, V>>`, `Err` (the entry given back) when full.
fn map_insert(c: &Coll) -> ir::Func {
    let sc = c.store();
    let (kt, vt, et) = (c.key.clone(), c.val.clone(), c.elem.clone());
    let ot = builtin_enum_ty("Option", vec![vt.clone()]);
    let rt =
        (c.kind == Kind::FixedMap).then(|| builtin_enum_ty("Result", vec![ot.clone(), et.clone()]));
    let mut b = B::new();
    // Where the Option<V> goes.
    let o = match &rt {
        Some(rt) => {
            b.tag("%out", 0);
            b.fa("%out", opt_payload(rt))
        }
        None => "%out".to_string(),
    };
    let s = b.fa("%m", 0);
    let e = b.op(Op::Call(c.f("find"), vec!["%m".into(), "%k".into()]));
    let z = b.u(0);
    let found = b.cmp(CmpOp::Ne, &e, &z);
    {
        let (sc, s, o, vt, ot) = (sc.clone(), s.clone(), o.clone(), vt.clone(), ot.clone());
        b.if_(found, move |b| {
            let one = b.u(1);
            let i = b.bin(BinOp::Sub, &e, &one);
            let ep = b.elem(&sc, &s, &i);
            let vp = b.fa(&ep, 1);
            let d = b.fa(&o, opt_payload(&ot));
            b.mv(&d, &vp, &vt);
            b.mv(&vp, "%v", &vt);
            b.tag(&o, 0);
            b.ret(None);
        });
    }
    let len = b.len(&s);
    let one = b.u(1);
    let len1 = b.bin(BinOp::Add, &len, &one);
    match &rt {
        Some(rt) => {
            let n = b.u(c.n as i128);
            let full = b.cmp(CmpOp::Eq, &len, &n);
            let (kt, vt, ep) = (kt.clone(), vt.clone(), err_payload(rt));
            b.if_(full, move |b| {
                let p = b.fa("%out", ep);
                let kp = b.fa(&p, 0);
                b.mv(&kp, "%k", &kt);
                let vp = b.fa(&p, 1);
                b.mv(&vp, "%v", &vt);
                b.tag("%out", 1);
                b.ret(None);
            });
        }
        None => {
            let f = b.op(Op::Const(Ty::Bool, ir::Lit::Bool(false)));
            b.op(Op::Call(
                c.f("reserve_total"),
                vec!["%m".into(), len1.clone(), f],
            ));
        }
    }
    // The entries' address again: no pointer into the map is held across `reserve_total`,
    // which may move them (RFC-0013 §5.6, "Generated code is checked").
    let s = b.fa("%m", 0);
    let ep = b.elem(&sc, &s, &len);
    let kp = b.fa(&ep, 0);
    b.mv(&kp, "%k", &kt);
    let vp = b.fa(&ep, 1);
    b.mv(&vp, "%v", &vt);
    b.store_f(&s, 1, len1.clone());
    if c.kind == Kind::Map {
        b.void(Op::Call(c.f("place"), vec!["%m".into(), len1]));
    }
    b.tag(&o, 1);
    let out_t = rt.unwrap_or(ot);
    b.finish(
        c.f("insert"),
        vec![
            ("%m", ptr_to(c.ty.clone())),
            ("%k", ptr_to(kt)),
            ("%v", ptr_to(vt)),
            ("%out", ptr_to(out_t)),
        ],
        Ty::Unit,
        c.no_heap(),
    )
}

/// `try_insert(k, v, out: Result<Option<V>, AllocError>)`: `Err` (dropping `v`) when the map
/// cannot grow.
fn map_try_insert(c: &Coll) -> ir::Func {
    let vt = c.val.clone();
    let ot = builtin_enum_ty("Option", vec![vt.clone()]);
    let rt = builtin_enum_ty("Result", vec![ot, resource("AllocError").unwrap().ty]);
    let mut b = B::new();
    let e = b.op(Op::Call(c.f("find"), vec!["%m".into(), "%k".into()]));
    let z = b.u(0);
    let absent = b.cmp(CmpOp::Eq, &e, &z);
    let f = c.f("reserve_total");
    b.if_(absent, move |b| {
        let s = b.fa("%m", 0);
        let len = b.len(&s);
        let one = b.u(1);
        let len1 = b.bin(BinOp::Add, &len, &one);
        let tr = b.op(Op::Const(Ty::Bool, ir::Lit::Bool(true)));
        let ok = b.op(Op::Call(f, vec!["%m".into(), len1, tr]));
        let bad = b.op(Op::Not(ok));
        b.if_(bad, move |b| {
            b.drop_at("%v", &vt);
            b.tag("%out", 1);
            b.ret(None);
        });
    });
    let o = b.fa("%out", opt_payload(&rt));
    b.void(Op::Call(
        c.f("insert"),
        vec!["%m".into(), "%k".into(), "%v".into(), o],
    ));
    b.tag("%out", 0);
    b.finish(
        c.f("try_insert"),
        vec![
            ("%m", ptr_to(c.ty.clone())),
            ("%k", ptr_to(c.key.clone())),
            ("%v", ptr_to(c.val.clone())),
            ("%out", ptr_to(rt)),
        ],
        Ty::Unit,
        false,
    )
}

/// `Map::remove(&k, out: Option<V>)`, O(1) expected (#212). The last entry moves into the hole,
/// as before, so insertion order changes only as RFC-0007 states. The index table is kept in
/// place, with no tombstones, so `find` and `place` (and so `get` and `insert`) are unchanged:
/// - the removed key's slot is emptied by backward-shift deletion (linear probing): each later
///   slot of its cluster whose key's home slot does not lie cyclically in `(hole, slot]` moves
///   back into the hole, up to the first empty slot;
/// - when an entry moved, the slot that holds the last entry's index + 1 (found by probing from
///   that key's hash) is set to the hole's.
fn map_remove(c: &Coll) -> ir::Func {
    let sc = c.store();
    let vt = c.val.clone();
    let ot = builtin_enum_ty("Option", vec![vt.clone()]);
    let mut b = B::new();
    let tcap = b.load_f("%m", 2);
    let z = b.u(0);
    let none = b.cmp(CmpOp::Eq, &tcap, &z);
    b.if_(none, |b| {
        b.tag("%out", 1);
        b.ret(None);
    });
    // Probe for the key, as `find` does, but keep the slot.
    let (pos, mask, tab) = probe_start(&mut b, c, "%k");
    let s = b.fa("%m", 0);
    let (head, found, next) = (b.lbl(), b.lbl(), b.lbl());
    b.br(&head, &head);
    let p = b.op(Op::Load(pos.clone()));
    let sp = b.op(Op::ElemAddr(tab.clone(), p.clone()));
    let e = b.op(Op::Load(sp));
    let z = b.u(0);
    let empty = b.cmp(CmpOp::Eq, &e, &z);
    b.if_(empty, |b| {
        b.tag("%out", 1);
        b.ret(None);
    });
    let one = b.u(1);
    let i = b.bin(BinOp::Sub, &e, &one);
    let entry = b.elem(&sc, &s, &i);
    let kp = b.fa(&entry, 0);
    let eq = b.key_eq(&kp, "%k", &c.key);
    b.cond(eq, &found, &next, &next);
    let one = b.u(1);
    let n = b.bin(BinOp::Add, &p, &one);
    let n = b.bin(BinOp::And, &n, &mask);
    b.void(Op::Store(pos.clone(), n));
    b.br(&head, &found);

    // Found at slot `p`, entry `i`: the value out first.
    let vp = b.fa(&entry, 1);
    let d = b.fa("%out", opt_payload(&ot));
    b.mv(&d, &vp, &vt);
    b.tag("%out", 0);

    // Backward-shift deletion from slot `p`. `(x + tcap - y) & mask` is the cyclic distance
    // from `y` up to `x` (no overflow: both are below `tcap`, a power of two below 2^32).
    let hole = b.slot(u32t());
    b.void(Op::Store(hole.clone(), p.clone()));
    let one = b.u(1);
    let j0 = b.bin(BinOp::Add, &p, &one);
    let j0 = b.bin(BinOp::And, &j0, &mask);
    b.void(Op::Store(pos.clone(), j0));
    let (shead, sbody, sout) = (b.lbl(), b.lbl(), b.lbl());
    b.br(&shead, &shead);
    let j = b.op(Op::Load(pos.clone()));
    let jp = b.op(Op::ElemAddr(tab.clone(), j.clone()));
    let x = b.op(Op::Load(jp));
    let z = b.u(0);
    let full = b.cmp(CmpOp::Ne, &x, &z);
    b.cond(full, &sbody, &sout, &sbody);
    let s2 = b.fa("%m", 0);
    let one = b.u(1);
    let xi = b.bin(BinOp::Sub, &x, &one);
    let xe = b.elem(&sc, &s2, &xi);
    let xk = b.fa(&xe, 0);
    let h = b.op(Op::Call(c.f("hash"), vec!["%m".into(), xk]));
    let h = b.op(Op::Trunc(u32t(), h));
    let h = b.bin(BinOp::And, &h, &mask);
    let hl = b.op(Op::Load(hole.clone()));
    let jt = b.bin(BinOp::Add, &j, &tcap);
    let from_home = b.bin(BinOp::Sub, &jt, &h);
    let from_home = b.bin(BinOp::And, &from_home, &mask);
    let from_hole = b.bin(BinOp::Sub, &jt, &hl);
    let from_hole = b.bin(BinOp::And, &from_hole, &mask);
    let back = b.cmp(CmpOp::Ge, &from_home, &from_hole);
    {
        let (tab, hole, j) = (tab.clone(), hole.clone(), j.clone());
        b.if_(back, move |b| {
            let hp = b.op(Op::ElemAddr(tab, hl));
            b.void(Op::Store(hp, x));
            b.void(Op::Store(hole, j));
        });
    }
    let one = b.u(1);
    let jn = b.bin(BinOp::Add, &j, &one);
    let jn = b.bin(BinOp::And, &jn, &mask);
    b.void(Op::Store(pos, jn));
    b.br(&shead, &sout);
    let hl = b.op(Op::Load(hole));
    let hp = b.op(Op::ElemAddr(tab, hl));
    let z = b.u(0);
    b.void(Op::Store(hp, z));

    // The last entry moves into the hole: its slot is repointed, then the entry is moved.
    let s = b.fa("%m", 0);
    let len = b.len(&s);
    let one = b.u(1);
    let last = b.bin(BinOp::Sub, &len, &one);
    let moved = b.cmp(CmpOp::Ne, &i, &last);
    {
        let (c2, sc, et, last) = (c.clone(), sc.clone(), c.elem.clone(), last.clone());
        b.if_(moved, move |b| {
            let s = b.fa("%m", 0);
            let lp = b.elem(&sc, &s, &last);
            let lk = b.fa(&lp, 0);
            let (pos, mask, tab) = probe_start(b, &c2, &lk);
            let (rhead, rhit, rnext) = (b.lbl(), b.lbl(), b.lbl());
            b.br(&rhead, &rhead);
            let q = b.op(Op::Load(pos.clone()));
            let qp = b.op(Op::ElemAddr(tab, q.clone()));
            let y = b.op(Op::Load(qp.clone()));
            let hit = b.cmp(CmpOp::Eq, &y, &len);
            b.cond(hit, &rhit, &rnext, &rnext);
            let one = b.u(1);
            let qn = b.bin(BinOp::Add, &q, &one);
            let qn = b.bin(BinOp::And, &qn, &mask);
            b.void(Op::Store(pos, qn));
            b.br(&rhead, &rhit);
            b.void(Op::Store(qp, e));
            let s = b.fa("%m", 0);
            let ep = b.elem(&sc, &s, &i);
            let lp = b.elem(&sc, &s, &last);
            b.mv(&ep, &lp, &et);
        });
    }
    // The entries' address again: the move above wrote through a pointer of its own.
    let s = b.fa("%m", 0);
    b.store_f(&s, 1, last);
    b.finish(
        c.f("remove"),
        vec![
            ("%m", ptr_to(c.ty.clone())),
            ("%k", ptr_to(c.key.clone())),
            ("%out", ptr_to(ot)),
        ],
        Ty::Unit,
        c.no_heap(),
    )
}

/// `get(&k, out: Option<V>)` (a copy; plain values only) and `remove(&k, out: Option<V>)` (the
/// last entry moves into the hole). `Map::remove` is [`map_remove`].
fn map_get_remove(c: &Coll, remove: bool) -> ir::Func {
    if remove && c.kind == Kind::Map {
        return map_remove(c);
    }
    let sc = c.store();
    let vt = c.val.clone();
    let ot = builtin_enum_ty("Option", vec![vt.clone()]);
    let mut b = B::new();
    let e = b.op(Op::Call(c.f("find"), vec!["%m".into(), "%k".into()]));
    let z = b.u(0);
    let absent = b.cmp(CmpOp::Eq, &e, &z);
    b.if_(absent, |b| {
        b.tag("%out", 1);
        b.ret(None);
    });
    let s = b.fa("%m", 0);
    let one = b.u(1);
    let i = b.bin(BinOp::Sub, &e, &one);
    let ep = b.elem(&sc, &s, &i);
    let vp = b.fa(&ep, 1);
    let d = b.fa("%out", opt_payload(&ot));
    b.mv(&d, &vp, &vt);
    b.tag("%out", 0);
    if remove {
        let len = b.len(&s);
        let last = b.bin(BinOp::Sub, &len, &one);
        let moved = b.cmp(CmpOp::Ne, &i, &last);
        let (sc2, s2, et, l2) = (sc.clone(), s.clone(), c.elem.clone(), last.clone());
        b.if_(moved, move |b| {
            let lp = b.elem(&sc2, &s2, &l2);
            b.mv(&ep, &lp, &et);
        });
        b.store_f(&s, 1, last);
    }
    b.finish(
        c.f(if remove { "remove" } else { "get" }),
        vec![
            ("%m", ptr_to(c.ty.clone())),
            ("%k", ptr_to(c.key.clone())),
            ("%out", ptr_to(ot)),
        ],
        Ty::Unit,
        c.no_heap(),
    )
}

/// `@drop.Map<K, V>` / `@drop.FixedMap<K, V, N>`: the entries in insertion order, then the table.
fn map_drop(c: &Coll) -> ir::Func {
    let sc = c.store();
    let mut b = B::new();
    let s = b.fa("%m", 0);
    if let Some(g) = sc.glue() {
        b.void(Op::Call(g, vec![s]));
    }
    if c.kind == Kind::Map {
        let t = b.load_f("%m", 2);
        let z = b.u(0);
        let had = b.cmp(CmpOp::Ne, &t, &z);
        b.if_(had, |b| {
            let p = b.load_f("%m", 1);
            b.void(Op::HeapFree(p));
        });
    }
    b.finish(
        format!("@drop.{}", c.name),
        vec![("%m", ptr_to(c.ty.clone()))],
        Ty::Unit,
        c.no_heap(),
    )
}

/// Every generated function of every instance (the unused ones are pruned by `emit`).
fn generate() -> Vec<ir::Func> {
    let colls: Vec<Coll> = COLLS.with(|c| c.borrow().values().cloned().collect());
    let mut out = Vec::new();
    for c in &colls {
        match c.kind {
            Kind::Vec | Kind::FixedVec => {
                if c.kind == Kind::Vec {
                    out.extend([
                        vec_grow(c),
                        vec_reserve(c),
                        push(c, true),
                        vec_try_with_capacity(c),
                    ]);
                }
                out.extend([
                    push(c, false),
                    pop(c),
                    insert(c),
                    remove(c, false),
                    remove(c, true),
                    swap(c),
                    truncate(c),
                ]);
                if is_copy(&c.elem) {
                    out.push(get(c));
                }
                if c.glue().is_some() {
                    out.push(vec_drop(c));
                }
            }
            Kind::Map | Kind::FixedMap => {
                if c.kind == Kind::Map {
                    out.extend([
                        map_hash(c),
                        map_place(c),
                        map_rebuild(c),
                        map_reserve(c),
                        map_reserve_add(c),
                        map_try_insert(c),
                    ]);
                }
                out.extend([map_find(c), map_insert(c), map_get_remove(c, true)]);
                if is_copy(&c.val) {
                    out.push(map_get_remove(c, false));
                }
                if c.glue().is_some() {
                    out.push(map_drop(c));
                }
                let en = ty_name(&c.elem);
                if let Some(info) = resource(&en).filter(|i| i.glue.is_some()) {
                    out.push(drop_glue(&en, &info));
                }
            }
            Kind::FixedString => out.push(push_str(c)),
            Kind::Ring => {}
        }
    }
    out
}

/// `@FixedString<N>.push_str(s, p, n) -> bool`: append the `n` bytes of text at `p`, or `false`
/// (nothing written) when they do not fit. Text in, text out: the UTF-8 invariant holds.
fn push_str(c: &Coll) -> ir::Func {
    let mut b = B::new();
    let len = b.len("%s");
    let cap = b.u(c.n as i128);
    let room = b.bin(BinOp::Sub, &cap, &len);
    let full = b.cmp(CmpOp::Gt, "%n", &room);
    b.if_(full, |b| {
        let no = b.op(Op::Const(Ty::Bool, ir::Lit::Bool(false)));
        b.ret(Some(no));
    });
    let z = b.u(0);
    let c2 = c.clone();
    let len2 = len.clone();
    b.range(&z, "%n", false, move |b, j| {
        let src = b.op(Op::ElemAddr("%p".into(), j.clone()));
        let at = b.bin(BinOp::Add, &len2, &j);
        let dst = b.elem(&c2, "%s", &at);
        let v = b.op(Op::Load(src));
        b.void(Op::Store(dst, v));
    });
    let end = b.bin(BinOp::Add, &len, "%n");
    b.store_f("%s", 1, end);
    let tr = b.op(Op::Const(Ty::Bool, ir::Lit::Bool(true)));
    b.ret(Some(tr));
    b.finish(
        c.f("push_str"),
        vec![
            ("%s", ptr_to(c.ty.clone())),
            ("%p", ptr_to(c.elem.clone())),
            ("%n", u32t()),
        ],
        Ty::Bool,
        true,
    )
}

/// Add the generated functions that the module calls (transitively), and `@rand_seed` if a
/// kept `Map` function reads a seed.
pub(super) fn emit(m: &mut ir::Module) {
    let mut pool: BTreeMap<String, ir::Func> = BTreeMap::new();
    for f in generate() {
        pool.entry(f.name.clone()).or_insert(f);
    }
    let calls = |f: &ir::Func| -> Vec<String> {
        f.blocks
            .iter()
            .flat_map(|b| &b.insts)
            .filter_map(|i| match &i.op {
                Op::Call(c, _) => Some(c.clone()),
                _ => None,
            })
            .collect()
    };
    let mut have: HashSet<String> = m.fns.iter().map(|f| f.name.clone()).collect();
    let mut work: Vec<String> = m.fns.iter().flat_map(calls).collect();
    while let Some(n) = work.pop() {
        if have.contains(&n) {
            continue;
        }
        if let Some(f) = pool.remove(&n) {
            work.extend(calls(&f));
            have.insert(n);
            m.fns.push(f);
        }
    }
    let seeded = m
        .fns
        .iter()
        .flat_map(|f| &f.blocks)
        .flat_map(|b| &b.insts)
        .any(|i| matches!(&i.op, Op::CallExtern(c, _) if c == "@rand_seed"));
    if seeded && m.ext("@rand_seed").is_none() {
        m.externs.push(ir::Extern {
            name: "@rand_seed".into(),
            params: Vec::new(),
            ret: u64t(),
            attrs: ir::Attrs::default(),
        });
    }
}

// ---------------------------------------------------------------- R2 (RFC-0007 4.4)

/// The heap type that `t` is or holds (a field, a payload, a type argument), if any.
pub(super) fn heap_in(t: &Ty) -> Option<String> {
    match t {
        Ty::Struct(n, _) if coll(n).is_some_and(|c| c.heap()) => Some(n.clone()),
        Ty::Struct(_, fs) => fs.iter().find_map(heap_in),
        Ty::Array(e, _) => heap_in(e),
        Ty::Ptr { pointee, .. } => heap_in(pointee),
        _ => None,
    }
}

/// R2: a `no_heap` (or `gpu`) function may not name a heap type anywhere: parameter, local,
/// return, field or type argument. Checked on the lowered function, so every way of naming one
/// (a binding, a temporary, a call result) is caught; the IR checker's `heap.alloc` rule stays
/// the backstop.
pub(super) fn check_r2(f: &ir::Func, ret: &Ty) -> R<()> {
    let cap = if f.attrs.gpu { "gpu" } else { "no_heap" };
    let mut found: Vec<(&Ty, usize)> = f.params.iter().map(|(_, t)| (t, f.line)).collect();
    found.push((ret, f.line));
    for i in f.blocks.iter().flat_map(|b| &b.insts) {
        if let Op::StackAlloc(t) = &i.op {
            found.push((t, i.line));
        }
    }
    for (t, line) in found {
        let Some(h) = heap_in(t) else { continue };
        let outer = match t {
            Ty::Ptr { pointee, .. } => (**pointee).clone(),
            t => t.clone(),
        };
        let named = ty_name(&outer);
        let c = coll(&h).unwrap();
        let fix = match (c.kind, cap) {
            // A `Vec` cannot be lent as a slice in stage 1 (RFC-0007 section 11).
            (Kind::Vec, "gpu") => format!(
                "take a `&[{}]` buffer (address space `global`) filled from an array",
                ty_name(&c.elem)
            ),
            (Kind::Vec, _) => format!(
                "use `FixedVec<{0}, N>`, or take `&[{0}]` and pass an array",
                ty_name(&c.elem)
            ),
            _ => format!(
                "use `FixedMap<{}, {}, N>`, or pass the values the function needs as a slice",
                ty_name(&c.key),
                ty_name(&c.val)
            ),
        };
        let what = if named == h {
            format!("`{h}`")
        } else {
            format!("`{named}` (it holds `{h}`)")
        };
        return Err(Diag::new(
            "capability",
            line,
            format!(
                "`{}` is `{cap}`, so it cannot name the heap type {what} (RFC-0007 R2)",
                f.name.trim_start_matches('@')
            ),
        )
        .with("cap", cap)
        .with("fn", f.name.trim_start_matches('@'))
        .with("type", named)
        .with("fix", fix));
    }
    Ok(())
}

use crate::Diag;

// ---------------------------------------------------------------- lowering

/// Methods that change the collection: a call is a write for the borrow rules (rule A: no
/// `push` while iterating or while a slice of it is in use).
pub(super) const MUTATING: &[&str] = &[
    "push",
    "try_push",
    "pop",
    "insert",
    "try_insert",
    "remove",
    "swap_remove",
    "clear",
    "truncate",
    "swap",
    "reserve",
    "try_reserve",
    "as_mut_slice",
    "push_str",
];

impl Fx<'_> {
    /// The collection an expression names (a binding, field, reference or global), if any.
    pub(super) fn coll_of_expr(&self, e: &Expr) -> Option<Coll> {
        if let Some(t) = self.field_type(e) {
            return coll_of(&t);
        }
        match &e.kind {
            // An element that is itself a collection (`vv[i]` of a `Vec<Vec<T>>`): reached as a
            // place for one method call or index, never borrowed (RFC-0007 section 11).
            ExprKind::Index(..) => coll_of(&self.place_ty(e)?),
            ExprKind::Var(n) if self.lookup(n).is_none() => {
                coll_of(&self.globals.get(n).filter(|g| !g.atomic)?.ty)
            }
            _ => None,
        }
    }

    /// The type a collection method call gives, without lowering it.
    pub(super) fn method_ty(&self, recv: &Expr, m: &str) -> Option<Ty> {
        let c = self.coll_of_expr(recv)?;
        let opt = |t: &Ty| builtin_enum_ty("Option", vec![t.clone()]);
        let alloc = || resource("AllocError").unwrap().ty;
        Some(match (c.kind, m) {
            (Kind::FixedString, "push_str") => builtin_enum_ty("Result", vec![Ty::Unit, Ty::Unit]),
            (Kind::FixedString, "byte_len") | (_, "len" | "capacity") => u32t(),
            (Kind::Map | Kind::FixedMap, "contains_key") => Ty::Bool,
            (Kind::Map | Kind::FixedMap, "get" | "remove") => opt(&c.val),
            (Kind::Map, "insert") => opt(&c.val),
            (Kind::Map, "try_insert") => builtin_enum_ty("Result", vec![opt(&c.val), alloc()]),
            (Kind::FixedMap, "insert") => {
                builtin_enum_ty("Result", vec![opt(&c.val), c.elem.clone()])
            }
            (Kind::Vec, "try_push" | "try_reserve") | (Kind::Map, "try_reserve") => {
                builtin_enum_ty("Result", vec![Ty::Unit, alloc()])
            }
            (Kind::FixedVec | Kind::Ring, "push") | (Kind::FixedVec, "insert") => {
                builtin_enum_ty("Result", vec![Ty::Unit, c.elem.clone()])
            }
            (Kind::Vec | Kind::FixedVec | Kind::Ring, "pop")
            | (Kind::Vec | Kind::FixedVec, "get")
            | (Kind::Map | Kind::FixedMap, "entry_at") => opt(&c.elem),
            (Kind::Vec | Kind::FixedVec, "remove" | "swap_remove") => c.elem.clone(),
            _ => Ty::Unit,
        })
    }

    /// `Vec::new()`, `Map::with_capacity(n)`, `FixedVec::new()`, … built in the memory at `dst`
    /// of type `ty` (which comes from context, like `None`).
    pub(super) fn std_new(
        &mut self,
        dst: &str,
        ty: &Ty,
        g: &str,
        f: &str,
        args: &[Expr],
        line: usize,
    ) -> R<()> {
        // `Vec::try_with_capacity(n)` gives `Result<Vec<T>, AllocError>`.
        let (c, result) = match coll_of(ty) {
            Some(c) => (c, false),
            None if f == "try_with_capacity" && super::is_result(ty) => {
                let ok = variants_of(ty).unwrap()[0].1[0].clone();
                match coll_of(&ok) {
                    Some(c) if c.kind == Kind::Vec => (c, true),
                    _ => {
                        return Err(err(
                            line,
                            format!("expected {}, found `{g}::{f}`", ty_name(ty)),
                        ));
                    }
                }
            }
            None => {
                return Err(err(
                    line,
                    format!("expected {}, found `{g}::{f}`", ty_name(ty)),
                ));
            }
        };
        let kind = match g {
            "Vec" => Kind::Vec,
            "Map" => Kind::Map,
            "FixedVec" => Kind::FixedVec,
            "FixedMap" => Kind::FixedMap,
            "Ring" => Kind::Ring,
            "FixedString" => Kind::FixedString,
            _ => return Err(err(line, format!("`{g}::{f}` is not a constructor"))),
        };
        if kind != c.kind {
            return Err(err(line, format!("expected {}, found `{g}::{f}`", c.name)));
        }
        let heap_arg = |a: &Expr| match &a.kind {
            ExprKind::Var(h) if h == "Heap" => Ok(()),
            _ => Err(err(
                a.line,
                "the allocator set is closed in stage 1: pass `Heap` (`Arena` is not shipped yet)",
            )),
        };
        let (cap, seeded) = match (kind, f, args) {
            (Kind::Vec | Kind::Map, "new", []) => (None, true),
            (Kind::Vec | Kind::Map, "new_in", [h]) => {
                heap_arg(h)?;
                (None, true)
            }
            (Kind::Vec | Kind::Map, "with_capacity", [n]) => (Some(n), true),
            (Kind::Vec, "try_with_capacity", [n]) if result => (Some(n), true),
            (Kind::Map, "new_unseeded", []) => (None, false),
            (Kind::Map, "with_capacity_unseeded", [n]) => (Some(n), false),
            (Kind::FixedVec | Kind::FixedMap | Kind::Ring | Kind::FixedString, "new", []) => {
                (None, false)
            }
            _ => {
                let forms = match kind {
                    Kind::Vec => {
                        "`new()`, `new_in(Heap)`, `with_capacity(n)`, `try_with_capacity(n)`"
                    }
                    Kind::Map => {
                        "`new()`, `new_in(Heap)`, `new_unseeded()`, `with_capacity(n)`, `with_capacity_unseeded(n)`"
                    }
                    _ => "`new()`",
                };
                return Err(err(line, format!("`{g}` is built with {forms}")));
            }
        };
        let n = match cap {
            Some(n) => Some(self.typed(n, &u32t())?.0),
            None => None,
        };
        if result {
            self.emit_void(
                Op::Call(c.f("try_with_capacity"), vec![n.unwrap(), dst.into()]),
                line,
            );
            return Ok(());
        }
        let z = self.konst(u32t(), 0, line);
        let store = |fx: &mut Self, p: &str, k: u32, v: &str| {
            let a = fx.emit(Op::FieldAddr(p.into(), k), line);
            fx.emit_void(Op::Store(a, v.into()), line);
        };
        match kind {
            Kind::Vec => {
                store(self, dst, 1, &z);
                store(self, dst, 2, &z);
            }
            Kind::FixedVec | Kind::FixedString => store(self, dst, 1, &z),
            Kind::FixedMap => {
                let s = self.emit(Op::FieldAddr(dst.into(), 0), line);
                store(self, &s, 1, &z);
            }
            Kind::Ring => {
                store(self, dst, 1, &z);
                store(self, dst, 2, &z);
            }
            Kind::Map => {
                let s = self.emit(Op::FieldAddr(dst.into(), 0), line);
                store(self, &s, 1, &z);
                store(self, &s, 2, &z);
                store(self, dst, 2, &z);
                // The seed is read at the first allocation of the index (`rebuild`), not here:
                // `Map::new()` calls nothing (RFC-0012 §4.7.1).
                let seed = self.konst(u64t(), 0, line);
                store(self, dst, 3, &seed);
                let flag = self.konst(u32t(), i128::from(!seeded), line);
                store(self, dst, 4, &flag);
                if seeded {
                    mark_seeded();
                }
            }
        }
        if let Some(n) = n {
            let f = self.emit(Op::Const(Ty::Bool, ir::Lit::Bool(false)), line);
            let name = if kind == Kind::Map {
                "reserve_total"
            } else {
                "reserve"
            };
            self.emit(Op::Call(c.f(name), vec![dst.into(), n, f]), line);
        }
        Ok(())
    }

    /// The value `e` of type `t` in a stack slot (a resource is moved in), for by-pointer arguments.
    fn arg_slot(&mut self, e: &Expr, t: &Ty) -> R<String> {
        let s = self.slot(t.clone(), e.line);
        if matches!(t, Ty::Struct(..)) {
            self.move_into(&s, e, t)?;
        } else {
            let (v, _) = self.typed(e, t)?;
            self.emit_void(Op::Store(s.clone(), v), e.line);
        }
        Ok(s)
    }

    /// A map key argument: `&k` (RFC-0007 `get(&K)`).
    fn key_arg(&mut self, e: &Expr, t: &Ty, m: &str) -> R<String> {
        let ExprKind::Inout(k) = &e.kind else {
            return Err(err(
                e.line,
                format!("pass the key by reference: `m.{m}(&k)`"),
            ));
        };
        self.arg_slot(k, t)
    }

    /// The element view of the fixed collection at `p`: first element, element type, length.
    /// Only inline storage is ever viewed (RFC-0007 section 11: no views into a `Vec` or `Map`
    /// buffer in stage 1; `no_storage_view` rejects them before this runs).
    pub(super) fn coll_view(&mut self, p: &str, c: &Coll, line: usize) -> (String, Ty, String) {
        debug_assert!(!c.heap(), "stage 1 never views growable storage");
        let (sp, sc) = if c.is_map() {
            (self.emit(Op::FieldAddr(p.into(), 0), line), c.store())
        } else {
            (p.to_string(), c.clone())
        };
        let lp = self.emit(Op::FieldAddr(sp.clone(), 1), line);
        let len = self.emit(Op::Load(lp), line);
        let a = self.emit(Op::FieldAddr(sp, 0), line);
        let z = self.konst(u32t(), 0, line);
        let first = self.emit(Op::ElemAddr(a, z), line);
        (first, sc.elem, len)
    }

    /// `v[i]` on a `Vec` or `FixedVec`: bounds-checked against the length.
    pub(super) fn coll_index(
        &mut self,
        p: &str,
        c: &Coll,
        i: &str,
        line: usize,
    ) -> R<(String, Ty)> {
        if c.kind == Kind::FixedString {
            return Err(err(
                line,
                "text cannot be indexed: a byte is not a character; use `s.as_str().as_bytes()[i]` (RFC-0006)",
            ));
        }
        if !matches!(c.kind, Kind::Vec | Kind::FixedVec) {
            return Err(err(line, format!("cannot index {}; use `get(&k)`", c.name)));
        }
        let lp = self.emit(Op::FieldAddr(p.into(), 1), line);
        let len = self.emit(Op::Load(lp), line);
        self.emit_void(Op::BoundsCheck(i.into(), len), line);
        let bp = self.emit(Op::FieldAddr(p.into(), 0), line);
        let base = if c.kind == Kind::Vec {
            self.emit(Op::Load(bp), line)
        } else {
            bp
        };
        Ok((
            self.emit(Op::ElemAddr(base, i.into()), line),
            c.elem.clone(),
        ))
    }

    /// A method call on a collection.
    pub(super) fn std_method(
        &mut self,
        recv: &Expr,
        m: &str,
        args: &[Expr],
        line: usize,
    ) -> R<(Option<String>, Ty)> {
        let dest = self.res_dest.take();
        let c = self.coll_of_expr(recv).expect("checked by the caller");
        if matches!(m, "as_slice" | "as_mut_slice" | "as_str") {
            super::no_storage_view(&c, m, line)?;
            return Err(err(
                line,
                format!("bind the view (`let s = v.{m}();`), pass it, or iterate it"),
            ));
        }
        // The receiver's address is computed before the arguments: an argument that changes
        // what the receiver lives in (`vv[0].push(g(&mut vv))`) would leave it dangling.
        if let Some(r) = self.arg_root(recv)
            && !super::borrowck::old_checker_off()
            && let Some(a) = args.iter().find(|a| self.acc_expr(a, r) > 1)
        {
            return Err(err(
                a.line,
                format!(
                    "`{r}` is the receiver of `{m}` and changed by its argument (overlapping access); bind the argument with `let` first"
                ),
            ));
        }
        // `clear`/`truncate` run the elements' destructors while the receiver is in use. When the
        // receiver lies inside a `global var` (`G[0].clear()`, through a reference into it) and a
        // destructor may change that global, it may drop or replace the very storage being
        // truncated (`G.pop()` drops `G[0]` and its elements a second time). `G.clear()` itself is
        // fine: `truncate` moves each element out before its destructor runs (ADR-0007
        // principle 2).
        if matches!(m, "clear" | "truncate")
            && let Some(r) = self.arg_root(recv)
        {
            let direct =
                matches!(&recv.kind, ExprKind::Var(n) if n == r && self.lookup(n).is_none());
            let mut roots = vec![r.to_string()];
            roots.extend(self.ref_roots.get(r).cloned().unwrap_or_default());
            // Rule B (RFC-0012 §4.7.3): a destructor that may reach foreign code changes what
            // foreign code re-entering the program may change, and is guarded when only an entry
            // the compiler cannot see could.
            let gs: Vec<String> = if direct {
                Vec::new()
            } else {
                roots.into_iter().filter(|g| self.mut_global(g)).collect()
            };
            let part = [Stmt::Expr(recv.clone())];
            for g in gs {
                let Some(rule) = self.rule_b_as(
                    &g,
                    |fx| fx.drop_of_touches(&c.elem, &g),
                    &part,
                    "global_reentrant_drop",
                ) else {
                    continue;
                };
                let how = if rule == "global_reentrant_drop" {
                    format!("may itself change `{g}`")
                } else {
                    format!(
                        "may run foreign code (an `extern fn`, or a function that calls one), which may re-enter the program through an `#[export]` that changes `{g}`"
                    )
                };
                return Err(err(
                    line,
                    format!(
                        "`{m}` drops elements stored inside the `global var` `{g}`, and their destructor {how} (and so free or move the storage being dropped); take the elements out first (`pop` in a loop), or keep the destructor from changing `{g}`"
                    ),
                )
                .with("rule", rule));
            }
        }
        let rt = self.method_ty(recv, m).unwrap();
        // Two-phase for a method that changes its receiver (`&mut self`), shared otherwise.
        let recv_mk = if MUTATING.contains(&m) {
            super::borrowck::Marker::TwoPhase
        } else {
            super::borrowck::Marker::Shared
        };
        // Ring: lowered inline with atomics, so a handler and main code can share a `global var`.
        let (p, pm) = if c.kind == Kind::Ring {
            match &recv.kind {
                ExprKind::Var(n) if self.lookup(n).is_none() => {
                    (self.emit(Op::GlobalAddr(format!("@{n}")), line), true)
                }
                _ => {
                    let (p, _, m) = self.place(recv)?;
                    (p, m)
                }
            }
        } else {
            self.in_storage = false;
            let (p, _, m) = self.place(recv)?;
            // RFC-0007 section 11: a receiver inside collection storage (`vv[i].push(x)`) is
            // used after the arguments run, so they must not be able to change that storage.
            if std::mem::take(&mut self.in_storage)
                && let Some(a) = args.iter().find(|a| !self.pure(a))
            {
                return Err(super::storage_order(a.line, "method's arguments"));
            }
            // RFC-0013 §4.3, O5: the receiver's autoref, before the arguments.
            let p = self.bk_borrow(recv_mk, p, super::borrowck::Role::Receiver, recv);
            (p, m)
        };
        if c.kind == Kind::Ring {
            return self.ring_method(&p, &c, m, args, dest, line);
        }
        if MUTATING.contains(&m) && !pm {
            return Err(err(
                line,
                format!(
                    "`{m}` changes {}, which is not mutable: declare it with `var` (or pass `&mut`)",
                    c.name
                ),
            ));
        }
        // Where a struct result goes: the caller's memory, or a temporary dropped right after.
        let mut tmp = None;
        let mut out = |fx: &mut Self| -> String {
            match &dest {
                Some(d) => d.clone(),
                None => {
                    let s = fx.slot(rt.clone(), line);
                    tmp = Some(s.clone());
                    s
                }
            }
        };
        let u = |fx: &mut Self, e: &Expr| fx.typed(e, &u32t()).map(|r| r.0);
        // RFC-0013 §4.3: each generated call's side-table entry (the receiver's kind as its
        // marker gives it, `out` for result slots, `owned` for an element moved in).
        let recv_kind = if recv_mk == super::borrowck::Marker::Shared {
            super::borrowck::ArgKind::Shared
        } else {
            super::borrowck::ArgKind::Unique
        };
        let callee = format!("{}.{m}", Self::bk_text(recv));
        let map = c.is_map();
        let note = |fx: &mut Self, f: &str, n: usize| {
            if let Some(k) = gen_arg_kinds(f, n, recv_kind, map) {
                fx.bk_call(callee.clone(), k);
            }
        };
        let call = |fx: &mut Self, f: &str, a: Vec<String>| {
            note(fx, f, a.len());
            fx.emit_void(Op::Call(c.f(f), a), line)
        };
        let arity = |k: usize| -> R<()> {
            if args.len() != k {
                return Err(err(
                    line,
                    format!("`{m}` takes {k} argument(s), got {}", args.len()),
                ));
            }
            Ok(())
        };
        let store = if c.is_map() {
            Some(self.emit(Op::FieldAddr(p.clone(), 0), line))
        } else {
            None
        };
        let sp = store.clone().unwrap_or_else(|| p.clone());
        let mut val = None;
        match (c.kind, m) {
            // RFC-0006 L2: text has no bare `len()`.
            (Kind::FixedString, "len") => {
                return Err(err(
                    line,
                    "text has no `len()`: use `byte_len()` (or `as_str().count_scalars()`) (RFC-0006 L2)",
                ));
            }
            (Kind::FixedString, "byte_len") => {
                arity(0)?;
                let lp = self.emit(Op::FieldAddr(sp, 1), line);
                val = Some(self.emit(Op::Load(lp), line));
            }
            (Kind::FixedString, "clear") => {
                arity(0)?;
                let z = self.konst(u32t(), 0, line);
                let lp = self.emit(Op::FieldAddr(sp, 1), line);
                self.emit_void(Op::Store(lp, z), line);
            }
            (Kind::FixedString, "push_str") => {
                arity(1)?;
                let (sp2, _, n, _, k) = self.view(&args[0])?;
                if k != super::VKind::Str {
                    return Err(err(
                        line,
                        "`push_str` takes text (`&str`); bytes become text through `text::from_utf8`",
                    ));
                }
                note(self, "push_str", 3);
                let ok = self.emit(Op::Call(c.f("push_str"), vec![p, sp2, n]), line);
                let o = out(self);
                self.alloc_result(&o, ok, line);
            }
            (_, "len") => {
                arity(0)?;
                let lp = self.emit(Op::FieldAddr(sp, 1), line);
                val = Some(self.emit(Op::Load(lp), line));
            }
            (_, "capacity") => {
                arity(0)?;
                val = Some(if c.heap() {
                    let cp = self.emit(Op::FieldAddr(sp, 2), line);
                    self.emit(Op::Load(cp), line)
                } else {
                    self.konst(u32t(), c.n as i128, line)
                });
            }
            (Kind::Vec | Kind::FixedVec, "push" | "try_push")
                if m == "push" || c.kind == Kind::Vec =>
            {
                arity(1)?;
                let x = self.arg_slot(&args[0], &c.elem)?;
                if c.kind == Kind::FixedVec {
                    let o = out(self);
                    call(self, "push", vec![p, x, o]);
                } else if m == "push" {
                    call(self, "push", vec![p, x]);
                } else {
                    note(self, "try_push", 2);
                    let ok = self.emit(Op::Call(c.f("try_push"), vec![p, x]), line);
                    let o = out(self);
                    self.alloc_result(&o, ok, line);
                }
            }
            (Kind::Vec | Kind::FixedVec, "pop") => {
                arity(0)?;
                let o = out(self);
                call(self, "pop", vec![p, o]);
            }
            (Kind::Vec | Kind::FixedVec, "get") => {
                arity(1)?;
                if !is_copy(&c.elem) {
                    return Err(err(
                        line,
                        format!(
                            "`get` copies the element, and {} is not plain data; move it out with `remove`, `pop` or `swap_remove` (stage 1 has no references into collection storage, RFC-0007 section 11)",
                            ty_name(&c.elem)
                        ),
                    ));
                }
                let i = u(self, &args[0])?;
                let o = out(self);
                call(self, "get", vec![p, i, o]);
            }
            (Kind::Vec | Kind::FixedVec, "swap") => {
                arity(2)?;
                let i = u(self, &args[0])?;
                let j = u(self, &args[1])?;
                call(self, "swap", vec![p, i, j]);
            }
            (Kind::Map | Kind::FixedMap, "entry_at") => {
                arity(1)?;
                if !is_copy(&c.elem) {
                    return Err(err(
                        line,
                        format!(
                            "`entry_at` copies the entry, and {} is not plain data; use `remove(&k)` (stage 1 has no references into collection storage, RFC-0007 section 11)",
                            ty_name(&c.elem)
                        ),
                    ));
                }
                // Entry `i` of the dense store, in iteration (insertion) order; `None` past the end.
                let i = u(self, &args[0])?;
                let o = out(self);
                let sc = c.store();
                note(self, "entry_at", 3);
                self.emit_void(Op::Call(sc.f("get"), vec![sp.clone(), i, o]), line);
            }
            (Kind::Vec | Kind::FixedVec, "insert") => {
                arity(2)?;
                let i = u(self, &args[0])?;
                let x = self.arg_slot(&args[1], &c.elem)?;
                let mut a = vec![p, i, x];
                if c.kind == Kind::FixedVec {
                    a.push(out(self));
                }
                call(self, "insert", a);
            }
            (Kind::Vec | Kind::FixedVec, "remove" | "swap_remove") => {
                arity(1)?;
                let i = u(self, &args[0])?;
                if matches!(c.elem, Ty::Struct(..)) {
                    let o = out(self);
                    call(self, m, vec![p, i, o]);
                } else {
                    let s = self.slot(c.elem.clone(), line);
                    call(self, m, vec![p, i, s.clone()]);
                    val = Some(self.emit(Op::Load(s), line));
                }
            }
            (Kind::Vec | Kind::FixedVec, "truncate" | "clear") => {
                let n = if m == "clear" {
                    arity(0)?;
                    self.konst(u32t(), 0, line)
                } else {
                    arity(1)?;
                    u(self, &args[0])?
                };
                call(self, "truncate", vec![p, n]);
            }
            (Kind::Vec | Kind::Map, "reserve" | "try_reserve") => {
                arity(1)?;
                let n = u(self, &args[0])?;
                let try_ = self.emit(Op::Const(Ty::Bool, ir::Lit::Bool(m == "try_reserve")), line);
                note(self, "reserve", 3);
                let ok = self.emit(Op::Call(c.f("reserve"), vec![p, n, try_]), line);
                if m == "try_reserve" {
                    let o = out(self);
                    self.alloc_result(&o, ok, line);
                }
            }
            (Kind::Map | Kind::FixedMap, "insert" | "try_insert")
                if m == "insert" || c.kind == Kind::Map =>
            {
                arity(2)?;
                let k = self.arg_slot(&args[0], &c.key)?;
                let v = self.arg_slot(&args[1], &c.val)?;
                let o = out(self);
                call(self, m, vec![p, k, v, o]);
            }
            (Kind::Map | Kind::FixedMap, "get" | "remove" | "contains_key") => {
                arity(1)?;
                if m == "get" && !is_copy(&c.val) {
                    return Err(err(
                        line,
                        format!(
                            "`get` copies the value, and {} is not plain data; move it out with `remove(&k)` (stage 1 has no references into collection storage, RFC-0007 section 11)",
                            ty_name(&c.val)
                        ),
                    ));
                }
                let k = self.key_arg(&args[0], &c.key, m)?;
                if m == "contains_key" {
                    note(self, "find", 2);
                    let e = self.emit(Op::Call(c.f("find"), vec![p, k]), line);
                    let z = self.konst(u32t(), 0, line);
                    val = Some(self.emit(Op::Cmp(CmpOp::Ne, e, z), line));
                } else {
                    let o = out(self);
                    call(self, m, vec![p, k, o]);
                }
            }
            _ => {
                let ms = match c.kind {
                    Kind::Vec => {
                        "len, capacity, push, try_push, pop, get, insert, remove, swap_remove, swap, truncate, clear, reserve, try_reserve"
                    }
                    Kind::FixedVec => {
                        "len, capacity, push, pop, get, insert, remove, swap_remove, swap, truncate, clear, as_slice, as_mut_slice"
                    }
                    Kind::Map => {
                        "len, capacity, insert, try_insert, get, entry_at, contains_key, remove, reserve, try_reserve"
                    }
                    Kind::FixedMap => "len, capacity, insert, get, entry_at, contains_key, remove",
                    Kind::Ring => "len, push, pop",
                    Kind::FixedString => "byte_len, capacity, push_str, clear, as_str",
                };
                return Err(err(
                    line,
                    format!("no method `{m}` on {}; it has {ms}", c.name),
                ));
            }
        }
        if let Some(t) = tmp
            && let Some((g, _)) = glue_of(&rt)
        {
            self.emit_void(Op::Call(g, vec![t]), line);
        }
        Ok(match val {
            Some(v) => (Some(v), rt),
            None => (None, rt),
        })
    }

    /// `Result<(), AllocError>` at `o` from a success flag.
    fn alloc_result(&mut self, o: &str, ok: String, line: usize) {
        let bad = self.emit(Op::Not(ok), line);
        let tag = self.emit(Op::Zext(u32t(), bad), line);
        let tp = self.emit(Op::FieldAddr(o.into(), 0), line);
        self.emit_void(Op::Store(tp, tag), line);
    }

    /// `Ring<T, N>` (SPSC): `push(x) -> Result<(), T>`, `pop() -> Option<T>`, `len()`. Every
    /// access to the ring is an `atomic.*` (the indices and the slots), so an interrupt handler
    /// may push while main code pops with no `critical` section (E8). The indices run freely and
    /// wrap; `N` is a power of two.
    fn ring_method(
        &mut self,
        p: &str,
        c: &Coll,
        m: &str,
        args: &[Expr],
        dest: Option<String>,
        line: usize,
    ) -> R<(Option<String>, Ty)> {
        let hp = self.emit(Op::FieldAddr(p.into(), 1), line);
        let tp = self.emit(Op::FieldAddr(p.into(), 2), line);
        let h = self.emit(Op::AtomicLoad(hp.clone()), line);
        let t = self.emit(Op::AtomicLoad(tp.clone()), line);
        let mask = self.konst(u32t(), c.n as i128 - 1, line);
        let buf = self.emit(Op::FieldAddr(p.into(), 0), line);
        let et = c.elem.clone();
        let res_t = match m {
            "push" => builtin_enum_ty("Result", vec![Ty::Unit, et.clone()]),
            "pop" => builtin_enum_ty("Option", vec![et.clone()]),
            "len" => {
                if !args.is_empty() {
                    return Err(err(line, "`len` takes no arguments"));
                }
                let n = self.emit(Op::Bin(BinOp::Sub, Some(Overflow::Wrap), t, h), line);
                return Ok((Some(n), u32t()));
            }
            _ => {
                return Err(err(
                    line,
                    format!("no method `{m}` on {}; it has len, push, pop", c.name),
                ));
            }
        };
        let o = match dest {
            Some(d) => d,
            None => self.slot(res_t.clone(), line),
        };
        let tag = |fx: &mut Self, k: i128| {
            let v = fx.konst(u32t(), k, line);
            let a = fx.emit(Op::FieldAddr(o.clone(), 0), line);
            fx.emit_void(Op::Store(a, v), line);
        };
        let (yes, no, join) = (self.new_label(), self.new_label(), self.new_label());
        if m == "push" {
            let [x] = args else {
                return Err(err(line, "`push` takes 1 argument"));
            };
            let (x, _) = self.typed(x, &et)?;
            let used = self.emit(
                Op::Bin(BinOp::Sub, Some(Overflow::Wrap), t.clone(), h),
                line,
            );
            let n = self.konst(u32t(), c.n as i128, line);
            let full = self.emit(Op::Cmp(CmpOp::Eq, used, n), line);
            self.finish(
                Term::CondBr(full, (yes.clone(), vec![]), (no.clone(), vec![])),
                line,
                yes,
            );
            let ep = self.emit(Op::FieldAddr(o.clone(), err_payload(&res_t)), line);
            self.emit_void(Op::Store(ep, x.clone()), line);
            tag(self, 1);
            self.finish(Term::Br(join.clone(), vec![]), line, no);
            let i = self.emit(Op::Bin(BinOp::And, None, t.clone(), mask), line);
            let sp = self.emit(Op::ElemAddr(buf, i), line);
            self.emit_void(Op::AtomicStore(sp, x), line);
            let one = self.konst(u32t(), 1, line);
            let t1 = self.emit(Op::Bin(BinOp::Add, Some(Overflow::Wrap), t, one), line);
            self.emit_void(Op::AtomicStore(tp, t1), line);
            tag(self, 0);
        } else {
            if !args.is_empty() {
                return Err(err(line, "`pop` takes no arguments"));
            }
            let empty = self.emit(Op::Cmp(CmpOp::Eq, h.clone(), t), line);
            self.finish(
                Term::CondBr(empty, (yes.clone(), vec![]), (no.clone(), vec![])),
                line,
                yes,
            );
            tag(self, 1);
            self.finish(Term::Br(join.clone(), vec![]), line, no);
            let i = self.emit(Op::Bin(BinOp::And, None, h.clone(), mask), line);
            let sp = self.emit(Op::ElemAddr(buf, i), line);
            let x = self.emit(Op::AtomicLoad(sp), line);
            let one = self.konst(u32t(), 1, line);
            let h1 = self.emit(Op::Bin(BinOp::Add, Some(Overflow::Wrap), h, one), line);
            self.emit_void(Op::AtomicStore(hp, h1), line);
            let pp = self.emit(Op::FieldAddr(o.clone(), opt_payload(&res_t)), line);
            self.emit_void(Op::Store(pp, x), line);
            tag(self, 0);
        }
        self.finish(Term::Br(join.clone(), vec![]), line, join);
        Ok((None, res_t))
    }
}

/// RFC-0013 §4.3: the argument kinds of a call to the generated method `f` of a collection
/// (`n` arguments, the receiver first): `None` for a method this table does not know, whose
/// arguments then count as deep writes (§4.2).
fn gen_arg_kinds(
    f: &str,
    n: usize,
    recv: super::borrowck::ArgKind,
    map: bool,
) -> Option<Vec<super::borrowck::ArgKind>> {
    use super::borrowck::ArgKind::{Copy, Out, Owned, Shared, Value};
    let rest: &[super::borrowck::ArgKind] = match (f, map) {
        ("push", _) => &[Owned, Out],
        ("try_push", _) => &[Owned],
        ("pop", _) => &[Out],
        ("get" | "remove", true) => &[Copy, Out],
        ("get" | "remove" | "swap_remove" | "entry_at", _) => &[Value, Out],
        ("swap", _) => &[Value, Value],
        ("insert" | "try_insert", true) => &[Owned, Owned, Out],
        ("insert", false) => &[Value, Owned, Out],
        ("truncate", _) => &[Value],
        ("reserve", _) => &[Value, Value],
        ("find", _) => &[Copy],
        ("push_str", _) => &[Shared, Value],
        _ => return None,
    };
    let mut k = vec![recv];
    k.extend(rest.iter().copied().take(n.saturating_sub(1)));
    (k.len() == n).then_some(k)
}
