//! RFC-0013 stage 1: the borrow check's markers, side table and action table.
//!
//! Lowering emits six marker instructions (RFC-0013 §4.3) into each user function's IR, with a
//! side-table entry per marker and per call. The frontend captures the marked function, then
//! erases the markers ([`erase`]) before the IR leaves it, so `check::verify`, the interpreter
//! and every backend see IR v0 unchanged. [`effects`] and [`def`] are the closed action table
//! (§5.4) that the dataflow of stage 2 ([`super::loans`]) builds on. Stage 2 runs that check in
//! shadow mode (M1, §10): [`shadow`] compiles a program with both checkers, and the old checker
//! alone decides.
//!
//! **Standalone use.** [`compile_marked`] (and [`with_marked`] for packages and C libraries)
//! gives the final module together with each user function's marked IR and side table, and
//! [`dump`] prints it (`oir dump --markers`). A tool such as a borrow-check fuzzer runs the
//! analysis on a [`Marked`] without going through `oir`.
//!
//! **Encoding.** Inside the frontend a marker is an `ir::Inst` whose op is a call to a reserved
//! name `@#<marker>.<site>` (no source or IR function name holds `#`). The encoding never leaves
//! the frontend: `check::verify` rejects a call to a name that starts with `@#`, so a missing
//! erase fails closed. A `borrow.*` marker defines `%bk.<site>`, a new SSA value
//! that carries the new loan; lowering uses it in place of the pointer it borrows, and [`erase`]
//! renames it back. Its counter is separate from lowering's, so the erased IR is the IR lowered
//! without markers, name for name (stage 1's "byte-identical" condition, RFC-0013 §12, §11.5).

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use crate::Diag;
use crate::ir::{self, Func, Inst, Op, Term};

use super::Candidate;

/// The six marker instructions of RFC-0013 §4.3.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Marker {
    /// `%r = borrow.shared %p`: a new shared loan on `p`'s paths, carried by `%r`.
    Shared,
    /// `%r = borrow.unique %p`: a new unique loan.
    Unique,
    /// `%r = borrow.two_phase %p`: a unique loan that acts as shared until its use as the call's
    /// argument (§6.4).
    TwoPhase,
    /// `move %p`: a resource moved out of a place; a write to every path under `p`.
    Move,
    /// `storage.dead %slot`: the end of a local's scope; a write to every path under the slot.
    StorageDead,
    /// `suspend`: an `await` (the poll function returns `Pending`).
    Suspend,
}

impl Marker {
    pub const ALL: [Marker; 6] = [
        Marker::Shared,
        Marker::Unique,
        Marker::TwoPhase,
        Marker::Move,
        Marker::StorageDead,
        Marker::Suspend,
    ];

    /// The marker's name in IR text.
    pub fn name(self) -> &'static str {
        match self {
            Marker::Shared => "borrow.shared",
            Marker::Unique => "borrow.unique",
            Marker::TwoPhase => "borrow.two_phase",
            Marker::Move => "move",
            Marker::StorageDead => "storage.dead",
            Marker::Suspend => "suspend",
        }
    }

    fn from_name(s: &str) -> Option<Marker> {
        Marker::ALL.into_iter().find(|m| m.name() == s)
    }

    /// A `borrow.*` marker: defines a new loan.
    pub fn is_borrow(self) -> bool {
        matches!(self, Marker::Shared | Marker::Unique | Marker::TwoPhase)
    }
}

/// The prefix of a marker's reserved callee name.
const PREFIX: &str = "@#";

/// The SSA value a `borrow.*` marker of side-table entry `site` defines.
pub fn loan_value(site: usize) -> String {
    format!("%bk.{site}")
}

/// The marker instruction for side-table entry `site`.
pub fn marker_inst(m: Marker, site: usize, operand: Option<String>, line: usize) -> Inst {
    Inst {
        dest: m.is_borrow().then(|| loan_value(site)),
        op: Op::Call(
            format!("{PREFIX}{}.{site}", m.name()),
            operand.into_iter().collect(),
        ),
        line,
    }
}

/// A marker instruction: which marker, its side-table entry and its operand (`None` for
/// `suspend`).
pub fn marker(op: &Op) -> Option<(Marker, usize, Option<&str>)> {
    let Op::Call(name, args) = op else {
        return None;
    };
    let (m, site) = name.strip_prefix(PREFIX)?.rsplit_once('.')?;
    Some((
        Marker::from_name(m)?,
        site.parse().ok()?,
        args.first().map(String::as_str),
    ))
}

/// What a marked expression is, as the side table records it (§4.3: "whether the loan is a
/// `let` binding, an argument, a holder field or a temporary").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// `let r = &x;`, `let s = v.as_slice();`
    Let,
    /// `&x` / `&mut x` written as a call argument.
    Argument,
    /// The autoref of a method receiver (`v.push(x)`, `v.len()`).
    Receiver,
    /// A view stored in a field of a struct literal or assigned to a view field.
    Holder,
    /// Any other operand (`&s[0..2] == "ab"`, a view passed on at once).
    Temporary,
    /// The loop loan of `for x in &v` / `for x in &mut v` (O6).
    Loop,
    /// A resource moved by value into a call.
    MoveArgument,
    /// A resource moved into a binding, a field or a return.
    MoveValue,
    /// The end of a local's scope.
    ScopeEnd,
    /// An `await`.
    Await,
}

impl Role {
    pub fn name(self) -> &'static str {
        match self {
            Role::Let => "let",
            Role::Argument => "argument",
            Role::Receiver => "receiver",
            Role::Holder => "holder",
            Role::Temporary => "temporary",
            Role::Loop => "loop",
            Role::MoveArgument => "move-argument",
            Role::MoveValue => "move-value",
            Role::ScopeEnd => "scope-end",
            Role::Await => "await",
        }
    }
}

/// One side-table entry: where a marker comes from in the source (§4.3, §9).
#[derive(Debug, Clone, PartialEq)]
pub struct Site {
    pub marker: Marker,
    pub role: Role,
    pub line: usize,
    /// The source text of the marked expression (`v.as_slice()`, `&mut v`), or of the bound
    /// name for a scope end.
    pub text: String,
    /// `suspend`: the block that resumes the task (the target of the straight-through edge
    /// of §5.3, "The graph of a task").
    pub resume: Option<String>,
}

/// How a call passes one IR argument (§4.3: "per argument, the parameter's reference kind").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArgKind {
    /// `&T`, `&[T]`, a `&self` receiver: a deep read.
    Shared,
    /// `&mut T`, `&mut [T]`, a `&mut self` receiver: a deep write.
    Unique,
    /// A resource moved by value (the callee owns it): a deep write of the caller's slot.
    Owned,
    /// A copyable struct passed by value as a pointer to a copy: a deep read (§5.4, B F11).
    Copy,
    /// A scalar, or a view's length.
    Value,
    /// The hidden result slot (`%ret.out`, a view's length slot): the callee writes it.
    Out,
}

impl ArgKind {
    pub fn name(self) -> &'static str {
        match self {
            ArgKind::Shared => "shared",
            ArgKind::Unique => "unique",
            ArgKind::Owned => "owned",
            ArgKind::Copy => "copy",
            ArgKind::Value => "value",
            ArgKind::Out => "out",
        }
    }
}

/// Side-table entry of one call: the callee's source name and each argument's kind.
#[derive(Debug, Clone, PartialEq)]
pub struct CallSite {
    /// Block index and instruction index of the call in the marked function.
    pub block: usize,
    pub inst: usize,
    /// The callee as the source names it (`grow`, `v.push`).
    pub callee: String,
    pub args: Vec<ArgKind>,
}

/// A user function's IR with its markers, as the check sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct MarkedFunc {
    pub func: Func,
    /// Indexed by a marker's site number.
    pub sites: Vec<Site>,
    pub calls: Vec<CallSite>,
    /// The root slots lowering gave a scope (bindings, temporaries, by-value parameters), in
    /// the order made. Each one is ended by a `storage.dead` on every path out of its scope.
    pub locals: Vec<String>,
    /// How each IR parameter is passed, in IR order (`%ret.out` and `%ret.len` as `Out`): the
    /// call side table's kinds seen from the callee (§5.1 parameter loans, §5.6 ties, §5.7).
    /// Empty when lowering does not know (a task's poll function has its own two).
    pub params: Vec<ArgKind>,
    /// What the frontend did to the function after this capture ([`rewrote`]).
    pub rewrite: Rewrite,
}

