//! RFC-0013 stage 2 (§12; migration step M1 of §10): the IR borrow check of §5, run in shadow
//! mode on the marked IR that [`super::borrowck`] captures.
//!
//! The check works on what lowering emitted, in the order it runs (§4.2):
//! - **paths** (§5.1): a root (a stack slot, a global, a `rodata` object, a pointer parameter's
//!   pointee, a parameter field's opaque `ext(p, π)`, a heap object) and projections `.k`,
//!   `[*]` and `^`. Two paths overlap when one is a prefix of the other;
//! - **loans** (§5.2): every pointer-typed SSA value that is not a root is a loan, with the
//!   paths it may point to, a kind (from its marker, or inferred: unique when a write, a unique
//!   argument or a free goes through it) and the loans of the pointer it came from (parents);
//! - **origins** (§5.3): the loans a value carries, flowing through SSA, through memory (stored
//!   origins with strong and weak updates), into call results (ties, §5.6) and, after a call
//!   whose callee has `stores_borrowed`, into the weak update of the argument's borrowed fields;
//! - **liveness** (§5.3): a loan is live where a value or a stored location that carries it may
//!   still be used (backward dataflow, with the straight-through `suspend` edges of a task);
//! - **actions** (§5.4) from [`super::borrowck::effects`], checked by the conflict rule (§5.5),
//!   the argument-overlap rule, the move rule (E0505, §5.5), the loans-stored-under-one-value
//!   rule, the escape and return rules (§5.7), the globals of a callee's summary (§7.1, §8.3.3)
//!   and the suspension rule (§8.1).
//!
//! Summaries (§5.6) are computed to a fixpoint over the whole program, generated functions
//! (collection methods, drop glue, task `start`/`cancel`) included: the globals a function may
//! read or write by name, `stores_borrowed(p)` and the result's ties. A tie is read from the
//! callee's IR (the parameters whose loans may reach its result or its out slot) instead of the
//! elision rule; this only narrows a result's origin to what the callee can return, and the
//! callee is checked against it (§14.4).
//!
//! What stage 2 does not do yet (RFC-0013 §14.4): length loans (§5.9), E8 (`critical.exit`,
//! §8.3.1), V1–V4 (§7.3, stage 4), reporting errors inside generated functions (their
//! summaries are used), and §9's full four-part diagnostics.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use crate::Diag;
use crate::check::{checks_class, coerces, result_ty};
use crate::ir::{FnSig, Func, Module, Op, Term, Ty};

use super::borrowck::{self as bc, ArgKind, CallSite, Def, Effect, Marked, MarkedFunc, Marker};

// ---------------------------------------------------------------------------------------------
// Bit sets

#[derive(Clone, Default, PartialEq, Eq, Debug)]
struct Bits(Vec<u64>);

impl Bits {
    fn has(&self, i: usize) -> bool {
        self.0.get(i / 64).is_some_and(|w| (w >> (i % 64)) & 1 == 1)
    }
    fn set(&mut self, i: usize) -> bool {
        let (w, b) = (i / 64, i % 64);
        if self.0.len() <= w {
            self.0.resize(w + 1, 0);
        }
        let old = self.0[w];
        self.0[w] |= 1 << b;
        old != self.0[w]
    }
    fn unset(&mut self, i: usize) {
        if let Some(w) = self.0.get_mut(i / 64) {
            *w &= !(1 << (i % 64));
        }
    }
    fn union(&mut self, o: &Bits) -> bool {
        if self.0.len() < o.0.len() {
            self.0.resize(o.0.len(), 0);
        }
        let mut ch = false;
        for (a, b) in self.0.iter_mut().zip(&o.0) {
            let n = *a | *b;
            if n != *a {
                *a = n;
                ch = true;
            }
        }
        ch
    }
    fn minus(&mut self, o: &Bits) {
        for (a, b) in self.0.iter_mut().zip(&o.0) {
            *a &= !*b;
        }
    }
    fn is_empty(&self) -> bool {
        self.0.iter().all(|w| *w == 0)
    }
    fn iter(&self) -> impl Iterator<Item = usize> + '_ {
        self.0.iter().enumerate().flat_map(|(i, w)| {
            let w = *w;
            (0..64)
                .filter(move |b| (w >> b) & 1 == 1)
                .map(move |b| i * 64 + b)
        })
    }
}

