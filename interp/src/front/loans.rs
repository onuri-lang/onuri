//! RFC-0013 stages 2 and 3 (§12; migration step M1 of §10): the IR borrow check of §5, run in
//! shadow mode on the marked IR that [`super::borrowck`] captures.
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
//! **Stage 3** (§12, "Calls and context"; §14.5, ADR-0032), still in shadow mode:
//! - the functions lowering generates (collection methods, drop glue, the text library) pass
//!   the same conflict rule (§5.6); an error there carries a `generated` field;
//! - E8 (§8.3.1): a loan on a global shared with an interrupt handler is dead at the
//!   `critical.exit` that unmasks interrupts;
//! - length loans (§5.9 as §5.9.1 and ADR-0036 read it): a length loaded from a collection's
//!   header that still bounds an access (through a dominating `bounds.check`, a comparison
//!   with the index, or as the index itself) is not changed by anything but the function's
//!   own store of that length moved by a constant; and in a generated collection method
//!   nothing about the receiver is kept across a call that may change it by name
//!   (`length_loan_conflict`).
//!
//! What it does not do yet (RFC-0013 §14.5 item 7): `#[no_reentry]`
//! (§8.3.3), V1–V4 (§7.3, stage 4), the escape and return rules inside generated functions,
//! and §9's full four-part diagnostics.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::hash::{BuildHasherDefault, Hasher};
use std::rc::Rc;

use crate::Diag;
use crate::check::{checks_class, coerces, result_ty};
use crate::ir::{FnSig, Func, Module, Op, Term, Ty};

use super::borrowck::{self as bc, ArgKind, CallSite, Def, Effect, Marked, MarkedFunc, Marker};

// ---------------------------------------------------------------------------------------------
// Fast hashing

/// The Fx hash (as rustc uses): the per-function maps are keyed by small integers and value
/// names, and nothing iterates them, so a fast hash changes no result.
#[derive(Default, Clone, Copy)]
struct Fx(u64);

impl Hasher for Fx {
    fn write(&mut self, bytes: &[u8]) {
        let (words, r) = bytes.as_chunks::<8>();
        for w in words {
            self.add(u64::from_le_bytes(*w));
        }
        if !r.is_empty() {
            let mut b = [0u8; 8];
            b[..r.len()].copy_from_slice(r);
            self.add(u64::from_le_bytes(b) ^ ((r.len() as u64) << 56));
        }
    }
    fn write_u8(&mut self, i: u8) {
        self.add(u64::from(i));
    }
    fn write_u32(&mut self, i: u32) {
        self.add(u64::from(i));
    }
    fn write_u64(&mut self, i: u64) {
        self.add(i);
    }
    fn write_usize(&mut self, i: usize) {
        self.add(i as u64);
    }
    fn finish(&self) -> u64 {
        self.0
    }
}