/// What the frontend's later passes did to a function after its marked IR was captured
/// (`keep_across_await`, `guard_calls`, `guard_roots`, `boundary::entry_null_checks`), as those
/// passes report it themselves ([`rewrote`]). [`remark`] trusts nothing else about a rewritten
/// function: an instruction of the module's function is the rewrite's only if it is listed
/// here, and an operand may differ from the captured one only by a rename listed here.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Rewrite {
    /// Every instruction a pass inserted, as it inserted it. Each defines a fresh name or
    /// stores through one (`store %keep.slot.x, %x`, `atomic.store %guard.p1, …`), so none is
    /// equal to an instruction of the captured function.
    pub inserted: Vec<Inst>,
    /// For each fresh name that replaced an operand of an existing instruction (`%keep.N`: a
    /// view of a text literal computed again after an `await`, or an integer loaded back from
    /// the task state), the value it replaced.
    pub renamed: HashMap<String, String>,
}

impl Rewrite {
    pub fn is_empty(&self) -> bool {
        self.inserted.is_empty() && self.renamed.is_empty()
    }
}

impl MarkedFunc {
    /// The side-table entry of the call at `(block, inst)`.
    pub fn call(&self, block: usize, inst: usize) -> Option<&CallSite> {
        self.calls
            .iter()
            .find(|c| c.block == block && c.inst == inst)
    }

    /// The number of markers of each kind, in the order of [`Marker::ALL`].
    pub fn counts(&self) -> [usize; 6] {
        let mut n = [0; 6];
        for i in self.func.blocks.iter().flat_map(|b| &b.insts) {
            if let Some((m, ..)) = marker(&i.op) {
                n[Marker::ALL.iter().position(|x| *x == m).unwrap()] += 1;
            }
        }
        n
    }
}

/// A compiled program with the marked IR of each user function.
#[derive(Debug, Clone)]
pub struct Marked {
    /// The module as it leaves the frontend (markers erased).
    pub module: ir::Module,
    /// Marked IR of every function lowered from source, by IR name. Generated functions
    /// (collection methods, drop glue, task `start`/`cancel`, entry wrappers) have no markers;
    /// the check reads them from `module` (§5.6: generated code is checked).
    pub funcs: Vec<MarkedFunc>,
}

impl Marked {
    pub fn func(&self, name: &str) -> Option<&MarkedFunc> {
        self.funcs.iter().find(|f| f.func.name == name)
    }
}

thread_local! {
    /// Lowering emits markers (on by default; RFC-0013 stage 1). Off only for the test that
    /// compares the erased IR with the IR lowered without markers.
    static EMIT: Cell<bool> = const { Cell::new(true) };
    /// Marked functions captured while a [`with_marked`] runs.
    static CAPTURE: RefCell<Option<Vec<MarkedFunc>>> = const { RefCell::new(None) };
    /// The markers check is on for this thread ([`with_markers_check`]).
    static CHECK: Cell<bool> = const { Cell::new(false) };
    /// The syntactic loan pass is off ([`test_only_without_old_checker`]).
    static OLD_OFF: Cell<bool> = const { Cell::new(false) };
}

/// Whether the syntactic loan pass (`check_borrows`) is switched off on this thread.
pub(crate) fn old_checker_off() -> bool {
    OLD_OFF.with(Cell::get)
}

/// RFC-0013 §11.10 (pass 8, B F12): the test mode in which the old checker's loan checks do
/// not run, so the IR check alone decides the loans they cover. Off: the whole syntactic loan
/// pass (`check_borrows` and everything it reaches, including the rule-B,
/// `global_borrow_escapes`, `a2_borrow_across_await`, `view_holder_drop` and
/// `move_while_borrowed` checks it makes for `let`-bound views and holders), and lowering's
/// argument-overlap, receiver, index/range-bound, `for`-body and returned-reference checks and
/// `view_store_escape`. Still on: the v0 type rules, RFC-0007 §11's errors, rule B at call
/// lowering, `value_scope_drop`, #118's temporary rules, `global_reentrant_drop`,
/// `move_out_of_global`, `for_body_drop` and `keep_across_await`'s `a2` check (RFC-0013 §14.4
/// item 2). Nothing that compiles or runs a program calls it; `oir borrowck` and
/// `oir-fuzz-borrow shadow` call it only to print the IR check's verdict, and the IR check's
/// verdict is never acted on in M1 (§10).
#[doc(hidden)]
pub fn test_only_without_old_checker<T>(f: impl FnOnce() -> T) -> T {
    struct G(bool);
    impl Drop for G {
        fn drop(&mut self) {
            OLD_OFF.with(|c| c.set(self.0));
        }
    }
    let _g = G(OLD_OFF.with(|c| c.replace(true)));
    f()
}

thread_local! {
    /// Every growth of a `Vec` reallocates ([`test_only_tight_growth`]).
    static TIGHT: Cell<bool> = const { Cell::new(false) };
}

/// Whether a `Vec` grows to exactly what is needed on this thread.
pub(crate) fn tight_growth() -> bool {
    TIGHT.with(Cell::get)
}

/// RFC-0013 §11.4, the physical part of the ground truth: a program compiled inside `f` grows
/// a `Vec` (and a `Map`'s entries) to exactly the capacity it needs, so every growth
/// reallocates and frees the old buffer, and any pointer kept into it is a use after free on
/// the interpreter. A `Map` also moves its index table at every growth (issue #175). Capacities differ from a normal build, so only the faults of such a run
/// mean anything, not its outputs. Nothing that compiles a program to ship calls this.
#[doc(hidden)]
pub fn test_only_tight_growth<T>(f: impl FnOnce() -> T) -> T {
    struct G(bool);
    impl Drop for G {
        fn drop(&mut self) {
            TIGHT.with(|c| c.set(self.0));
        }
    }
    let _g = G(TIGHT.with(|c| c.replace(true)));
    f()
}

thread_local! {
    /// The injected capacity limit of the heap collections ([`test_only_max_cap`]); 0: none.
    static MAX_CAP: Cell<u32> = const { Cell::new(0) };
}

/// The capacity limit a test injected on this thread, if any.
pub(crate) fn max_cap_override() -> Option<u32> {
    Some(MAX_CAP.with(Cell::get)).filter(|n| *n != 0)
}

/// ADR-0045: a program compiled inside `f` has `n` as the largest capacity of a `Vec` and of
/// a `Map`'s entries, in place of the real limit (their bytes below 2^31), so the paths of
/// the generated functions past that limit (`grow` and `reserve` trapping or, for the `try_`
/// methods, failing) can be reached with a handful of elements. Test use only: nothing that
/// compiles a program to ship calls this.
#[doc(hidden)]
pub fn test_only_max_cap<T>(n: u32, f: impl FnOnce() -> T) -> T {
    struct G(u32);
    impl Drop for G {
        fn drop(&mut self) {
            MAX_CAP.with(|c| c.set(self.0));
        }
    }
    let _g = G(MAX_CAP.with(|c| c.replace(n)));
    f()
}

thread_local! {
    /// The values `keep_across_await` could not keep ([`test_only_collect_lost`]).
    static LOST: RefCell<Option<Vec<Lost>>> = const { RefCell::new(None) };
}

/// A value an `async fn` defines before an `await` and uses after it, that
/// `keep_across_await` cannot keep (it is no view of a text literal): the frontend's
/// `a2_borrow_across_await`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lost {
    /// The poll function (`@f.poll`).
    pub func: String,
    /// The lost SSA value, as named after the markers are erased.
    pub value: String,
    /// The line of the use after the `await`.
    pub line: usize,
}

/// RFC-0013 §8.1, "The two checks must agree": the test mode in which `keep_across_await`
/// records each value it cannot keep instead of rejecting the program, so that the IR check
/// can be run on the same poll function and asked for its `a2_borrow_across_await`. The module
/// compiled this way uses values that are undefined after a resume: it is for the check only
/// and must never run. Nothing that compiles or runs a program calls this.
#[doc(hidden)]
pub fn test_only_collect_lost<T>(f: impl FnOnce() -> T) -> (T, Vec<Lost>) {
    struct G(Option<Vec<Lost>>);
    impl Drop for G {
        fn drop(&mut self) {
            LOST.with(|c| *c.borrow_mut() = self.0.take());
        }
    }
    let g = G(LOST.with(|c| c.borrow_mut().replace(Vec::new())));
    let r = f();
    let lost = LOST.with(|c| c.borrow_mut().take());
    drop(g);
    (r, lost.unwrap_or_default())
}