// ---------------------------------------------------------------------------------------------
// Paths (§5.1)

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
enum Root {
    /// A `stack.alloc` slot, by its SSA name.
    Slot(String),
    /// A writable global.
    Global(String),
    /// A `rodata` object: never written, never freed.
    Rodata(String),
    /// The pointee of pointer parameter `i` (`p^`).
    Param(usize),
    /// `ext(p, π)`: what the borrowed field at path `π` under parameter `p` points to.
    Ext(usize, Vec<Proj>),
    /// A heap object made in this function, or workgroup memory.
    Heap(String),
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
enum Proj {
    F(u32),
    E,
    D,
}

/// Paths longer than this are cut: a cut path stands for everything under it, which only
/// makes the check stricter.
const MAXP: usize = 10;

#[derive(Default)]
struct Paths {
    roots: Vec<Root>,
    rix: HashMap<Root, u32>,
    tab: Vec<(u32, Vec<Proj>)>,
    ix: HashMap<(u32, Vec<Proj>), u32>,
}

impl Paths {
    fn root(&mut self, r: Root) -> u32 {
        if let Some(i) = self.rix.get(&r) {
            return self.path(*i, Vec::new());
        }
        let i = self.roots.len() as u32;
        self.roots.push(r.clone());
        self.rix.insert(r, i);
        self.path(i, Vec::new())
    }
    fn path(&mut self, root: u32, mut proj: Vec<Proj>) -> u32 {
        proj.truncate(MAXP);
        let k = (root, proj);
        if let Some(i) = self.ix.get(&k) {
            return *i;
        }
        let i = self.tab.len() as u32;
        self.tab.push(k.clone());
        self.ix.insert(k, i);
        i
    }
    fn ext(&mut self, p: u32, add: &[Proj]) -> u32 {
        let (r, mut proj) = self.tab[p as usize].clone();
        proj.extend_from_slice(add);
        self.path(r, proj)
    }
    fn root_of(&self, p: u32) -> &Root {
        &self.roots[self.tab[p as usize].0 as usize]
    }
    fn proj(&self, p: u32) -> &[Proj] {
        &self.tab[p as usize].1
    }
    /// `a` is a prefix of `b`: `b` lies under `a`.
    fn covers(&self, a: u32, b: u32) -> bool {
        if a == b {
            return true;
        }
        let (ra, pa) = &self.tab[a as usize];
        let (rb, pb) = &self.tab[b as usize];
        ra == rb && pa.len() <= pb.len() && pa[..] == pb[..pa.len()]
    }
    fn overlap(&self, a: u32, b: u32) -> bool {
        self.covers(a, b) || self.covers(b, a)
    }
    fn any_overlap(&self, a: &BTreeSet<u32>, b: &BTreeSet<u32>) -> bool {
        a.iter().any(|x| b.iter().any(|y| self.overlap(*x, *y)))
    }
    /// A path of local memory: a stack slot of this frame, not through a pointer it holds.
    fn local(&self, p: u32) -> bool {
        matches!(self.root_of(p), Root::Slot(_)) && !self.proj(p).contains(&Proj::D)
    }
    /// One exact place of local memory: a strong update may replace its origin (§5.3).
    fn exact_local(&self, p: u32) -> bool {
        self.local(p) && !self.proj(p).contains(&Proj::E)
    }
    fn rodata(&self, p: u32) -> bool {
        matches!(self.root_of(p), Root::Rodata(_))
    }
    fn show(&self, p: u32) -> String {
        let mut s = match self.root_of(p) {
            Root::Slot(n) | Root::Global(n) | Root::Rodata(n) | Root::Heap(n) => n.clone(),
            Root::Param(i) => format!("param#{i}^"),
            Root::Ext(i, pr) => format!("ext(param#{i}, {})", show_proj(pr)),
        };
        s.push_str(&show_proj(self.proj(p)));
        s
    }
}

fn show_proj(p: &[Proj]) -> String {
    p.iter()
        .map(|x| match x {
            Proj::F(k) => format!(".{k}"),
            Proj::E => "[*]".into(),
            Proj::D => "^".into(),
        })
        .collect()
}

/// Field `k` of struct `n` is an owning pointer: a `Vec`'s buffer, a `Map`'s index table.
fn owning_field(n: &str, k: usize) -> bool {
    (k == 0 && n.starts_with("Vec<")) || (k == 1 && n.starts_with("Map<"))
}

/// The borrowed pointer leaves of a value of type `t`: the projections to each pointer in it
/// that is not an owning pointer.
fn ptr_leaves(t: &Ty, pre: &mut Vec<Proj>, out: &mut Vec<Vec<Proj>>) {
    if pre.len() > MAXP || out.len() > 64 {
        return;
    }
    match t {
        // A class object is reached through a counted pointer (§5.8): owning, not a loan.
        Ty::Ptr { pointee, .. } if matches!(&**pointee, Ty::Struct(n, _) if n.starts_with("class:")) =>
            {}
        Ty::Ptr { .. } => out.push(pre.clone()),
        Ty::Struct(n, fs) => {
            for (k, f) in fs.iter().enumerate() {
                // A collection's buffer is an owning pointer: moving it carries no loan (§5.1).
                if owning_field(n, k) {
                    continue;
                }
                pre.push(Proj::F(k as u32));
                ptr_leaves(f, pre, out);
                pre.pop();
            }
        }
        Ty::Array(e, _) => {
            pre.push(Proj::E);
            ptr_leaves(e, pre, out);
            pre.pop();
        }
        _ => {}
    }
}

/// The borrowed pointer leaves of `t` that sit in a view struct, with whether the view is
/// `&mut` (the mode of [`Fa::loc_mode`]).
fn leaf_modes(t: &Ty) -> Vec<(Vec<Proj>, bool)> {
    fn go(t: &Ty, pre: &mut Vec<Proj>, out: &mut Vec<(Vec<Proj>, bool)>) {
        if pre.len() > MAXP || out.len() > 64 {
            return;
        }
        match t {
            Ty::Struct(n, fs) if n.starts_with('&') => {
                pre.push(Proj::F(0));
                out.push((pre.clone(), n.starts_with("&mut")));
                pre.pop();
            }
            Ty::Struct(_, fs) => {
                for (k, f) in fs.iter().enumerate() {
                    pre.push(Proj::F(k as u32));
                    go(f, pre, out);
                    pre.pop();
                }
            }
            Ty::Array(e, _) => {
                pre.push(Proj::E);
                go(e, pre, out);
                pre.pop();
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    go(t, &mut Vec::new(), &mut out);
    out
}

fn leaves(t: &Ty) -> Vec<Vec<Proj>> {
    let mut out = Vec::new();
    ptr_leaves(t, &mut Vec::new(), &mut out);
    out
}

// ---------------------------------------------------------------------------------------------
// Loans (§5.2)

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Shared,
    Unique,
    /// `borrow.two_phase`: shared while reserved, unique once its call activates it (§6.4).
    TwoPhase,
    /// No marker: decided after the dataflow from how it is used (§5.2).
    Infer,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Src {
    /// A `borrow.*` marker, by side-table site.
    Marker(usize),
    /// A pointer parameter's parameter loan.
    Param(usize),
    /// A field loan on `ext(p, π)`, or what a load from memory this frame cannot see gives.
    Field,
    /// An internal pointer: `field.addr`, `elem.addr`, a load of an owning pointer.
    Internal,
    /// A load of a borrowed field: a copy of the loans stored there.
    Copied,
    /// A call result (§5.6).
    Result,
    /// A heap buffer stored by `heap.try_alloc_n`.
    Alloc,
}

#[derive(Clone, Debug)]
struct Loan {
    kind: Kind,
    src: Src,
    paths: BTreeSet<u32>,
    parents: Bits,
    line: usize,
    value: String,
}

// ---------------------------------------------------------------------------------------------
// Summaries (§5.6)

/// What a function may do that its caller cannot see in its own IR.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Summary {
    /// Globals it may read by name, through any callee, destructor or re-entered export.
    pub reads: BTreeSet<String>,
    /// Globals it may write by name.
    pub writes: BTreeSet<String>,
    /// `stores_borrowed(p)` by parameter index (§5.6, ADR-0018).
    pub stores_borrowed: BTreeSet<usize>,
    /// The parameters whose loans may reach its result or a result slot.
    pub ties: BTreeSet<usize>,
    /// The pointer parameters it may write through (§5.6), directly or through a callee.
    pub writes_through: BTreeSet<usize>,
}

impl Summary {
    fn absorb(&mut self, o: &Summary) {
        self.reads.extend(o.reads.iter().cloned());
        self.writes.extend(o.writes.iter().cloned());
    }
}

struct Sums<'m> {
    m: &'m Module,
    by_fn: HashMap<String, Summary>,
    /// An extern with no `#[no_reentry]`: the union of every host-callable root (§8.3.3).
    foreign: Summary,
    /// The summaries reached their fixpoint (else the check fails closed).
    complete: bool,
}

impl<'m> Sums<'m> {
    fn foreign_of(m: &Module, by_fn: &HashMap<String, Summary>) -> Summary {
        let mut s = Summary::default();
        for f in &m.fns {
            if f.attrs.export.is_some()
                && let Some(x) = by_fn.get(&f.name)
            {
                s.absorb(x);
            }
        }
        s
    }
    /// `call_indirect` through a pointer of type `sig` (§5.4, `IndirectSummary`): the union over
    /// the address-taken functions whose pointer type converts to it, plus the foreign summary
    /// for a plain fnptr type, which may hold a foreign address. `None` for the ties means "every
    /// pointer argument" (a foreign target).
    fn indirect(&self, sig: Option<&FnSig>) -> (Summary, bool) {
        let mut s = Summary::default();
        let Some(sig) = sig else {
            let mut f = self.foreign.clone();
            for g in self.m.address_taken() {
                if let Some(x) = self.by_fn.get(&g.name) {
                    f.absorb(x);
                    f.stores_borrowed.extend(x.stores_borrowed.iter().copied());
                    f.ties.extend(x.ties.iter().copied());
                }
            }
            return (f, true);
        };
        let target = Ty::FnPtr(Box::new(sig.clone()));
        for g in self.m.address_taken() {
            if coerces(&Ty::FnPtr(Box::new(g.sig())), &target)
                && let Some(x) = self.by_fn.get(&g.name)
            {
                s.absorb(x);
                s.stores_borrowed.extend(x.stores_borrowed.iter().copied());
                s.ties.extend(x.ties.iter().copied());
            }
        }
        let foreign = !checks_class(sig);
        if foreign {
            s.absorb(&self.foreign);
        }
        (s, foreign)
    }
}

// ---------------------------------------------------------------------------------------------
// The analysis of one function

#[derive(Clone, Default)]
struct VInfo {
    paths: BTreeSet<u32>,
    origin: Bits,
}

#[derive(Clone, Default, PartialEq)]
struct State {
    /// Stored origins: the loans each memory location may hold (§5.3).
    mem: BTreeMap<u32, Bits>,
    /// Two-phase loans activated by their call (§6.4).
    act: Bits,
}

impl State {
    fn join(&mut self, o: &State) -> bool {
        let mut ch = self.act.union(&o.act);
        for (k, v) in &o.mem {
            ch |= self.mem.entry(*k).or_default().union(v);
        }
        ch
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Acc {
    Read,
    Write,
}

/// One error of the check, before it becomes a [`Diag`].
struct Err {
    rule: &'static str,
    line: usize,
    msg: String,
}

struct Fa<'a> {
    m: &'a Module,
    f: &'a Func,
    mf: Option<&'a MarkedFunc>,
    sums: &'a Sums<'a>,
    ty: HashMap<String, Ty>,
    defs: HashMap<String, (usize, usize)>,
    pkind: Vec<ArgKind>,
    task_global: Option<String>,
    succ: Vec<Vec<usize>>,
    paths: Paths,
    loans: Vec<Loan>,
    own: HashMap<String, usize>,
    call_loan: HashMap<(usize, usize), usize>,
    fb: HashMap<u32, usize>,
    vid: HashMap<String, usize>,
    vals: Vec<VInfo>,
    changed: bool,
    /// After the dataflow: the transitive parents of each loan.
    anc: Vec<Bits>,
    sum: Summary,
    errs: Vec<Err>,
    reported: HashSet<usize>,
    checking: bool,
    /// The instruction being checked, as IR text (for messages).
    at: Option<String>,
    /// The loan the instruction being checked makes: it acts after the instruction's accesses.
    cur_def: Option<usize>,
    /// The mode of each borrowed location stored to (see [`Fa::loc_mode`]).
    umode: HashMap<u32, bool>,
    /// The live loans that a live value may still write through (see [`Fa::live_loans`]).
    live_uniq: Bits,
    /// The forward dataflow reached its fixpoint.
    converged: bool,
}

fn is_ptr(t: Option<&Ty>) -> bool {
    matches!(t, Some(Ty::Ptr { .. }))
}

fn operands(op: &Op) -> Vec<&str> {
    let mut v: Vec<&str> = Vec::new();
    match op {
        Op::Bin(_, _, a, b) | Op::Cmp(_, a, b) | Op::FBin(_, a, b) => v.extend([a.as_str(), b]),
        Op::Not(a)
        | Op::Zext(_, a)
        | Op::Sext(_, a)
        | Op::Trunc(_, a)
        | Op::IntToPtr(a, _)
        | Op::FNeg(a)
        | Op::FCvt(_, a)
        | Op::HeapFree(a)
        | Op::Load(a)
        | Op::VolatileLoad(a)
        | Op::AtomicLoad(a)
        | Op::FnPtrIsNull(a)
        | Op::HeapAllocN(_, a) => v.push(a),
        Op::ElemAddr(a, b)
        | Op::Store(a, b)
        | Op::VolatileStore(a, b)
        | Op::AtomicStore(a, b)
        | Op::BoundsCheck(a, b)
        | Op::HeapTryAllocN(_, a, b) => v.extend([a.as_str(), b]),
        Op::AtomicAdd { ptr, val, .. } => v.extend([ptr.as_str(), val]),
        Op::FieldAddr(a, _) => v.push(a),
        Op::CopyBytes(a, b, c) => v.extend([a.as_str(), b, c]),
        Op::Call(_, args) | Op::CallExtern(_, args) => v.extend(args.iter().map(String::as_str)),
        Op::CallIndirect(p, args) => {
            v.push(p);
            v.extend(args.iter().map(String::as_str));
        }
        Op::Const(..)
        | Op::GlobalAddr(_)
        | Op::FuncAddr(_)
        | Op::FnPtrNull(_)
        | Op::StackAlloc(_)
        | Op::HeapAlloc(_)
        | Op::CriticalEnter
        | Op::CriticalExit
        | Op::GpuLocalId(_)
        | Op::GpuWorkgroupId(_)
        | Op::GpuBarrier
        | Op::GpuSharedAlloc(_) => {}
    }
    v
}

fn term_operands(t: &Term) -> Vec<&str> {
    let mut v: Vec<&str> = Vec::new();
    match t {
        Term::Br(_, a) => v.extend(a.iter().map(String::as_str)),
        Term::CondBr(c, (_, a), (_, b)) => {
            v.push(c);
            v.extend(a.iter().chain(b).map(String::as_str));
        }
        Term::Switch(c, (_, a), cs) => {
            v.push(c);
            v.extend(a.iter().map(String::as_str));
            for (_, (_, a)) in cs {
                v.extend(a.iter().map(String::as_str));
            }
        }
        Term::Ret(Some(r)) => v.push(r),
        Term::Ret(None) | Term::Trap(_) => {}
    }
    v
}

fn targets(t: &Term) -> Vec<(&str, &[String])> {
    match t {
        Term::Br(l, a) => vec![(l.as_str(), a.as_slice())],
        Term::CondBr(_, (l, a), (m, b)) => vec![(l.as_str(), a.as_slice()), (m, b)],
        Term::Switch(_, (l, a), cs) => {
            let mut v = vec![(l.as_str(), a.as_slice())];
            v.extend(cs.iter().map(|(_, (l, a))| (l.as_str(), a.as_slice())));
            v
        }
        Term::Ret(_) | Term::Trap(_) => vec![],
    }
}

impl<'a> Fa<'a> {
    fn new(
        m: &'a Module,
        f: &'a Func,
        mf: Option<&'a MarkedFunc>,
        sums: &'a Sums<'a>,
        checking: bool,
    ) -> Self {
        let mut ty: HashMap<String, Ty> = HashMap::new();
        for (n, t) in &f.params {
            ty.insert(n.clone(), t.clone());
        }
        for b in &f.blocks {
            for (n, t) in &b.params {
                ty.insert(n.clone(), t.clone());
            }
        }
        let mut defs = HashMap::new();
        for (bi, b) in f.blocks.iter().enumerate() {
            for (k, i) in b.insts.iter().enumerate() {
                if let Some(d) = &i.dest {
                    defs.insert(d.clone(), (bi, k));
                }
            }
        }
        loop {
            let mut progress = false;
            for i in f.blocks.iter().flat_map(|b| &b.insts) {
                let Some(d) = i.dest.as_deref().filter(|d| !ty.contains_key(*d)) else {
                    continue;
                };
                let t = match bc::def(&i.op) {
                    Def::Loan { base, .. } => ty.get(base).cloned(),
                    _ if bc::marker(&i.op).is_some() => None,
                    _ => {
                        let view: HashMap<&str, Ty> =
                            ty.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
                        result_ty(m, &i.op, &view)
                    }
                };
                if let Some(t) = t {
                    ty.insert(d.to_string(), t);
                    progress = true;
                }
            }
            if !progress {
                break;
            }
        }
        let pkind = match mf {
            Some(mf) if mf.params.len() == f.params.len() => mf.params.clone(),
            _ => f
                .params
                .iter()
                .map(|(_, t)| {
                    if matches!(t, Ty::Ptr { .. }) {
                        ArgKind::Unique
                    } else {
                        ArgKind::Value
                    }
                })
                .collect(),
        };
        let task_global = f
            .name
            .strip_suffix(".poll")
            .map(|base| format!("{base}.tasks"));
        let bix: HashMap<&str, usize> = f
            .blocks
            .iter()
            .enumerate()
            .map(|(i, b)| (b.label.as_str(), i))
            .collect();
        let mut succ: Vec<Vec<usize>> = f
            .blocks
            .iter()
            .map(|b| {
                targets(&b.term)
                    .iter()
                    .filter_map(|(l, _)| bix.get(l).copied())
                    .collect()
            })
            .collect();
        // §5.3, "The graph of a task": a straight-through edge from each `suspend` to the
        // block that resumes it, for liveness and for the flow of origins.
        if let Some(mf) = mf {
            for (bi, b) in f.blocks.iter().enumerate() {
                for i in &b.insts {
                    if let Some((Marker::Suspend, site, _)) = bc::marker(&i.op)
                        && let Some(r) = mf.sites.get(site).and_then(|s| s.resume.as_deref())
                        && let Some(&ri) = bix.get(r)
                        && !succ[bi].contains(&ri)
                    {
                        succ[bi].push(ri);
                    }
                }
            }
        }
        let mut fa = Fa {
            m,
            f,
            mf,
            sums,
            ty,
            defs,
            pkind,
            task_global,
            succ,
            paths: Paths::default(),
            loans: Vec::new(),
            own: HashMap::new(),
            call_loan: HashMap::new(),
            fb: HashMap::new(),
            vid: HashMap::new(),
            vals: Vec::new(),
            changed: false,
            anc: Vec::new(),
            sum: Summary::default(),
            errs: Vec::new(),
            reported: HashSet::new(),
            checking,
            at: None,
            cur_def: None,
            umode: HashMap::new(),
            live_uniq: Bits::default(),
            converged: false,
        };
        fa.init();
        fa
    }

    fn val(&mut self, v: &str) -> usize {
        if let Some(i) = self.vid.get(v) {
            return *i;
        }
        let i = self.vals.len();
        self.vid.insert(v.to_string(), i);
        self.vals.push(VInfo::default());
        i
    }

    fn info(&self, v: &str) -> VInfo {
        self.vid
            .get(v)
            .map(|i| self.vals[*i].clone())
            .unwrap_or_default()
    }

    fn new_loan(&mut self, kind: Kind, src: Src, line: usize, value: &str) -> usize {
        self.loans.push(Loan {
            kind,
            src,
            paths: BTreeSet::new(),
            parents: Bits::default(),
            line,
            value: value.to_string(),
        });
        self.loans.len() - 1
    }

    fn init(&mut self) {
        // Parameter loans (§5.1).
        for (i, (n, t)) in self.f.params.iter().enumerate() {
            let v = self.val(n);
            if !matches!(t, Ty::Ptr { .. }) {
                continue;
            }
            let kind = match self.pkind.get(i) {
                Some(ArgKind::Shared) => Kind::Shared,
                _ => Kind::Unique,
            };
            let l = self.new_loan(kind, Src::Param(i), self.f.line, n);
            let p = self.paths.root(Root::Param(i));
            self.loans[l].paths.insert(p);
            self.vals[v].paths.insert(p);
            self.vals[v].origin.set(l);
        }
        // Every pointer-typed value that is not a root is a loan.
        let f = self.f;
        for (bi, b) in f.blocks.iter().enumerate() {
            for (n, t) in &b.params {
                self.val(n);
                // A pointer joined at a block parameter (an `if`, `match` or block value) is a
                // reference of its own: lowering marks no borrow there, and a pointer no marker
                // explains is still a loan (§4.2, default deny).
                if matches!(t, Ty::Ptr { .. }) {
                    let l = self.new_loan(Kind::Infer, Src::Internal, b.term_line, n);
                    self.own.insert(n.clone(), l);
                }
            }
            for i in &b.insts {
                let Some(d) = &i.dest else { continue };
                self.val(d);
                // A task's poll function computes the address of its state in its first block,
                // again on every poll: those pointers are the task-state root (§5.1), not loans.
                if bi == 0 && self.task_global.is_some() {
                    continue;
                }
                let ptr = is_ptr(self.ty.get(d));
                let (kind, src) = match bc::def(&i.op) {
                    Def::Loan { marker, .. } => {
                        let site = bc::marker(&i.op).map_or(0, |(_, s, _)| s);
                        let k = match marker {
                            Marker::Shared => Kind::Shared,
                            Marker::Unique => Kind::Unique,
                            _ => Kind::TwoPhase,
                        };
                        (k, Src::Marker(site))
                    }
                    Def::Derived { .. } => (Kind::Infer, Src::Internal),
                    Def::Loaded { .. } if ptr => (Kind::Infer, Src::Internal),
                    Def::Result { .. } if ptr => (Kind::Infer, Src::Result),
                    _ => continue,
                };
                let l = self.new_loan(kind, src, i.line, d);
                self.own.insert(d.clone(), l);
            }
        }
    }

    // -----------------------------------------------------------------------------------------
    // Memory

    fn stored_at(&self, st: &State, at: &BTreeSet<u32>) -> Bits {
        let mut o = Bits::default();
        for (k, v) in &st.mem {
            if at.iter().any(|p| self.paths.overlap(*p, *k)) {
                o.union(v);
            }
        }
        o
    }

    /// The loans stored under `at`, transitively (§5.3, "Stored under" is transitive), with
    /// the paths they reach and the memory locations read.
    fn stored_under(&self, st: &State, at: &BTreeSet<u32>) -> (Bits, BTreeSet<u32>, Vec<u32>) {
        let mut paths = at.clone();
        let mut loans = Bits::default();
        let mut keys = Vec::new();
        let mut seen: HashSet<u32> = HashSet::new();
        loop {
            let mut grew = false;
            for (k, v) in &st.mem {
                if seen.contains(k) {
                    continue;
                }
                if paths.iter().any(|p| self.paths.overlap(*p, *k)) {
                    seen.insert(*k);
                    keys.push(*k);
                    loans.union(v);
                    for l in v.iter() {
                        for p in &self.loans[l].paths {
                            paths.insert(*p);
                        }
                    }
                    grew = true;
                }
            }
            if !grew {
                break;
            }
        }
        (loans, paths, keys)
    }

    /// What a load from non-local memory at `p` gives when this frame does not know what is
    /// stored there: the field loan on `ext(i, π)` under a parameter (§5.1), else a loan on
    /// everything under `p^`.
    fn fallback(&mut self, p: u32, line: usize) -> usize {
        if let Some(l) = self.fb.get(&p) {
            return *l;
        }
        let (root, proj) = (self.paths.root_of(p).clone(), self.paths.proj(p).to_vec());
        let (path, parent, kind) = match root {
            Root::Param(i) => {
                let q = self.paths.root(Root::Ext(i, proj));
                (q, self.param_loan(i), Kind::Shared)
            }
            Root::Ext(i, mut pi) => {
                pi.extend(proj);
                let q = self.paths.root(Root::Ext(i, pi));
                (q, self.param_loan(i), Kind::Shared)
            }
            _ => (self.paths.ext(p, &[Proj::D]), None, Kind::Infer),
        };
        let l = self.new_loan(kind, Src::Field, line, &self.paths.show(p));
        self.loans[l].paths.insert(path);
        if let Some(pl) = parent {
            self.loans[l].parents.set(pl);
        }
        self.fb.insert(p, l);
        l
    }

    fn param_loan(&self, i: usize) -> Option<usize> {
        self.loans
            .iter()
            .position(|l| matches!(l.src, Src::Param(j) if j == i))
    }

    /// Whether a load through `ptr` reads an owning pointer (a collection's buffer, a class
    /// object): it then gives `P^` (§5.2).
    fn owning_load(&self, ptr: &str, dest_ty: Option<&Ty>) -> bool {
        if let Some(Ty::Ptr { pointee, .. }) = dest_ty
            && matches!(&**pointee, Ty::Struct(n, _) if n.starts_with("class:"))
        {
            return true;
        }
        if let Some(&(b, k)) = self.defs.get(ptr)
            && let Op::FieldAddr(q, f) = &self.f.blocks[b].insts[k].op
            && let Some(Ty::Ptr { pointee, .. }) = self.ty.get(q.as_str())
            && let Ty::Struct(n, _) = &**pointee
        {
            return owning_field(n, *f as usize);
        }
        false
    }

    /// The mode of a borrowed location written through `ptr`: unique for a `&mut` view's
    /// pointer, shared for a `&` view's, unknown otherwise (§5.5: a stored value acts as an
    /// argument of its field's type).
    fn loc_mode(&self, ptr: &str) -> Option<bool> {
        if let Some(&(b, k)) = self.defs.get(ptr)
            && let Op::FieldAddr(q, 0) = &self.f.blocks[b].insts[k].op
            && let Some(Ty::Ptr { pointee, .. }) = self.ty.get(q.as_str())
            && let Ty::Struct(n, _) = &**pointee
            && n.starts_with('&')
        {
            return Some(n.starts_with("&mut"));
        }
        None
    }

    /// A field loan's kind: unique for a `&mut` view's pointer.
    fn field_kind(&self, ptr: &str) -> Kind {
        if let Some(&(b, k)) = self.defs.get(ptr)
            && let Op::FieldAddr(q, 0) = &self.f.blocks[b].insts[k].op
            && let Some(Ty::Ptr { pointee, .. }) = self.ty.get(q.as_str())
            && let Ty::Struct(n, _) = &**pointee
            && n.starts_with("&mut")
        {
            return Kind::Unique;
        }
        Kind::Shared
    }

    /// The paths of the loans of `o` that are not a parent of another loan of `o`: where a
    /// value with that origin points.
    fn top_paths(&self, o: &Bits) -> BTreeSet<u32> {
        let mut par = Bits::default();
        for l in o.iter() {
            par.union(&self.loans[l].parents);
        }
        let mut ps = BTreeSet::new();
        for l in o.iter() {
            if !par.has(l) {
                ps.extend(self.loans[l].paths.iter().copied());
            }
        }
        if ps.is_empty() {
            for l in o.iter() {
                ps.extend(self.loans[l].paths.iter().copied());
            }
        }
        ps
    }

    fn store_origin(&mut self, st: &mut State, at: &BTreeSet<u32>, o: &Bits) {
        if at.len() == 1 {
            let t = *at.iter().next().unwrap();
            if self.paths.exact_local(t) {
                st.mem.retain(|k, _| !self.paths.covers(t, *k));
                if !o.is_empty() {
                    st.mem.insert(t, o.clone());
                }
                return;
            }
        }
        if o.is_empty() {
            return;
        }
        for t in at {
            st.mem.entry(*t).or_default().union(o);
        }
    }

    // -----------------------------------------------------------------------------------------
    // Values

    fn grow_val(&mut self, d: &str, paths: &BTreeSet<u32>, origin: &Bits) {
        let i = self.val(d);
        let mut ch = false;
        for p in paths {
            ch |= self.vals[i].paths.insert(*p);
        }
        ch |= self.vals[i].origin.union(origin);
        if let Some(&l) = self.own.get(d) {
            for p in paths {
                ch |= self.loans[l].paths.insert(*p);
            }
            let mut par = origin.clone();
            par.unset(l);
            ch |= self.loans[l].parents.union(&par);
            ch |= self.vals[i].origin.set(l);
        }
        self.changed |= ch;
    }

    fn sig_of(&self, fnptr: &str) -> Option<FnSig> {
        match self.ty.get(fnptr) {
            Some(Ty::FnPtr(s)) => Some((**s).clone()),
            _ => None,
        }
    }

    /// The callee's summary and whether its ties are "every pointer argument".
    fn callee(&self, op: &Op) -> (Summary, bool) {
        match op {
            Op::Call(f, _) => match self.sums.by_fn.get(f) {
                Some(s) => (s.clone(), false),
                None => (Summary::default(), true),
            },
            Op::CallExtern(e, _) => {
                // A runtime import calls no program code (RFC-0012 §4.7.3), outside a C
                // library; any other extern may re-enter every host-callable root (§8.3.3).
                let name = e.strip_prefix('@').unwrap_or(e);
                let rt = !self.m.c_library
                    && self.m.ext(e).is_some_and(|x| {
                        super::lower::runtime_import_types(name, &x.params, &x.ret)
                    });
                if rt {
                    (Summary::default(), false)
                } else {
                    (self.sums.foreign.clone(), false)
                }
            }
            Op::CallIndirect(p, _) => self.sums.indirect(self.sig_of(p).as_ref()),
            _ => (Summary::default(), false),
        }
    }

    /// A call result's origin (§5.6): the origins of the tied arguments with every loan stored
    /// under them, carried by the call's own result loan, whose paths are theirs.
    fn tie_origin(
        &mut self,
        bi: usize,
        k: usize,
        args: &[String],
        sum: &Summary,
        all: bool,
        st: &State,
    ) -> (BTreeSet<u32>, Bits, usize) {
        let mut paths = BTreeSet::new();
        let mut origin = Bits::default();
        for (j, a) in args.iter().enumerate() {
            if !(all || sum.ties.contains(&j)) || !is_ptr(self.ty.get(a.as_str())) {
                continue;
            }
            let ai = self.info(a);
            let (under, up, _) = self.stored_under(st, &ai.paths);
            paths.extend(up);
            origin.union(&ai.origin);
            origin.union(&under);
        }
        let line = self.f.blocks[bi].insts[k].line;
        let dest = self.f.blocks[bi].insts[k].dest.clone();
        let l = match dest.as_deref().and_then(|d| self.own.get(d)) {
            Some(l) => *l,
            None => match self.call_loan.get(&(bi, k)) {
                Some(l) => *l,
                None => {
                    let l = self.new_loan(Kind::Infer, Src::Result, line, "a call's result");
                    self.call_loan.insert((bi, k), l);
                    l
                }
            },
        };
        for p in &paths {
            self.changed |= self.loans[l].paths.insert(*p);
        }
        let mut par = origin.clone();
        par.unset(l);
        self.changed |= self.loans[l].parents.union(&par);
        origin.set(l);
        (paths, origin, l)
    }

    // -----------------------------------------------------------------------------------------
    // The transfer function: one instruction

    fn kind_at(&self, l: usize, st: &State) -> Kind {
        match self.loans[l].kind {
            Kind::TwoPhase | Kind::Unique if st.act.has(l) => Kind::Unique,
            Kind::TwoPhase | Kind::Unique | Kind::Infer | Kind::Shared => Kind::Shared,
        }
    }

    fn report(&mut self, l: Option<usize>, rule: &'static str, line: usize, msg: String) {
        if !self.checking {
            return;
        }
        if let Some(l) = l
            && !self.reported.insert(l)
        {
            return;
        }
        self.errs.push(Err { rule, line, msg });
    }

    fn describe(&self, l: usize) -> String {
        let ln = &self.loans[l];
        let what = match ln.src {
            Src::Marker(s) => self
                .mf
                .and_then(|m| m.sites.get(s))
                .map(|s| format!("`{}`", s.text))
                .unwrap_or_else(|| format!("`{}`", ln.value)),
            Src::Param(i) => format!("parameter `{}`", self.f.params[i].0),
            _ => format!("the pointer `{}`", ln.value),
        };
        let on: Vec<String> = ln.paths.iter().map(|p| self.paths.show(*p)).collect();
        format!("{what} (line {}, on {})", ln.line, on.join(", "))
    }

    /// The conflict rule (§5.5) for one access.
    #[allow(clippy::too_many_arguments)]
    fn conflict(
        &mut self,
        acc: Acc,
        at: &BTreeSet<u32>,
        origin: &Bits,
        live: &Bits,
        st: &State,
        line: usize,
        what: &str,
        rule: &'static str,
    ) {
        if !self.checking || at.is_empty() {
            return;
        }
        for l in live.iter() {
            if origin.has(l) || Some(l) == self.cur_def {
                continue;
            }
            let k = self.kind_at(l, st);
            if acc == Acc::Read && (k != Kind::Unique || !self.live_uniq.has(l)) {
                continue;
            }
            if !self.paths.any_overlap(&self.loans[l].paths, at) {
                continue;
            }
            let rule = if self.loans[l].kind == Kind::TwoPhase && !st.act.has(l) {
                "two_phase_conflict"
            } else {
                rule
            };
            let msg = format!(
                "{} is still in use, and {what} {} it (line {line}{})",
                self.describe(l),
                if acc == Acc::Write {
                    "may change or free"
                } else {
                    "reads"
                },
                self.at
                    .as_deref()
                    .map_or(String::new(), |a| format!(", at `{a}`"))
            );
            self.report(Some(l), rule, line, msg);
        }
    }

    /// The loans a moved or stored value carries as values, not as reborrowed parents: the
    /// maximal loans of `o`, a copy of a stored loan standing for it, each with the internal
    /// pointers' chain up to the marker, parameter or result it came from (§5.5, E0505).
    fn moved_uniques(&self, o: &Bits) -> Vec<usize> {
        let tops: Vec<usize> = o
            .iter()
            .filter(|x| !o.iter().any(|y| y != *x && self.anc[y].has(*x)))
            .collect();
        let mut out = Vec::new();
        let mut work = tops;
        let mut seen = HashSet::new();
        while let Some(x) = work.pop() {
            if !seen.insert(x) {
                continue;
            }
            match self.loans[x].src {
                Src::Copied => work.extend(self.direct(x)),
                Src::Internal => {
                    if self.loans[x].kind == Kind::Unique {
                        out.push(x);
                    }
                    work.extend(self.direct(x));
                }
                _ => {
                    if self.loans[x].kind == Kind::Unique {
                        out.push(x);
                    }
                }
            }
        }
        out
    }

    /// E0505 (§5.5, "Moving a unique loan"): storing or moving a value that carries unique `U`
    /// is a unique access to `U`'s paths for every live loan derived from `U` or overlapping
    /// it, except the loans the value carries.
    fn move_rule(&mut self, moved: &Bits, live: &Bits, line: usize, what: &str) {
        if !self.checking {
            return;
        }
        for u in self.moved_uniques(moved) {
            for l in live.iter() {
                if moved.has(l) || l == u {
                    continue;
                }
                if self.anc[l].has(u)
                    || self
                        .paths
                        .any_overlap(&self.loans[l].paths, &self.loans[u].paths)
                {
                    let msg = format!(
                        "{what} moves {}, while {} is still in use",
                        self.describe(u),
                        self.describe(l)
                    );
                    self.report(Some(l), "borrow_conflict", line, msg);
                }
            }
        }
    }

    /// The loans `x` was made from directly: its parents that are not ancestors of another
    /// of its parents (a loan's parents are its base's whole origin).
    fn direct(&self, x: usize) -> Vec<usize> {
        let par: Vec<usize> = self.loans[x].parents.iter().collect();
        par.iter()
            .copied()
            .filter(|a| !par.iter().any(|b| b != a && self.anc[*b].has(*a)))
            .collect()
    }

    /// The canonical loans of a stored value: its maximal loans, a copy standing for the loans
    /// it copied.
    fn canon(&self, o: &Bits) -> Vec<usize> {
        let mut out = Vec::new();
        let mut work: Vec<usize> = o
            .iter()
            .filter(|x| !o.iter().any(|y| y != *x && self.anc[y].has(*x)))
            .collect();
        let mut seen = HashSet::new();
        while let Some(x) = work.pop() {
            if !seen.insert(x) {
                continue;
            }
            match self.loans[x].src {
                Src::Copied => work.extend(self.direct(x)),
                // An internal pointer into a loan's memory stands for that loan.
                Src::Internal if !self.loans[x].parents.is_empty() => work.extend(self.direct(x)),
                _ => out.push(x),
            }
        }
        out
    }

    /// Two stored values that conflict (§5.5, "Loans stored under one value"): each acts as an
    /// argument of its field's type (`ua`, `ub`: unique for a `&mut` field; `None` takes the
    /// loan's own kind). One unique loan stored twice conflicts with itself; two overlapping
    /// loans conflict when either value is unique. Derivation never excuses it.
    fn values_conflict(
        &self,
        a: &Bits,
        ua: Option<bool>,
        b: &Bits,
        ub: Option<bool>,
    ) -> Option<(usize, usize)> {
        let ca = self.canon(a);
        let cb = self.canon(b);
        for x in &ca {
            for y in &cb {
                let ux = ua.unwrap_or(self.loans[*x].kind == Kind::Unique);
                let uy = ub.unwrap_or(self.loans[*y].kind == Kind::Unique);
                if !(ux || uy) {
                    continue;
                }
                if x == y
                    || self
                        .paths
                        .any_overlap(&self.loans[*x].paths, &self.loans[*y].paths)
                {
                    return Some((*x, *y));
                }
            }
        }
        None
    }

    /// Loans worth the escape rule: they point somewhere, and not only at `rodata`.
    fn escaping(&self, o: &Bits) -> Vec<usize> {
        o.iter()
            .filter(|l| {
                let ps = &self.loans[*l].paths;
                !ps.is_empty() && !ps.iter().all(|p| self.paths.rodata(*p))
            })
            .collect()
    }

    fn is_task_local(&self, p: u32) -> bool {
        matches!(self.paths.root_of(p), Root::Global(g) if Some(g) == self.task_global.as_ref())
    }

    /// The escape and return rules (§5.7) for a write of origin `o` to `at`.
    fn escape(&mut self, at: &BTreeSet<u32>, o: &Bits, line: usize, what: &str) {
        if !self.checking || self.mf.is_none() {
            return;
        }
        let es = self.escaping(o);
        if es.is_empty() {
            return;
        }
        for t in at.clone() {
            let root = self.paths.root_of(t).clone();
            match root {
                Root::Rodata(_) => {}
                Root::Slot(_) if self.paths.local(t) => {
                    // No self-reference.
                    for l in &es {
                        if self.loans[*l]
                            .paths
                            .iter()
                            .any(|p| self.paths.root_of(*p) == &root)
                        {
                            let msg = format!(
                                "{what} stores {} into the value it borrows",
                                self.describe(*l)
                            );
                            self.report(None, "borrow_escapes", line, msg);
                            return;
                        }
                    }
                }
                Root::Global(_) if self.is_task_local(t) => {}
                Root::Param(i) => match self.pkind.get(i) {
                    Some(ArgKind::Owned | ArgKind::Copy) => {}
                    Some(ArgKind::Out) => self.return_rule(&es, line, what),
                    _ => {
                        // Moving a holder's own views between its fields (pass 8, M8-1).
                        let exempt = es.iter().all(|l| {
                            matches!(self.loans[*l].src, Src::Param(j) if j == i)
                                || matches!(self.loans[*l].src, Src::Field | Src::Copied)
                                    && self.loans[*l].paths.iter().all(|p| {
                                        matches!(self.paths.root_of(*p), Root::Ext(j, _) if *j == i)
                                            && self.paths.proj(*p).is_empty()
                                    })
                        });
                        if !exempt {
                            let msg = format!(
                                "{what} stores {} through parameter `{}`, where it would outlive this call",
                                self.describe(es[0]),
                                self.f.params[i].0
                            );
                            self.report(None, "borrow_escapes", line, msg);
                            return;
                        }
                    }
                },
                _ => {
                    let msg = format!(
                        "{what} stores {} into {}, where it would outlive its source",
                        self.describe(es[0]),
                        self.paths.show(t)
                    );
                    self.report(None, "borrow_escapes", line, msg);
                    return;
                }
            }
        }
    }

    /// §5.7, "What a return may carry".
    fn return_rule(&mut self, es: &[usize], line: usize, what: &str) {
        for l in es {
            let ok = self.loans[*l]
                .paths
                .iter()
                .all(|p| match self.paths.root_of(*p) {
                    Root::Rodata(_) => true,
                    Root::Param(i) | Root::Ext(i, _) => {
                        matches!(self.pkind.get(*i), Some(ArgKind::Shared | ArgKind::Unique))
                    }
                    _ => false,
                });
            if !ok {
                let msg = format!(
                    "{what} returns {}, which does not outlive this call",
                    self.describe(*l)
                );
                self.report(None, "borrow_escapes", line, msg);
                return;
            }
        }
    }

    /// The loans stored under one value (§5.5): a store at `t` tested against the loans
    /// already stored under the same local value.
    fn one_value(
        &mut self,
        st: &State,
        at: &BTreeSet<u32>,
        o: &Bits,
        mode: Option<bool>,
        line: usize,
        what: &str,
    ) {
        if !self.checking || o.is_empty() {
            return;
        }
        for t in at {
            if !self.paths.local(*t) {
                continue;
            }
            let root = self.paths.root_of(*t).clone();
            let others: Vec<(u32, Bits)> = st
                .mem
                .iter()
                .filter(|(k, _)| {
                    self.paths.root_of(**k) == &root
                        && !self.paths.covers(*t, **k)
                        && !self.paths.covers(**k, *t)
                })
                .map(|(k, v)| (*k, v.clone()))
                .collect();
            for (k, v) in others {
                let km = self.umode.get(&k).copied();
                if let Some((x, _)) = self.values_conflict(o, mode, &v, km) {
                    let msg = format!(
                        "{what} stores {} beside a loan it conflicts with under the same value",
                        self.describe(x)
                    );
                    self.report(Some(x), "borrow_conflict", line, msg);
                    return;
                }
            }
        }
    }

    fn summary_access(&mut self, acc: Acc, at: &BTreeSet<u32>) {
        for p in at {
            match self.paths.root_of(*p) {
                Root::Global(g) => {
                    let g = g.clone();
                    match acc {
                        Acc::Read => self.sum.reads.insert(g),
                        Acc::Write => self.sum.writes.insert(g),
                    };
                }
                Root::Param(i) | Root::Ext(i, _) if acc == Acc::Write => {
                    let i = *i;
                    self.sum.writes_through.insert(i);
                }
                _ => {}
            }
        }
    }

    /// The actions of instruction `k` of block `bi` (§5.4). A call with no side-table entry
    /// (drop glue, the text library, generated code) passes each argument as a deep write by
    /// default (§4.2), unless the callee's summary shows it never writes through that parameter.
    fn effects_at(&self, bi: usize, k: usize) -> Vec<Effect<'a>> {
        let f: &'a Func = self.f;
        let i = &f.blocks[bi].insts[k];
        let call = self.mf.and_then(|m| m.call(bi, k));
        let mut e = bc::effects(&i.op, call);
        if call.is_none()
            && let Op::Call(c, args) = &i.op
            && let Some(sum) = self.sums.by_fn.get(c)
        {
            for (j, x) in e.iter_mut().enumerate().take(args.len()) {
                if let Effect::DeepWrite { arg } = *x
                    && !sum.writes_through.contains(&j)
                {
                    *x = Effect::DeepRead { arg };
                }
            }
        }
        e
    }

    /// The loans in `o` are used to write: a unique or two-phase loan among them is active from
    /// here on (§6.4). Until then it acts as shared: a read through another pointer while no
    /// write went through it yet cannot see a change it made (ADR-0023 decision 5).
    fn activate(st: &mut State, o: &Bits) {
        st.act.union(o);
    }

    fn note_stores_borrowed(&mut self, at: &BTreeSet<u32>, o: &Bits) {
        if o.is_empty() {
            return;
        }
        for p in at {
            match self.paths.root_of(*p) {
                Root::Param(i) => {
                    let i = *i;
                    self.sum.stores_borrowed.insert(i);
                    // A loan that reaches a parameter's memory may be a result.
                    self.note_ties(o);
                    let _ = i;
                }
                Root::Ext(..) => self.note_ties(o),
                _ => {}
            }
        }
    }

    fn note_ties(&mut self, o: &Bits) {
        let mut ts = Vec::new();
        for l in o.iter() {
            for p in &self.loans[l].paths {
                if let Root::Param(i) | Root::Ext(i, _) = self.paths.root_of(*p) {
                    ts.push(*i);
                }
            }
        }
        self.sum.ties.extend(ts);
    }

    /// The live loans after an instruction.
    /// The live loans after an instruction; also sets [`Fa::live_uniq`], the ones live through
    /// a value that may still write: a value whose own loan is shared (a shared reborrow) keeps
    /// the loans it came from live, but only as shared, since nothing can write through it.
    fn live_loans(&mut self, st: &State, ssa: &Bits, mem: &Bits) -> Bits {
        let mut o = Bits::default();
        let mut uniq = Bits::default();
        let add = |fa: &Fa, x: &Bits, o: &mut Bits, uniq: &mut Bits| {
            o.union(x);
            let mut par = Bits::default();
            for l in x.iter() {
                par.union(&fa.loans[l].parents);
            }
            if x.iter()
                .any(|l| !par.has(l) && matches!(fa.loans[l].kind, Kind::Unique | Kind::TwoPhase))
            {
                uniq.union(x);
            }
        };
        for v in ssa.iter() {
            add(self, &self.vals[v].origin, &mut o, &mut uniq);
        }
        for (k, v) in &st.mem {
            if mem.has(*k as usize) {
                add(self, v, &mut o, &mut uniq);
            }
        }
        self.live_uniq = uniq;
        o
    }

    /// One instruction: its definition, its actions and its effect on memory. With `live`
    /// (the live values and memory locations after it), the checks run too. Returns the memory
    /// locations it reads and the ones it overwrites, for liveness.
    #[allow(clippy::too_many_lines)]
    fn inst(
        &mut self,
        bi: usize,
        k: usize,
        st: &mut State,
        live: Option<(&Bits, &Bits)>,
    ) -> (Vec<u32>, Vec<u32>) {
        let f = self.f;
        let i = &f.blocks[bi].insts[k];
        let line = i.line;
        if live.is_some() {
            self.at = Some(crate::ir::print::inst(i));
        }
        self.cur_def = i.dest.as_deref().and_then(|d| self.own.get(d)).copied();
        let call: Option<&CallSite> = self.mf.and_then(|m| m.call(bi, k));
        let mut reads: Vec<u32> = Vec::new();
        let mut kills: Vec<u32> = Vec::new();
        let is_call = matches!(
            i.op,
            Op::Call(..) | Op::CallExtern(..) | Op::CallIndirect(..)
        ) && bc::marker(&i.op).is_none();
        // ---- The definition.
        if let Some(d) = &i.dest {
            let dty = self.ty.get(d.as_str()).cloned();
            match bc::def(&i.op) {
                Def::Root => {
                    let r = match &i.op {
                        Op::GlobalAddr(g) => {
                            if self.m.globals.iter().any(|x| &x.name == g && x.is_rodata()) {
                                Root::Rodata(g.clone())
                            } else {
                                Root::Global(g.clone())
                            }
                        }
                        Op::StackAlloc(_) => Root::Slot(d.clone()),
                        _ => Root::Heap(d.clone()),
                    };
                    let p = self.paths.root(r);
                    self.grow_val(d, &BTreeSet::from([p]), &Bits::default());
                }
                Def::Derived { base } => {
                    let bi_ = self.info(base);
                    let pr = match &i.op {
                        Op::FieldAddr(_, k) => Proj::F(*k),
                        _ => Proj::E,
                    };
                    let ps: BTreeSet<u32> = bi_
                        .paths
                        .iter()
                        .map(|p| self.paths.ext(*p, &[pr]))
                        .collect();
                    self.grow_val(d, &ps, &bi_.origin);
                }
                Def::Loan { base, .. } => {
                    let bi_ = self.info(base);
                    self.grow_val(d, &bi_.paths, &bi_.origin);
                }
                Def::Loaded { ptr } if is_ptr(dty.as_ref()) => {
                    let pi = self.info(ptr);
                    reads.extend(
                        st.mem
                            .keys()
                            .filter(|k| pi.paths.iter().any(|p| self.paths.overlap(*p, **k))),
                    );
                    if self.owning_load(ptr, dty.as_ref()) {
                        let ps: BTreeSet<u32> = pi
                            .paths
                            .iter()
                            .map(|p| self.paths.ext(*p, &[Proj::D]))
                            .collect();
                        self.grow_val(d, &ps, &pi.origin);
                    } else {
                        // A borrowed field: the loans stored there (§5.2), and for memory this
                        // frame does not own, what the caller may have stored.
                        let mut o = self.stored_at(st, &pi.paths);
                        for p in pi.paths.clone() {
                            if !self.paths.local(p) {
                                let l = self.fallback(p, line);
                                if self.loans[l].src == Src::Field
                                    && matches!(self.loans[l].kind, Kind::Shared)
                                    && self.field_kind(ptr) == Kind::Unique
                                {
                                    self.loans[l].kind = Kind::Unique;
                                }
                                o.set(l);
                            }
                        }
                        let ps = self.top_paths(&o);
                        if let Some(&l) = self.own.get(d.as_str()) {
                            self.loans[l].src = Src::Copied;
                        }
                        self.grow_val(d, &ps, &o);
                    }
                }
                Def::Loaded { .. } | Def::Plain | Def::Raw | Def::Result { .. } => {}
            }
        }
        // ---- Calls.
        if is_call {
            let (cname, args): (Option<&str>, &[String]) = match &i.op {
                Op::Call(c, a) => (Some(c.as_str()), a.as_slice()),
                Op::CallExtern(_, a) => (None, a.as_slice()),
                Op::CallIndirect(_, a) => (None, a.as_slice()),
                _ => unreachable!(),
            };
            let effects = self.effects_at(bi, k);
            let (sum, all) = self.callee(&i.op);
            // Per argument: its access, its deep paths with the access through each stored
            // loan, and the loans the access uses (§5.3, "A deep access uses what is stored
            // under it"; F4: they count as its origin).
            struct Arg {
                acc: Option<Acc>,
                out: bool,
                owned: bool,
                paths: BTreeSet<u32>,
                origin: Bits,
                stored: Bits,
                entries: Vec<(BTreeSet<u32>, Acc)>,
            }
            let mut av: Vec<Arg> = Vec::new();
            for (j, a) in args.iter().enumerate() {
                let e = effects.get(j);
                let (acc, out) = match e {
                    Some(Effect::DeepRead { .. }) => (Some(Acc::Read), false),
                    Some(Effect::DeepWrite { .. }) => (Some(Acc::Write), false),
                    Some(Effect::OutSlot { .. }) => (Some(Acc::Write), true),
                    _ => (None, false),
                };
                let owned = matches!(
                    call.and_then(|c| c.args.get(j)),
                    Some(ArgKind::Owned | ArgKind::Copy)
                );
                let ai = self.info(a);
                let (stored, deep, keys) = if acc.is_some() && !out {
                    self.stored_under(st, &ai.paths)
                } else {
                    (Bits::default(), ai.paths.clone(), Vec::new())
                };
                reads.extend(keys);
                let mut entries = vec![(ai.paths.clone(), acc.unwrap_or(Acc::Read))];
                for l in stored.iter() {
                    let la = if acc == Some(Acc::Write) && self.loans[l].kind != Kind::Shared {
                        Acc::Write
                    } else {
                        Acc::Read
                    };
                    entries.push((self.loans[l].paths.clone(), la));
                }
                let _ = deep;
                av.push(Arg {
                    acc,
                    out,
                    owned,
                    paths: ai.paths,
                    origin: ai.origin,
                    stored,
                    entries,
                });
            }
            let live_loans = live.map(|(s, m)| (s.clone(), m.clone()));
            // The checks of the arguments and of the summary, against the loans live after.
            if let Some((ls, lm)) = &live_loans {
                // The loans the call writes through are active from it on (§6.4).
                let mut st_after = st.clone();
                for a in &av {
                    if a.acc == Some(Acc::Write) {
                        Self::activate(&mut st_after, &a.origin);
                        Self::activate(&mut st_after, &a.stored);
                    }
                }
                let live_l = self.live_loans(&st_after, ls, lm);
                let what = format!(
                    "the call `{}`",
                    call.map(|c| c.callee.clone())
                        .or(cname.map(str::to_string))
                        .unwrap_or_else(|| "through a function pointer".into())
                );
                // The call's own result loans are made by it, after its arguments act.
                let mut made = Bits::default();
                if let Some(l) = i.dest.as_deref().and_then(|d| self.own.get(d)) {
                    made.set(*l);
                }
                if let Some(l) = self.call_loan.get(&(bi, k)) {
                    made.set(*l);
                }
                for a in &av {
                    let Some(acc) = a.acc else { continue };
                    let mut origin = a.origin.clone();
                    origin.union(&a.stored);
                    origin.union(&made);
                    for (ps, ea) in &a.entries {
                        self.conflict(
                            if acc == Acc::Write { *ea } else { Acc::Read },
                            ps,
                            &origin,
                            &live_l,
                            &st_after,
                            line,
                            &what,
                            "borrow_conflict",
                        );
                    }
                    if a.owned {
                        let mut moved = a.stored.clone();
                        moved.union(&a.origin);
                        self.move_rule(&moved, &live_l, line, &what);
                    }
                }
                // Arguments of one call act at the same time (§5.5).
                'pairs: for x in 0..av.len() {
                    for y in x + 1..av.len() {
                        if av[x].acc.is_none() || av[y].acc.is_none() {
                            continue;
                        }
                        for (p1, a1) in &av[x].entries {
                            for (p2, a2) in &av[y].entries {
                                if (*a1 == Acc::Write || *a2 == Acc::Write)
                                    && self.paths.any_overlap(p1, p2)
                                {
                                    let msg = format!(
                                        "{what}: arguments {} and {} overlap, and one of them may change it",
                                        x + 1,
                                        y + 1
                                    );
                                    self.report(None, "borrow_conflict_args", line, msg);
                                    break 'pairs;
                                }
                            }
                        }
                    }
                    // The loans stored under one argument (§5.5).
                    if av[x].acc.is_some() && !av[x].out && !av[x].stored.is_empty() {
                        let keys: Vec<(Bits, Option<bool>)> = st
                            .mem
                            .iter()
                            .filter(|(k, _)| av[x].paths.iter().any(|p| self.paths.covers(*p, **k)))
                            .map(|(k, v)| (v.clone(), self.umode.get(k).copied()))
                            .collect();
                        'one: for a in 0..keys.len() {
                            for b in a + 1..keys.len() {
                                if let Some((l, _)) = self
                                    .values_conflict(&keys[a].0, keys[a].1, &keys[b].0, keys[b].1)
                                {
                                    let msg = format!(
                                        "{what}: argument {} holds {} twice or beside a loan it conflicts with",
                                        x + 1,
                                        self.describe(l)
                                    );
                                    self.report(Some(l), "borrow_conflict", line, msg);
                                    break 'one;
                                }
                            }
                        }
                    }
                }
                // A borrow of a global lent to a callee that may change it by name (or read it,
                // under a unique loan): `main`'s rule B (§8.3.2), seen on the IR.
                // `clear` and `truncate` of a whole global, whose destructors change that
                // global, hold nothing across them: a property of the generator (§7.2, rule 2,
                // pinned by #121's must-run tests), not of this rule.
                let generated = cname.is_some_and(|c| {
                    self.sums.by_fn.contains_key(c)
                        && !c.starts_with("@drop.")
                        && (c.starts_with("@Vec<")
                            || c.starts_with("@FixedVec<")
                            || c.starts_with("@Map<")
                            || c.starts_with("@FixedMap<")
                            || c.starts_with("@FixedString<")
                            || c.starts_with("@Ring<"))
                });
                'lend: for (j, a) in av.iter().enumerate() {
                    let Some(acc) = a.acc else { continue };
                    // A unique argument the callee never writes through stays reserved
                    // (ADR-0023 decision 5): a read of the global by name is no conflict.
                    let acc = if acc == Acc::Write
                        && !all
                        && cname.is_some()
                        && !sum.writes_through.contains(&j)
                    {
                        Acc::Read
                    } else {
                        acc
                    };
                    for (n, (ps, ea)) in a.entries.iter().enumerate() {
                        if generated
                            && n == 0
                            && ps.iter().all(|p| {
                                matches!(self.paths.root_of(*p), Root::Global(_))
                                    && self.paths.proj(*p).is_empty()
                            })
                        {
                            continue;
                        }
                        let ea = if acc == Acc::Write { *ea } else { Acc::Read };
                        for p in ps {
                            if let Root::Global(g) = self.paths.root_of(*p)
                                && (sum.writes.contains(g)
                                    || (ea == Acc::Write && sum.reads.contains(g)))
                            {
                                let msg = format!(
                                    "{what} is lent a borrow of the global `{g}`, which it may change by name while the borrow is in use"
                                );
                                let rule = if matches!(i.op, Op::CallExtern(..)) {
                                    "reentry_conflict"
                                } else {
                                    "borrow_conflict"
                                };
                                self.report(None, rule, line, msg);
                                break 'lend;
                            }
                        }
                    }
                }
                // The callee's effects on globals by name (§7.1, §8.3.3).
                for (acc, gs) in [(Acc::Write, &sum.writes), (Acc::Read, &sum.reads)] {
                    for g in gs {
                        let p = self.paths.root(Root::Global(g.clone()));
                        let rule = if matches!(i.op, Op::CallExtern(..)) {
                            "reentry_conflict"
                        } else {
                            "borrow_conflict"
                        };
                        let w = format!("{what} (which may use the global `{g}` by name)");
                        self.conflict(
                            acc,
                            &BTreeSet::from([p]),
                            &Bits::default(),
                            &live_l,
                            &st_after,
                            line,
                            &w,
                            rule,
                        );
                    }
                }
                // Escapes through the arguments: a loan passed to a task's start or a
                // thread is kept where this frame cannot see it (§5.7).
                if let Some(c) = cname
                    && c.ends_with(".start")
                {
                    for a in &av {
                        let mut o = a.origin.clone();
                        o.union(&a.stored);
                        if a.owned && !self.escaping(&a.stored).is_empty() {
                            let msg =
                                format!("{what} keeps {}", self.describe(self.escaping(&o)[0]));
                            self.report(None, "borrow_escapes", line, msg);
                        }
                    }
                }
            }
            // Summary mode: the globals, `stores_borrowed` forwarding.
            if !self.checking {
                self.sum.absorb(&sum);
                for (j, a) in av.iter().enumerate() {
                    if let Some(acc) = a.acc {
                        for (ps, ea) in &a.entries {
                            self.summary_access(
                                if acc == Acc::Write { *ea } else { Acc::Read },
                                ps,
                            );
                        }
                    }
                    if a.acc == Some(Acc::Write)
                        && !a.out
                        && (all || sum.stores_borrowed.contains(&j) || cname.is_none())
                    {
                        for p in &a.paths {
                            if let Root::Param(pi) = self.paths.root_of(*p) {
                                let pi = *pi;
                                self.sum.stores_borrowed.insert(pi);
                            }
                        }
                    }
                }
            }
            // Activation.
            for a in &av {
                if a.acc == Some(Acc::Write) {
                    Self::activate(st, &a.origin);
                    Self::activate(st, &a.stored);
                }
            }
            // The result and the result slots (§5.6).
            let dest_ptr = i.dest.as_deref().is_some_and(|d| is_ptr(self.ty.get(d)));
            let has_out = av.iter().any(|a| a.out);
            let no_table = call.is_none() && !matches!(i.op, Op::CallExtern(..));
            if dest_ptr || has_out || (no_table && !sum.ties.is_empty()) {
                let (ps, o, _) = self.tie_origin(bi, k, args, &sum, all, st);
                if dest_ptr {
                    let d = i.dest.clone().unwrap();
                    self.grow_val(&d, &ps, &o);
                }
                for (j, a) in av.iter().enumerate() {
                    let is_out = a.out;
                    let weak_any = no_table && a.acc == Some(Acc::Write);
                    if !(is_out || weak_any) {
                        continue;
                    }
                    let pt = match self.ty.get(args[j].as_str()) {
                        Some(Ty::Ptr { pointee, .. }) => (**pointee).clone(),
                        _ => continue,
                    };
                    let lv = leaves(&pt);
                    if lv.is_empty() {
                        continue;
                    }
                    let mut at = BTreeSet::new();
                    for p in &a.paths {
                        for l in &lv {
                            at.insert(self.paths.ext(*p, l));
                        }
                    }
                    if is_out {
                        if let Some((_, _)) = &live_loans {
                            let w = format!("the result slot of line {line}");
                            self.escape(&at, &o, line, &w);
                        }
                        if !self.checking {
                            self.note_stores_borrowed(&at, &o);
                        }
                        if at.len() == 1 && self.paths.exact_local(*at.iter().next().unwrap()) {
                            let t = *at.iter().next().unwrap();
                            kills.push(t);
                        }
                        // A strong update only when there is one exact local destination.
                        if at.len() == 1 {
                            self.store_origin(st, &at, &o);
                        } else {
                            for t in &at {
                                st.mem.entry(*t).or_default().union(&o);
                            }
                        }
                    } else {
                        for t in &at {
                            st.mem.entry(*t).or_default().union(&o);
                        }
                    }
                }
            }
            // The weak update after a callee that may store loans into borrowed fields under a
            // unique argument (§5.3, ADR-0018).
            for (j, a) in av.iter().enumerate() {
                if a.acc != Some(Acc::Write) || a.out {
                    continue;
                }
                if !(all || sum.stores_borrowed.contains(&j) || cname.is_none()) {
                    continue;
                }
                let (_, deep, _) = self.stored_under(st, &a.paths);
                let keys: Vec<u32> = st
                    .mem
                    .keys()
                    .copied()
                    .filter(|k| deep.iter().any(|p| self.paths.covers(*p, *k)))
                    .collect();
                let mut u = Bits::default();
                for kk in &keys {
                    u.union(&st.mem[kk]);
                }
                for kk in keys {
                    st.mem.get_mut(&kk).unwrap().union(&u);
                }
            }
            return (reads, kills);
        }
        // ---- Every other instruction: its actions.
        let effects = self.effects_at(bi, k);
        let live_l = live.map(|(s, m)| self.live_loans_after(st, s, m, &effects));
        let mut writes_through = Bits::default();
        for e in &effects {
            match e {
                Effect::Write { ptr } | Effect::WriteAll { ptr } => {
                    writes_through.union(&self.info(ptr).origin);
                }
                Effect::Store { into, .. } | Effect::CopyOrigins { into, .. } => {
                    writes_through.union(&self.info(into).origin);
                }
                Effect::Move { place } => {
                    writes_through.union(&self.info(place).origin);
                }
                Effect::Borrow {
                    kind: Marker::Unique,
                    ptr,
                } => {
                    writes_through.union(&self.info(ptr).origin);
                }
                _ => {}
            }
        }
        for e in &effects {
            match e {
                Effect::Read { ptr } | Effect::Atomic { ptr } => {
                    let pi = self.info(ptr);
                    if let Some(ll) = &live_l {
                        let w = format!("the read of line {line}");
                        self.conflict(
                            Acc::Read,
                            &pi.paths,
                            &pi.origin,
                            ll,
                            st,
                            line,
                            &w,
                            "borrow_conflict",
                        );
                    }
                    if !self.checking {
                        self.summary_access(Acc::Read, &pi.paths);
                    }
                    if matches!(e, Effect::Read { .. })
                        && !matches!(i.op, Op::Load(_) | Op::VolatileLoad(_))
                    {
                        reads.extend(
                            st.mem
                                .keys()
                                .filter(|k| pi.paths.iter().any(|p| self.paths.overlap(*p, **k))),
                        );
                    }
                }
                Effect::Write { ptr } | Effect::WriteAll { ptr } => {
                    let pi = self.info(ptr);
                    if let Some(ll) = &live_l {
                        let w = format!("the write of line {line}");
                        self.conflict(
                            Acc::Write,
                            &pi.paths,
                            &pi.origin,
                            ll,
                            st,
                            line,
                            &w,
                            "borrow_conflict",
                        );
                    }
                    if !self.checking {
                        self.summary_access(Acc::Write, &pi.paths);
                    }
                    if let Op::HeapTryAllocN(..) = &i.op {
                        let key = (bi, k);
                        let l = match self.call_loan.get(&key) {
                            Some(l) => *l,
                            None => {
                                let l =
                                    self.new_loan(Kind::Infer, Src::Alloc, line, "a heap buffer");
                                let p = self.paths.root(Root::Heap(format!("alloc.{bi}.{k}")));
                                self.loans[l].paths.insert(p);
                                self.call_loan.insert(key, l);
                                l
                            }
                        };
                        let mut o = Bits::default();
                        o.set(l);
                        self.store_origin(st, &pi.paths, &o);
                    }
                }
                Effect::Store { value, into } => {
                    let vi = self.info(value);
                    let ti = self.info(into);
                    if !is_ptr(self.ty.get(*value)) && vi.origin.is_empty() {
                        continue;
                    }
                    // Storing an owning pointer moves ownership; loads from it give `P^`.
                    let vty = self.ty.get(*value).cloned();
                    if self.owning_load(into, vty.as_ref()) {
                        continue;
                    }
                    let mode = self.loc_mode(into);
                    if let Some(md) = mode {
                        for t in &ti.paths {
                            self.umode.insert(*t, md);
                        }
                    }
                    if let Some(ll) = &live_l {
                        let w = format!("the store of line {line}");
                        self.escape(&ti.paths, &vi.origin, line, &w);
                        self.move_rule(&vi.origin, ll, line, &w);
                        self.one_value(st, &ti.paths, &vi.origin, mode, line, &w);
                    }
                    if !self.checking {
                        self.note_stores_borrowed(&ti.paths, &vi.origin);
                    }
                    if ti.paths.len() == 1
                        && self.paths.exact_local(*ti.paths.iter().next().unwrap())
                    {
                        kills.push(*ti.paths.iter().next().unwrap());
                    }
                    self.store_origin(st, &ti.paths, &vi.origin);
                }
                Effect::CopyOrigins { from, into } => {
                    let fi = self.info(from);
                    let ti = self.info(into);
                    let pt = match self.ty.get(*from) {
                        Some(Ty::Ptr { pointee, .. }) => (**pointee).clone(),
                        _ => Ty::Unit,
                    };
                    // The stored origins under the source, by their path below it.
                    let mut rel: BTreeMap<Vec<Proj>, Bits> = BTreeMap::new();
                    for (kk, v) in &st.mem {
                        for f_ in &fi.paths {
                            if self.paths.covers(*f_, *kk) {
                                let suf =
                                    self.paths.proj(*kk)[self.paths.proj(*f_).len()..].to_vec();
                                rel.entry(suf).or_default().union(v);
                                reads.push(*kk);
                            } else if self.paths.covers(*kk, *f_) {
                                rel.entry(Vec::new()).or_default().union(v);
                                reads.push(*kk);
                            }
                        }
                    }
                    for lf in leaves(&pt) {
                        for f_ in fi.paths.clone() {
                            if !self.paths.local(f_) {
                                let p = self.paths.ext(f_, &lf);
                                let l = self.fallback(p, line);
                                let e = rel.entry(lf.clone()).or_default();
                                e.set(l);
                                if let Some(pl) = self.loans[l].parents.iter().next() {
                                    e.set(pl);
                                }
                            }
                        }
                    }
                    let mut all_o = Bits::default();
                    for v in rel.values() {
                        all_o.union(v);
                    }
                    if let Some(ll) = &live_l {
                        let w = format!("the copy of line {line}");
                        self.escape(&ti.paths, &all_o, line, &w);
                        self.move_rule(&all_o, ll, line, &w);
                    }
                    if !self.checking {
                        self.note_stores_borrowed(&ti.paths, &all_o);
                    }
                    let exact = ti.paths.len() == 1
                        && self.paths.exact_local(*ti.paths.iter().next().unwrap());
                    if exact {
                        let t = *ti.paths.iter().next().unwrap();
                        kills.push(t);
                        st.mem.retain(|kk, _| !self.paths.covers(t, *kk));
                    }
                    let mut modes: HashMap<Vec<Proj>, bool> = HashMap::new();
                    for (lf, md) in leaf_modes(&pt) {
                        modes.insert(lf, md);
                    }
                    for (suf, v) in rel {
                        if v.is_empty() {
                            continue;
                        }
                        for d in &ti.paths {
                            let p = self.paths.ext(*d, &suf);
                            if let Some(md) = modes.get(&suf) {
                                self.umode.insert(p, *md);
                            }
                            st.mem.entry(p).or_default().union(&v);
                        }
                    }
                }
                Effect::Borrow { kind, ptr } => {
                    let pi = self.info(ptr);
                    if let Some(ll) = &live_l {
                        let d = i.dest.clone().unwrap_or_default();
                        let o = self.info(&d).origin;
                        let acc = if *kind == Marker::Unique {
                            Acc::Write
                        } else {
                            Acc::Read
                        };
                        let w = format!("forming the loan of line {line}");
                        self.conflict(acc, &pi.paths, &o, ll, st, line, &w, "borrow_conflict");
                    }
                }
                Effect::Move { place } => {
                    let pi = self.info(place);
                    let (stored, _, keys) = self.stored_under(st, &pi.paths);
                    reads.extend(keys);
                    if let Some(ll) = &live_l {
                        let w = format!("the move of line {line}");
                        self.conflict(
                            Acc::Write,
                            &pi.paths,
                            &pi.origin,
                            ll,
                            st,
                            line,
                            &w,
                            "borrow_outlives_drop",
                        );
                        self.move_rule(&stored, ll, line, &w);
                    }
                }
                Effect::StorageDead { slot } => {
                    let pi = self.info(slot);
                    if let Some(ll) = &live_l {
                        let w = format!(
                            "the end of the scope of `{}` (line {line})",
                            self.site_text(bi, k)
                        );
                        self.conflict(
                            Acc::Write,
                            &pi.paths,
                            &Bits::default(),
                            ll,
                            st,
                            line,
                            &w,
                            "borrow_outlives_drop",
                        );
                    }
                    for p in &pi.paths {
                        kills.push(*p);
                    }
                    let ps = pi.paths.clone();
                    st.mem
                        .retain(|kk, _| !ps.iter().any(|p| self.paths.covers(*p, *kk)));
                }
                Effect::Suspend => {
                    if let Some(ll) = &live_l {
                        for l in ll.iter() {
                            let bad = self.loans[l].paths.iter().any(|p| {
                                matches!(self.paths.root_of(*p), Root::Slot(_) | Root::Global(_))
                            });
                            if bad {
                                let msg = format!(
                                    "{} is still in use across `await` (line {line})",
                                    self.describe(l)
                                );
                                self.report(Some(l), "a2_borrow_across_await", line, msg);
                            }
                        }
                    }
                }
                Effect::Use { .. }
                | Effect::CriticalExit
                | Effect::Return { .. }
                | Effect::DeepRead { .. }
                | Effect::DeepWrite { .. }
                | Effect::OutSlot { .. }
                | Effect::Summary { .. }
                | Effect::IndirectSummary { .. } => {}
            }
        }
        Self::activate(st, &writes_through);
        (reads, kills)
    }

    fn live_loans_after(&mut self, st: &State, ssa: &Bits, mem: &Bits, _e: &[Effect]) -> Bits {
        self.live_loans(st, ssa, mem)
    }

    fn site_text(&self, bi: usize, k: usize) -> String {
        let i = &self.f.blocks[bi].insts[k];
        bc::marker(&i.op)
            .and_then(|(_, s, _)| self.mf.and_then(|m| m.sites.get(s)))
            .map_or_else(String::new, |s| s.text.clone())
    }

    fn term(&mut self, bi: usize, st: &State, live: Option<(&Bits, &Bits)>) {
        let f = self.f;
        let b = &f.blocks[bi];
        // Block arguments flow into the target's parameters.
        for (l, args) in targets(&b.term) {
            let Some(ti) = f.blocks.iter().position(|x| x.label == l) else {
                continue;
            };
            for ((pn, _), a) in f.blocks[ti].params.iter().zip(args) {
                let ai = self.info(a);
                let pn = pn.clone();
                self.grow_val(&pn, &ai.paths, &ai.origin);
            }
        }
        if let Term::Ret(Some(v)) = &b.term {
            let vi = self.info(v);
            if !self.checking {
                self.note_ties(&vi.origin);
            }
            if let Some((ls, lm)) = live {
                let es = self.escaping(&vi.origin);
                if !es.is_empty() && self.mf.is_some() {
                    let w = format!("the return of line {}", b.term_line);
                    self.return_rule(&es, b.term_line, &w);
                }
                let ll = self.live_loans(st, ls, lm);
                self.move_rule(&vi.origin, &ll, b.term_line, "the return");
            }
        }
    }

    // -----------------------------------------------------------------------------------------
    // The dataflow

    fn forward(&mut self) -> Vec<Option<State>> {
        let n = self.f.blocks.len();
        let mut inn: Vec<Option<State>> = vec![None; n];
        if n == 0 {
            return inn;
        }
        inn[0] = Some(State::default());
        // Every set only grows and all are finite, so this converges; the bound only guards
        // against a bug, and hitting it fails closed.
        self.converged = false;
        for _round in 0..1000 {
            self.changed = false;
            let mut any = false;
            for bi in 0..n {
                let Some(mut st) = inn[bi].clone() else {
                    continue;
                };
                for k in 0..self.f.blocks[bi].insts.len() {
                    self.inst(bi, k, &mut st, None);
                }
                self.term(bi, &st, None);
                for s in self.succ[bi].clone() {
                    match &mut inn[s] {
                        Some(x) => any |= x.join(&st),
                        slot @ None => {
                            *slot = Some(st.clone());
                            any = true;
                        }
                    }
                }
            }
            if !any && !self.changed {
                self.converged = true;
                break;
            }
        }
        inn
    }

    fn ancestors(&mut self) {
        let n = self.loans.len();
        let mut anc: Vec<Bits> = self.loans.iter().map(|l| l.parents.clone()).collect();
        loop {
            let mut ch = false;
            for i in 0..n {
                let ps: Vec<usize> = anc[i].iter().collect();
                for p in ps {
                    if p < n && p != i {
                        let a = anc[p].clone();
                        ch |= anc[i].union(&a);
                    }
                }
            }
            if !ch {
                break;
            }
        }
        for (i, a) in anc.iter_mut().enumerate() {
            a.unset(i);
        }
        self.anc = anc;
    }

    /// §5.2: an unmarked loan is unique when a write, a unique argument or a free goes
    /// through it or a pointer derived from it, except through a two-phase loan, whose parents
    /// stay shared while it is reserved (§6.4).
    fn infer_kinds(&mut self) {
        let f = self.f;
        let mut uniq = Bits::default();
        for (bi, b) in f.blocks.iter().enumerate() {
            for k in 0..b.insts.len() {
                for e in self.effects_at(bi, k) {
                    let p = match e {
                        Effect::Write { ptr } | Effect::WriteAll { ptr } => ptr,
                        Effect::CopyOrigins { into, .. } => into,
                        Effect::DeepWrite { arg } => arg,
                        Effect::OutSlot { dest } => dest,
                        Effect::Move { place } => place,
                        _ => continue,
                    };
                    let o = self.info(p).origin;
                    let mut tp = Bits::default();
                    for l in o.iter() {
                        if self.loans[l].kind == Kind::TwoPhase {
                            tp.union(&self.anc[l]);
                        }
                    }
                    let mut u = o.clone();
                    u.minus(&tp);
                    uniq.union(&u);
                }
            }
        }
        for l in uniq.iter() {
            if self.loans[l].kind == Kind::Infer {
                self.loans[l].kind = Kind::Unique;
            }
        }
        for l in &mut self.loans {
            if l.kind == Kind::Infer {
                l.kind = Kind::Shared;
            }
        }
    }

    fn summarize(mut self) -> Summary {
        self.checking = false;
        let inn = self.forward();
        self.ancestors();
        self.infer_kinds();
        // One more pass collects the summary with the final origins and kinds.
        self.sum = Summary::default();
        for (bi, st) in inn.iter().enumerate() {
            let Some(mut st) = st.clone() else { continue };
            for k in 0..self.f.blocks[bi].insts.len() {
                self.inst(bi, k, &mut st, None);
            }
            self.term(bi, &st, None);
        }
        // Ties are parameter indices whose type can carry a loan.
        let np = self.f.params.len();
        self.sum.ties.retain(|i| *i < np);
        self.sum.stores_borrowed.retain(|i| *i < np);
        self.sum
    }

    fn check(mut self) -> Vec<Err> {
        let inn = self.forward();
        if !self.converged {
            return vec![Err {
                rule: "internal_no_fixpoint",
                line: self.f.line,
                msg: "the borrow check's dataflow did not reach its fixpoint".into(),
            }];
        }
        self.ancestors();
        self.infer_kinds();
        self.checking = true;
        let f = self.f;
        let n = f.blocks.len();
        // Per instruction: memory locations read and overwritten (for liveness).
        let mut rk: Vec<Vec<(Vec<u32>, Vec<u32>)>> = vec![Vec::new(); n];
        self.checking = false;
        for bi in 0..n {
            let Some(mut st) = inn[bi].clone() else {
                continue;
            };
            for k in 0..f.blocks[bi].insts.len() {
                let r = self.inst(bi, k, &mut st, None);
                rk[bi].push(r);
            }
        }
        self.checking = true;
        // Backward liveness of values and of memory locations.
        let mut use_v: Vec<Vec<Vec<usize>>> = Vec::with_capacity(n);
        for b in &f.blocks {
            let mut per = Vec::new();
            for i in &b.insts {
                let mut u: Vec<usize> = operands(&i.op)
                    .into_iter()
                    .filter_map(|o| self.vid.get(o).copied())
                    .collect();
                if let Some((_, _, Some(o))) = bc::marker(&i.op)
                    && let Some(&x) = self.vid.get(o)
                {
                    u.push(x);
                }
                per.push(u);
            }
            per.push(
                term_operands(&b.term)
                    .into_iter()
                    .filter_map(|o| self.vid.get(o).copied())
                    .collect(),
            );
            use_v.push(per);
        }
        let def_v = |fa: &Fa, bi: usize, k: usize| -> Option<usize> {
            f.blocks[bi].insts[k]
                .dest
                .as_deref()
                .and_then(|d| fa.vid.get(d).copied())
        };
        let mut lin: Vec<(Bits, Bits)> = vec![(Bits::default(), Bits::default()); n];
        let mut lout: Vec<(Bits, Bits)> = vec![(Bits::default(), Bits::default()); n];
        loop {
            let mut ch = false;
            for bi in (0..n).rev() {
                let mut out = (Bits::default(), Bits::default());
                for s in &self.succ[bi] {
                    out.0.union(&lin[*s].0);
                    out.1.union(&lin[*s].1);
                }
                // Block parameters are defined at entry: not live into the predecessor.
                lout[bi] = out.clone();
                let (mut sv, mut sm) = out;
                for x in &use_v[bi][f.blocks[bi].insts.len()] {
                    sv.set(*x);
                }
                for k in (0..f.blocks[bi].insts.len()).rev() {
                    if let Some(d) = def_v(&self, bi, k) {
                        sv.unset(d);
                    }
                    for x in &use_v[bi][k] {
                        sv.set(*x);
                    }
                    if let Some((r, kl)) = rk[bi].get(k) {
                        for kk in kl {
                            sm.unset(*kk as usize);
                        }
                        for kk in r {
                            sm.set(*kk as usize);
                        }
                    }
                }
                for (pn, _) in &f.blocks[bi].params {
                    if let Some(x) = self.vid.get(pn) {
                        sv.unset(*x);
                    }
                }
                if lin[bi].0 != sv || lin[bi].1 != sm {
                    lin[bi] = (sv, sm);
                    ch = true;
                }
            }
            if !ch {
                break;
            }
        }
        // The checks, with the live values and locations after each instruction.
        for bi in 0..n {
            let Some(mut st) = inn[bi].clone() else {
                continue;
            };
            let ni = f.blocks[bi].insts.len();
            let mut after: Vec<(Bits, Bits)> = vec![(Bits::default(), Bits::default()); ni + 1];
            let (mut sv, mut sm) = lout[bi].clone();
            after[ni] = (sv.clone(), sm.clone());
            for x in &use_v[bi][ni] {
                sv.set(*x);
            }
            for k in (0..ni).rev() {
                after[k] = (sv.clone(), sm.clone());
                if let Some(d) = def_v(&self, bi, k) {
                    sv.unset(d);
                }
                for x in &use_v[bi][k] {
                    sv.set(*x);
                }
                if let Some((r, kl)) = rk[bi].get(k) {
                    for kk in kl {
                        sm.unset(*kk as usize);
                    }
                    for kk in r {
                        sm.set(*kk as usize);
                    }
                }
            }
            for (k, (a, b)) in after.iter().take(ni).enumerate() {
                self.inst(bi, k, &mut st, Some((a, b)));
            }
            let (a, b) = after[ni].clone();
            self.term(bi, &st, Some((&a, &b)));
        }
        self.errs
    }
}