impl Fx {
    #[inline]
    fn add(&mut self, w: u64) {
        self.0 = (self.0.rotate_left(5) ^ w).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
}

type FxMap<K, V> = HashMap<K, V, BuildHasherDefault<Fx>>;
type FxSet<K> = HashSet<K, BuildHasherDefault<Fx>>;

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
    /// `self ∪= o \ {skip}`, without building `o \ {skip}`.
    fn union_except(&mut self, o: &Bits, skip: usize) -> bool {
        if self.0.len() < o.0.len() {
            self.0.resize(o.0.len(), 0);
        }
        let mut ch = false;
        for (i, (a, b)) in self.0.iter_mut().zip(&o.0).enumerate() {
            let b = if i == skip / 64 {
                *b & !(1 << (skip % 64))
            } else {
                *b
            };
            let n = *a | b;
            if n != *a {
                *a = n;
                ch = true;
            }
        }
        ch
    }
    /// The members in ascending order.
    fn iter(&self) -> impl Iterator<Item = usize> + '_ {
        self.0.iter().enumerate().flat_map(|(i, w)| {
            let mut w = *w;
            std::iter::from_fn(move || {
                if w == 0 {
                    return None;
                }
                let b = w.trailing_zeros() as usize;
                w &= w - 1;
                Some(i * 64 + b)
            })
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
    rix: FxMap<Root, u32>,
    tab: Vec<(u32, Vec<Proj>)>,
    ix: FxMap<(u32, Vec<Proj>), u32>,
    /// `ext(p, [x])`, once computed.
    ext1: FxMap<(u32, Proj), u32>,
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
        if let [x] = add
            && let Some(&q) = self.ext1.get(&(p, *x))
        {
            return q;
        }
        let (r, mut proj) = self.tab[p as usize].clone();
        proj.extend_from_slice(add);
        let q = self.path(r, proj);
        if let [x] = add {
            self.ext1.insert((p, *x), q);
        }
        q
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
struct Loan<'a> {
    kind: Kind,
    src: Src,
    paths: BTreeSet<u32>,
    parents: Bits,
    line: usize,
    value: Cow<'a, str>,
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
    /// Globals it may access atomically by name (§8.3.4): an atomic access may write, so a
    /// caller checks it as one (`Acc::Atomic`), not as a read (ADR-0029).
    pub atomics: BTreeSet<String>,
    /// The pointer parameters it may access atomically through, directly or through a callee
    /// (`Ring` methods through `&Ring`): the caller's shared argument there is an atomic access.
    pub atomics_through: BTreeSet<usize>,
    /// Per pointer parameter it may write through: the fields of the parameter's pointee the
    /// writes lie under, each as a path of at most [`FIELD_DEPTH`] field indices (the empty
    /// path for a write not under one field: the whole pointee, an element of it, what a
    /// borrowed field of it points to, or a field past [`MAX_FIELD`]). Only §5.9 reads it: a
    /// length loan on one field of a collection is not ended by a callee that writes the
    /// others (`push` keeps the length across `grow`, which writes the buffer and the
    /// capacity; `Map.insert` keeps the entries' length across `reserve_total`).
    writes_fields: BTreeMap<usize, BTreeSet<Vec<u32>>>,
}

/// Fields past this are not told apart, and field paths are cut at [`FIELD_DEPTH`], so the
/// summaries of a component stay bounded.
const MAX_FIELD: u32 = 63;
const FIELD_DEPTH: usize = 2;

/// A std collection's header type: the memory whose integers are lengths (§5.9, ADR-0036).
fn collection_type(t: Option<&Ty>) -> bool {
    let Some(Ty::Ptr { pointee, .. }) = t else {
        return false;
    };
    let Ty::Struct(n, _) = &**pointee else {
        return false;
    };
    [
        "Vec<",
        "FixedVec<",
        "Map<",
        "FixedMap<",
        "FixedString<",
        "Ring<",
    ]
    .iter()
    .any(|p| n.starts_with(p))
}

impl Summary {
    fn absorb(&mut self, o: &Summary) {
        self.reads.extend(o.reads.iter().cloned());
        self.writes.extend(o.writes.iter().cloned());
        self.atomics.extend(o.atomics.iter().cloned());
    }
    /// The per-parameter facts of `o`, which only its own analysis gives.
    fn absorb_params(&mut self, o: Summary) {
        self.stores_borrowed.extend(o.stores_borrowed);
        self.ties.extend(o.ties);
        self.writes_through.extend(o.writes_through);
        self.atomics_through.extend(o.atomics_through);
        for (i, fs) in o.writes_fields {
            self.writes_fields.entry(i).or_default().extend(fs);
        }
    }
}

struct Sums<'m> {
    m: &'m Module,
    by_fn: HashMap<String, Summary>,
    /// An extern with no `#[no_reentry]`: the union of every host-callable root (§8.3.3).
    foreign: Summary,
    /// The summaries reached their fixpoint (else the check fails closed).
    complete: bool,
    /// The globals shared with an interrupt handler (E8, §8.3.1).
    shared: HashSet<String>,
}

impl<'m> Sums<'m> {
    /// The foreign summary (§8.3.3): the union of what every function foreign code may enter
    /// may do (`entries`, [`foreign_entries`]).
    fn foreign_of(entries: &[usize], m: &Module, by_fn: &HashMap<String, Summary>) -> Summary {
        let mut s = Summary::default();
        for &i in entries {
            if let Some(x) = by_fn.get(&m.fns[i].name) {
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
                    f.atomics_through.extend(x.atomics_through.iter().copied());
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
                s.atomics_through.extend(x.atomics_through.iter().copied());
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
    /// An atomic access: it may write, so it conflicts with an active unique loan (§8.3.4).
    Atomic,
    Write,
}

/// An instruction's definition, as [`Fa::inst`] needs it on every visit.
#[derive(Clone, Copy)]
struct DInfo {
    /// The result is a pointer.
    ptr: bool,
    /// A load of an owning pointer ([`Fa::owning_load`]).
    owning: bool,
    /// The loan the result is ([`Fa::own`]).
    own: Option<usize>,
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
    /// The type of each value (fixed after [`Fa::new`]; shared so a reader needs no clone).
    ty: Rc<FxMap<&'a str, Ty>>,
    defs: FxMap<&'a str, (usize, usize)>,
    pkind: Vec<ArgKind>,
    task_global: Option<String>,
    succ: Vec<Vec<usize>>,
    /// The actions of each instruction, once computed ([`Fa::eff`]).
    eff: Vec<Vec<Option<Rc<[Effect<'a>]>>>>,
    /// Per instruction, what its definition is.
    dinfo: Vec<Vec<DInfo>>,
    /// Block index by label.
    bix: FxMap<&'a str, usize>,
    paths: Paths,
    loans: Vec<Loan<'a>>,
    own: FxMap<&'a str, usize>,
    call_loan: FxMap<(usize, usize), usize>,
    fb: FxMap<u32, usize>,
    vid: FxMap<&'a str, usize>,
    /// What each value may point to and carry, shared so that reading it needs no copy.
    vals: Vec<Rc<VInfo>>,
    changed: bool,
    /// After the dataflow: the transitive parents of each loan.
    anc: Vec<Bits>,
    sum: Summary,
    errs: Vec<Err>,
    reported: FxSet<usize>,
    checking: bool,
    /// The instruction being checked (block, index), printed as IR text in messages.
    at: Option<(usize, usize)>,
    /// The loan the instruction being checked makes: it acts after the instruction's accesses.
    cur_def: Option<usize>,
    /// The mode of each borrowed location stored to (see [`Fa::loc_mode`]).
    umode: FxMap<u32, bool>,
    /// The live loans that a live value may still write through (see [`Fa::live_loans`]).
    live_uniq: Bits,
    /// The forward dataflow reached its fixpoint.
    converged: bool,
    /// [`Fa::inst`] lists every memory location a load reads (for liveness); only the pass
    /// after the dataflow needs them.
    want_reads: bool,
    /// E8 (§8.3.1): the critical-section depth before each instruction, when the function has
    /// a `critical.exit` and the module has a global shared with an interrupt handler.
    crit: Option<Vec<Vec<u32>>>,
    /// The values with a use that is not the pointer of an `atomic.*` access (nor an address
    /// derived for one): only these make a loan on a shared global a plain access (§8.3.4).
    plain_used: FxSet<&'a str>,
    /// Why [`Fa::crit`] could not be computed for a function E8's exit rule applies to.
    crit_err: Option<(usize, String)>,
    /// Every loan found live across a `suspend` (§8.1), whether or not it was reported (a loan
    /// is reported once, under its first rule): for the agreement test ([`a2_loans_of`]).
    a2: Vec<usize>,
    /// §5.9: the integer loads of the function, by length-loan index (block, instruction).
    len_roots: Vec<(usize, usize)>,
    /// The length loans live across the instruction being checked.
    len_live: Vec<usize>,
    /// The length loan whose loaded value, moved by constants, the instruction being checked
    /// stores: the function's own store of such a value does not end it
    /// ([`Fa::len_conflict`]).
    len_exempt: Bits,
    /// The arguments of a call are being checked: their writes are checked against the
    /// length loans per field of the callee's summary, not here.
    len_off: bool,
    len_reported: FxSet<usize>,
    /// Per `store`: the length loan its value is, moved by constants.
    len_stored: Vec<Vec<Option<Bits>>>,
    /// In a generated collection method: each `elem.addr` (block, instruction) with the
    /// length loans that justify it ([`Fa::len_after_reentry`]).
    len_accesses: Vec<(usize, usize, Bits)>,
    /// In a generated collection method: the calls that may change a global by name.
    len_calls: Vec<(usize, usize)>,
}

/// The generated methods of the std collections: the functions whose receiver may be a whole
/// global that a destructor they call changes by name (ADR-0023 decision 4; §7.2 rule 2).
fn generated_collection_method(c: &str) -> bool {
    !c.starts_with("@drop.")
        && (c.starts_with("@Vec<")
            || c.starts_with("@FixedVec<")
            || c.starts_with("@Map<")
            || c.starts_with("@FixedMap<")
            || c.starts_with("@FixedString<")
            || c.starts_with("@Ring<"))
}

/// A function the std generators emit (a collection method, drop glue, the text library):
/// it has no source signature, so no check of its body against one.
fn generated_function(c: &str) -> bool {
    generated_collection_method(c) || c.starts_with("@drop.") || c.starts_with("@text.")
}

/// Whether E8's exit rule (§8.3.1) has anything to check in `f`.
fn checking_e8(f: &Func, sums: &Sums) -> bool {
    !sums.shared.is_empty()
        && f.blocks
            .iter()
            .any(|b| b.insts.iter().any(|i| matches!(i.op, Op::CriticalExit)))
}

/// The values of `f` with a plain use: any use but the pointer operand of an `atomic.*`
/// access, or the base of a `field.addr`/`elem.addr` whose result has no plain use either.
fn plain_used(f: &Func) -> FxSet<&str> {
    let mut out: FxSet<&str> = FxSet::default();
    let mut derived: Vec<(&str, &str)> = Vec::new();
    for b in &f.blocks {
        for i in &b.insts {
            let atomic = match &i.op {
                Op::AtomicLoad(p) | Op::AtomicStore(p, _) | Op::AtomicAdd { ptr: p, .. } => {
                    Some(p.as_str())
                }
                _ => None,
            };
            match (&i.op, &i.dest) {
                (Op::FieldAddr(x, _), Some(d)) => derived.push((x, d)),
                (Op::ElemAddr(x, ix), Some(d)) => {
                    derived.push((x, d));
                    out.insert(ix);
                }
                _ => {
                    if let Some((_, _, Some(o))) = bc::marker(&i.op) {
                        // A `borrow.*` marker passes its operand on as `%bk.<site>`.
                        if let Some(d) = &i.dest {
                            derived.push((o, d));
                        }
                        continue;
                    }
                    for (n, o) in operands(&i.op).into_iter().enumerate() {
                        if !(n == 0 && Some(o) == atomic) {
                            out.insert(o);
                        }
                    }
                }
            }
        }
        out.extend(term_operands(&b.term));
    }
    loop {
        let n = out.len();
        for (x, d) in &derived {
            if out.contains(d) {
                out.insert(x);
            }
        }
        if out.len() == n {
            return out;
        }
    }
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
        let nv = f.params.len()
            + f.blocks
                .iter()
                .map(|b| b.params.len() + b.insts.len())
                .sum::<usize>();
        let mut ty: FxMap<&'a str, Ty> = FxMap::with_capacity_and_hasher(nv, Default::default());
        for (n, t) in &f.params {
            ty.insert(n.as_str(), t.clone());
        }
        for b in &f.blocks {
            for (n, t) in &b.params {
                ty.insert(n.as_str(), t.clone());
            }
        }
        let mut defs = FxMap::with_capacity_and_hasher(nv, Default::default());
        for (bi, b) in f.blocks.iter().enumerate() {
            for (k, i) in b.insts.iter().enumerate() {
                if let Some(d) = &i.dest {
                    defs.insert(d.as_str(), (bi, k));
                }
            }
        }
        loop {
            let mut progress = false;
            let mut untyped = 0;
            for i in f.blocks.iter().flat_map(|b| &b.insts) {
                let Some(d) = i.dest.as_deref().filter(|d| !ty.contains_key(*d)) else {
                    continue;
                };
                untyped += 1;
                let t = match bc::def(&i.op) {
                    Def::Loan { base, .. } => ty.get(base).cloned(),
                    _ if bc::marker(&i.op).is_some() => None,
                    _ => result_ty(m, &i.op, &ty),
                };
                if let Some(t) = t {
                    ty.insert(d, t);
                    progress = true;
                    untyped -= 1;
                }
            }
            // Another round types nothing new once every value has a type.
            if !progress || untyped == 0 {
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
        let bix: FxMap<&'a str, usize> = f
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
            ty: Rc::new(ty),
            defs,
            pkind,
            task_global,
            succ,
            eff: f.blocks.iter().map(|b| vec![None; b.insts.len()]).collect(),
            bix,
            dinfo: Vec::new(),
            paths: Paths::default(),
            loans: Vec::new(),
            own: FxMap::default(),
            call_loan: FxMap::default(),
            fb: FxMap::default(),
            vid: FxMap::default(),
            vals: Vec::new(),
            changed: false,
            anc: Vec::new(),
            sum: Summary::default(),
            errs: Vec::new(),
            reported: FxSet::default(),
            checking,
            at: None,
            cur_def: None,
            umode: FxMap::default(),
            live_uniq: Bits::default(),
            converged: false,
            want_reads: false,
            crit: None,
            plain_used: FxSet::default(),
            crit_err: None,
            a2: Vec::new(),
            len_roots: Vec::new(),
            len_live: Vec::new(),
            len_exempt: Bits::default(),
            len_off: false,
            len_reported: FxSet::default(),
            len_stored: Vec::new(),
            len_accesses: Vec::new(),
            len_calls: Vec::new(),
        };
        fa.init();
        if checking_e8(f, sums) {
            // Unbalanced sections (`check::check` rejects such a module) leave E8's exit rule
            // with no depths to work from: the check then fails closed (`check_rest`).
            match crate::check::critical_depths(f) {
                Ok(d) => fa.crit = Some(d),
                Err(d) => fa.crit_err = Some((d.line, d.msg)),
            }
            fa.plain_used = plain_used(f);
        }
        // What each instruction's definition is, looked up once.
        let mut dinfo = Vec::with_capacity(f.blocks.len());
        for b in &f.blocks {
            let mut v = Vec::with_capacity(b.insts.len());
            for i in &b.insts {
                let dty = i.dest.as_deref().and_then(|d| fa.ty.get(d));
                let ptr = is_ptr(dty);
                let owning = match bc::def(&i.op) {
                    Def::Loaded { ptr: p } if ptr => fa.owning_load(p, dty),
                    _ => false,
                };
                let own = i.dest.as_deref().and_then(|d| fa.own.get(d)).copied();
                v.push(DInfo { ptr, owning, own });
            }
            dinfo.push(v);
        }
        fa.dinfo = dinfo;
        fa
    }

    fn val(&mut self, v: &'a str) -> usize {
        if let Some(i) = self.vid.get(v) {
            return *i;
        }
        let i = self.vals.len();
        self.vid.insert(v, i);
        self.vals.push(Rc::default());
        i
    }

    fn info(&self, v: &str) -> Rc<VInfo> {
        self.vid
            .get(v)
            .map(|i| Rc::clone(&self.vals[*i]))
            .unwrap_or_default()
    }

    fn new_loan(&mut self, kind: Kind, src: Src, line: usize, value: Cow<'a, str>) -> usize {
        self.loans.push(Loan {
            kind,
            src,
            paths: BTreeSet::new(),
            parents: Bits::default(),
            line,
            value,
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
            let l = self.new_loan(kind, Src::Param(i), self.f.line, n.as_str().into());
            let p = self.paths.root(Root::Param(i));
            self.loans[l].paths.insert(p);
            let x = Rc::make_mut(&mut self.vals[v]);
            x.paths.insert(p);
            x.origin.set(l);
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
                    let l =
                        self.new_loan(Kind::Infer, Src::Internal, b.term_line, n.as_str().into());
                    self.own.insert(n.as_str(), l);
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
                let ptr = is_ptr(self.ty.get(d.as_str()));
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
                let l = self.new_loan(kind, src, i.line, d.as_str().into());
                self.own.insert(d.as_str(), l);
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
        let l = self.new_loan(kind, Src::Field, line, self.paths.show(p).into());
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

    fn grow_val(&mut self, d: &'a str, paths: &BTreeSet<u32>, origin: &Bits) {
        let i = self.val(d);
        let mut ch = false;
        let x = Rc::make_mut(&mut self.vals[i]);
        for p in paths {
            ch |= x.paths.insert(*p);
        }
        ch |= x.origin.union(origin);
        if let Some(&l) = self.own.get(d) {
            for p in paths {
                ch |= self.loans[l].paths.insert(*p);
            }
            ch |= self.loans[l].parents.union_except(origin, l);
            ch |= Rc::make_mut(&mut self.vals[i]).origin.set(l);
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
                // library, and neither does the `Map` generator's seed read in one (ADR-0030);
                // any other extern may re-enter every host-callable root (§8.3.3).
                if no_reentry(self.m, &self.f.name, e) {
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
                    let l = self.new_loan(Kind::Infer, Src::Result, line, "a call's result".into());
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
        // A read by another pointer never conflicts (§5.5, ADR-0029): it sees the current
        // memory, and a pointer it keeps is itself a loan, which a later write through a
        // unique loan conflicts with while it is live. Only a write, a free or a move (and an
        // atomic access, which may write) can invalidate what a live loan points to.
        if !self.checking || at.is_empty() || acc == Acc::Read {
            return;
        }
        if acc == Acc::Write && !self.len_off {
            self.len_conflict(at, line, what, "may change");
        }
        for l in live.iter() {
            if origin.has(l) || Some(l) == self.cur_def {
                continue;
            }
            let k = self.kind_at(l, st);
            if acc == Acc::Atomic && (k != Kind::Unique || !self.live_uniq.has(l)) {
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
                    "atomically accesses"
                },
                self.at.map_or(String::new(), |(b, k)| format!(
                    ", at `{}`",
                    crate::ir::print::inst(&self.f.blocks[b].insts[k])
                ))
            );
            self.report(Some(l), rule, line, msg);
        }
    }

    /// §5.9, as ADR-0036 reads it: a write of `at` while a length loan on an overlapping path
    /// is live is an error, unless the write is the function's own `store` of that very
    /// length moved by constants (the generators lower a length by one and then move the
    /// element at the old length out, §7.2 rule 2: the function knows the length it stored).
    fn len_conflict(&mut self, at: &BTreeSet<u32>, line: usize, what: &str, does: &str) {
        for x in 0..self.len_live.len() {
            let r = self.len_live[x];
            if self.len_exempt.has(r) {
                continue;
            }
            let (b, k) = self.len_roots[r];
            let ld = &self.f.blocks[b].insts[k];
            let Op::Load(p) = &ld.op else { continue };
            if !self.paths.any_overlap(&self.info(p).paths, at) {
                continue;
            }
            self.len_report(r, line, what, does);
        }
    }

    fn len_report(&mut self, r: usize, line: usize, what: &str, does: &str) {
        if !self.len_reported.insert(r) {
            return;
        }
        let (b, k) = self.len_roots[r];
        let ld = &self.f.blocks[b].insts[k];
        let msg = format!(
            "the length read at line {} (`{}`) still bounds an access, and {what} {does} it (line {line}{})",
            ld.line,
            crate::ir::print::inst(ld),
            self.at.map_or(String::new(), |(b, k)| format!(
                ", at `{}`",
                crate::ir::print::inst(&self.f.blocks[b].insts[k])
            ))
        );
        self.report(None, "length_loan_conflict", line, msg);
    }

    /// §7.2 rule 2 for lengths: inside a generated collection method the receiver may be a
    /// whole global (ADR-0023 decision 4 exempts that receiver from rule B at the caller), so
    /// a call that may run code which changes globals by name (a destructor, drop glue, an
    /// extern that may re-enter) ends every length loan on the receiver.
    fn len_receiver(&mut self, line: usize, what: &str) {
        for x in 0..self.len_live.len() {
            let r = self.len_live[x];
            let (b, k) = self.len_roots[r];
            let Op::Load(p) = &self.f.blocks[b].insts[k].op else {
                continue;
            };
            let on_receiver = self
                .info(p)
                .paths
                .iter()
                .any(|q| matches!(self.paths.root_of(*q), Root::Param(0) | Root::Ext(0, _)));
            if on_receiver {
                self.len_report(
                    r,
                    line,
                    what,
                    "may run code that changes the collection by name, and with",
                );
            }
        }
    }

    /// §5.9: the length loans live after each instruction (per block, per instruction).
    ///
    /// Every integer loaded from a field of a std collection's header is a candidate
    /// (`len_roots`): that is the memory whose integers count elements. A value *carries* the
    /// loans of the loads it is computed from by integer arithmetic, passed from as a block
    /// argument, or kept in one of the function's own integer slots (a loop counter: a
    /// `stack.alloc` of an integer whose address is only loaded from and stored to).
    ///
    /// A loan is live at a point when a value carrying it is still going to justify a use of
    /// the collection. The uses are an `elem.addr` and a `store` of an integer into a header
    /// field (the function writes a length it computed from the one it read). What justifies
    /// an `elem.addr` is found by walking back over everything that dominates it (its block,
    /// then the dominators' blocks), starting from its index:
    ///
    /// - a value a justifying value was computed from justifies too;
    /// - the bound of a `bounds.check` a justifying value passed justifies too, and it
    ///   *replaces* the checked value (the lengths that one was computed from no longer
    ///   matter: `v[n - 1]` after a `push` is checked against the length read after it) when
    ///   the bound is a length of the collection accessed, or the access is not directly into
    ///   a collection's storage (a view, an array: the bound is part of the view's value);
    /// - what the index, or a value it was computed from, is compared with justifies too (a
    ///   loop counter compared with a length before the access: a guard is a bound).
    ///
    /// Only what dominates the access counts, so the nearest dominating check of a value is
    /// the one met first.
    fn len_analysis(&mut self) -> Vec<Vec<Vec<usize>>> {
        let f = self.f;
        let n = f.blocks.len();
        let ty = Rc::clone(&self.ty);
        let int = |v: &str| matches!(ty.get(v), Some(Ty::Int { .. }));
        let mut ids: FxMap<&'a str, usize> = FxMap::default();
        let mut id = |v: &'a str| {
            let k = ids.len();
            *ids.entry(v).or_insert(k)
        };
        let fdefs = &self.defs;
        let op_of =
            |v: &str| -> Option<&'a Op> { fdefs.get(v).map(|&(b, k)| &f.blocks[b].insts[k].op) };
        // The header a pointer is a field of, when that is a std collection's.
        let header = |p: &str| -> Option<&'a str> {
            match op_of(p)? {
                Op::FieldAddr(h, _) if collection_type(ty.get(h.as_str())) => Some(h.as_str()),
                _ => None,
            }
        };
        let mut roots: Vec<(usize, usize)> = Vec::new();
        let mut root_hdr: Vec<&'a str> = Vec::new();
        let mut root_name: FxMap<&'a str, usize> = FxMap::default();
        let mut root_of: Vec<(usize, usize)> = Vec::new();
        for (bi, b) in f.blocks.iter().enumerate() {
            for (k, i) in b.insts.iter().enumerate() {
                if let (Op::Load(p), Some(d)) = (&i.op, &i.dest)
                    && int(d)
                    && let Some(h) = header(p)
                {
                    root_of.push((id(d.as_str()), roots.len()));
                    root_name.insert(d.as_str(), roots.len());
                    roots.push((bi, k));
                    root_hdr.push(h);
                }
            }
        }
        if roots.is_empty() {
            self.len_roots.clear();
            return Vec::new();
        }
        // The function's own integer slots.
        let mut slots: FxSet<&'a str> = FxSet::default();
        for i in f.blocks.iter().flat_map(|b| &b.insts) {
            if let (Op::StackAlloc(Ty::Int { .. }), Some(d)) = (&i.op, &i.dest) {
                slots.insert(d.as_str());
            }
        }
        if !slots.is_empty() {
            for b in &f.blocks {
                for i in &b.insts {
                    match &i.op {
                        Op::Load(_) => {}
                        Op::Store(_, v) => {
                            slots.remove(v.as_str());
                        }
                        op => {
                            for o in operands(op) {
                                slots.remove(o);
                            }
                        }
                    }
                }
                for (_, args) in targets(&b.term) {
                    for a in args {
                        slots.remove(a.as_str());
                    }
                }
                if let Term::Ret(Some(v)) = &b.term {
                    slots.remove(v.as_str());
                }
            }
        }
        let arith = |op: &Op| {
            matches!(
                op,
                Op::Bin(..) | Op::Zext(..) | Op::Sext(..) | Op::Trunc(..)
            )
        };
        // Per instruction: the value it defines (an integer result, or the content of a slot
        // it stores to) and the values that one is computed from.
        type Def = (Option<usize>, Vec<usize>);
        let mut defs: Vec<Vec<Def>> = Vec::with_capacity(n);
        // Per instruction: the (index, bound) of a `bounds.check`; the sides of a comparison
        // of integers.
        let mut checks: Vec<Vec<Option<(usize, usize)>>> = Vec::with_capacity(n);
        let mut cmps: Vec<Vec<Option<(usize, usize)>>> = Vec::with_capacity(n);
        // The block that defines each integer result.
        let mut def_blk: FxMap<usize, usize> = FxMap::default();
        for (bi, b) in f.blocks.iter().enumerate() {
            let mut per: Vec<Def> = Vec::with_capacity(b.insts.len());
            let mut ck = Vec::with_capacity(b.insts.len());
            let mut cm = Vec::with_capacity(b.insts.len());
            for i in &b.insts {
                let d = i.dest.as_deref().filter(|d| int(d)).map(&mut id);
                if let Some(d) = d {
                    def_blk.insert(d, bi);
                }
                per.push(match &i.op {
                    Op::Load(s) if d.is_some() && slots.contains(s.as_str()) => {
                        (d, vec![id(s.as_str())])
                    }
                    Op::Store(s, v) if slots.contains(s.as_str()) => {
                        (Some(id(s.as_str())), vec![id(v.as_str())])
                    }
                    op if d.is_some() && arith(op) => (
                        d,
                        operands(op)
                            .into_iter()
                            .filter(|o| int(o))
                            .map(&mut id)
                            .collect(),
                    ),
                    _ => (d, Vec::new()),
                });
                ck.push(match &i.op {
                    Op::BoundsCheck(x, m) => Some((id(x.as_str()), id(m.as_str()))),
                    _ => None,
                });
                cm.push(match &i.op {
                    Op::Cmp(_, x, y) if int(x) && int(y) => Some((id(x.as_str()), id(y.as_str()))),
                    _ => None,
                });
            }
            defs.push(per);
            checks.push(ck);
            cmps.push(cm);
        }
        // Per block: its integer parameters, and per successor edge the arguments passed.
        let params: Vec<Vec<Option<usize>>> = f
            .blocks
            .iter()
            .map(|b| {
                b.params
                    .iter()
                    .map(|(pn, _)| int(pn).then(|| id(pn.as_str())))
                    .collect()
            })
            .collect();
        let edges: Vec<Vec<(usize, Vec<usize>)>> = f
            .blocks
            .iter()
            .map(|b| {
                targets(&b.term)
                    .into_iter()
                    .filter_map(|(l, args)| {
                        let t = *self.bix.get(l)?;
                        Some((t, args.iter().map(|a| id(a.as_str())).collect()))
                    })
                    .collect()
            })
            .collect();
        // The values the accesses and header stores name, before `ids` is final.
        // Per block and instruction: (candidate, the checked value's name).
        type Use<'s> = Option<(usize, Option<&'s str>)>;
        let mut uses: Vec<Vec<Use<'a>>> = Vec::with_capacity(n);
        for b in &f.blocks {
            uses.push(
                b.insts
                    .iter()
                    .map(|i| match &i.op {
                        Op::ElemAddr(base, x) => Some((id(x.as_str()), Some(base.as_str()))),
                        Op::Store(q, v) if int(v) && header(q).is_some() => {
                            Some((id(v.as_str()), None))
                        }
                        _ => None,
                    })
                    .collect(),
            );
        }
        // What each value carries.
        let mut der: Vec<Bits> = vec![Bits::default(); ids.len()];
        for (v, r) in &root_of {
            der[*v].set(*r);
        }
        loop {
            let mut ch = false;
            for bi in 0..n {
                for (d, ops) in &defs[bi] {
                    let Some(d) = d else { continue };
                    for o in ops {
                        if o != d {
                            let src = der[*o].clone();
                            ch |= der[*d].union(&src);
                        }
                    }
                }
                for (t, args) in &edges[bi] {
                    for (p, a) in params[*t].iter().zip(args) {
                        if let Some(p) = p
                            && p != a
                        {
                            let src = der[*a].clone();
                            ch |= der[*p].union(&src);
                        }
                    }
                }
            }
            if !ch {
                break;
            }
        }
        // Two header pointers are one header: the same value, or the same single path.
        let same_hdr = |x: &str, y: &str| {
            x == y || {
                let (a, b) = (self.info(x), self.info(y));
                a.paths.len() == 1 && a.paths == b.paths
            }
        };
        // The header whose storage `base` is, when it is one directly: a `Vec`'s buffer
        // loaded from its header, or a field of the header (inline storage).
        let storage_of = |base: &str| -> Option<&'a str> {
            match op_of(base)? {
                Op::Load(q) => header(q),
                Op::FieldAddr(..) => header(base),
                _ => None,
            }
        };
        let idom = crate::check::idoms(f);
        // What justifies the access at (`bi`, `k`) with index `x` into `base`. `idx` are the
        // justifying values that are the index or what it was computed from; the others are
        // bounds. A comparison makes a bound only of what an index value is compared with:
        // a bound compared with something else (`old == nt` before the table of size `nt` is
        // filled) says nothing about the access.
        let justify = |bi: usize, k: usize, x: usize, base: &str| -> Vec<usize> {
            let direct = storage_of(base);
            let mut just = vec![x];
            let mut idx = vec![x];
            let (mut b, mut end) = (bi, k);
            let mut walked: Vec<usize> = Vec::new();
            loop {
                for j in (0..end).rev() {
                    if let Some((cx, m)) = checks[b][j] {
                        if let Some(at) = just.iter().position(|v| *v == cx) {
                            let replaces = match direct {
                                None => true,
                                Some(h) => der[m].iter().any(|r| same_hdr(root_hdr[r], h)),
                            };
                            if replaces {
                                just.swap_remove(at);
                                idx.retain(|v| *v != cx);
                            }
                            if !just.contains(&m) {
                                just.push(m);
                            }
                        }
                        continue;
                    }
                    if let Some((x, y)) = cmps[b][j] {
                        match (idx.contains(&x), idx.contains(&y)) {
                            (true, false) if !just.contains(&y) => just.push(y),
                            (false, true) if !just.contains(&x) => just.push(x),
                            _ => {}
                        }
                    }
                    let (d, ops) = &defs[b][j];
                    let Some(d) = d else { continue };
                    if just.contains(d) {
                        let index = idx.contains(d);
                        for o in ops {
                            if !just.contains(o) {
                                just.push(*o);
                            }
                            if index && !idx.contains(o) {
                                idx.push(*o);
                            }
                        }
                    } else if matches!(f.blocks[b].insts[j].op, Op::Load(_))
                        && ops.iter().any(|o| idx.contains(o))
                    {
                        // Another read of a slot whose content is the index.
                        just.push(*d);
                        idx.push(*d);
                    }
                }
                walked.push(b);
                // Nothing earlier names a value whose definition was passed.
                if just
                    .iter()
                    .all(|v| def_blk.get(v).is_some_and(|d| walked.contains(d)))
                {
                    break;
                }
                match idom.get(b).copied().flatten() {
                    Some(p) if p != b => {
                        b = p;
                        end = defs[b].len();
                    }
                    _ => break,
                }
            }
            just
        };
        let method = generated_collection_method(&f.name);
        let mut accesses: Vec<(usize, usize, Bits)> = Vec::new();
        let mut just: Vec<Vec<Vec<usize>>> = Vec::with_capacity(n);
        for (bi, per) in uses.iter().enumerate() {
            let mut out = Vec::with_capacity(per.len());
            for (k, u) in per.iter().enumerate() {
                out.push(match u {
                    Some((x, Some(base))) => {
                        let j = justify(bi, k, *x, base);
                        if method {
                            let mut rs = Bits::default();
                            for v in &j {
                                rs.union(&der[*v]);
                            }
                            accesses.push((bi, k, rs));
                        }
                        j
                    }
                    Some((v, None)) => vec![*v],
                    None => Vec::new(),
                });
            }
            just.push(out);
        }
        // Backward: the values that still justify an access.
        let step = |ll: &mut Bits, (d, ops): &Def, just: &[usize]| {
            if let Some(d) = d
                && ll.has(*d)
            {
                ll.unset(*d);
                for o in ops {
                    ll.set(*o);
                }
            }
            for x in just {
                ll.set(*x);
            }
        };
        let out_of = |lin: &[Bits], bi: usize| {
            let mut out = Bits::default();
            for (t, args) in &edges[bi] {
                let mut x = lin[*t].clone();
                for (p, a) in params[*t].iter().zip(args) {
                    if let Some(p) = p
                        && x.has(*p)
                    {
                        x.unset(*p);
                        x.set(*a);
                    }
                }
                out.union(&x);
            }
            out
        };
        let mut lin: Vec<Bits> = vec![Bits::default(); n];
        loop {
            let mut ch = false;
            for bi in (0..n).rev() {
                let mut ll = out_of(&lin, bi);
                for (d, j) in defs[bi].iter().zip(&just[bi]).rev() {
                    step(&mut ll, d, j);
                }
                if lin[bi] != ll {
                    lin[bi] = ll;
                    ch = true;
                }
            }
            if !ch {
                break;
            }
        }
        let mut live: Vec<Vec<Vec<usize>>> = Vec::with_capacity(n);
        for (bi, block) in defs.iter().enumerate() {
            let mut ll = out_of(&lin, bi);
            let mut per: Vec<Vec<usize>> = vec![Vec::new(); block.len()];
            for (k, d) in block.iter().enumerate().rev() {
                let mut rs = Bits::default();
                for c in ll.iter() {
                    rs.union(&der[c]);
                }
                per[k] = rs.iter().filter(|r| roots[*r] != (bi, k)).collect();
                step(&mut ll, d, &just[bi][k]);
            }
            live.push(per);
        }
        // The exemption of the function's own `store` (ADR-0036 decision 1): the length it
        // stores is the loaded one moved by constants (`len - 1` in `pop`, `truncate`,
        // `remove`), so the function knows the stored length exactly.
        let moved_by_constants = |v: &str| -> Option<usize> {
            let konst = |x: &str| matches!(op_of(x), Some(Op::Const(..)));
            let mut cur = v;
            for _ in 0..8 {
                if let Some(r) = root_name.get(cur) {
                    return Some(*r);
                }
                cur = match op_of(cur)? {
                    Op::Bin(crate::ir::BinOp::Add | crate::ir::BinOp::Sub, _, a, b) if konst(b) => {
                        a
                    }
                    Op::Bin(crate::ir::BinOp::Add, _, a, b) if konst(a) => b,
                    _ => return None,
                };
            }
            None
        };
        let stored: Vec<Vec<Option<Bits>>> = f
            .blocks
            .iter()
            .map(|b| {
                b.insts
                    .iter()
                    .map(|i| match &i.op {
                        Op::Store(_, v) => moved_by_constants(v).map(|r| {
                            let mut x = Bits::default();
                            x.set(r);
                            x
                        }),
                        _ => None,
                    })
                    .collect()
            })
            .collect();
        self.len_stored = stored;
        self.len_roots = roots;
        self.len_accesses = accesses;
        live
    }

    /// §7.2 rule 2 for lengths, the second half ([`Fa::len_receiver`] is the first): in a
    /// generated collection method, whose receiver may be a whole global, an access into the
    /// receiver's storage that can come after a call which may change that global by name
    /// must be justified by a length of the receiver. With `len_receiver`, which ends every
    /// such length that is live across the call, that length was read after the call. An
    /// access there that no length justifies (an index kept from before the call in a way
    /// the analysis does not follow) is rejected.
    fn len_after_reentry(&mut self) {
        if self.len_calls.is_empty() || self.len_accesses.is_empty() {
            return;
        }
        let f = self.f;
        let succ = |b: usize| -> Vec<usize> {
            targets(&f.blocks[b].term)
                .into_iter()
                .filter_map(|(l, _)| self.bix.get(l).copied())
                .collect()
        };
        let mut found: Vec<(usize, usize, usize)> = Vec::new();
        for &(bi, k, ref rs) in &self.len_accesses {
            let Op::ElemAddr(base, _) = &f.blocks[bi].insts[k].op else {
                continue;
            };
            let on_receiver = |paths: &BTreeSet<u32>| {
                paths
                    .iter()
                    .any(|q| matches!(self.paths.root_of(*q), Root::Param(0) | Root::Ext(0, _)))
            };
            if !on_receiver(&self.info(base).paths) {
                continue;
            }
            let justified = rs.iter().any(|r| {
                let (b, k) = self.len_roots[r];
                matches!(&f.blocks[b].insts[k].op, Op::Load(p) if on_receiver(&self.info(p).paths))
            });
            if justified {
                continue;
            }
            // A call that reaches the access.
            let call = self.len_calls.iter().find(|&&(cb, ck)| {
                if cb == bi && ck < k {
                    return true;
                }
                let (mut seen, mut work) = (vec![false; f.blocks.len()], succ(cb));
                while let Some(x) = work.pop() {
                    if x == bi {
                        return true;
                    }
                    if !std::mem::replace(&mut seen[x], true) {
                        work.extend(succ(x));
                    }
                }
                false
            });
            if let Some(&(cb, ck)) = call {
                found.push((bi, k, f.blocks[cb].insts[ck].line));
            }
        }
        for (bi, k, call_line) in found {
            let i = &f.blocks[bi].insts[k];
            let msg = format!(
                "`{}` reads the collection's storage after the call at line {call_line}, which may run code that changes the collection by name, and no length read after that call justifies the index",
                crate::ir::print::inst(i)
            );
            self.at = Some((bi, k));
            self.report(None, "length_loan_conflict", i.line, msg);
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
                        Acc::Atomic => self.sum.atomics.insert(g),
                        Acc::Write => self.sum.writes.insert(g),
                    };
                }
                Root::Param(i) | Root::Ext(i, _) if acc == Acc::Write => {
                    let i = *i;
                    let mut field: Vec<u32> = Vec::new();
                    if matches!(self.paths.root_of(*p), Root::Param(_)) {
                        for x in self.paths.proj(*p).iter().take(FIELD_DEPTH) {
                            match x {
                                Proj::F(k) if *k <= MAX_FIELD => field.push(*k),
                                _ => break,
                            }
                        }
                    }
                    self.sum.writes_through.insert(i);
                    self.sum.writes_fields.entry(i).or_default().insert(field);
                }
                Root::Param(i) | Root::Ext(i, _) if acc == Acc::Atomic => {
                    let i = *i;
                    self.sum.atomics_through.insert(i);
                }
                _ => {}
            }
        }
    }

    /// [`Fa::effects_at`], computed once per instruction: the summaries are fixed while one
    /// function is analysed.
    fn eff(&mut self, bi: usize, k: usize) -> Rc<[Effect<'a>]> {
        if let Some(e) = &self.eff[bi][k] {
            return Rc::clone(e);
        }
        let e: Rc<[Effect<'a>]> = self.effects_at(bi, k).into();
        self.eff[bi][k] = Some(Rc::clone(&e));
        e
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
            self.at = Some((bi, k));
        }
        let di = self.dinfo[bi][k];
        self.cur_def = di.own;
        let call: Option<&CallSite> = self.mf.and_then(|m| m.call(bi, k));
        let mut reads: Vec<u32> = Vec::new();
        let mut kills: Vec<u32> = Vec::new();
        let is_call = matches!(
            i.op,
            Op::Call(..) | Op::CallExtern(..) | Op::CallIndirect(..)
        ) && bc::marker(&i.op).is_none();
        // ---- The definition.
        if let Some(d) = &i.dest {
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
                Def::Loaded { ptr } if di.ptr => {
                    let pi = self.info(ptr);
                    if self.want_reads {
                        reads.extend(
                            st.mem
                                .keys()
                                .filter(|k| pi.paths.iter().any(|p| self.paths.overlap(*p, **k))),
                        );
                    }
                    if di.owning {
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
            let effects = self.eff(bi, k);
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
                // A shared argument the callee may access atomically through (a `Ring`
                // method through `&Ring`) is an atomic access, which may write (§8.3.4).
                let acc = match acc {
                    Some(Acc::Read) if sum.atomics_through.contains(&j) => Some(Acc::Atomic),
                    a => a,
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
                    } else if acc == Some(Acc::Atomic) {
                        Acc::Atomic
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
                    paths: ai.paths.clone(),
                    origin: ai.origin.clone(),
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
                // A generated function has no signature of its own to be checked against: the
                // side table gives the kind its method has in the language (`&self`), and its
                // body is what the generator emitted. A body that may write through an
                // argument the caller lends as shared is an error here, at the call (found by
                // the mutation mode, ADR-0036 decision 6: a store put into `Map.find`).
                if let Some(c) = call
                    && cname.is_some_and(generated_function)
                {
                    for j in 0..av.len() {
                        if c.args.get(j) == Some(&ArgKind::Shared)
                            && sum.writes_through.contains(&j)
                            && !sum.atomics_through.contains(&j)
                        {
                            let msg = format!(
                                "{what} lends its argument {j} as shared, and the generated function it calls may write through it (line {line})"
                            );
                            self.report(None, "generated_writes_shared", line, msg);
                        }
                    }
                }
                // §5.9: against the length loans, an argument written through is the fields the
                // callee's summary names when the call has no source signature (a generated
                // function calling another: `push` across `grow`), everything under it
                // otherwise.
                let by_field = call.is_none() && !all && matches!(i.op, Op::Call(..));
                for (j, a) in av.iter().enumerate() {
                    if a.acc != Some(Acc::Write) || self.len_live.is_empty() {
                        continue;
                    }
                    let fields = sum
                        .writes_fields
                        .get(&j)
                        .filter(|fs| by_field && !a.out && !a.owned && !fs.contains(&Vec::new()));
                    if let Some(fs) = fields {
                        let mut at = BTreeSet::new();
                        for p in &a.paths {
                            for ks in fs {
                                let add: Vec<Proj> = ks.iter().map(|k| Proj::F(*k)).collect();
                                at.insert(self.paths.ext(*p, &add));
                            }
                        }
                        self.len_conflict(&at, line, &what, "may change");
                    } else {
                        for (ps, ea) in &a.entries {
                            if *ea == Acc::Write {
                                self.len_conflict(ps, line, &what, "may change");
                            }
                        }
                    }
                }
                if generated_collection_method(&self.f.name) && (all || !sum.writes.is_empty()) {
                    self.len_receiver(line, &what);
                    self.len_calls.push((bi, k));
                    // Drop glue and destructors take what they are given as their own: the
                    // length drop glue reads once is true only while no name reaches its
                    // parameter. So the receiver's storage, which may be a global's, is not
                    // handed to one (the generators move the element out first, §7.2 rule 2).
                    let callee_is_method = cname.is_some_and(generated_collection_method);
                    if !callee_is_method
                        && av.iter().any(|a| {
                            a.paths.iter().any(|q| {
                                matches!(self.paths.root_of(*q), Root::Param(0) | Root::Ext(0, _))
                            })
                        })
                    {
                        let msg = format!(
                            "{what} is given a pointer into the collection and may run code that changes the collection by name: what it reads there (a length kept by drop glue) is not protected (line {line})"
                        );
                        self.report(None, "length_loan_conflict", line, msg);
                    }
                }
                self.len_off = true;
                for a in &av {
                    let Some(acc) = a.acc else { continue };
                    let mut origin = a.origin.clone();
                    origin.union(&a.stored);
                    origin.union(&made);
                    for (ps, ea) in &a.entries {
                        self.conflict(
                            if acc == Acc::Read { Acc::Read } else { *ea },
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
                self.len_off = false;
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
                    self.sums.by_fn.contains_key(c) && generated_collection_method(c)
                });
                'lend: for a in &av {
                    let Some(acc) = a.acc else { continue };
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
                        let ea = if acc == Acc::Read { Acc::Read } else { *ea };
                        for p in ps {
                            if let Root::Global(g) = self.paths.root_of(*p)
                                && (sum.writes.contains(g)
                                    || (ea == Acc::Write
                                        && (sum.reads.contains(g) || sum.atomics.contains(g))))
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
                for (acc, gs) in [
                    (Acc::Write, &sum.writes),
                    (Acc::Atomic, &sum.atomics),
                    (Acc::Read, &sum.reads),
                ] {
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
                        // The fields the callee writes under this argument, when its summary
                        // names them (§5.9, `writes_fields`).
                        let fields = sum.writes_fields.get(&j).filter(|fs| {
                            acc == Acc::Write
                                && call.is_none()
                                && !all
                                && matches!(i.op, Op::Call(..))
                                && !a.out
                                && !a.owned
                                && !fs.contains(&Vec::new())
                        });
                        for (n, (ps, ea)) in a.entries.iter().enumerate() {
                            let acc = if acc == Acc::Read { Acc::Read } else { *ea };
                            match fields {
                                Some(fs) if n == 0 => {
                                    let mut at = BTreeSet::new();
                                    for p in ps {
                                        for ks in fs {
                                            let add: Vec<Proj> =
                                                ks.iter().map(|k| Proj::F(*k)).collect();
                                            at.insert(self.paths.ext(*p, &add));
                                        }
                                    }
                                    self.summary_access(acc, &at);
                                }
                                _ => self.summary_access(acc, ps),
                            }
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
            let dest_ptr = di.ptr;
            let has_out = av.iter().any(|a| a.out);
            let no_table = call.is_none() && !matches!(i.op, Op::CallExtern(..));
            if dest_ptr || has_out || (no_table && !sum.ties.is_empty()) {
                let (ps, o, _) = self.tie_origin(bi, k, args, &sum, all, st);
                if dest_ptr {
                    let d = i.dest.as_deref().unwrap();
                    self.grow_val(d, &ps, &o);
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
        let effects = self.eff(bi, k);
        // Only an action is checked against the live loans.
        let live_l = live
            .filter(|_| !effects.is_empty())
            .map(|(s, m)| self.live_loans(st, s, m));
        let mut writes_through = Bits::default();
        for e in effects.iter() {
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
        for e in effects.iter() {
            match e {
                Effect::Read { ptr } | Effect::Atomic { ptr } => {
                    let pi = self.info(ptr);
                    if let Some(ll) = &live_l {
                        let (acc, w) = if matches!(e, Effect::Atomic { .. }) {
                            (Acc::Atomic, format!("the atomic access of line {line}"))
                        } else {
                            (Acc::Read, format!("the read of line {line}"))
                        };
                        self.conflict(
                            acc,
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
                        let acc = if matches!(e, Effect::Atomic { .. }) {
                            Acc::Atomic
                        } else {
                            Acc::Read
                        };
                        self.summary_access(acc, &pi.paths);
                    }
                    if self.want_reads
                        && matches!(e, Effect::Read { .. })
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
                                let l = self.new_loan(
                                    Kind::Infer,
                                    Src::Alloc,
                                    line,
                                    "a heap buffer".into(),
                                );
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
                    if self.owning_load(into, self.ty.get(*value)) {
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
                        let o = self.info(&d).origin.clone();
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
                                if self.checking {
                                    self.a2.push(l);
                                }
                                self.report(Some(l), "a2_borrow_across_await", line, msg);
                            }
                        }
                    }
                }
                Effect::CriticalExit => {
                    // E8 (§8.3.1): a loan on a global shared with an interrupt handler is dead
                    // at the exit that unmasks interrupts (depth 1 before it), unless it is
                    // only ever the pointer of an atomic access (§8.3.4).
                    let outer =
                        self.crit.as_ref().and_then(|d| d.get(bi)?.get(k).copied()) == Some(1);
                    if let (true, Some(ll)) = (outer, &live_l) {
                        for l in ll.iter() {
                            let g = self.loans[l].paths.iter().find_map(|p| {
                                match self.paths.root_of(*p) {
                                    Root::Global(g) if self.sums.shared.contains(g) => {
                                        Some(g.clone())
                                    }
                                    _ => None,
                                }
                            });
                            let Some(g) = g else { continue };
                            if !self.plain_used.contains(&*self.loans[l].value) {
                                continue;
                            }
                            let msg = format!(
                                "{} is still in use after the critical section ends (line {line}); `{g}` is shared with an interrupt handler (E8)",
                                self.describe(l)
                            );
                            self.report(Some(l), "e8_borrow_outlives_critical", line, msg);
                        }
                    }
                }
                Effect::Use { .. }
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
            let Some(&ti) = self.bix.get(l) else {
                continue;
            };
            for ((pn, _), a) in f.blocks[ti].params.iter().zip(args) {
                let ai = self.info(a);
                self.grow_val(pn, &ai.paths, &ai.origin);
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
                for e in self.eff(bi, k).iter() {
                    let p = match *e {
                        Effect::Write { ptr } | Effect::WriteAll { ptr } => ptr,
                        Effect::CopyOrigins { into, .. } => into,
                        Effect::DeepWrite { arg } => arg,
                        Effect::OutSlot { dest } => dest,
                        Effect::Move { place } => place,
                        _ => continue,
                    };
                    let o = self.info(p).origin.clone();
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

    fn check(self) -> Vec<Err> {
        self.check_a2().0
    }

    /// [`Fa::check`], and the value of every loan live across a `suspend`.
    fn check_a2(mut self) -> (Vec<Err>, Vec<String>) {
        let inn = self.forward();
        if !self.converged {
            return (
                vec![Err {
                    rule: "internal_no_fixpoint",
                    line: self.f.line,
                    msg: "the borrow check's dataflow did not reach its fixpoint".into(),
                }],
                Vec::new(),
            );
        }
        self.ancestors();
        self.infer_kinds();
        self.checking = true;
        let f = self.f;
        let n = f.blocks.len();
        // Per instruction: memory locations read and overwritten (for liveness).
        let mut rk: Vec<Vec<(Vec<u32>, Vec<u32>)>> = vec![Vec::new(); n];
        self.checking = false;
        self.want_reads = true;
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
        self.want_reads = false;
        self.check_all(&inn, &rk)
    }

    /// The summary and, with `check`, the errors, from one forward dataflow (§14.4 item 13).
    ///
    /// The same as [`Fa::summarize`] followed by [`Fa::check`] on a fresh analysis with the
    /// same summaries: summary mode and check mode differ only in what they write to
    /// [`Fa::sum`] and in the checks, which need the live sets and so run only after the
    /// dataflow; the pass that collects the summary is the pass that collects what each
    /// instruction reads and overwrites.
    fn run(mut self, check: bool) -> (Summary, Option<Vec<Err>>) {
        self.checking = false;
        let inn = self.forward();
        self.ancestors();
        self.infer_kinds();
        self.sum = Summary::default();
        let n = self.f.blocks.len();
        let mut rk: Vec<Vec<(Vec<u32>, Vec<u32>)>> = vec![Vec::new(); n];
        self.want_reads = true;
        for (bi, st) in inn.iter().enumerate() {
            let Some(mut st) = st.clone() else { continue };
            for k in 0..self.f.blocks[bi].insts.len() {
                let r = self.inst(bi, k, &mut st, None);
                rk[bi].push(r);
            }
            self.term(bi, &st, None);
        }
        self.want_reads = false;
        let np = self.f.params.len();
        let mut sum = std::mem::take(&mut self.sum);
        sum.ties.retain(|i| *i < np);
        sum.stores_borrowed.retain(|i| *i < np);
        if !check {
            return (sum, None);
        }
        if !self.converged {
            return (
                sum,
                Some(vec![Err {
                    rule: "internal_no_fixpoint",
                    line: self.f.line,
                    msg: "the borrow check's dataflow did not reach its fixpoint".into(),
                }]),
            );
        }
        self.checking = true;
        (sum, Some(self.check_rest(&inn, &rk)))
    }

    /// The checks of [`Fa::check`] after the dataflow: liveness, then every instruction with
    /// the live values and locations after it.
    fn check_rest(self, inn: &[Option<State>], rk: &[Vec<(Vec<u32>, Vec<u32>)>]) -> Vec<Err> {
        self.check_all(inn, rk).0
    }

    /// The errors, and the value of every loan live across a `suspend` ([`Fa::a2`]).
    fn check_all(
        mut self,
        inn: &[Option<State>],
        rk: &[Vec<(Vec<u32>, Vec<u32>)>],
    ) -> (Vec<Err>, Vec<String>) {
        if let Some((line, why)) = self.crit_err.take() {
            // E8's exit rule (§8.3.1) cannot run without the section depths. `check::check`
            // rejects the module for the same reason, so no program gets here; if one ever
            // does, the rule is not silently off.
            self.errs.push(Err {
                rule: "internal_critical_depths",
                line,
                msg: format!(
                    "the critical sections do not balance ({why}), so E8's exit rule cannot be checked"
                ),
            });
        }
        let f = self.f;
        let n = f.blocks.len();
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
        let dv: Vec<Vec<Option<usize>>> = f
            .blocks
            .iter()
            .map(|b| {
                b.insts
                    .iter()
                    .map(|i| i.dest.as_deref().and_then(|d| self.vid.get(d).copied()))
                    .collect()
            })
            .collect();
        let def_v = |_: &Fa, bi: usize, k: usize| -> Option<usize> { dv[bi][k] };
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
                    if let Some(x) = self.vid.get(pn.as_str()) {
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
        // The checks, with the live values and locations after each instruction. The sets
        // after each instruction of a block are kept in one buffer: (offset, value words,
        // location words) per instruction.
        let mut flat: Vec<u64> = Vec::new();
        let mut at_k: Vec<(usize, usize, usize)> = Vec::new();
        let keep = |flat: &mut Vec<u64>, sv: &Bits, sm: &Bits| {
            let o = flat.len();
            flat.extend_from_slice(&sv.0);
            flat.extend_from_slice(&sm.0);
            (o, sv.0.len(), sm.0.len())
        };
        let lens = self.len_analysis();
        let (mut a, mut b) = (Bits::default(), Bits::default());
        let load =
            |flat: &[u64], (o, lv, lm): (usize, usize, usize), a: &mut Bits, b: &mut Bits| {
                a.0.clear();
                a.0.extend_from_slice(&flat[o..o + lv]);
                b.0.clear();
                b.0.extend_from_slice(&flat[o + lv..o + lv + lm]);
            };
        for bi in 0..n {
            let Some(mut st) = inn[bi].clone() else {
                continue;
            };
            let ni = f.blocks[bi].insts.len();
            flat.clear();
            at_k.clear();
            at_k.resize(ni + 1, (0, 0, 0));
            let (mut sv, mut sm) = lout[bi].clone();
            at_k[ni] = keep(&mut flat, &sv, &sm);
            for x in &use_v[bi][ni] {
                sv.set(*x);
            }
            for k in (0..ni).rev() {
                at_k[k] = keep(&mut flat, &sv, &sm);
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
            for (k, at) in at_k.iter().take(ni).enumerate() {
                load(&flat, *at, &mut a, &mut b);
                if let Some(per) = lens.get(bi) {
                    self.len_live.clone_from(&per[k]);
                    self.len_exempt = self.len_stored[bi][k].clone().unwrap_or_default();
                }
                self.inst(bi, k, &mut st, Some((&a, &b)));
            }
            self.len_live.clear();
            load(&flat, at_k[ni], &mut a, &mut b);
            self.term(bi, &st, Some((&a, &b)));
        }
        self.len_after_reentry();
        let a2 = self
            .a2
            .iter()
            .map(|&l| self.loans[l].value.to_string())
            .collect();
        (self.errs, a2)
    }
}

// ---------------------------------------------------------------------------------------------
// Whole program

/// Whether a call of extern `e` calls no program code: a runtime import outside a C library
/// (RFC-0012 §4.7.3). Any other extern may re-enter every host-callable root (§8.3.3).
fn runtime_import(m: &Module, e: &str) -> bool {
    let name = e.strip_prefix('@').unwrap_or(e);
    // An `import("lib", "sym")` is a C function of a library, whatever its name: it may call
    // back (RFC-0011 4.5).
    !m.c_library
        && m.ext(e).is_some_and(|x| {
            x.attrs.import.is_none() && super::lower::runtime_import_types(name, &x.params, &x.ret)
        })
}

/// Whether `caller`'s call of extern `e` calls no program code: a runtime import outside a C
/// library ([`runtime_import`]), or, in any module, `@rand_seed() -> u64` called by a `Map`'s
/// generated functions (ADR-0030). The source cannot name those functions, and the frontend
/// already treats that call as one that never re-enters (`global_touches`, no entry guard).
/// The trust is the host contract of syntax-v0 §3 (RFC-0012 §4.7.3): a host that gives a C
/// library `rand_seed` does not call back into the library from it. A call of `rand_seed`
/// that the source wrote keeps the foreign summary in a C library.
fn no_reentry(m: &Module, caller: &str, e: &str) -> bool {
    runtime_import(m, e)
        || (e == "@rand_seed"
            && caller.starts_with("@Map<")
            && m.ext(e).is_some_and(|x| {
                super::lower::runtime_import_types("rand_seed", &x.params, &x.ret)
            }))
}

/// The functions whose summaries the analysis of each function of `m` may read (§5.6), by
/// index into `m.fns`: its direct callees; every export for an extern that may re-enter one
/// (the foreign summary, §8.3.3); the address-taken functions and every export for a
/// `call_indirect` (`IndirectSummary`, §5.4). `body(i)` is the IR the analysis sees.
/// The functions foreign code may enter (§8.3.3), by index into `m.fns`: every export, and
/// every address-taken function whose pointer may reach foreign code (`check::foreign_route`,
/// ADR-0022: passed to an extern, in an export's signature, stored to memory, `inttoptr`
/// memory, or any of them in a C library). A callback registered with foreign code is entered
/// like an export (#161).
fn foreign_entries(m: &Module) -> Vec<usize> {
    let routed = crate::check::foreign_routed(m);
    // The one-pass version must agree with `foreign_route` function by function.
    debug_assert_eq!(
        routed,
        m.address_taken()
            .iter()
            .filter(|g| crate::check::foreign_route(m, g).is_some())
            .map(|g| g.name.clone())
            .collect::<HashSet<String>>()
    );
    (0..m.fns.len())
        .filter(|&i| m.fns[i].attrs.export.is_some() || routed.contains(&m.fns[i].name))
        .collect()
}

fn summary_deps<'m>(
    m: &'m Module,
    entries: &[usize],
    body: impl Fn(usize) -> &'m Func,
) -> Vec<Vec<usize>> {
    let idx: HashMap<&str, usize> = m
        .fns
        .iter()
        .enumerate()
        .map(|(i, f)| (f.name.as_str(), i))
        .collect();
    let exports = entries;
    let taken: Vec<usize> = m
        .address_taken()
        .iter()
        .filter_map(|f| idx.get(f.name.as_str()).copied())
        .collect();
    (0..m.fns.len())
        .map(|i| {
            let mut d: BTreeSet<usize> = BTreeSet::new();
            for ins in body(i).blocks.iter().flat_map(|b| &b.insts) {
                match &ins.op {
                    Op::Call(c, _) => d.extend(idx.get(c.as_str()).copied()),
                    Op::CallExtern(e, _) if !no_reentry(m, &body(i).name, e) => {
                        d.extend(exports.iter().copied());
                    }
                    Op::CallIndirect(..) => {
                        d.extend(taken.iter().copied());
                        d.extend(exports.iter().copied());
                    }
                    _ => {}
                }
            }
            d.into_iter().collect()
        })
        .collect()
}

/// The strongly connected components of `deps` (Tarjan), each one after every component it
/// depends on: callees before callers.
fn sccs(deps: &[Vec<usize>]) -> Vec<Vec<usize>> {
    let n = deps.len();
    let mut index = vec![usize::MAX; n];
    let mut low = vec![0usize; n];
    let mut on = vec![false; n];
    let mut stack: Vec<usize> = Vec::new();
    let mut out: Vec<Vec<usize>> = Vec::new();
    let mut next = 0usize;
    for root in 0..n {
        if index[root] != usize::MAX {
            continue;
        }
        // (node, next edge to visit)
        let mut work: Vec<(usize, usize)> = vec![(root, 0)];
        index[root] = next;
        low[root] = next;
        next += 1;
        stack.push(root);
        on[root] = true;
        while let Some(&mut (v, ref mut e)) = work.last_mut() {
            if let Some(&w) = deps[v].get(*e) {
                *e += 1;
                if index[w] == usize::MAX {
                    index[w] = next;
                    low[w] = next;
                    next += 1;
                    stack.push(w);
                    on[w] = true;
                    work.push((w, 0));
                } else if on[w] {
                    low[v] = low[v].min(index[w]);
                }
                continue;
            }
            work.pop();
            if let Some(&(u, _)) = work.last() {
                low[u] = low[u].min(low[v]);
            }
            if low[v] == index[v] {
                let mut c = Vec::new();
                loop {
                    let w = stack.pop().expect("tarjan stack");
                    on[w] = false;
                    c.push(w);
                    if w == v {
                        break;
                    }
                }
                // Popped from the stack: the members discovered last (the callees, in a call
                // graph) come first.
                out.push(c);
            }
        }
    }
    out
}

/// The summaries of every function of `mk`, to a fixpoint (§5.6).
///
/// Bottom-up over the call graph's strongly connected components (§14.4 item 13): a function
/// outside a cycle is analysed once, after every function whose summary it reads, and the same
/// dataflow gives its errors when `check` is set. The functions of a cycle are analysed in the
/// order Tarjan's stack gives them (callees first) and then from a worklist: a function is
/// analysed again only when a summary it reads grew. Each growth adds a fact, so the number of
/// analyses is bounded by the component's lattice height; past that bound (a bug) the check
/// fails closed.
///
/// The first version ([`reference_summaries`]) analysed every function again each round and
/// kept the union over rounds. That union can hold a stale read: in an early round a call of a
/// callee whose `writes_through` is not known yet is a deep read, so the caller's summary reads
/// the global it passes; once the callee's summary is known the call is a deep write and the
/// summary writes that global too. Here the callee's summary is final first, so only the
/// write is recorded. A write of a global conflicts wherever a read of it does (§5.5), so the
/// verdicts and errors are the same; `borrowck_shadow.rs` checks both on the corpora.
fn summaries<'m>(mk: &'m Marked, check: bool) -> (Sums<'m>, HashMap<&'m str, Vec<Err>>) {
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
        complete: true,
        shared: crate::check::handler_shared_globals(m),
    };
    let mut errs: HashMap<&'m str, Vec<Err>> = HashMap::new();
    let mf_of = |i: usize| marked.get(m.fns[i].name.as_str()).copied();
    let body = |i: usize| mf_of(i).map_or(&m.fns[i], |x| &x.func);
    let entries = foreign_entries(m);
    let deps = summary_deps(m, &entries, body);
    // Who reads whose summary, for the worklist inside a component.
    let mut rdeps: Vec<Vec<usize>> = vec![Vec::new(); m.fns.len()];
    for (i, ds) in deps.iter().enumerate() {
        for &d in ds {
            rdeps[d].push(i);
        }
    }
    let nglobals = m.globals.len();
    for c in sccs(&deps) {
        let cyclic = c.len() > 1 || deps[c[0]].contains(&c[0]);
        let in_c: HashSet<usize> = c.iter().copied().collect();
        // A summary only grows, and each growth adds at least one fact: a global read, written
        // or accessed atomically, or a parameter in `ties`, `stores_borrowed`, `writes_through`
        // or `atomics_through`, or one of the boundedly many field paths of a parameter's
        // `writes_fields`. So at most
        // `height` growths happen in the component, each re-queuing at most every member; past
        // that bound something is wrong, and the check fails closed.
        let height: usize = c
            .iter()
            .map(|&i| {
                let fields = (MAX_FIELD as usize + 1).pow(FIELD_DEPTH as u32 + 1);
                3 * nglobals + (4 + fields) * m.fns[i].params.len() + 1
            })
            .sum();
        let limit = c.len() * (height + 1);
        let mut queue: std::collections::VecDeque<usize> = c.iter().copied().collect();
        let mut queued: HashSet<usize> = in_c.clone();
        let mut analyses = 0usize;
        while let Some(i) = queue.pop_front() {
            queued.remove(&i);
            analyses += 1;
            if analyses > limit {
                sums.complete = false;
                break;
            }
            // Outside a cycle every summary this analysis reads is final, so the same
            // dataflow also gives the check's errors.
            let ck = check && !cyclic;
            let (s, e) = Fa::new(m, body(i), mf_of(i), &sums, false).run(ck);
            if let Some(e) = e {
                errs.insert(m.fns[i].name.as_str(), e);
            }
            let name = &m.fns[i].name;
            let mut s2 = sums.by_fn[name].clone();
            s2.absorb(&s);
            s2.absorb_params(s);
            if s2 != sums.by_fn[name] {
                sums.by_fn.insert(name.clone(), s2);
                if entries.contains(&i) {
                    sums.foreign = Sums::foreign_of(&entries, m, &sums.by_fn);
                }
                // Every member that reads this summary (through the foreign summary too:
                // the dependencies include it) is analysed again.
                for &j in &rdeps[i] {
                    if in_c.contains(&j) && queued.insert(j) {
                        queue.push_back(j);
                    }
                }
            }
        }
    }
    (sums, errs)
}

/// The summaries as the first version computed them: every function analysed again each round
/// until no summary changes (at most 256 rounds). Kept as the reference for tests
/// ([`reference_check`]); it costs rounds × the whole program.
fn reference_summaries(mk: &Marked) -> Sums<'_> {
    let m = &mk.module;
    let marked: HashMap<&str, &MarkedFunc> =
        mk.funcs.iter().map(|f| (f.func.name.as_str(), f)).collect();
    let entries = foreign_entries(m);
    let mut sums = Sums {
        m,
        by_fn: m
            .fns
            .iter()
            .map(|f| (f.name.clone(), Summary::default()))
            .collect(),
        foreign: Summary::default(),
        complete: false,
        shared: crate::check::handler_shared_globals(m),
    };
    for _ in 0..256 {
        let mut next: HashMap<String, Summary> = HashMap::new();
        for f in &m.fns {
            let mf = marked.get(f.name.as_str()).copied();
            let func = mf.map_or(f, |x| &x.func);
            let s = Fa::new(m, func, mf, &sums, false).summarize();
            let mut s2 = sums.by_fn[&f.name].clone();
            s2.absorb(&s);
            s2.absorb_params(s);
            next.insert(f.name.clone(), s2);
        }
        let foreign = Sums::foreign_of(&entries, m, &next);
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

fn diags(mk: &Marked, sums: &Sums, mut errs: HashMap<&str, Vec<Err>>) -> Vec<Diag> {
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
    let marked: HashMap<&str, &MarkedFunc> =
        mk.funcs.iter().map(|f| (f.func.name.as_str(), f)).collect();
    for mf in &mk.funcs {
        let errs = errs
            .remove(mf.func.name.as_str())
            .unwrap_or_else(|| Fa::new(&mk.module, &mf.func, Some(mf), sums, true).check());
        for e in errs {
            out.push(
                Diag::new("borrow", e.line, format!("{}: {}", mf.func.name, e.msg))
                    .with("rule", e.rule),
            );
        }
    }
    // §5.6, "Generated code is checked": the functions lowering generates (collection methods,
    // drop glue, the text library, a task's `start` and `cancel`) pass the same conflict rule.
    // An error here is a bug of the generator, not of the program, and fails closed all the
    // same; `generated` names the function, since such IR has no source line.
    for f in &mk.module.fns {
        if marked.contains_key(f.name.as_str()) {
            continue;
        }
        let errs = errs
            .remove(f.name.as_str())
            .unwrap_or_else(|| Fa::new(&mk.module, f, None, sums, true).check());
        for e in errs {
            out.push(
                Diag::new(
                    "borrow",
                    e.line,
                    format!("generated function {}: {}", f.name, e.msg),
                )
                .with("rule", e.rule)
                .with("generated", f.name.clone()),
            );
        }
    }
    out.sort_by_key(|d| d.line);
    out
}

/// [`check`] as the first version ran it: [`reference_summaries`], then a fresh analysis of each
/// function for its errors. For tests: [`check`] must give the same diagnostics.
#[doc(hidden)]
pub fn reference_check(mk: &Marked) -> Vec<Diag> {
    let sums = reference_summaries(mk);
    diags(mk, &sums, HashMap::new())
}

/// The summaries of [`reference_check`] (for tests).
#[doc(hidden)]
pub fn reference_summaries_of(mk: &Marked) -> Vec<(String, Summary)> {
    let mut v: Vec<(String, Summary)> = reference_summaries(mk).by_fn.into_iter().collect();
    v.sort_by(|a, b| a.0.cmp(&b.0));
    v
}

/// The IR borrow check of RFC-0013 §5 on a compiled program's marked IR: every error, sorted
/// by line. Each is a `Diag` of kind `borrow` with a `rule` (§9). Empty when it accepts.
pub fn check(mk: &Marked) -> Vec<Diag> {
    let (sums, errs) = summaries(mk, true);
    diags(mk, &sums, errs)
}

/// The pointer-typed values of the marked function `name` (for §8.1's agreement test, which
/// asks whether a value `keep_across_await` lost is a pointer).
#[doc(hidden)]
pub fn pointer_values_of(mk: &Marked, name: &str) -> BTreeSet<String> {
    let (sums, _) = summaries(mk, false);
    let Some(mf) = mk.funcs.iter().find(|f| f.func.name == name) else {
        return BTreeSet::new();
    };
    let fa = Fa::new(&mk.module, &mf.func, Some(mf), &sums, false);
    fa.ty
        .iter()
        .filter(|(_, t)| matches!(t, Ty::Ptr { .. }))
        .map(|(v, _)| v.to_string())
        .collect()
}

/// For §8.1's agreement test, per lost pointer (issue #181 item 2): the values of the marked
/// function `name` that are a loan the check finds live across a `suspend`
/// (`a2_borrow_across_await`), each under the name it has once the markers are erased, which is
/// how `keep_across_await` names what it loses.
#[doc(hidden)]
pub fn a2_loans_of(mk: &Marked, name: &str) -> BTreeSet<String> {
    let (sums, _) = summaries(mk, false);
    let Some(mf) = mk.funcs.iter().find(|f| f.func.name == name) else {
        return BTreeSet::new();
    };
    let ren = bc::erase(&mut mf.func.clone());
    let (_, a2) = Fa::new(&mk.module, &mf.func, Some(mf), &sums, true).check_a2();
    a2.into_iter()
        .map(|v| ren.get(&v).cloned().unwrap_or(v))
        .collect()
}

/// The summary of each function (for tests and `oir dump --markers`).
pub fn summaries_of(mk: &Marked) -> Vec<(String, Summary)> {
    let (s, _) = summaries(mk, false);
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
            rewrite: Default::default(),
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

    /// A module of IR text with no marked function: every function is checked as generated
    /// code is (§5.6).
    fn unmarked(src: &str) -> Marked {
        Marked {
            module: crate::parse::parse(src).unwrap_or_else(|d| panic!("{}", d.to_json())),
            funcs: Vec::new(),
        }
    }

    fn rules(e: &[Diag]) -> Vec<(String, Option<String>)> {
        let get = |d: &Diag, k: &str| {
            d.extra
                .iter()
                .find(|(x, _)| *x == k)
                .map(|(_, v)| v.clone())
        };
        e.iter()
            .map(|d| (get(d, "rule").unwrap(), get(d, "generated")))
            .collect()
    }

    /// §5.6, "Generated code is checked": the shapes the generator had before stage 3, as IR.
    /// `swap` kept two element pointers of one buffer across a write through either; `insert`
    /// kept the address of the map's entries across `reserve_total(%m, …)`; `place` took the
    /// map as `&mut` beside a key inside it. Each is a conflict in the generated function, and
    /// the shape the generator emits now is accepted.
    #[test]
    fn errors_inside_generated_functions_are_reported() {
        let swap = |held: bool| {
            let again = if held {
                ""
            } else {
                "    %q2 = elem.addr %v, %j\n"
            };
            let q = if held { "%q" } else { "%q2" };
            format!(
                "onuri.ir 0
fn @FixedVec<u32, 4>.swap(%v: ptr<[u32; 4], private>, %i: u32, %j: u32) -> unit {{
  ^entry:
    %t = stack.alloc u32
    %p = elem.addr %v, %i
    %x = load %p
    store %t, %x
    %q = elem.addr %v, %j
    %y = load %q
    store %p, %y
{again}    %z = load %t
    store {q}, %z
    ret
}}
"
            )
        };
        let e = check(&unmarked(&swap(true)));
        assert_eq!(
            rules(&e),
            vec![(
                "borrow_conflict".to_string(),
                Some("@FixedVec<u32, 4>.swap".to_string())
            )],
            "{e:?}"
        );
        let e = check(&unmarked(&swap(false)));
        assert!(e.is_empty(), "{e:?}");

        // A callee that writes through its parameter, and a caller that keeps an address
        // under the same parameter across the call, or passes one beside it.
        let caller = |body: &str| {
            format!(
                "onuri.ir 0
fn @grow(%m: ptr<[u32; 4], private>) -> unit {{
  ^entry:
    %z = const u32 0
    %p = elem.addr %m, %z
    store %p, %z
    ret
}}
fn @place(%m: ptr<[u32; 4], private>, %k: ptr<u32, private>) -> unit {{
  ^entry:
    %z = const u32 0
    %p = elem.addr %m, %z
    %x = load %k
    store %p, %x
    ret
}}
fn @insert(%m: ptr<[u32; 4], private>) -> u32 {{
  ^entry:
    %one = const u32 1
{body}}}
"
            )
        };
        let held = caller(
            "    %e = elem.addr %m, %one
    call @grow(%m)
    %x = load %e
    ret %x
",
        );
        let e = check(&unmarked(&held));
        assert_eq!(
            rules(&e),
            vec![("borrow_conflict".to_string(), Some("@insert".to_string()))],
            "{e:?}"
        );
        let again = caller(
            "    call @grow(%m)
    %e = elem.addr %m, %one
    %x = load %e
    ret %x
",
        );
        assert!(check(&unmarked(&again)).is_empty());
        let beside = caller(
            "    %e = elem.addr %m, %one
    call @place(%m, %e)
    ret %one
",
        );
        let e = check(&unmarked(&beside));
        assert!(
            rules(&e).contains(&(
                "borrow_conflict_args".to_string(),
                Some("@insert".to_string())
            )),
            "{e:?}"
        );
        // The first version's pipeline reports the same.
        for src in [swap(true), swap(false), held, again, beside] {
            let mk = unmarked(&src);
            let f: Vec<String> = check(&mk).iter().map(Diag::to_json).collect();
            let r: Vec<String> = reference_check(&mk).iter().map(Diag::to_json).collect();
            assert_eq!(f, r);
        }
    }

    /// E8 (§8.3.1) on IR: `@G` is touched by an interrupt handler and by `@main`. A pointer
    /// into it that is formed inside the critical section and read after the section's exit is
    /// `e8_borrow_outlives_critical`; read before the exit, or used after it only as the pointer
    /// of an atomic access (§8.3.4), it is accepted; and a global no handler touches is not
    /// shared. (`check::check` rejects the first form as a plain access outside `critical`
    /// too; the frontend never emits it.)
    #[test]
    fn a_loan_on_a_handler_shared_global_ends_with_its_critical_section() {
        let prog = |main: &str| {
            format!(
                "onuri.ir 0
global @G: [u32; 4] = 0
global @L: [u32; 4] = 0
handler(interrupt(1))
fn @irq() -> unit {{
  ^entry:
    critical.enter
    %g = global.addr @G
    %z = const u32 0
    %p = elem.addr %g, %z
    store %p, %z
    critical.exit
    ret
}}
entry
fn @main() -> u32 {{
  ^entry:
    %z = const u32 0
{main}}}
"
            )
        };
        let e8 = |main: &str| {
            let mk = unmarked(&prog(main));
            let e = check(&mk);
            let r: Vec<String> = reference_check(&mk).iter().map(Diag::to_json).collect();
            assert_eq!(e.iter().map(Diag::to_json).collect::<Vec<_>>(), r);
            rules(&e).into_iter().map(|(r, _)| r).collect::<Vec<_>>()
        };
        // Read after the exit.
        assert_eq!(
            e8("    critical.enter
    %g = global.addr @G
    %p = elem.addr %g, %z
    critical.exit
    %x = load %p
    ret %x
"),
            vec!["e8_borrow_outlives_critical"]
        );
        // Read inside the section.
        assert!(
            e8("    critical.enter
    %g = global.addr @G
    %p = elem.addr %g, %z
    %x = load %p
    critical.exit
    ret %x
")
            .is_empty()
        );
        // Only the inner exit of a nested section passed: interrupts are still masked.
        assert!(
            e8("    critical.enter
    critical.enter
    %g = global.addr @G
    %p = elem.addr %g, %z
    critical.exit
    %x = load %p
    critical.exit
    ret %x
")
            .is_empty()
        );
        // An atomic access after the exit (§8.3.4).
        assert!(
            e8("    critical.enter
    %g = global.addr @G
    %p = elem.addr %g, %z
    critical.exit
    %x = atomic.load %p, relaxed, system
    ret %x
")
            .is_empty()
        );
        // A global the handler never touches.
        assert!(
            e8("    critical.enter
    %g = global.addr @L
    %p = elem.addr %g, %z
    critical.exit
    %x = load %p
    ret %x
")
            .is_empty()
        );
        // On one path only: the loan is live at the exit when the read may follow it.
        assert_eq!(
            e8("    critical.enter
    %g = global.addr @G
    %p = elem.addr %g, %z
    %c = load %p
    critical.exit
    %b = eq %c, %z
    cond_br %b, ^a, ^b
  ^a:
    %x = load %p
    ret %x
  ^b:
    ret %z
"),
            vec!["e8_borrow_outlives_critical"]
        );
    }

    /// §5.9 as ADR-0036 reads it. IR text has no struct types, and a length is a field of a
    /// collection's header, so each case is an edit of a function the generator emitted: the
    /// rules of the IR check on the program after `edit` changed generated function `func`.
    fn len_rules(src: &str, func: &str, edit: impl FnOnce(&mut Func)) -> Vec<String> {
        let mut mk = bc::compile_marked(src, crate::front::Candidate::A)
            .unwrap_or_else(|d| panic!("{}", d.to_json()));
        assert!(check(&mk).is_empty(), "the program as generated passes");
        edit(mk.module.fns.iter_mut().find(|f| f.name == func).unwrap());
        let e = check(&mk);
        for d in &e {
            let generated = d.extra.iter().find(|(k, _)| *k == "generated");
            assert_eq!(generated.map(|(_, v)| v.as_str()), Some(func), "{d:?}");
        }
        rules(&e).into_iter().map(|(r, _)| r).collect()
    }

    /// (block, instruction) of the first instruction of `f` that `pick` accepts.
    fn find_inst(f: &Func, pick: impl Fn(&Func, &crate::ir::Inst) -> bool) -> (usize, usize) {
        for (b, bl) in f.blocks.iter().enumerate() {
            for (k, i) in bl.insts.iter().enumerate() {
                if pick(f, i) {
                    return (b, k);
                }
            }
        }
        panic!("no such instruction in {}", f.name);
    }

    /// Whether `i` stores to field 1 of the receiver (a `Vec`'s length).
    fn stores_len(f: &Func, i: &crate::ir::Inst) -> bool {
        let Op::Store(p, _) = &i.op else { return false };
        f.blocks
            .iter()
            .flat_map(|b| &b.insts)
            .any(|d| d.dest.as_deref() == Some(p.as_str()) && matches!(&d.op, Op::FieldAddr(_, 1)))
    }

    const LEN_SRC: &str = "extern fn output(v: u32);
global var LOG: u32 = 0;
#[drop(close)] resource struct Conn { id: u32 }
fn close(c: Conn) { LOG = c.id; }
#[drop(quiet)] resource struct Mute { id: u32 }
fn quiet(c: Mute) { }
#[entry] fn main() -> u32 {
    var v: Vec<u32> = Vec::new();
    v.push(1); v.push(2);
    v.swap(0, 1);
    let a = v.pop();
    v.truncate(1);
    var c: Vec<Conn> = Vec::new();
    c.push(Conn { id: 1 }); c.push(Conn { id: 2 });
    c.truncate(0);
    var q: Vec<Mute> = Vec::new();
    q.push(Mute { id: 1 });
    q.truncate(0);
    return v.len();
}";

    /// The function's own store (issue #174). The generated `pop` loads the length, stores
    /// the length minus one and then moves out the slot at that index with no check: the
    /// stored value is derived from the load, so the loan goes on. Storing any other value
    /// there while the loaded length still bounds the access ends it; the same store after
    /// the access does not.
    #[test]
    fn a_length_loan_and_the_functions_own_store() {
        let conflict = vec!["length_loan_conflict".to_string()];
        let pop = "@Vec<u32>.pop";
        assert!(len_rules(LEN_SRC, pop, |_| {}).is_empty());
        // Store a constant of the block instead of `len - 1`.
        let to_const = |f: &mut Func| {
            let (b, k) = find_inst(f, stores_len);
            let c = f.blocks[b].insts[..k]
                .iter()
                .find(|i| matches!(i.op, Op::Const(..)))
                .and_then(|i| i.dest.clone())
                .unwrap();
            let Op::Store(_, v) = &mut f.blocks[b].insts[k].op else {
                unreachable!()
            };
            *v = c;
            (b, k)
        };
        assert_eq!(
            len_rules(LEN_SRC, pop, |f| {
                to_const(f);
            }),
            conflict
        );
        // The same store moved to the end of the block, after the slot was read.
        let moved = |f: &mut Func| {
            let (b, k) = to_const(f);
            let st = f.blocks[b].insts.remove(k);
            f.blocks[b].insts.push(st);
        };
        assert!(len_rules(LEN_SRC, pop, moved).is_empty());
    }

    /// A callee: the generated `push` keeps the length it loaded across `grow`, which writes
    /// the buffer and the capacity. With a callee that writes the length in its place
    /// (`truncate`) the loan is ended.
    #[test]
    fn a_length_loan_and_a_callee() {
        let push = "@Vec<u32>.push";
        assert!(len_rules(LEN_SRC, push, |_| {}).is_empty());
        let shrink = |f: &mut Func| {
            let (b, k) = find_inst(
                f,
                |_, i| matches!(&i.op, Op::Call(c, _) if c.ends_with(".grow")),
            );
            let Op::Call(c, args) = &mut f.blocks[b].insts[k].op else {
                unreachable!()
            };
            *c = "@Vec<u32>.truncate".to_string();
            args.truncate(2);
            f.blocks[b].insts[k].dest = None;
        };
        assert_eq!(
            len_rules(LEN_SRC, push, shrink),
            vec!["length_loan_conflict".to_string()]
        );
    }

    /// A destructor (§7.2 rule 2): the receiver of a generated collection method may be a
    /// whole global, which the caller's rule B does not protect (ADR-0023 decision 4). The
    /// generated `truncate` reads the length again in each round. An access after the
    /// destructor call at an index from the length read before it is rejected when the
    /// destructor may change a global by name, and not when it cannot.
    #[test]
    fn a_length_loan_and_a_destructor_in_a_generated_method() {
        let stale = |f: &mut Func| {
            let (b, k) = find_inst(f, |_, i| matches!(i.op, Op::ElemAddr(..)));
            let mut again = f.blocks[b].insts[k].clone();
            again.dest = Some("%stale".to_string());
            let call = f.blocks[b]
                .insts
                .iter()
                .position(|i| matches!(i.op, Op::Call(..)))
                .unwrap();
            assert!(call > k);
            f.blocks[b].insts.insert(call + 1, again);
        };
        assert_eq!(
            len_rules(LEN_SRC, "@Vec<Conn>.truncate", stale),
            vec!["length_loan_conflict".to_string()]
        );
        assert!(len_rules(LEN_SRC, "@Vec<Mute>.truncate", stale).is_empty());
    }

    /// Across a call with no source signature, a length loan is ended only by the fields the
    /// callee's summary says it writes: the generated `push` keeps the length it loaded across
    /// `grow`, which writes the buffer and the capacity.
    #[test]
    fn a_generated_callee_ends_only_the_length_loans_on_the_fields_it_writes() {
        let mk = bc::compile_marked(LEN_SRC, crate::front::Candidate::A).unwrap();
        assert!(check(&mk).is_empty());
        let (sums, _) = summaries(&mk, false);
        let fields = |f: &str| sums.by_fn[f].writes_fields.get(&0).cloned();
        assert_eq!(
            fields("@Vec<u32>.grow"),
            Some(BTreeSet::from([vec![0], vec![2]])),
            "the buffer and the capacity"
        );
        assert_eq!(
            fields("@Vec<u32>.truncate"),
            Some(BTreeSet::from([vec![1]]))
        );
        assert_eq!(
            fields("@Vec<u32>.push"),
            Some(BTreeSet::from([vec![0], vec![1], vec![2]]))
        );
    }

    // --- Review of #186 (ADR-0036, "Review round 1"). ---

    /// The errors of the IR check on `src` after `add` made a new function from the module's.
    /// Each error must be in that function.
    fn len_errs_added(src: &str, add: impl FnOnce(&Module) -> Func) -> Vec<Diag> {
        let mut mk = bc::compile_marked(src, crate::front::Candidate::A)
            .unwrap_or_else(|d| panic!("{}", d.to_json()));
        assert!(check(&mk).is_empty(), "the program as generated passes");
        let f = add(&mk.module);
        let name = f.name.clone();
        mk.module.fns.push(f);
        let e = check(&mk);
        for d in &e {
            let generated = d.extra.iter().find(|(k, _)| *k == "generated");
            assert_eq!(
                generated.map(|(_, v)| v.as_str()),
                Some(name.as_str()),
                "{d:?}"
            );
        }
        e
    }

    fn all_length(e: &[Diag]) -> bool {
        !e.is_empty() && rules(e).iter().all(|(r, _)| r == "length_loan_conflict")
    }

    fn u32c(dest: &str, v: i128) -> crate::ir::Inst {
        crate::ir::Inst {
            dest: Some(dest.to_string()),
            op: Op::Const(
                Ty::Int {
                    signed: false,
                    bits: 32,
                },
                crate::ir::Lit::Int(v),
            ),
            line: 0,
        }
    }

    fn void(op: Op) -> crate::ir::Inst {
        crate::ir::Inst {
            dest: None,
            op,
            line: 0,
        }
    }

    fn named(dest: &str, op: Op) -> crate::ir::Inst {
        crate::ir::Inst {
            dest: Some(dest.to_string()),
            op,
            line: 0,
        }
    }

    /// H1 of the review. The shape `truncate` had before #71, which §5.9 says "is rejected":
    /// the length is read once, a loop takes its counter from a stack slot and only
    /// *compares* it with that length, each element is dropped where it lies, and the length
    /// is stored at the end. The first version of the rule found no loan there (the index is
    /// loaded from a stack slot, and a length used in a comparison "is no loan"), so with a
    /// receiver that is a global and a destructor that pops it, an element was dropped twice.
    /// Today's drop glue has exactly this loop, so the shape is made from it: as a method of
    /// the collection it is rejected, with and without the final store; as the drop glue it
    /// is, and with a destructor that changes no global, it is accepted.
    #[test]
    fn a_length_compared_with_a_slot_counter_is_a_loan_across_a_destructor() {
        let as_method = |elem: &str, store_len: bool| {
            let elem = elem.to_string();
            move |m: &Module| {
                let mut f = m.func(&format!("@drop.Vec<{elem}>")).unwrap().clone();
                f.name = format!("@Vec<{elem}>.truncate_as_before_71");
                if store_len {
                    // `store self.len, 0` in place of the buffer's free.
                    for b in &mut f.blocks {
                        if let Some(k) =
                            b.insts.iter().position(|i| matches!(i.op, Op::HeapFree(_)))
                        {
                            b.insts.splice(
                                k..=k,
                                [
                                    u32c("%old.z", 0),
                                    named("%old.p", Op::FieldAddr("%v".into(), 1)),
                                    void(Op::Store("%old.p".into(), "%old.z".into())),
                                ],
                            );
                        }
                    }
                }
                f
            }
        };
        for store_len in [true, false] {
            let e = len_errs_added(LEN_SRC, as_method("Conn", store_len));
            assert!(all_length(&e), "{e:?}");
            // The length read once is live across the destructor call, through the
            // comparison with the counter.
            assert!(
                e.iter().any(|d| d.msg.contains("the length read at")
                    && d.msg
                        .contains("may run code that changes the collection by name")),
                "{e:?}"
            );
            // A destructor that changes no global cannot reach the receiver.
            assert!(len_errs_added(LEN_SRC, as_method("Mute", store_len)).is_empty());
        }
    }

    /// The other half of H1: drop glue is covered by what makes it safe. Drop glue keeps the
    /// length it read across the destructors it calls, which is sound because its parameter is
    /// its own: no name reaches it. A generated collection method, whose receiver may be a
    /// global, therefore never hands a pointer into the receiver to drop glue or a destructor
    /// that may change a global (the generators move the element out first).
    #[test]
    fn a_method_does_not_hand_the_receivers_storage_to_drop_glue() {
        let in_place = |f: &mut Func| {
            let (b, k) = find_inst(f, |_, i| matches!(i.op, Op::ElemAddr(..)));
            let p = f.blocks[b].insts[k].dest.clone().unwrap();
            let c = f.blocks[b]
                .insts
                .iter()
                .position(|i| matches!(&i.op, Op::Call(c, _) if !c.starts_with("@Vec<")))
                .unwrap();
            let Op::Call(_, args) = &mut f.blocks[b].insts[c].op else {
                unreachable!()
            };
            args[0] = p;
        };
        let e = len_rules(LEN_SRC, "@Vec<Conn>.truncate", in_place);
        assert_eq!(e, vec!["length_loan_conflict".to_string()]);
        assert!(len_rules(LEN_SRC, "@Vec<Mute>.truncate", in_place).is_empty());
    }

    /// The length is lowered before the destructor runs (§7.2 rule 2), and a store of a length
    /// is a use of the length it was computed from: with the store moved behind the destructor
    /// call, the length read before the call is live across it.
    #[test]
    fn a_length_stored_after_a_destructor_is_a_loan_across_it() {
        let later = |f: &mut Func| {
            let (b, k) = find_inst(f, stores_len);
            let st = f.blocks[b].insts.remove(k);
            let c = f.blocks[b]
                .insts
                .iter()
                .position(|i| matches!(&i.op, Op::Call(c, _) if !c.starts_with("@Vec<")))
                .unwrap();
            assert!(c >= k);
            f.blocks[b].insts.insert(c + 1, st);
        };
        assert_eq!(
            len_rules(LEN_SRC, "@Vec<Conn>.truncate", later),
            vec!["length_loan_conflict".to_string()]
        );
        assert!(len_rules(LEN_SRC, "@Vec<Mute>.truncate", later).is_empty());
    }

    /// H2 of the review. A `bounds.check` justifies an access in a later block when it
    /// dominates it. `swap` checks both indices in its entry block and takes the elements'
    /// addresses in the `if i != j` block; a shrinking call or store at the top of that block
    /// was accepted, because the walk for the check looked only inside the access's block and
    /// then found nothing to protect. The same store before the length is read is accepted.
    #[test]
    fn a_bounds_check_in_a_dominating_block_holds_its_length() {
        let swap = "@Vec<u32>.swap";
        assert!(len_rules(LEN_SRC, swap, |_| {}).is_empty());
        let access_block = |f: &Func| {
            let (b, _) = find_inst(f, |_, i| matches!(i.op, Op::ElemAddr(..)));
            assert!(
                b != 0
                    && f.blocks[0]
                        .insts
                        .iter()
                        .any(|i| matches!(i.op, Op::BoundsCheck(..))),
                "the checks are in the entry block, the accesses are not"
            );
            b
        };
        let call = |f: &mut Func| {
            let b = access_block(f);
            f.blocks[b].insts.splice(
                0..0,
                [
                    u32c("%h2.z", 0),
                    void(Op::Call(
                        "@Vec<u32>.truncate".into(),
                        vec!["%v".into(), "%h2.z".into()],
                    )),
                ],
            );
        };
        let store_at = |f: &mut Func, b: usize, k: usize| {
            f.blocks[b].insts.splice(
                k..k,
                [
                    u32c("%h2.z", 0),
                    named("%h2.p", Op::FieldAddr("%v".into(), 1)),
                    void(Op::Store("%h2.p".into(), "%h2.z".into())),
                ],
            );
        };
        let conflict = vec!["length_loan_conflict".to_string()];
        assert_eq!(len_rules(LEN_SRC, swap, call), conflict);
        assert_eq!(
            len_rules(LEN_SRC, swap, |f| {
                let b = access_block(f);
                store_at(f, b, 0);
            }),
            conflict
        );
        // Before the length is read (after the slots of the entry block).
        assert!(
            len_rules(LEN_SRC, swap, |f| {
                let k = f.blocks[0]
                    .insts
                    .iter()
                    .position(|i| !matches!(i.op, Op::StackAlloc(_)))
                    .unwrap();
                store_at(f, 0, k);
            })
            .is_empty()
        );
    }

    /// The same across the block split of a text range: `&f.as_str()[a..b]` checks its bounds
    /// against the string's length, calls `@text.range_ok`, and takes the address in the block
    /// after the test of its result. A store to the length at the top of that block is
    /// rejected; the program as lowered is accepted.
    #[test]
    fn a_text_range_check_holds_the_length_across_its_block_split() {
        let src = "extern fn output(v: u32);
#[entry] fn main() -> u32 {
    var f: FixedString<8> = FixedString::new();
    let _ = f.push_str(\"abcd\");
    let s = &f.as_str()[1..3];
    return s.byte_len();
}";
        let mut mk = bc::compile_marked(src, crate::front::Candidate::A)
            .unwrap_or_else(|d| panic!("{}", d.to_json()));
        assert!(check(&mk).is_empty(), "the program as lowered passes");
        let main = mk
            .funcs
            .iter_mut()
            .find(|f| f.func.name.starts_with("@main"))
            .unwrap();
        let f = &mut main.func;
        // The range's checks, `@text.range_ok` (whose second argument is the loaded length),
        // and the first access after it, in another block.
        let (cb, ck) = find_inst(
            f,
            |_, i| matches!(&i.op, Op::Call(c, _) if c == "@text.range_ok"),
        );
        let Op::Call(_, args) = f.blocks[cb].insts[ck].op.clone() else {
            unreachable!()
        };
        let lenp = f
            .blocks
            .iter()
            .flat_map(|b| &b.insts)
            .find_map(|d| match &d.op {
                Op::Load(p) if d.dest.as_deref() == Some(args[1].as_str()) => Some(p.clone()),
                _ => None,
            })
            .unwrap();
        assert!(
            f.blocks[cb].insts[..ck]
                .iter()
                .any(|i| matches!(i.op, Op::BoundsCheck(..))),
            "the checks are in the block of the range test"
        );
        let eb = (cb + 1..f.blocks.len())
            .find(|b| {
                f.blocks[*b]
                    .insts
                    .iter()
                    .any(|i| matches!(i.op, Op::ElemAddr(..)))
            })
            .expect("the access is in a later block");
        let line = f.blocks[eb].insts[0].line;
        let mut z = u32c("%h2.z", 0);
        z.line = line;
        let mut st = void(Op::Store(lenp, "%h2.z".into()));
        st.line = line;
        f.blocks[eb].insts.splice(0..0, [z, st]);
        let e = check(&mk);
        assert!(all_length(&e), "{e:?}");
    }

    /// A check drops the lengths its index was computed from only when its bound is a length
    /// of the collection accessed (review of #186). `pop` with `store len, <a constant>` before
    /// the slot is read is rejected; adding `bounds.check last, 1048576` in front of the
    /// access made the first version accept it. A check against the length read again after
    /// the store is a real one, and is accepted.
    #[test]
    fn a_check_against_another_bound_does_not_end_a_length_loan() {
        let pop = "@Vec<u32>.pop";
        let to_const = |f: &mut Func| {
            let (b, k) = find_inst(f, stores_len);
            f.blocks[b].insts.insert(k, u32c("%nb.c", 7));
            let Op::Store(_, v) = &mut f.blocks[b].insts[k + 1].op else {
                unreachable!()
            };
            *v = "%nb.c".into();
        };
        // (block, instruction, index) of the access.
        let access = |f: &Func| {
            let (b, k) = find_inst(f, |_, i| matches!(i.op, Op::ElemAddr(..)));
            let Op::ElemAddr(_, x) = &f.blocks[b].insts[k].op else {
                unreachable!()
            };
            (b, k, x.clone())
        };
        let conflict = vec!["length_loan_conflict".to_string()];
        assert_eq!(len_rules(LEN_SRC, pop, to_const), conflict);
        let any_bound = |f: &mut Func| {
            to_const(f);
            let (b, k, x) = access(f);
            f.blocks[b].insts.splice(
                k..k,
                [
                    u32c("%nb.big", 1 << 20),
                    void(Op::BoundsCheck(x, "%nb.big".into())),
                ],
            );
        };
        assert_eq!(len_rules(LEN_SRC, pop, any_bound), conflict);
        // The same check in the function as generated changes nothing.
        assert!(
            len_rules(LEN_SRC, pop, |f| {
                let (b, k, x) = access(f);
                f.blocks[b].insts.splice(
                    k..k,
                    [
                        u32c("%nb.big", 1 << 20),
                        void(Op::BoundsCheck(x, "%nb.big".into())),
                    ],
                );
            })
            .is_empty()
        );
        // Checked against the length of this collection, read after the store.
        let real_bound = |f: &mut Func| {
            to_const(f);
            let (b, k, x) = access(f);
            f.blocks[b].insts.splice(
                k..k,
                [
                    named("%nb.p", Op::FieldAddr("%v".into(), 1)),
                    named("%nb.len", Op::Load("%nb.p".into())),
                    void(Op::BoundsCheck(x, "%nb.len".into())),
                ],
            );
        };
        assert!(len_rules(LEN_SRC, pop, real_bound).is_empty());
    }

    /// The function's own store keeps a length loan only when it stores the loaded length
    /// moved by constants, which is all the generators do (`len - 1`). `len - len` is
    /// "derived from the load" and is zero: the first version accepted it.
    #[test]
    fn the_own_store_exemption_is_the_loaded_length_moved_by_a_constant() {
        let pop = "@Vec<u32>.pop";
        let stored = |f: &Func| {
            let (b, k) = find_inst(f, stores_len);
            let Op::Store(_, v) = &f.blocks[b].insts[k].op else {
                unreachable!()
            };
            (b, k, v.clone())
        };
        // As generated: `len - 1`, a `sub` of the load and a constant.
        let mk = bc::compile_marked(LEN_SRC, crate::front::Candidate::A).unwrap();
        let f = mk.module.func(pop).unwrap();
        let (_, _, v) = stored(f);
        let def = f
            .blocks
            .iter()
            .flat_map(|b| &b.insts)
            .find(|i| i.dest.as_deref() == Some(v.as_str()))
            .unwrap();
        let Op::Bin(crate::ir::BinOp::Sub, _, len, one) = &def.op else {
            panic!("{def:?}")
        };
        let (len, one) = (len.clone(), one.clone());
        let with = |op: crate::ir::BinOp, a: &str, b: &str| {
            let (a, b) = (a.to_string(), b.to_string());
            move |f: &mut Func| {
                let (bi, k, _) = stored(f);
                f.blocks[bi].insts.insert(
                    k,
                    named("%os.v", Op::Bin(op, Some(crate::ir::Overflow::Wrap), a, b)),
                );
                let Op::Store(_, v) = &mut f.blocks[bi].insts[k + 1].op else {
                    unreachable!()
                };
                *v = "%os.v".into();
            }
        };
        let conflict = vec!["length_loan_conflict".to_string()];
        use crate::ir::BinOp::{Mul, Sub};
        assert_eq!(len_rules(LEN_SRC, pop, with(Sub, &len, &len)), conflict);
        assert_eq!(len_rules(LEN_SRC, pop, with(Mul, &len, &len)), conflict);
        // Two constants down: still the loaded length moved by constants.
        assert!(len_rules(LEN_SRC, pop, with(Sub, &v, &one)).is_empty());
    }

    /// Found by the mutation mode (ADR-0036 decision 6). A generated function has no source
    /// signature to be checked against: the call side table gives the kind its method has in
    /// the language. A `&self` method whose body writes through `self` (here a store put into
    /// `Map.find`, which `contains_key` calls) was accepted, and the tracker faulted with a
    /// write through the caller's shared loan. The call now is the write its callee's summary
    /// says it is.
    #[test]
    fn a_generated_reader_that_writes_is_a_write_at_its_call() {
        let src = "extern fn output(v: u32);
#[entry] fn main() -> u32 {
    var m: Map<u32, u32> = Map::new();
    let k = 1u32;
    let s = &m;
    if s.contains_key(&k) { return 1; }
    return s.len();
}";
        let mut mk = bc::compile_marked(src, crate::front::Candidate::A)
            .unwrap_or_else(|d| panic!("{}", d.to_json()));
        assert!(check(&mk).is_empty(), "the program as generated passes");
        let find = mk
            .module
            .fns
            .iter_mut()
            .find(|f| f.name == "@Map<u32, u32>.find")
            .unwrap();
        let k = find.blocks[0]
            .insts
            .iter()
            .position(|i| !matches!(i.op, Op::StackAlloc(_)))
            .unwrap();
        find.blocks[0].insts.splice(
            k..k,
            [
                u32c("%w.z", 0),
                named("%w.p", Op::FieldAddr("%m".into(), 2)),
                void(Op::Store("%w.p".into(), "%w.z".into())),
            ],
        );
        let e = check(&mk);
        assert!(!e.is_empty(), "a write through `&self` is accepted");
        assert!(e.iter().all(|d| d.msg.contains("contains_key")), "{e:?}");
    }

    /// E8's exit rule (§8.3.1) on IR, for the four tests below (the cases the review of #178
    /// asked for, issue #181 item 4): `@G` is touched by an interrupt handler `@irq` and by
    /// `@main`, whose bodies after `%z = const u32 0` are `irq` and `main`. Gives each error's
    /// rule and function, after checking that the reference pipeline reports the same.
    fn e8_exit(irq: &str, main: &str) -> Vec<(String, String)> {
        let mk = unmarked(&format!(
            "onuri.ir 0
global @G: [u32; 4] = 0
handler(interrupt(1))
fn @irq() -> unit {{
  ^entry:
    %z = const u32 0
{irq}}}
entry
fn @main() -> u32 {{
  ^entry:
    %z = const u32 0
{main}}}
"
        ));
        let e = check(&mk);
        let r: Vec<String> = reference_check(&mk).iter().map(Diag::to_json).collect();
        assert_eq!(e.iter().map(Diag::to_json).collect::<Vec<_>>(), r);
        e.iter()
            .map(|d| {
                let f = d.msg.split(':').next().unwrap().to_string();
                (rules(std::slice::from_ref(d))[0].0.clone(), f)
            })
            .collect()
    }

    /// A handler that touches `@G` inside its own section and keeps nothing.
    const E8_IRQ: &str = "    critical.enter
    %g = global.addr @G
    %p = elem.addr %g, %z
    store %p, %z
    critical.exit
    ret
";

    fn e8_outlives(f: &str) -> Vec<(String, String)> {
        vec![("e8_borrow_outlives_critical".to_string(), f.to_string())]
    }

    /// E8's exit rule: a pointer stored to a slot inside the section, loaded and read after
    /// the exit, outlives the section; loaded and read inside it, nothing does.
    #[test]
    fn e8_exit_rule_a_pointer_stored_and_loaded_again_after_the_exit() {
        assert_eq!(
            e8_exit(
                E8_IRQ,
                "    %s = stack.alloc ptr<u32, private>
    critical.enter
    %g = global.addr @G
    %p = elem.addr %g, %z
    store %s, %p
    critical.exit
    %q = load %s
    %x = load %q
    ret %x
"
            ),
            e8_outlives("generated function @main")
        );
        assert!(
            e8_exit(
                E8_IRQ,
                "    %s = stack.alloc ptr<u32, private>
    critical.enter
    %g = global.addr @G
    %p = elem.addr %g, %z
    store %s, %p
    %q = load %s
    %x = load %q
    critical.exit
    ret %x
"
            )
            .is_empty()
        );
    }

    /// E8's exit rule: a write after the exit through a pointer formed inside the section.
    #[test]
    fn e8_exit_rule_a_write_after_the_exit() {
        assert_eq!(
            e8_exit(
                E8_IRQ,
                "    critical.enter
    %g = global.addr @G
    %p = elem.addr %g, %z
    critical.exit
    store %p, %z
    ret %z
"
            ),
            e8_outlives("generated function @main")
        );
    }

    /// E8's exit rule with an exit inside a loop. Each iteration with its own section and
    /// pointer is accepted; a pointer formed in an earlier section and read in each
    /// iteration's is live at every exit the back edge follows.
    #[test]
    fn e8_exit_rule_an_exit_inside_a_loop() {
        assert!(
            e8_exit(
                E8_IRQ,
                "    br ^head
  ^head:
    critical.enter
    %g = global.addr @G
    %p = elem.addr %g, %z
    %c = load %p
    critical.exit
    %b = eq %c, %z
    cond_br %b, ^out, ^head
  ^out:
    ret %c
"
            )
            .is_empty()
        );
        assert_eq!(
            e8_exit(
                E8_IRQ,
                "    critical.enter
    %g = global.addr @G
    %p = elem.addr %g, %z
    br ^head
  ^head:
    %c = load %p
    critical.exit
    %b = eq %c, %z
    cond_br %b, ^out, ^again
  ^again:
    critical.enter
    br ^head
  ^out:
    ret %c
"
            ),
            e8_outlives("generated function @main")
        );
    }

    /// E8's exit rule on the handler side ("the handler side is the same rule"): a pointer the
    /// handler forms in its own section and uses after it.
    #[test]
    fn e8_exit_rule_the_handler_side() {
        assert_eq!(
            e8_exit(
                "    critical.enter
    %g = global.addr @G
    %p = elem.addr %g, %z
    critical.exit
    %x = load %p
    store %p, %x
    ret
",
                "    critical.enter
    %g = global.addr @G
    %p = elem.addr %g, %z
    %x = load %p
    critical.exit
    ret %x
"
            ),
            e8_outlives("generated function @irq")
        );
    }

    /// Issue #181 item 4: when the section depths cannot be computed (an exit with no enter),
    /// E8's exit rule has nothing to work from. The check then fails closed instead of running
    /// with the rule off. (`check::check` rejects such a module before any back end.)
    #[test]
    fn unbalanced_critical_sections_fail_closed() {
        let mk = unmarked(
            "onuri.ir 0
global @G: [u32; 4] = 0
handler(interrupt(1))
fn @irq() -> unit {
  ^entry:
    critical.enter
    %g = global.addr @G
    %z = const u32 0
    %p = elem.addr %g, %z
    store %p, %z
    critical.exit
    ret
}
entry
fn @main() -> u32 {
  ^entry:
    %z = const u32 0
    %g = global.addr @G
    %p = elem.addr %g, %z
    critical.exit
    %x = load %p
    ret %x
}
",
        );
        assert!(crate::check::check(&mk.module).is_err());
        let e = check(&mk);
        let r: Vec<String> = reference_check(&mk).iter().map(Diag::to_json).collect();
        assert_eq!(e.iter().map(Diag::to_json).collect::<Vec<_>>(), r);
        assert!(
            rules(&e)
                .iter()
                .any(|(r, _)| r == "internal_critical_depths"),
            "{e:?}"
        );
    }

    #[test]
    fn components_come_callees_first() {
        // 0 → 1 → 2 → 1 (a cycle of 1 and 2), 3 → 3 (recursion), 4 alone.
        let deps = vec![vec![1], vec![2], vec![1], vec![3], vec![]];
        let c = sccs(&deps);
        assert_eq!(c.len(), 4, "{c:?}");
        let at = |x: usize| c.iter().position(|k| k.contains(&x)).unwrap();
        let mut one = c[at(1)].clone();
        one.sort_unstable();
        assert_eq!(one, vec![1, 2]);
        assert!(at(1) < at(0), "{c:?}");
        assert_eq!(c[at(3)], vec![3]);
        assert_eq!(c[at(4)], vec![4]);
    }

    #[test]
    fn the_check_equals_the_reference_through_call_indirect() {
        // The extern and indirect dependencies (§5.4, §8.3.3) put `@w` before `@main`.
        for taken in ["@w", "@r"] {
            let mk = program(taken);
            let f: Vec<String> = check(&mk).iter().map(Diag::to_json).collect();
            let r: Vec<String> = reference_check(&mk).iter().map(Diag::to_json).collect();
            assert_eq!(f, r);
            assert_eq!(summaries_of(&mk), reference_summaries_of(&mk));
        }
    }
}