/// In [`test_only_collect_lost`]: record a lost value (its function is filled in by
/// [`lost_in`]) and say that the caller must not reject it.
pub(crate) fn lost(value: &str, line: usize) -> bool {
    LOST.with(|c| {
        c.borrow_mut().as_mut().is_some_and(|v| {
            v.push(Lost {
                func: String::new(),
                value: value.to_string(),
                line,
            });
            true
        })
    })
}

/// Name the function of the lost values recorded since the last call.
pub(crate) fn lost_in(func: &str) {
    LOST.with(|c| {
        if let Some(v) = c.borrow_mut().as_mut() {
            for l in v.iter_mut().filter(|l| l.func.is_empty()) {
                l.func = func.to_string();
            }
        }
    });
}

/// Whether lowering emits markers.
pub(crate) fn emitting() -> bool {
    EMIT.with(Cell::get)
}

/// Run `f` with marker emission off: lowering then produces exactly stage 1's IR. Test use only
/// (the byte-identical test of RFC-0013 §11.5); the frontend's output is the same either way.
pub fn without_markers<T>(f: impl FnOnce() -> T) -> T {
    let _g = EmitGuard(EMIT.with(|e| e.replace(false)));
    f()
}

/// Restores `EMIT` when dropped, also when the compile panics.
struct EmitGuard(bool);

impl Drop for EmitGuard {
    fn drop(&mut self) {
        EMIT.with(|e| e.set(self.0));
    }
}

/// Restores `CAPTURE` when dropped, also when the compile panics.
struct CaptureGuard(Option<Option<Vec<MarkedFunc>>>);

impl Drop for CaptureGuard {
    fn drop(&mut self) {
        if let Some(old) = self.0.take() {
            CAPTURE.with(|c| c.replace(old));
        }
    }
}

/// Restores `CHECK` when dropped.
struct CheckGuard(bool);

impl Drop for CheckGuard {
    fn drop(&mut self) {
        CHECK.with(|c| c.set(self.0));
    }
}

/// Run `f` with the markers check on, as `ONURI_MARKERS_CHECK=1` does for a whole process:
/// every compile in it also lowers without markers and asserts the same output.
pub fn with_markers_check<T>(f: impl FnOnce() -> T) -> T {
    let _g = CheckGuard(CHECK.with(|c| c.replace(true)));
    f()
}

/// Whether `ONURI_MARKERS_CHECK` asks every compile to check that markers change nothing
/// (test use: `ONURI_MARKERS_CHECK=1 cargo test --workspace` checks every program the tests
/// compile).
pub(crate) fn self_check() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    CHECK.with(Cell::get)
        || *ON.get_or_init(|| std::env::var_os("ONURI_MARKERS_CHECK").is_some_and(|v| v != "0"))
}

/// Lower again with markers off and capture off (`again`), and panic if the result differs
/// from `got`, which was lowered with markers. Only when markers were emitted.
pub(crate) fn assert_same(
    got: &Result<ir::Module, Diag>,
    again: impl FnOnce() -> Result<ir::Module, Diag>,
) {
    if !emitting() {
        return;
    }
    let plain = {
        let _g = CaptureGuard(Some(CAPTURE.with(|c| c.replace(None))));
        without_markers(again)
    };
    if let Some(why) = difference(got, &plain) {
        panic!("RFC-0013 markers changed the frontend's output: {why}");
    }
}

/// Where two frontend results differ (`None`: identical).
pub fn difference(a: &Result<ir::Module, Diag>, b: &Result<ir::Module, Diag>) -> Option<String> {
    match (a, b) {
        (Ok(x), Ok(y)) if x == y => None,
        (Ok(x), Ok(y)) => {
            for (f, g) in x.fns.iter().zip(&y.fns) {
                if f != g {
                    return Some(format!(
                        "function {} differs:\n--- with markers, erased\n{}--- without markers\n{}",
                        f.name,
                        ir::print::func(f),
                        ir::print::func(g)
                    ));
                }
            }
            Some("the modules differ outside their functions".into())
        }
        (Err(x), Err(y)) if x == y => None,
        (x, y) => Some(format!(
            "with markers {}, without {}",
            match x {
                Ok(_) => "accepted".to_string(),
                Err(d) => d.to_json(),
            },
            match y {
                Ok(_) => "accepted".to_string(),
                Err(d) => d.to_json(),
            }
        )),
    }
}

/// Run `f` (a lowering that is not the program's own, such as a package's per-module check)
/// without collecting its marked IR.
pub fn without_capture<T>(f: impl FnOnce() -> T) -> T {
    let _g = CaptureGuard(Some(CAPTURE.with(|c| c.replace(None))));
    f()
}

/// Run `f` (a compile) and collect the marked IR of every user function it lowers.
pub fn with_marked<T>(f: impl FnOnce() -> T) -> (T, Vec<MarkedFunc>) {
    let mut g = CaptureGuard(Some(CAPTURE.with(|c| c.replace(Some(Vec::new())))));
    let r = f();
    let old = g.0.take().unwrap();
    let got = CAPTURE.with(|c| c.replace(old)).unwrap_or_default();
    (r, got)
}

/// Compile one source file and keep the marked IR of its functions.
pub fn compile_marked(src: &str, cand: Candidate) -> Result<Marked, Diag> {
    let (m, funcs) = with_marked(|| super::compile_with(src, cand));
    Ok(Marked { module: m?, funcs })
}

/// The functions of `m` as the interpreter's loan tracker runs them (RFC-0013 §11.4,
/// `Machine::enable_loan_tracker`): each function's marked IR with, per instruction, what the
/// tracker does there.
///
/// The frontend rewrites some functions after their marked IR is captured: a task's poll
/// function (`keep_across_await` computes the views of literals again after an `await`, and
/// the function is marked `nonblocking`), and, in a C library, a function with a guarded
/// foreign call or a null-checked entry. For those the markers are put back into the module's
/// function ([`remark`]). Either way a function is listed only when erasing the markers of
/// what the tracker runs gives exactly the module's function, so the program that runs is the
/// program that was compiled. A function for which that fails runs as plain IR and is named
/// in `untracked`: a run of it is no evidence about loans, and the fuzzer counts it.
pub fn loan_funcs(m: &Marked) -> crate::interp::LoanFuncs {
    use crate::interp::{LoanAct, LoanFunc};
    let mut out = crate::interp::LoanFuncs::default();
    for mf in &m.funcs {
        // A captured function that is not in the module never runs.
        let Some(fin) = m.module.func(&mf.func.name) else {
            continue;
        };
        // The module's types are IR types: the frontend erases the source-only parts of its
        // function-pointer types last (`Module::erase_source_types`), after the capture.
        let mut typed = mf.clone();
        typed.func.erase_source_types();
        let mf = &typed;
        let mut plain = mf.func.clone();
        erase(&mut plain);
        // Where each call of the marked function is in the function the tracker runs.
        let (func, at) = if plain == *fin {
            (mf.func.clone(), None)
        } else if let Some((f, at)) = remark(mf, fin) {
            (f, Some(at))
        } else {
            out.untracked.push(mf.func.name.clone());
            continue;
        };
        let calls: HashMap<(usize, usize), &CallSite> = mf
            .calls
            .iter()
            .filter_map(|c| {
                let k = (c.block, c.inst);
                Some((
                    match &at {
                        Some(at) => *at.get(&k)?,
                        None => k,
                    },
                    c,
                ))
            })
            .collect();
        let acts = func
            .blocks
            .iter()
            .enumerate()
            .map(|(bi, b)| {
                b.insts
                    .iter()
                    .enumerate()
                    .map(|(ii, i)| match marker(&i.op) {
                        Some((
                            k @ (Marker::Shared | Marker::Unique | Marker::TwoPhase),
                            site,
                            _,
                        )) => LoanAct::Borrow {
                            unique: k != Marker::Shared,
                            line: mf.sites.get(site).map_or(i.line, |s| s.line),
                        },
                        Some((Marker::Move, ..)) => LoanAct::Move,
                        Some((Marker::StorageDead, ..)) => LoanAct::Dead,
                        Some((Marker::Suspend, ..)) => LoanAct::Skip,
                        None => {
                            let ws: Vec<usize> = calls.get(&(bi, ii)).map_or(Vec::new(), |c| {
                                (0..c.args.len())
                                    .filter(|&k| {
                                        matches!(c.args[k], ArgKind::Unique | ArgKind::Owned)
                                    })
                                    .collect()
                            });
                            if ws.is_empty() {
                                LoanAct::Run
                            } else {
                                LoanAct::Call(ws)
                            }
                        }
                    })
                    .collect()
            })
            .collect();
        out.funcs
            .insert(mf.func.name.clone(), LoanFunc { func, acts });
    }
    out
}