// ---------------------------------------------------------------------------------------------
// Whole program

/// The summaries of every function of `mk`, to a fixpoint (§5.6).
fn summaries<'m>(mk: &'m Marked) -> Sums<'m> {
    let m = &mk.module;
    let marked: HashMap<&str, &MarkedFunc> =
        mk.funcs.iter().map(|f| (f.func.name.as_str(), f)).collect();
    let mut sums = Sums {
        m,
        by_fn: m
            .fns
            .iter()
            .map(|f| (f.name.clone(), Summary::default()))
            .collect(),
        foreign: Summary::default(),
        complete: false,
    };
    for _ in 0..256 {
        let mut next: HashMap<String, Summary> = HashMap::new();
        for f in &m.fns {
            let mf = marked.get(f.name.as_str()).copied();
            let func = mf.map_or(f, |x| &x.func);
            let s = Fa::new(m, func, mf, &sums, false).summarize();
            let mut s2 = sums.by_fn[&f.name].clone();
            s2.absorb(&s);
            s2.stores_borrowed.extend(s.stores_borrowed);
            s2.ties.extend(s.ties);
            s2.writes_through.extend(s.writes_through);
            next.insert(f.name.clone(), s2);
        }
        let foreign = Sums::foreign_of(m, &next);
        let done = next == sums.by_fn && foreign == sums.foreign;
        sums.by_fn = next;
        sums.foreign = foreign;
        if done {
            sums.complete = true;
            break;
        }
    }
    sums
}

/// The IR borrow check of RFC-0013 §5 on a compiled program's marked IR: every error, sorted
/// by line. Each is a `Diag` of kind `borrow` with a `rule` (§9). Empty when it accepts.
pub fn check(mk: &Marked) -> Vec<Diag> {
    let sums = summaries(mk);
    let mut out: Vec<Diag> = Vec::new();
    if !sums.complete {
        out.push(
            Diag::new(
                "borrow",
                0,
                "the borrow check's summaries did not reach their fixpoint",
            )
            .with("rule", "internal_no_fixpoint"),
        );
    }
    for mf in &mk.funcs {
        let errs = Fa::new(&mk.module, &mf.func, Some(mf), &sums, true).check();
        for e in errs {
            out.push(
                Diag::new("borrow", e.line, format!("{}: {}", mf.func.name, e.msg))
                    .with("rule", e.rule),
            );
        }
    }
    out.sort_by_key(|d| d.line);
    out
}

/// The summary of each function (for tests and `oir dump --markers`).
pub fn summaries_of(mk: &Marked) -> Vec<(String, Summary)> {
    let s = summaries(mk);
    let mut v: Vec<(String, Summary)> = s.by_fn.into_iter().collect();
    v.sort_by(|a, b| a.0.cmp(&b.0));
    v
}