/// Where each instruction of a marked function (block, instruction) is in the function the
/// tracker runs ([`remark`]).
type Moved = HashMap<(usize, usize), (usize, usize)>;

/// The operands of a terminator, in a fixed order.
fn term_operands_mut(t: &mut Term) -> Vec<&mut String> {
    match t {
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
    }
}

/// `fin`, the module's function, with the markers of its marked IR `mf` put back, for a
/// function the frontend rewrote after the capture ([`loan_funcs`]). Also where each
/// instruction of `mf` is in the result (block, instruction; the terminator of block `b` under
/// the key `(b, usize::MAX)`, as the block of the result that ends with it).
///
/// The rewrites insert instructions, name some operands anew (a view of a literal computed
/// again after an `await`), and split the entry block in front of its first instruction that
/// is no `stack.alloc` (the re-entrancy guard of a C library's roots, the null checks of an
/// export's function-pointer parameters). Each of them reports what it inserted and renamed
/// ([`rewrote`], `mf.rewrite`), and the match is exact against that report:
///
/// - an instruction of `fin` is skipped only if the report lists it as inserted;
/// - every other instruction of `fin` is, in order, one instruction of `mf` without its
///   markers: of the block with the same label, and then of blocks only `fin` has that are
///   reached from it. It has the same destination, line and operation, and each operand is the
///   captured one or a name the report says replaced that value there (`%keep.N`);
/// - a marker stays before the instruction it was before, and an operand keeps the marked name
///   (`%bk.N`, which carries the loan) unless the rewrite replaced it.
///
/// There is no search: the next instruction that is not an inserted one either is the next
/// captured instruction or the function is not followed. `None` then, whenever the two
/// functions do not have the same number of such instructions, whenever erasing the result's
/// markers does not give `fin` exactly, and whenever [`remark_holds`] fails on the result.
fn remark(mf: &MarkedFunc, fin: &Func) -> Option<(Func, Moved)> {
    let ren = erase(&mut mf.func.clone());
    let res = |s: &str| ren.get(s).map_or(s.to_string(), String::clone);
    let rw = &mf.rewrite;
    let inserted = |f: &Inst| rw.inserted.contains(f);
    // The operand `o` of the module's instruction is the captured operand `name`, or what the
    // rewrite put in its place.
    let stands = |o: &str, name: &str| {
        let was = res(name);
        o == was || rw.renamed.get(o).is_some_and(|v| *v == was)
    };
    // `f` is `m` up to the operands the rewrite renamed.
    let same = |m: &Inst, f: &Inst| {
        if m.dest != f.dest || m.line != f.line {
            return false;
        }
        let (mut x, mo) = (f.op.clone(), crate::check::operands(&m.op));
        let fo = crate::check::operands(&f.op);
        if fo.len() != mo.len() || !fo.iter().zip(&mo).all(|(a, b)| stands(a, b)) {
            return false;
        }
        for (a, b) in crate::check::operands_mut(&mut x).into_iter().zip(&mo) {
            *a = b.to_string();
        }
        x == m.op
    };
    // The first instruction of block `fi` from `c` on that the rewrite did not insert, if it
    // is `m`: `Ok(None)` when the block has no such instruction left.
    let find = |fi: usize, c: usize, m: &Inst| -> Result<Option<usize>, ()> {
        let rest = &fin.blocks[fi].insts[c..];
        match rest.iter().position(|f| !inserted(f)) {
            None => Ok(None),
            Some(j) if same(m, &rest[j]) => Ok(Some(c + j)),
            Some(_) => Err(()),
        }
    };
    // The operand names of a terminator, and the terminator with them blanked.
    let shape = |t: &Term| {
        let mut t = t.clone();
        let names: Vec<String> = term_operands_mut(&mut t)
            .into_iter()
            .map(std::mem::take)
            .collect();
        (t, names)
    };
    let marked: std::collections::HashSet<&str> =
        mf.func.blocks.iter().map(|b| b.label.as_str()).collect();
    let mut taken = std::collections::HashSet::new();
    // The first block only `fin` has, reached from block `fi` through such blocks, where `ok`.
    let onward =
        |fi: usize, taken: &std::collections::HashSet<usize>, ok: &dyn Fn(usize) -> bool| {
            let (mut work, mut seen) = (std::collections::VecDeque::from([fi]), vec![fi]);
            while let Some(b) = work.pop_front() {
                let labels: Vec<&String> = match &fin.blocks[b].term {
                    Term::Br(l, _) => vec![l],
                    Term::CondBr(_, (a, _), (c, _)) => vec![a, c],
                    Term::Switch(_, (d, _), cases) => std::iter::once(d)
                        .chain(cases.iter().map(|(_, (l, _))| l))
                        .collect(),
                    Term::Ret(_) | Term::Trap(_) => Vec::new(),
                };
                for l in labels {
                    let Some(n) = fin.blocks.iter().position(|x| x.label == *l) else {
                        continue;
                    };
                    if marked.contains(l.as_str()) || taken.contains(&n) || seen.contains(&n) {
                        continue;
                    }
                    if ok(n) {
                        return Some(n);
                    }
                    seen.push(n);
                    work.push_back(n);
                }
            }
            None
        };
    let mut out = fin.clone();
    let mut at = HashMap::new();
    let mut matched = 0usize;
    for (mi, mb) in mf.func.blocks.iter().enumerate() {
        let mut fi = fin.blocks.iter().position(|b| b.label == mb.label)?;
        if mb.params != fin.blocks[fi].params {
            return None;
        }
        let mut insts = Vec::with_capacity(fin.blocks[fi].insts.len() + mb.insts.len());
        let mut c = 0;
        // The rest of block `fi` is as the rewrite left it; the block's instructions go on in
        // block `n`.
        macro_rules! go_on {
            ($n:expr) => {{
                insts.extend(fin.blocks[fi].insts[c..].iter().cloned());
                out.blocks[fi].insts = std::mem::take(&mut insts);
                fi = $n;
                taken.insert(fi);
                c = 0;
            }};
        }
        for (k, m) in mb.insts.iter().enumerate() {
            if marker(&m.op).is_some() {
                at.insert((mi, k), (fi, insts.len()));
                insts.push(m.clone());
                continue;
            }
            let j = match find(fi, c, m).ok()? {
                Some(j) => j,
                None => {
                    let n = onward(fi, &taken, &|n| matches!(find(n, 0, m), Ok(Some(_))))?;
                    go_on!(n);
                    find(fi, 0, m).ok()??
                }
            };
            insts.extend(fin.blocks[fi].insts[c..j].iter().cloned());
            let mut merged = fin.blocks[fi].insts[j].clone();
            for (o, name) in crate::check::operands_mut(&mut merged.op)
                .into_iter()
                .zip(crate::check::operands(&m.op))
            {
                // Otherwise `o` is the rewrite's name for the value (`same`).
                if res(name) == *o {
                    *o = name.to_string();
                }
            }
            at.insert((mi, k), (fi, insts.len()));
            insts.push(merged);
            matched += 1;
            c = j + 1;
        }
        let (mt, names) = shape(&mb.term);
        if shape(&fin.blocks[fi].term).0 != mt
            || fin.blocks[fi].insts[c..].iter().any(|f| !inserted(f))
        {
            let n = onward(fi, &taken, &|n| {
                shape(&fin.blocks[n].term).0 == mt && fin.blocks[n].insts.iter().all(inserted)
            })?;
            go_on!(n);
        }
        insts.extend(fin.blocks[fi].insts[c..].iter().cloned());
        out.blocks[fi].insts = insts;
        at.insert((mi, usize::MAX), (fi, usize::MAX));
        let ops = term_operands_mut(&mut out.blocks[fi].term);
        if ops.len() != names.len() {
            return None;
        }
        for (o, name) in ops.into_iter().zip(&names) {
            if !stands(o, name) {
                return None;
            }
            if res(name) == *o {
                o.clone_from(name);
            }
        }
    }
    // Every instruction of `fin` is a captured one or one the rewrite inserted.
    let own = fin
        .blocks
        .iter()
        .flat_map(|b| &b.insts)
        .filter(|f| !inserted(f))
        .count();
    if matched != own {
        return None;
    }
    let mut plain = out.clone();
    erase(&mut plain);
    (plain == *fin && remark_holds(mf, &out, &at)).then_some((out, at))
}

/// The post-condition of [`remark`], checked on its result and on nothing it computed on the
/// way: `out` carries every loan of the captured function `mf` at the instruction that had it.
/// `at` says where each instruction and terminator of `mf` is in `out`.
///
/// - Every marker of `mf` is in `out`, unchanged, at its place.
/// - Every other instruction of `mf` is at its place with the same destination, line and
///   operation, and each operand is the captured name, or a name the rewrite reports as the
///   replacement of that value (`mf.rewrite.renamed`). The same for terminators.
/// - Each name a marker defines (`%bk.N`) is used in `out` at exactly the operands of the
///   instructions and terminators that used it in `mf`, except those the rewrite replaced. So
///   no marked operand is lost to another instruction, and none is attached to an instruction
///   other than the one whose captured form used it.
/// - No two instructions of `mf` are at one place, and the instructions of one block of `mf`
///   that are in one block of `out` are there in the same order.
///
/// A use the rewrite replaced is a view of a text literal computed again from the literal's
/// address, or an integer (`keep_across_await`): the first points into read-only static data,
/// which no write reaches, so the loan the marker gave it could never be invalidated.
pub(crate) fn remark_holds(mf: &MarkedFunc, out: &Func, at: &Moved) -> bool {
    use std::collections::HashSet;
    const TERM: usize = usize::MAX;
    let ren = erase(&mut mf.func.clone());
    let res = |s: &str| ren.get(s).map_or(s.to_string(), String::clone);
    let rw = &mf.rewrite;
    let bk: HashSet<String> = mf
        .func
        .blocks
        .iter()
        .flat_map(|b| &b.insts)
        .filter(|i| marker(&i.op).is_some())
        .filter_map(|i| i.dest.clone())
        .collect();
    // Where `out` must use a marker's name: (name, block, instruction or `TERM`, operand).
    let mut want: HashSet<(String, usize, usize, usize)> = HashSet::new();
    let mut places = HashSet::new();
    // The operands `os` of `out` at `(fi, j)` are the captured operands `ms`, or what the
    // rewrite put in their place.
    let mut operands = |ms: &[String], os: &[String], fi: usize, j: usize| -> bool {
        ms.len() == os.len()
            && ms.iter().zip(os).enumerate().all(|(n, (m, o))| {
                if m == o {
                    if bk.contains(m) {
                        want.insert((m.clone(), fi, j, n));
                    }
                    true
                } else {
                    rw.renamed.get(o).is_some_and(|v| *v == res(m))
                }
            })
    };
    let names = |t: &Term| -> (Term, Vec<String>) {
        let mut t = t.clone();
        let names = term_operands_mut(&mut t)
            .into_iter()
            .map(std::mem::take)
            .collect();
        (t, names)
    };
    for (mi, mb) in mf.func.blocks.iter().enumerate() {
        // The order of a block's instructions is kept: within one block of `out`, a later
        // instruction of the marked block is further down.
        let mut last: HashMap<usize, usize> = HashMap::new();
        for (k, m) in mb.insts.iter().enumerate() {
            let Some(&(fi, j)) = at.get(&(mi, k)) else {
                return false;
            };
            if last.insert(fi, j).is_some_and(|l| l >= j) {
                return false;
            }
            let Some(o) = out.blocks.get(fi).and_then(|b| b.insts.get(j)) else {
                return false;
            };
            if !places.insert((fi, j)) || o.dest != m.dest || o.line != m.line {
                return false;
            }
            let ms: Vec<String> = crate::check::operands(&m.op)
                .into_iter()
                .map(str::to_string)
                .collect();
            let os: Vec<String> = crate::check::operands(&o.op)
                .into_iter()
                .map(str::to_string)
                .collect();
            if marker(&m.op).is_some() {
                // A marker is unchanged (its operand may be another marker's name).
                if o != m || !operands(&ms, &ms, fi, j) {
                    return false;
                }
                continue;
            }
            let mut shape = o.op.clone();
            for (a, b) in crate::check::operands_mut(&mut shape).into_iter().zip(&ms) {
                a.clone_from(b);
            }
            if shape != m.op || !operands(&ms, &os, fi, j) {
                return false;
            }
        }
        let Some(&(fi, TERM)) = at.get(&(mi, TERM)) else {
            return false;
        };
        let Some(ob) = out.blocks.get(fi) else {
            return false;
        };
        let ((mt, ms), (ot, os)) = (names(&mb.term), names(&ob.term));
        if !places.insert((fi, TERM)) || mt != ot || !operands(&ms, &os, fi, TERM) {
            return false;
        }
    }
    // Every use of a marker's name in `out` is one of those, and each of those is there.
    let mut got = 0usize;
    for (fi, b) in out.blocks.iter().enumerate() {
        let insts = b.insts.iter().enumerate().map(|(j, i)| {
            let os: Vec<String> = crate::check::operands(&i.op)
                .into_iter()
                .map(str::to_string)
                .collect();
            (j, os)
        });
        for (j, os) in insts.chain([(TERM, names(&b.term).1)]) {
            for (n, o) in os.into_iter().enumerate() {
                if bk.contains(&o) {
                    if !want.contains(&(o, fi, j, n)) {
                        return false;
                    }
                    got += 1;
                }
            }
        }
    }
    got == want.len()
}

/// Lowering hands a finished function over: keep its marked IR if a [`with_marked`] runs, and
/// erase its markers in place. Returns the renaming that erasing applied (`%bk.N` to the value
/// it borrowed), so lowering's own tables can follow it.
pub(crate) fn hand_over(
    func: &mut Func,
    sites: Vec<Site>,
    calls: Vec<CallSite>,
    locals: Vec<String>,
    params: Vec<ArgKind>,
) -> HashMap<String, String> {
    CAPTURE.with(|c| {
        if let Some(v) = c.borrow_mut().as_mut() {
            // One program has one function of each name: a second capture means a side
            // lowering (a const fold, a module check) ran without `without_capture`.
            assert!(
                !v.iter().any(|g| g.func.name == func.name),
                "RFC-0013: `{}` was captured twice; wrap the side lowering in `without_capture`",
                func.name
            );
            v.push(MarkedFunc {
                func: func.clone(),
                sites,
                calls,
                locals,
                params,
                rewrite: Rewrite::default(),
            });
        }
    });
    erase(func)
}

/// A pass of the frontend changed the function `func` after it was handed over: record the
/// instructions it inserted and the operands it renamed (new name, the value it replaced), for
/// [`remark`]. Every pass that changes a source function after [`hand_over`] must call this;
/// a change that is not reported makes the function untracked ([`loan_funcs`]), never
/// silently tracked.
pub(crate) fn rewrote(
    func: &str,
    inserted: impl IntoIterator<Item = Inst>,
    renamed: impl IntoIterator<Item = (String, String)>,
) {
    CAPTURE.with(|c| {
        if let Some(v) = c.borrow_mut().as_mut()
            && let Some(f) = v.iter_mut().rev().find(|f| f.func.name == func)
        {
            f.rewrite.inserted.extend(inserted);
            f.rewrite.renamed.extend(renamed);
        }
    });
}

/// A function lowered earlier was renamed (`@main` to `@main.body` by the entry wrapper):
/// rename its captured copy too.
pub(crate) fn renamed(from: &str, to: &str) {
    CAPTURE.with(|c| {
        if let Some(v) = c.borrow_mut().as_mut()
            && let Some(f) = v.iter_mut().rev().find(|f| f.func.name == from)
        {
            f.func.name = to.to_string();
        }
    });
}