#[cfg(test)]
mod tests {
    //! `call_indirect` has no source form on `main` yet (RFC-0011's function pointers are in
    //! review), so its summary (§5.4, `IndirectSummary`) is tested on IR with a marker put in by
    //! hand, as lowering would put it.
    use super::*;
    use crate::front::borrowck::{Role, Site, marker_inst};

    /// `@main` holds a shared loan on `@G` across a `call_indirect` of `@via`'s pointer type, and
    /// `@w`, whose address is taken, clears `@G` by name.
    fn program(taken: &str) -> Marked {
        let src = format!(
            "onuri.ir 0
global @G: u32 = 0
fn @w() -> unit {{
  ^entry:
    %g = global.addr @G
    %z = const u32 7
    store %g, %z
    ret
}}
fn @r() -> unit {{
  ^entry:
    ret
}}
fn @main() -> u32 {{
  ^entry:
    %f = func.addr {taken}
    %g = global.addr @G
    call_indirect %f()
    %v = load %g
    ret %v
}}
"
        );
        let module = crate::parse::parse(&src).unwrap_or_else(|d| panic!("{}", d.to_json()));
        let mut main = module.func("@main").unwrap().clone();
        // `%bk.0 = borrow.shared %g` after the global's address, used by the load.
        main.blocks[0]
            .insts
            .insert(2, marker_inst(Marker::Shared, 0, Some("%g".into()), 1));
        if let Op::Load(p) = &mut main.blocks[0].insts[4].op {
            *p = "%bk.0".into();
        }
        let mf = MarkedFunc {
            func: main,
            sites: vec![Site {
                marker: Marker::Shared,
                role: Role::Let,
                line: 1,
                text: "&G".into(),
                resume: None,
            }],
            calls: Vec::new(),
            locals: Vec::new(),
            params: Vec::new(),
        };
        Marked {
            module,
            funcs: vec![mf],
        }
    }

    #[test]
    fn indirect_summary_is_the_union_over_address_taken_targets() {
        // The pointer may hold `@w`, which writes `@G` by name: the live loan conflicts.
        let e = check(&program("@w"));
        assert!(
            e.iter().any(|d| d.msg.contains("@G")),
            "expected a conflict through call_indirect: {e:?}"
        );
        // Only `@r` is address-taken, and a plain fnptr also takes the foreign summary, which
        // is empty here (no export): accepted.
        let e = check(&program("@r"));
        assert!(e.is_empty(), "{e:?}");
    }

    #[test]
    fn plain_fnptr_takes_the_foreign_summary() {
        let mut mk = program("@r");
        // Make `@w` an export: foreign code may re-enter it during a call through a plain
        // fnptr that may hold a foreign address (§5.4, §8.3.3).
        let w = mk.module.fns.iter_mut().find(|f| f.name == "@w").unwrap();
        w.attrs.export = Some("w".into());
        let e = check(&mk);
        assert!(
            e.iter().any(|d| d.msg.contains("@G")),
            "expected the foreign summary through a plain fnptr: {e:?}"
        );
    }
}