/// Remove every marker from `func` and rename each `%bk.N` back to the value it borrowed.
/// Returns that renaming.
pub fn erase(func: &mut Func) -> HashMap<String, String> {
    let mut ren: HashMap<String, String> = HashMap::new();
    let mut any = false;
    for b in &mut func.blocks {
        b.insts.retain(|i| match marker(&i.op) {
            Some((_, _, op)) => {
                any = true;
                if let (Some(d), Some(op)) = (&i.dest, op) {
                    ren.insert(d.clone(), op.to_string());
                }
                false
            }
            None => true,
        });
    }
    if !any {
        return ren;
    }
    // A marker may borrow through another marker's value: resolve to the first unmarked one.
    let keys: Vec<String> = ren.keys().cloned().collect();
    for k in keys {
        let mut v = ren[&k].clone();
        let mut n = 0;
        while let Some(w) = ren.get(&v) {
            v = w.clone();
            n += 1;
            assert!(n <= ren.len(), "marker cycle at {k}");
        }
        ren.insert(k, v);
    }
    if ren.is_empty() {
        return ren;
    }
    let fix = |s: &mut String| {
        if let Some(v) = ren.get(s.as_str()) {
            s.clone_from(v);
        }
    };
    for b in &mut func.blocks {
        for i in &mut b.insts {
            for o in crate::check::operands_mut(&mut i.op) {
                fix(o);
            }
        }
        match &mut b.term {
            Term::Br(_, a) => a.iter_mut().for_each(fix),
            Term::CondBr(c, (_, a), (_, d)) => {
                fix(c);
                a.iter_mut().chain(d.iter_mut()).for_each(fix);
            }
            Term::Switch(c, (_, a), cases) => {
                fix(c);
                a.iter_mut().for_each(fix);
                cases
                    .iter_mut()
                    .flat_map(|(_, (_, a))| a.iter_mut())
                    .for_each(fix);
            }
            Term::Ret(r) => r.iter_mut().for_each(fix),
            Term::Trap(_) => {}
        }
    }
    ren
}

// ---------------------------------------------------------------------------------------------
// The action table (RFC-0013 §5.4)

/// What an instruction's result is (§5.1, §5.2). Exhaustive over [`Op`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Def<'a> {
    /// No result, or a result that is not a pointer (a `u32`, a `bool`): an empty origin.
    Plain,
    /// A root: a stack slot, a global, the heap object of an allocation, workgroup memory.
    Root,
    /// A pointer derived from `base` (`field.addr`, `elem.addr`): `base`'s loan is its parent.
    Derived { base: &'a str },
    /// A value loaded through `ptr`: for a pointer, the paths of what is stored there (§5.2).
    Loaded { ptr: &'a str },
    /// A raw pointer (`inttoptr`): no loan, not checked (§5.8).
    Raw,
    /// A call result: what the callee's signature ties it to (§5.6).
    Result { callee: &'a str },
    /// A `borrow.*` marker: a new loan on `base`'s paths.
    Loan { marker: Marker, base: &'a str },
}

/// One action of an instruction or terminator on paths (§5.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect<'a> {
    /// Read `paths(ptr)` through `ptr`.
    Read { ptr: &'a str },
    /// Write `paths(ptr)` through `ptr`.
    Write { ptr: &'a str },
    /// An atomic access to `paths(ptr)`: conflicts only with unique loans (§8.3.4).
    Atomic { ptr: &'a str },
    /// `value`'s origin flows into `paths(into)` (§5.3); the escape rule applies (§5.7).
    Store { value: &'a str, into: &'a str },
    /// The origins stored under `paths(from)` flow into `paths(into)` (`copy.bytes`).
    CopyOrigins { from: &'a str, into: &'a str },
    /// Write every path under `paths(ptr)` (`heap.free`, a destructor's argument).
    WriteAll { ptr: &'a str },
    /// A `borrow.*` marker: a new loan of this kind on `paths(ptr)`. Not an access by itself;
    /// it is where a conflict with the new loan is reported.
    Borrow { kind: Marker, ptr: &'a str },
    /// A call's result slot (`%ret.out`, a view's length slot): the callee writes the result
    /// there. A strong update of the destination's origin with the result's tie origin when
    /// it is one exact local path (§5.3, §5.6), and an out-slot store for §5.7 otherwise.
    OutSlot { dest: &'a str },
    /// A call argument: a deep read of every path under its paths.
    DeepRead { arg: &'a str },
    /// A call argument: a deep write of every path under its paths (a unique parameter, a
    /// by-value resource, or no side-table entry: default deny, §4.2).
    DeepWrite { arg: &'a str },
    /// The callee's summary: the globals it may read or write by name (§5.6).
    Summary { callee: &'a str },
    /// `call_indirect` through `fnptr` (§5.4): the union of the summaries of every
    /// address-taken function whose pointer type converts to `fnptr`'s type. Only a
    /// `cap(no_heap)` or `cap(ui_thread)` fnptr type has a complete target set
    /// (spec/ir-v0.md, `call_indirect`). A plain fnptr may hold a foreign address (an extern's
    /// result or argument, memory C wrote, `inttoptr` in a C library), so for a plain fnptr
    /// type the union also takes the summary of a foreign or unknown extern (§8.3.3: it may
    /// re-enter every host-callable root). The effect carries the fnptr operand so that the
    /// check reads its type.
    IndirectSummary { fnptr: &'a str },
    /// A use of a value (a branch argument, a condition, an operand that is not an access).
    Use { value: &'a str },
    /// `ret v`: a use of `v`, whose origin must satisfy §5.7.
    Return { value: Option<&'a str> },
    /// `critical.exit` ends loans on handler-shared globals (§8.3.1).
    CriticalExit,
    /// `move %p`: a write to every path under `p` (§4.3).
    Move { place: &'a str },
    /// `storage.dead %slot`: a write to every path under the slot; later uses of its loans are
    /// errors.
    StorageDead { slot: &'a str },
    /// `suspend`: no loan on task state or the poll frame may be live across it (§8.1).
    Suspend,
}

/// What `op` defines. One exhaustive `match`: a new instruction does not compile without a
/// decision here (§4.2, default deny).
pub fn def(op: &Op) -> Def<'_> {
    if let Some((m, _, base)) = marker(op) {
        return match (m.is_borrow(), base) {
            (true, Some(base)) => Def::Loan { marker: m, base },
            _ => Def::Plain,
        };
    }
    match op {
        Op::StackAlloc(_)
        | Op::GlobalAddr(_)
        | Op::HeapAlloc(_)
        | Op::HeapAllocN(..)
        | Op::GpuSharedAlloc(_) => Def::Root,
        Op::FieldAddr(p, _) | Op::ElemAddr(p, _) => Def::Derived { base: p },
        Op::Load(p) | Op::VolatileLoad(p) | Op::AtomicLoad(p) => Def::Loaded { ptr: p },
        Op::IntToPtr(..) => Def::Raw,
        Op::Call(f, _) | Op::CallExtern(f, _) => Def::Result { callee: f },
        // Through a function pointer: the callee is any function whose address is taken.
        Op::CallIndirect(p, _) => Def::Result { callee: p },
        // A function pointer is a code address, not Onuri memory: no loan.
        Op::FnPtrNull(_) | Op::FnPtrIsNull(_) => Def::Plain,
        Op::Const(..)
        | Op::Bin(..)
        | Op::Not(_)
        | Op::Cmp(..)
        | Op::Zext(..)
        | Op::Sext(..)
        | Op::Trunc(..)
        | Op::FuncAddr(_)
        | Op::CopyBytes(..)
        | Op::HeapTryAllocN(..)
        | Op::HeapFree(_)
        | Op::Store(..)
        | Op::VolatileStore(..)
        | Op::AtomicStore(..)
        | Op::AtomicAdd { .. }
        | Op::CriticalEnter
        | Op::CriticalExit
        | Op::BoundsCheck(..)
        | Op::GpuLocalId(_)
        | Op::GpuWorkgroupId(_)
        | Op::GpuBarrier
        | Op::FBin(..)
        | Op::FNeg(_)
        | Op::FCvt(..) => Def::Plain,
    }
}

/// The actions of one instruction (§5.4). `call` gives each argument's kind from the call's
/// side-table entry; without one, every argument is a deep write (default deny, §4.2).
pub fn effects<'a>(op: &'a Op, call: Option<&CallSite>) -> Vec<Effect<'a>> {
    if let Some((m, _, p)) = marker(op) {
        return match (m, p) {
            (Marker::Move, Some(place)) => vec![Effect::Move { place }],
            (Marker::StorageDead, Some(slot)) => vec![Effect::StorageDead { slot }],
            (Marker::Suspend, _) => vec![Effect::Suspend],
            (m, Some(ptr)) if m.is_borrow() => vec![Effect::Borrow { kind: m, ptr }],
            // A malformed marker has no action, and `check::verify` rejects any marker left
            // in the IR.
            _ => vec![],
        };
    }
    match op {
        Op::Load(p) | Op::VolatileLoad(p) => vec![Effect::Read { ptr: p }],
        Op::Store(p, v) | Op::VolatileStore(p, v) => {
            vec![
                Effect::Write { ptr: p },
                Effect::Store { value: v, into: p },
            ]
        }
        Op::CopyBytes(d, s, n) => vec![
            Effect::Read { ptr: s },
            Effect::Write { ptr: d },
            Effect::CopyOrigins { from: s, into: d },
            Effect::Use { value: n },
        ],
        Op::AtomicLoad(p) => vec![Effect::Atomic { ptr: p }],
        Op::AtomicStore(p, v) => {
            vec![
                Effect::Atomic { ptr: p },
                Effect::Store { value: v, into: p },
            ]
        }
        Op::AtomicAdd { ptr, val, .. } => {
            vec![Effect::Atomic { ptr }, Effect::Use { value: val }]
        }
        // It stores the new pointer, an owning root with an empty origin: a write.
        Op::HeapTryAllocN(_, n, dst) => vec![Effect::Write { ptr: dst }, Effect::Use { value: n }],
        Op::HeapFree(p) => vec![Effect::WriteAll { ptr: p }],
        Op::Call(f, args) | Op::CallExtern(f, args) | Op::CallIndirect(f, args) => {
            let indirect = matches!(op, Op::CallIndirect(..));
            let mut out: Vec<Effect> = args
                .iter()
                .enumerate()
                .map(|(k, a)| match call.and_then(|c| c.args.get(k)) {
                    Some(ArgKind::Shared | ArgKind::Copy) => Effect::DeepRead { arg: a },
                    Some(ArgKind::Value) => Effect::Use { value: a },
                    Some(ArgKind::Out) => Effect::OutSlot { dest: a },
                    Some(ArgKind::Unique | ArgKind::Owned) | None => Effect::DeepWrite { arg: a },
                })
                .collect();
            if indirect {
                // §5.4: as `call`, with the union of the summaries of the address-taken
                // functions of the fnptr's type, plus a foreign call's for a plain fnptr type
                // (see `Effect::IndirectSummary`).
                out.push(Effect::Use { value: f });
                out.push(Effect::IndirectSummary { fnptr: f });
            } else {
                out.push(Effect::Summary { callee: f });
            }
            out
        }
        Op::FnPtrIsNull(p) => vec![Effect::Use { value: p }],
        Op::FnPtrNull(_) => vec![],
        Op::CriticalExit => vec![Effect::CriticalExit],
        Op::ElemAddr(_, i) | Op::HeapAllocN(_, i) => vec![Effect::Use { value: i }],
        Op::BoundsCheck(i, n) => vec![Effect::Use { value: i }, Effect::Use { value: n }],
        Op::FieldAddr(..)
        | Op::StackAlloc(_)
        | Op::GlobalAddr(_)
        | Op::FuncAddr(_)
        | Op::HeapAlloc(_)
        | Op::GpuSharedAlloc(_)
        | Op::GpuLocalId(_)
        | Op::GpuWorkgroupId(_)
        | Op::GpuBarrier
        | Op::CriticalEnter
        | Op::Const(..)
        | Op::Bin(..)
        | Op::Not(_)
        | Op::Cmp(..)
        | Op::Zext(..)
        | Op::Sext(..)
        | Op::Trunc(..)
        | Op::IntToPtr(..)
        | Op::FBin(..)
        | Op::FNeg(_)
        | Op::FCvt(..) => vec![],
    }
}

/// The actions of a terminator (§5.4): uses of its arguments; `ret` is a return.
pub fn term_effects(t: &Term) -> Vec<Effect<'_>> {
    fn uses(a: &[String]) -> Vec<Effect<'_>> {
        a.iter().map(|v| Effect::Use { value: v }).collect()
    }
    match t {
        Term::Br(_, a) => uses(a),
        Term::CondBr(c, (_, a), (_, d)) => {
            let mut v = vec![Effect::Use { value: c }];
            v.extend(uses(a));
            v.extend(uses(d));
            v
        }
        Term::Switch(c, (_, a), cases) => {
            let mut v = vec![Effect::Use { value: c }];
            v.extend(uses(a));
            for (_, (_, a)) in cases {
                v.extend(uses(a));
            }
            v
        }
        Term::Ret(r) => vec![Effect::Return {
            value: r.as_deref(),
        }],
        Term::Trap(_) => vec![],
    }
}

// ---------------------------------------------------------------------------------------------
// Dump (`oir dump --markers`)

/// The marked IR of `f` as text, each marker with its side-table entry and each call with its
/// argument kinds as a comment.
pub fn dump(f: &MarkedFunc) -> String {
    let mut out = String::new();
    let func = &f.func;
    let ps: Vec<String> = func
        .params
        .iter()
        .map(|(n, t)| format!("{n}: {}", ir::print::ty(t)))
        .collect();
    out.push_str(&format!(
        "fn {}({}) -> {} {{\n",
        func.name,
        ps.join(", "),
        ir::print::ty(&func.ret)
    ));
    for (bi, b) in func.blocks.iter().enumerate() {
        out.push_str(&ir::print::block_head(b));
        for (k, i) in b.insts.iter().enumerate() {
            if let Some((m, site, p)) = marker(&i.op) {
                let lhs = i
                    .dest
                    .as_ref()
                    .map(|d| format!("{d} = "))
                    .unwrap_or_default();
                let opnd = p.map(|p| format!(" {p}")).unwrap_or_default();
                let note = f
                    .sites
                    .get(site)
                    .map(|s| {
                        let r = s
                            .resume
                            .as_ref()
                            .map(|r| format!(", resumes at ^{r}"))
                            .unwrap_or_default();
                        format!("  ; {} line {}: {}{r}", s.role.name(), s.line, s.text)
                    })
                    .unwrap_or_default();
                out.push_str(&format!("    {lhs}{}{opnd}{note}\n", m.name()));
                continue;
            }
            out.push_str("    ");
            out.push_str(&ir::print::inst(i));
            if let Some(c) = f.call(bi, k) {
                let ks: Vec<&str> = c.args.iter().map(|a| a.name()).collect();
                out.push_str(&format!("  ; {}({})", c.callee, ks.join(", ")));
            }
            out.push('\n');
        }
        out.push_str("    ");
        out.push_str(&ir::print::term(&b.term));
        out.push('\n');
    }
    out.push_str("}\n");
    out
}

// ---------------------------------------------------------------------------------------------
// Shadow mode (RFC-0013 stage 2, migration step M1 of §10)

/// The IR borrow check of RFC-0013 §5 on a program's marked IR ([`super::loans::check`]).
pub fn check(m: &Marked) -> Vec<Diag> {
    super::loans::check(m)
}

/// Both checkers on one program (§10, M1). The old checker decides; the IR check's verdict is
/// only compared with it.
#[derive(Debug, Clone)]
pub struct Shadow {
    /// The frontend's verdict, with every rule on (what M1 ships).
    pub old: Result<(), Diag>,
    /// The frontend's verdict with its syntactic loan pass off (§11.10, B F12): `None` when the
    /// old checker accepts (then it is the same program).
    pub old_off: Option<Result<(), Diag>>,
    /// The IR check's errors on the marked IR, from the compile that got that far (with the
    /// loan pass on when it accepts, off otherwise); `None` when neither compile lowered.
    pub ir: Option<Vec<Diag>>,
    /// The marked IR the IR check ran on.
    pub marked: Option<Marked>,
}

impl Shadow {
    /// The IR check accepts.
    pub fn ir_accepts(&self) -> Option<bool> {
        self.ir.as_ref().map(Vec::is_empty)
    }
}

/// Compile `src` (as a program, or as a C library with `lib`) with both checkers (§10, M1).
pub fn shadow(src: &str, cand: Candidate, lib: bool) -> Shadow {
    shadow_with(|| {
        if lib {
            super::compile_library(src, cand)
        } else {
            super::compile_with(src, cand)
        }
    })
}

/// [`shadow`] for a package directory (RFC-0008: `main.onu` and its module tree).
pub fn shadow_dir(root: &std::path::Path, cand: Candidate) -> Shadow {
    shadow_with(|| super::modules::compile_dir(root, cand).map(|p| p.module))
}

fn shadow_with(build: impl Fn() -> Result<ir::Module, Diag>) -> Shadow {
    let compile = |_: ()| {
        let (m, funcs) = with_marked(&build);
        m.map(|module| Marked { module, funcs })
    };
    match compile(()) {
        Ok(mk) => Shadow {
            old: Ok(()),
            old_off: None,
            ir: Some(check(&mk)),
            marked: Some(mk),
        },
        Err(d) => {
            let off = test_only_without_old_checker(|| compile(()));
            match off {
                Ok(mk) => Shadow {
                    old: Err(d),
                    old_off: Some(Ok(())),
                    ir: Some(check(&mk)),
                    marked: Some(mk),
                },
                Err(d2) => Shadow {
                    old: Err(d),
                    old_off: Some(Err(d2)),
                    ir: None,
                    marked: None,
                },
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inst(dest: &str, op: Op, line: usize) -> Inst {
        Inst {
            dest: (!dest.is_empty()).then(|| dest.to_string()),
            op,
            line,
        }
    }

    /// A captured function with one `&mut` loan used by a store, and the function a rewrite
    /// made of it: as `keep_across_await` does, it spills `%x` right after its definition (a
    /// store on the same line as the marked store) and names the stored value of the marked
    /// store anew. That is the shape of the review's reproducer (PR #182, round 2).
    fn rewritten() -> (MarkedFunc, Func) {
        let src = "onuri.ir 0
fn @f() -> unit {
  ^entry:
    %a = stack.alloc u32
    %slot = stack.alloc u32
    %x = const u32 1
    %y = const u32 2
    store %a, %y
    ret
}
";
        let module = crate::parse::parse(src).unwrap_or_else(|d| panic!("{}", d.to_json()));
        let plain = module.func("@f").unwrap().clone();
        // All on one source line, as the statements of the reproducer are.
        let line = plain.blocks[0].insts[4].line;
        let mut marked = plain.clone();
        for i in &mut marked.blocks[0].insts {
            i.line = line;
        }
        let mut fin = marked.clone();
        marked.blocks[0]
            .insts
            .insert(4, marker_inst(Marker::Unique, 0, Some("%a".into()), line));
        marked.blocks[0].insts[5].op = Op::Store("%bk.0".into(), "%y".into());
        let spill = inst("", Op::Store("%slot".into(), "%x".into()), line);
        let again = inst("%keep.1", Op::Load("%slot".into()), line);
        fin.blocks[0].insts[4].op = Op::Store("%a".into(), "%keep.1".into());
        fin.blocks[0].insts.insert(4, again.clone());
        fin.blocks[0].insts.insert(3, spill.clone());
        let mf = MarkedFunc {
            func: marked,
            sites: Vec::new(),
            calls: Vec::new(),
            locals: Vec::new(),
            params: Vec::new(),
            rewrite: Rewrite {
                inserted: vec![spill, again],
                renamed: HashMap::from([("%keep.1".to_string(), "%y".to_string())]),
            },
        };
        (mf, fin)
    }

    /// The marked store keeps its loan through the rewrite: `%bk.0` is the address of the
    /// store that had it, not of the spill the rewrite put in front of it.
    #[test]
    fn remark_keeps_a_loan_on_the_instruction_that_had_it() {
        let (mf, fin) = rewritten();
        let (out, at) = remark(&mf, &fin).expect("the function is followed");
        let stores: Vec<&Op> = out.blocks[0]
            .insts
            .iter()
            .map(|i| &i.op)
            .filter(|o| matches!(o, Op::Store(..)))
            .collect();
        assert_eq!(
            stores,
            [
                &Op::Store("%slot".into(), "%x".into()),
                &Op::Store("%bk.0".into(), "%keep.1".into())
            ]
        );
        assert!(remark_holds(&mf, &out, &at));
        let mut plain = out.clone();
        erase(&mut plain);
        assert_eq!(plain, fin);
    }

    /// A rewrite that does not report what it did is not guessed at: without the list of
    /// inserted instructions, or without the rename, the function is not followed (and
    /// `loan_funcs` counts it as untracked).
    #[test]
    fn remark_follows_only_what_the_rewrite_reported() {
        let (mf, fin) = rewritten();
        let mut silent = mf.clone();
        silent.rewrite = Rewrite::default();
        assert!(remark(&silent, &fin).is_none());
        let mut no_rename = mf.clone();
        no_rename.rewrite.renamed.clear();
        assert!(remark(&no_rename, &fin).is_none());
        let mut no_spill = mf.clone();
        no_spill.rewrite.inserted.remove(0);
        assert!(remark(&no_spill, &fin).is_none());
        // An instruction the rewrite inserted is never taken for a captured one, even when it
        // has the same operation on the same line: here the report lists the real store as
        // inserted too, so the only store left to match is the spill.
        let mut wrong = mf.clone();
        wrong.rewrite.inserted.push(inst(
            "",
            Op::Store("%a".into(), "%keep.1".into()),
            fin.blocks[0].insts[0].line,
        ));
        assert!(remark(&wrong, &fin).is_none());
        let m = Marked {
            module: ir::Module {
                fns: vec![fin.clone()],
                ..crate::parse::parse("onuri.ir 0\n").unwrap()
            },
            funcs: vec![silent],
        };
        assert_eq!(loan_funcs(&m).untracked, ["@f"]);
    }

    /// The post-condition on hand-made misalignments, each of which still gives the module's
    /// function when its markers are erased (the only test the first `remark` had): the marker
    /// attached in front of the spill with its loan used by nothing (what the first `remark`
    /// produced for the review's reproducer), the loan dropped from the store that had it, the
    /// loan used by a second instruction, and two captured instructions at one place.
    #[test]
    fn the_post_condition_rejects_a_misaligned_loan() {
        let (mf, fin) = rewritten();
        let (good, at) = remark(&mf, &fin).unwrap();
        let erased = |f: &Func| {
            let mut p = f.clone();
            erase(&mut p);
            p
        };
        let pos = |f: &Func, op: &Op| f.blocks[0].insts.iter().position(|i| i.op == *op).unwrap();
        let marked_store = (0usize, 5usize);
        assert!(matches!(
            mf.func.blocks[0].insts[marked_store.1].op,
            Op::Store(..)
        ));

        // 1. The first `remark`: the marked store is taken to be the spill store, the module's
        //    operands are kept, and `%bk.0` is used nowhere.
        let mut bad = fin.clone();
        let spill = pos(&bad, &Op::Store("%slot".into(), "%x".into()));
        bad.blocks[0]
            .insts
            .insert(spill, mf.func.blocks[0].insts[4].clone());
        let mut bad_at = Moved::new();
        // %a, %slot, %x, the marker, the spill taken for the marked store; `%y` after it.
        for (k, j) in [(0, 0), (1, 1), (2, 2), (4, 3), (5, 4), (3, 5)] {
            bad_at.insert((0, k), (0, j));
        }
        bad_at.insert((0, usize::MAX), (0, usize::MAX));
        assert_eq!(erased(&bad), fin, "erasing the markers shows nothing");
        assert!(!remark_holds(&mf, &bad, &bad_at));

        // 2. Every instruction at its place, but the store that had the loan lost it.
        let mut lost = good.clone();
        let j = at[&marked_store].1;
        lost.blocks[0].insts[j].op = Op::Store("%a".into(), "%keep.1".into());
        assert_eq!(erased(&lost), fin);
        assert!(!remark_holds(&mf, &lost, &at));

        // 3. The loan is also used by an instruction whose captured form did not use it.
        let mut extra = good.clone();
        let again = pos(&extra, &Op::Load("%slot".into()));
        extra.blocks[0]
            .insts
            .push(inst("", Op::Store("%bk.0".into(), "%x".into()), 1));
        assert!(again < extra.blocks[0].insts.len());
        assert!(!remark_holds(&mf, &extra, &at));

        // 4. Two captured instructions at one place.
        let mut twice = at.clone();
        twice.insert((0, 3), at[&marked_store]);
        assert!(!remark_holds(&mf, &good, &twice));

        assert!(remark_holds(&mf, &good, &at));
    }
}
