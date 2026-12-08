//! Debug-only run-time checks for the borrow-checker soundness fuzzer
//! (the `fuzz-borrow` crate, `oir-fuzz-borrow`). They are off unless a run calls
//! [`Machine::enable_debug_checks`](super::Machine::enable_debug_checks); a normal run never
//! creates this state, so its behaviour and speed do not change. No back end sees any of it.
//!
//! A program the frontend accepts must never trip one of these. Each is a fault no safe
//! program can cause, on top of the interpreter's own `use after free`.
//!
//! # The physical checks (#133)
//!
//! - **Stale reads (buffer generation and length).** After a call to a std collection method
//!   (`@FixedVec<u32, 4>.clear`, `@Vec<u32>.truncate`, …) the element slots past the
//!   collection's length are *dead*; a later write makes a slot live again. Reading a dead
//!   slot is a read through a view formed before the collection shrank. A reallocated or
//!   dropped buffer is freed, so reading it is the existing `use after free`.
//! - **Scope ends.** The stack objects of a call are freed when it returns, so a view of a
//!   callee's local that outlived the call (`view_store_escape`) is a use after scope end.
//! - **Alias stamps** (a small, tree-borrows-like model). The fuzzer names the reference
//!   parameters of each function ([`DebugChecks::protect`]); every call tags the pointer it
//!   passes with a fresh tag that remembers the tag it was derived from, the memory it covers
//!   and the time it was made. Tags travel with the pointer value through `elem.addr`,
//!   `field.addr`, loads and stores. Then:
//!   - a read through a `&` tag of a slot written (or killed) after the tag was made is a
//!     stale read: something changed the memory while a shared borrow of it was live;
//!   - a write through a `&` tag is a write through a shared view;
//!   - while a call with a `&mut` parameter runs, an access to the memory that parameter
//!     covers through a pointer not derived from it is an alias of a unique borrow.
//!
//! # The loan tracker (RFC-0013 §11.4, issue #175)
//!
//! [`Machine::enable_loan_tracker`](super::Machine::enable_loan_tracker) adds the part that
//! plain memory checks miss: a view into a slot that was moved out and filled again, a view
//! used after its owner was moved, and a read of a slot whose destructor already ran. With
//! it on:
//!
//! - **Every pointer carries its loan.** A pointer made by `elem.addr` or `field.addr`, and an
//!   owning pointer loaded from memory (a collection's buffer), gets a tag of its own whose
//!   parent is the tag of the pointer it was made from (§5.2: every pointer value is a loan).
//!   A pointer is stored with the marker's or parameter's loan it was computed from, and a
//!   borrowed pointer loaded from memory keeps the tag it was stored with (§5.3). The
//!   program's functions run as their *marked* IR ([`LoanFuncs`]), so each `borrow.shared`,
//!   `borrow.unique` and `borrow.two_phase` marker of §4.3 makes the loan the static check
//!   sees, with its kind and source line. Every source function does: a task's poll function,
//!   a function with a `call_indirect`, and a function the frontend rewrote after its marked
//!   IR was captured (an entry guard, a null check) included. One that could not be run that
//!   way is named in [`LoanFuncs::untracked`] and counted by the fuzzer, never run silently.
//! - **A write invalidates the loans it does not go through** (§5.5). Each slot remembers its
//!   last write and the tag it went through. An access through a tag `t` is a
//!   `dynamic loan violation` when the slot was written, after `t` or one of its ancestors
//!   was made, through a pointer that is not derived from that tag. Reads invalidate nothing
//!   (ADR-0029). Besides `store` and `copy.bytes`, these count as a write through their
//!   pointer, of everything under it (the buffers of the `Vec`s it holds included, §5.4's
//!   deep access): a `move` marker; a call's `&mut` and by-value resource arguments, as the
//!   call side table names them (so `v.remove(0)` invalidates every view of `v`, whichever
//!   slots it happens to touch); and entering a function with a `&mut` parameter.
//!   A `borrow.*` marker checks no slot: the loan it makes is a child of its operand's and
//!   is ended wherever that one is, so an access through it is checked against the parent
//!   too (the marker's operand is the place a view is formed from, so it does not know which
//!   slots the new view covers; an empty view covers none). Passing a pointer whose loan is
//!   already invalid as a `&mut` or by-value argument is a violation: before a deep
//!   write stamps a slot as written through its loan, that loan is checked for the slot, for
//!   everything the write covers (the whole extent of a `&mut` view, by its length, and the
//!   buffers the value owns), at the call and again at the callee's entry. A stamp without
//!   the check would erase the record of the conflicting write it should have reported.
//! - **Poisoned slots.** A slot is dead, as past a collection's length, after its
//!   `storage.dead` marker, after the destructor or drop glue called on it returned, and,
//!   inside a collection method, past the length the method has stored when it calls a
//!   destructor (the element was moved out). Emptying a slot is also a write through the
//!   pointer whose owner emptied it, so every other loan on it is invalid from then on, even
//!   after the slot is filled again.
//! - **A whole global as a generated method's receiver.** `G.clear()` may run a destructor
//!   that changes `G` by name; the generators hold nothing across that call (§7.2 rule 2), and
//!   the static check exempts this receiver from rule B for the same reason (ADR-0023
//!   decision 4). So the receiver loan of a std collection method on a whole global is not
//!   invalidated by a write through another path; the loans it was made from still are
//!   (`let r = &mut G; r.clear();`), and so is a pointer the method computed before the
//!   destructor ran and used after it, which checks §7.2 rule 2 at run time.
//!
//! The tracker follows the rules of §5.4 and §5.5 on the instructions that run; the physical
//! checks above and `borrowck::test_only_tight_growth` do not depend on them. What it does not
//! model: loan kinds beyond "a write through a shared loan" (a unique loan moved while a loan
//! derived from it is live, E0505), `suspend` (a task keeps no pointer across an `await`, so
//! there is no tag to carry over; `a2` is the static rule), and the end of a scope inside a
//! generated function (a collection method, drop glue, a task's `start` and `cancel`), which
//! has no markers: there it follows the tags of address computations.
//!
//! **The whole test suite under the tracker.** In a build with the cargo feature
//! `test-loan-tracker`, and only there, the environment variable `ONURI_TEST_LOAN_TRACKER`
//! makes every [`Machine`](super::Machine) start with the debug checks and the tracker on (no
//! reference parameters named, no marked IR: address computations, ownership and poisoning
//! only). `ONURI_TEST_LOAN_TRACKER=1 cargo test --workspace --features
//! onuri-interp/test-loan-tracker` then shows that no test program trips it; the tests that
//! expect a particular fault of the plain interpreter are the only ones that may differ.
//! Nothing enables the feature, so the `oir` that ships never reads the variable
//! (`interp/tests/loan_tracker_env.rs`).
//!
//! # Drop accounting and what a method's own code does (issue #201)
//!
//! Things the checks above could not see, and now do. All but the last depend on no loan
//! rule, so they run with and without the loan tracker.
//!
//! - **Each resource value is dropped once.** A slot remembers which value it holds: a `store`
//!   makes a new one, and a `copy.bytes` of a type that holds a resource (a type with a
//!   `#[drop]` function, [`DebugChecks::destructors`]) carries the value to its destination,
//!   since a resource is never copied, only moved. When a destructor is entered on a value it
//!   already ran on (through another copy of it), that is a `double drop`. When the drop glue
//!   of a `Vec` or `FixedVec` of resources returns and an element below the length has not
//!   had its destructor run (it was pushed while the glue ran), that is a `lost drop`.
//! - **A dropped element is gone at once.** When a destructor returns, the value it ran on is
//!   dead (loan tracker), also when drop glue called it for an element or a field, so a later
//!   destructor of the same drop that reads it is a stale read. Only the destructor that a
//!   type's own glue calls on the same value is not the end of it: the glue drops the fields
//!   after it.
//! - **A method's own shrinking store.** When a collection method stores a lower length into
//!   its receiver, the element slots from the new length up to the old one are dead from that
//!   instruction on, not only when the method returns. The one exception is a store of
//!   exactly one less in a method that moves an element out after lowering the length
//!   ([`moves_out`]: `pop`, `truncate`; `remove` and `swap_remove` move first): the slot at
//!   the new length is the element it is moving, and it dies when the method returns or
//!   calls a destructor. Anywhere else (a `get`, an `insert`,
//!   a `push` that stores a lower length) the slot dies at the store. A collection's drop glue
//!   is watched the same way, with no exception: it never lowers the length of the value it
//!   drops, so the elements it would drop after such a store are gone.
//! - **`copy.bytes` reads.** Copying a struct out of a slot that is past its collection's
//!   length is a stale read like a `load`; so is copying a value none of whose slots holds a
//!   value (each slot dead for any reason, or never written: a fresh buffer's slots past the
//!   length). A fixed collection moved whole still copies its spare slots: the spare capacity
//!   of every `FixedVec`, `FixedString` and `FixedMap` inside the copied type is exempt, and a
//!   value with one live slot is a value (the tag of an enum whose unused payload was dropped
//!   and written again).
//! - **An address inside an array stays in it** (loan tracker; #222's review). `field.addr`
//!   of an array field, and `elem.addr` from a pointer to an array that no bound covers yet,
//!   tag their result with the array's slots, and every address computed from that one
//!   (`elem.addr`, `field.addr`, a `borrow.*` marker) keeps the bound. An array inside an
//!   array is its own bound only where the source indexes it (#251): an `elem.addr` to an
//!   inner array with an index the function bounds-checks (`g.m[i]`). Lowering walks a nested
//!   array with the inner array's pointer from an unchecked constant 0 (`[[0u16; 5]; 4]` is
//!   filled by one loop of 20), and that walk keeps the outer bound. A reference parameter of
//!   a source function keeps the bound of the address passed to it, and one of array type no
//!   more than its own array ([`Dbg::narrow`]; #251). An access through a bounded address
//!   outside its array is a fault, also where the object goes on after the array (a
//!   `FixedVec`'s `len`). Computing such an address is not: an empty view at the end of an
//!   array points at the next field. A pointer loaded from memory starts unbounded.
//!
//! Both models assume `&` gives no interior mutability: nothing may change memory a live `&`
//! view covers. That holds for the subset the fuzzer generates (no `Atomic` behind `&`, no
//! `Ring`, whose methods are atomic); a program that writes through `&Atomic<T>` would be a
//! false alarm here.

use std::collections::{HashMap, HashSet};

use crate::ir::Func;

/// Whether the generated collection method `f` moves an element out of its receiver by
/// lowering the length by one first (issue #201): only in these may a store of exactly one less
/// leave the slot at the new length readable until the method returns or calls a destructor.
/// In every other method, and in drop glue, any lower length kills every slot it uncovers.
/// `remove` and `swap_remove` (of every collection) store the new length only after moving
/// the element out, so they need no exemption (#251; #245's review).
pub fn moves_out(f: &str) -> bool {
    const MOVES_OUT: [&str; 2] = [".pop", ".truncate"];
    !f.starts_with("@drop.") && MOVES_OUT.iter().any(|m| f.ends_with(m))
}

/// What the debug checks need from the program besides its IR.
#[derive(Debug, Clone, Default)]
pub struct DebugChecks {
    /// For each IR function (`@f`), the reference parameters each call tags.
    pub protect: HashMap<String, Vec<Protect>>,
    /// The IR functions that are a resource's destructor (`#[drop(f)]`). The loan tracker
    /// poisons the value such a function was called on once it returns.
    pub destructors: HashSet<String>,
}

/// A reference parameter: `ptr` is its IR parameter (`%arg.s`), `len` the length parameter
/// of a view (`%arg.s.len`), and `unique` whether it is `&mut`.
#[derive(Debug, Clone)]
pub struct Protect {
    pub ptr: String,
    pub len: Option<String>,
    pub unique: bool,
}

/// What the loan tracker does at one instruction of a function's marked IR.
#[derive(Debug, Clone, PartialEq)]
pub enum LoanAct {
    /// An ordinary instruction.
    Run,
    /// `%r = borrow.* %p`: `%r` is `%p` with a new loan (`unique` for `borrow.unique` and
    /// `borrow.two_phase`), made at source line `line`.
    Borrow { unique: bool, line: usize },
    /// `move %p`: a write of everything under `%p`, through `%p`.
    Move,
    /// `storage.dead %p`: the slots of `%p` are dead.
    Dead,
    /// A marker with no run-time effect (`suspend`).
    Skip,
    /// A call whose side-table entry passes these arguments (by position) as `&mut` or as a
    /// resource by value: each is a write of everything under it, through it.
    Call(Vec<usize>),
}

/// The marked IR of one function (RFC-0013 §4.3) as the loan tracker runs it: `func` with its
/// marker instructions in place, and for each instruction what the tracker does there.
#[derive(Debug, Clone)]
pub struct LoanFunc {
    pub func: Func,
    /// Indexed by block, then instruction.
    pub acts: Vec<Vec<LoanAct>>,
}

/// The functions of a program that the loan tracker runs as marked IR, by IR name
/// (`front::borrowck::loan_funcs` builds it). A function not listed runs as it is: a generated
/// function, which has no markers and is followed by its address computations alone, or one
/// of `untracked`.
#[derive(Debug, Clone, Default)]
pub struct LoanFuncs {
    pub funcs: HashMap<String, LoanFunc>,
    /// The source functions whose marked IR could not be lined up with the module's function
    /// (`front::borrowck::loan_funcs`). They run as plain IR, so the tracker sees no `borrow.*`
    /// loan, no `move` and no scope end in them: a clean run of a program with one is not
    /// evidence that its loans are sound, and `oir-fuzz-borrow` counts and reports them.
    pub untracked: Vec<String>,
}

/// What a tag is.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// An address computed from the parent's (`elem.addr`, `field.addr`, an owning pointer
    /// loaded through it): a loan with no kind of its own. Only the loan tracker makes these.
    Derived,
    /// A `&` parameter, or a `borrow.shared` marker.
    Shared,
    /// A `&mut` parameter, or a `borrow.unique` or `borrow.two_phase` marker.
    Unique,
}

/// A borrow tag. Tag ids start at 1 (0 is "untagged": a root, which is never invalid).
struct Tag {
    parent: u32,
    kind: Kind,
    /// The clock when the tag was made.
    born: u64,
    /// The clock when the borrow began; for a `&` tag derived from another `&` tag, the
    /// parent's (a reborrow of a shared borrow is as old as it). Used without the loan tracker.
    stamp: u64,
    /// A parameter's tag: the memory it covers. Empty (`lo == hi`) for every other tag.
    obj: usize,
    lo: u64,
    hi: u64,
    /// Index into [`Dbg::names`]: the function whose parameter or marker made the tag.
    func: u32,
    /// The source line of the marker that made the tag; 0 for a parameter.
    line: u32,
    /// A marker's loan on a whole global, passed as the receiver of a generated collection
    /// method ([`Dbg::open`]): a write by another path does not invalidate it.
    open: bool,
    /// Loan tracker: the array an address with this tag lies in, as an index into
    /// [`Dbg::extents`] plus one (0: none). Kept in the tag, so a bound costs no entry of its
    /// own per address computed (#251).
    bound: u32,
}

/// The most tags one run makes; past it nothing new is tagged (the checks stay sound, they
/// only see less).
const MAX_TAGS: usize = 1 << 22;

/// Why a slot counts as written.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Cause {
    Write,
    /// A `&mut` or by-value argument of a call, or a `&mut` parameter at entry.
    Call,
    Move,
    Dead,
    /// Dead because its collection's length no longer covers it (the other deaths are
    /// [`Cause::Dead`]: a scope end, a destructor).
    Spare,
}

/// What the debug checks know of a running `copy.bytes`: whether it carries the values it
/// copies, and the source slots (object, from, to) that may be dead.
pub(super) type CopyPlan = (bool, Vec<(usize, usize, usize)>);

#[derive(Default)]
pub(super) struct Dbg {
    cfg: DebugChecks,
    /// The loan tracker is on (RFC-0013 §11.4).
    pub loans: bool,
    clock: u64,
    /// Each slot's last write or kill: when, through which tag, and what it was.
    last: HashMap<(usize, usize), (u64, u32, Cause)>,
    dead: HashSet<(usize, usize)>,
    tags: Vec<Tag>,
    names: Vec<String>,
    /// The `&mut` tags of the calls now running.
    live_unique: Vec<u32>,
    /// The stack objects of each running call (innermost last).
    pub frames: Vec<Vec<usize>>,
    /// Stack objects freed when their call returned.
    pub scope_freed: HashSet<usize>,
    /// The receivers of the std collection methods now running (innermost last); kept only
    /// with the loan tracker.
    pub receivers: Vec<super::Val>,
    /// The innermost running call is drop glue (`@drop.T`).
    pub in_glue: bool,
    /// What the innermost running call was called on, if it is drop glue: (object, slot, type).
    /// The type is the pointer's shared `Arc<Ty>`; `==` on it compares the types structurally.
    pub glue_arg: Option<(usize, u64, std::sync::Arc<crate::ir::Ty>)>,
    /// The length slot of each collection method's receiver, and of each collection's drop
    /// glue's value, now running (innermost last), in both modes: a lower length stored there
    /// kills the slots it uncovers at once. The flag: the function moves an element out, so a
    /// store of exactly one less leaves the slot at the new length to it ([`moves_out`]).
    pub recv_len: Vec<Option<(super::Val, usize, usize, bool)>>,
    /// Loan tracker: the arrays addresses lie in (object, first slot, end), each once
    /// (`extent_ix`); a tag names its own by [`Tag::bound`]. An access through the tag outside
    /// it is a fault, also inside the same object. The list grows with the arrays bounded,
    /// not with the addresses computed into them.
    extents: Vec<(usize, usize, usize)>,
    extent_ix: HashMap<(usize, usize, usize), u32>,
    /// For each function run, the values it passes to a `bounds.check` as the index
    /// ([`Dbg::index_checked`]).
    checked: HashMap<String, HashSet<String>>,
    /// The resource types of the program: the struct each `#[drop]` function takes, and that
    /// function.
    pub res_types: HashMap<String, String>,
    /// The value each slot holds, for the slots that were asked ([`Dbg::value`]).
    vids: HashMap<(usize, usize), u64>,
    next_vid: u64,
    /// The (value, destructor) pairs that ran.
    dropped: HashSet<(u64, u32)>,
    /// Test use only ([`Machine::record_drop_sites`](super::Machine::record_drop_sites)): the
    /// generated collection functions now running, outermost first, each with the global that what
    /// it was called on lies in, if any; and how often a `#[drop]` function was entered under
    /// each such stack.
    pub gen_frames: Option<Vec<(String, Option<usize>)>>,
    pub drop_sites: std::collections::BTreeMap<String, u64>,
    /// The `copy.bytes` now running: whether it carries the values it copies, and the source
    /// slots (object, from, to) that may be dead (spare capacity copied with its collection).
    pub copy: Option<CopyPlan>,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Access {
    Read,
    Write,
    /// The source of `copy.bytes` inside spare capacity that is copied with its collection: a
    /// dead slot may be copied (a fixed collection moved whole).
    Copy,
    /// The source of any other `copy.bytes`: a slot past its collection's length may not.
    CopyLive,
    /// A call argument written through (a deep write): the loan must be valid, the slot
    /// need not be live. (The message still names a reborrow, which no longer checks.)
    Use,
}

impl Dbg {
    pub fn new(cfg: DebugChecks) -> Self {
        Dbg {
            cfg,
            frames: vec![Vec::new()],
            names: vec![String::new()],
            ..Dbg::default()
        }
    }

    fn tag(&self, t: u32) -> &Tag {
        &self.tags[t as usize - 1]
    }

    /// Whether `t` is `anc` or was derived from it.
    fn descends(&self, mut t: u32, anc: u32) -> bool {
        // A tag is younger than its parent, so the walk can stop below `anc`.
        while t >= anc && t != 0 {
            if t == anc {
                return true;
            }
            t = self.tag(t).parent;
        }
        false
    }

    /// How a message names the loan of tag `t`.
    fn loan_name(&self, t: &Tag) -> String {
        let f = &self.names[t.func as usize];
        match (t.kind, t.line) {
            (Kind::Derived, _) => "an address computed before the change".into(),
            (Kind::Shared, 0) => format!("`&` parameter of `{f}`"),
            (Kind::Unique, 0) => format!("`&mut` parameter of `{f}`"),
            (Kind::Shared, l) => format!("shared loan made at line {l} of `{f}`"),
            (Kind::Unique, l) => format!("unique loan made at line {l} of `{f}`"),
        }
    }

    /// Check one access to slot `i` of object `o` through a pointer with tag `tag`.
    pub fn check(&self, tag: u32, o: usize, i: usize, a: Access) -> Result<(), String> {
        if tag != 0
            && let Some((bo, lo, hi)) = self.bound_of(tag)
            && bo == o
            && !(lo..hi).contains(&i)
        {
            return Err(
                "debug check: access outside the array it indexes: the address was computed by `elem.addr` past the array's end (or before its start), into the rest of the object that holds it"
                    .into(),
            );
        }
        if a == Access::CopyLive
            && self.dead.contains(&(o, i))
            && self.last.get(&(o, i)).is_some_and(|l| l.2 == Cause::Spare)
        {
            return Err(
                "debug check: stale read: `copy.bytes` from a slot past its collection's current length (the element was moved out or the collection shrank)"
                    .into(),
            );
        }
        if a == Access::Read && self.dead.contains(&(o, i)) {
            return Err(
                if self
                    .last
                    .get(&(o, i))
                    .is_some_and(|l| matches!(l.2, Cause::Dead | Cause::Spare))
                    && self.loans
                {
                    "debug check: stale read: the slot holds no value (it is past its collection's current length, its scope ended, or its destructor ran)"
                    .into()
                } else {
                    "debug check: stale read: the slot is past its collection's current length (a view formed before the collection shrank)"
                    .into()
                },
            );
        }
        if a == Access::Write {
            // A `&mut` borrow made from a `&` one writes through a shared view too.
            let mut p = tag;
            while p != 0 {
                let t = self.tag(p);
                if t.kind == Kind::Shared {
                    return Err(format!(
                        "debug check: write through a shared view ({})",
                        self.loan_name(t)
                    ));
                }
                p = t.parent;
            }
        }
        if self.loans {
            self.check_loan(tag, o, i, a)?;
        } else if tag != 0 && a == Access::Read {
            let t = self.tag(tag);
            if t.kind == Kind::Shared && self.last.get(&(o, i)).is_some_and(|l| l.0 > t.stamp) {
                return Err(format!(
                    "debug check: stale read through a shared view ({}): the memory was changed while the view was live",
                    self.loan_name(t)
                ));
            }
        }
        if a == Access::Use {
            return Ok(());
        }
        for &u in &self.live_unique {
            let t = self.tag(u);
            if t.obj == o && (t.lo..t.hi).contains(&(i as u64)) && !self.descends(tag, u) {
                return Err(format!(
                    "debug check: alias of a unique borrow: memory lent to the `&mut` parameter of `{}` is {} through another path while that call runs",
                    self.names[t.func as usize],
                    if a == Access::Write {
                        "written"
                    } else {
                        "read"
                    }
                ));
            }
        }
        Ok(())
    }

    /// The loan rule (RFC-0013 §5.5, at run time): the slot's last write must have gone through
    /// every loan of `tag`'s chain that is older than it.
    fn check_loan(&self, tag: u32, o: usize, i: usize, a: Access) -> Result<(), String> {
        let Some(&(when, by, cause)) = self.last.get(&(o, i)) else {
            return Ok(());
        };
        // The youngest tag of the chain that is older than the write. Tags above it are older
        // still, and a writer derived from it is derived from them too.
        let mut t = tag;
        while t != 0 && self.tag(t).born > when {
            t = self.tag(t).parent;
        }
        // An open receiver loan (a whole global, module docs) is not invalidated itself; the
        // loans it was made from are judged in its place.
        loop {
            if t == 0 || self.descends(by, t) {
                return Ok(());
            }
            if !self.tag(t).open {
                break;
            }
            t = self.tag(t).parent;
        }
        // Name the loan the stale address was computed from.
        let mut l = self.tag(t);
        while l.kind == Kind::Derived && l.parent != 0 {
            l = self.tag(l.parent);
        }
        if l.kind == Kind::Shared && l.line == 0 && a == Access::Read {
            return Err(format!(
                "debug check: stale read through a shared view ({}): the memory was changed while the view was live",
                self.loan_name(l)
            ));
        }
        Err(format!(
            "debug check: dynamic loan violation: {} through a stale pointer ({}): after it was made, the memory was {}",
            match a {
                Access::Write => "a write",
                Access::Use => "a reborrow or a call argument",
                _ => "a read",
            },
            self.loan_name(l),
            match cause {
                Cause::Write => "written through another path",
                Cause::Call => "lent to a call as `&mut` or given to it by value",
                Cause::Move => "moved out",
                Cause::Dead | Cause::Spare =>
                    "left without a value (its collection shrank, its scope ended or its destructor ran)",
            }
        ))
    }

    /// Slot `i` of `o` was written through `tag`: it is live, and newer than every tag made
    /// before now.
    pub fn wrote(&mut self, tag: u32, o: usize, i: usize) {
        self.clock += 1;
        self.last.insert((o, i), (self.clock, tag, Cause::Write));
        self.dead.remove(&(o, i));
        self.vids.remove(&(o, i));
    }

    /// The value slot `i` of `o` holds (module docs, drop accounting).
    pub fn value(&mut self, o: usize, i: usize) -> u64 {
        let next = &mut self.next_vid;
        *self.vids.entry((o, i)).or_insert_with(|| {
            *next += 1;
            *next
        })
    }

    /// The destructor `f` is entered on the value whose first slot is `i` of `o`: an error if
    /// it already ran on that value; else what to pass to [`Dbg::drop_done`] when it returns.
    pub fn drop_enter(&mut self, f: &str, o: usize, i: usize) -> Result<(u64, u32), String> {
        let key = (self.value(o, i), self.name(f));
        if self.dropped.contains(&key) {
            return Err(format!(
                "debug check: double drop: the destructor `{}` runs on a value it already ran on (the value was moved out and dropped, and a copy of it stayed behind)",
                f.trim_start_matches('@')
            ));
        }
        Ok(key)
    }

    pub fn drop_done(&mut self, key: (u64, u32)) {
        self.dropped.insert(key);
    }

    /// Whether the destructor `f` ran on the value in slot `i` of `o`.
    pub fn was_dropped(&mut self, f: &str, o: usize, i: usize) -> bool {
        let key = (self.value(o, i), self.name(f));
        self.dropped.contains(&key)
    }

    /// Slot `i` of `o` counts as written through `tag` (a deep write of §5.4); its value and
    /// whether it is live do not change.
    pub fn stamp(&mut self, tag: u32, o: usize, i: usize, cause: Cause) {
        self.clock += 1;
        self.last.insert((o, i), (self.clock, tag, cause));
    }

    /// `copy.bytes` copied a slot through `tag`: the destination is dead when the source was.
    pub fn copied(&mut self, tag: u32, src: (usize, usize), dst: (usize, usize)) {
        self.wrote(tag, dst.0, dst.1);
        if self.dead.contains(&src) {
            self.dead.insert(dst);
        }
        if self.copy.as_ref().is_some_and(|c| c.0) {
            let v = self.value(src.0, src.1);
            self.vids.insert(dst, v);
        }
    }

    /// Slots `lo..hi` of `o` no longer hold a value. `by` is the tag of the pointer whose
    /// owner emptied them (a collection method's receiver, a destructor's argument, the slot of
    /// a `storage.dead`): loans that pointer was not derived from are invalid from now on.
    pub fn kill(&mut self, by: u32, o: usize, lo: usize, hi: usize) {
        self.kill_as(by, o, lo, hi, Cause::Dead)
    }

    /// [`kill`](Self::kill) with its cause: [`Cause::Spare`] for slots past a length.
    pub fn kill_as(&mut self, by: u32, o: usize, lo: usize, hi: usize, cause: Cause) {
        for i in lo..hi {
            if self.dead.insert((o, i)) {
                self.clock += 1;
                self.last.insert((o, i), (self.clock, by, cause));
            }
        }
    }

    pub fn protects(&self, f: &str) -> Option<Vec<Protect>> {
        self.cfg.protect.get(f).cloned()
    }

    /// Whether `f` is a destructor or drop glue: the value it was called on is gone when it
    /// returns.
    pub fn destroys(&self, f: &str) -> bool {
        f.starts_with("@drop.") || self.cfg.destructors.contains(f)
    }

    /// Whether `f` is a `#[drop]` function.
    pub fn is_destructor(&self, f: &str) -> bool {
        self.cfg.destructors.contains(f)
    }

    fn name(&mut self, func: &str) -> u32 {
        match self.names.iter().rposition(|n| n == func) {
            Some(k) => k as u32,
            None => {
                self.names.push(func.to_string());
                self.names.len() as u32 - 1
            }
        }
    }

    fn push(&mut self, t: Tag) -> Option<u32> {
        if self.tags.len() >= MAX_TAGS {
            return None;
        }
        self.tags.push(t);
        Some(self.tags.len() as u32)
    }

    /// A new parameter tag derived from `parent` for `lo..hi` of `obj`; `None` past
    /// [`MAX_TAGS`].
    pub fn new_tag(
        &mut self,
        parent: u32,
        unique: bool,
        obj: usize,
        lo: u64,
        hi: u64,
        func: &str,
    ) -> Option<u32> {
        let stamp = if !unique && parent != 0 && self.tag(parent).kind == Kind::Shared {
            self.tag(parent).stamp
        } else {
            self.clock
        };
        self.clock += 1;
        let (born, func) = (self.clock, self.name(func));
        let t = self.push(Tag {
            parent,
            kind: if unique { Kind::Unique } else { Kind::Shared },
            born,
            stamp,
            obj,
            lo,
            hi,
            func,
            line: 0,
            open: false,
            bound: 0,
        })?;
        if unique {
            self.live_unique.push(t);
        }
        Some(t)
    }

    /// The tag of an address computed from a pointer with tag `parent` (`parent` itself past
    /// [`MAX_TAGS`], which only sees less).
    pub fn derived(&mut self, parent: u32) -> u32 {
        self.loan(parent, Kind::Derived, "", 0)
    }

    /// The tag of a `borrow.*` marker at `line` of `func` on a pointer with tag `parent`.
    pub fn borrowed(&mut self, parent: u32, unique: bool, func: &str, line: usize) -> u32 {
        let k = if unique { Kind::Unique } else { Kind::Shared };
        self.loan(parent, k, func, line.max(1))
    }

    fn loan(&mut self, parent: u32, kind: Kind, func: &str, line: usize) -> u32 {
        self.clock += 1;
        let born = self.clock;
        let func = if func.is_empty() { 0 } else { self.name(func) };
        self.push(Tag {
            parent,
            kind,
            born,
            stamp: born,
            obj: 0,
            lo: 0,
            hi: 0,
            func,
            line: line as u32,
            open: false,
            bound: 0,
        })
        .unwrap_or(parent)
    }

    /// The tag a pointer with tag `t` is stored in memory with: the loan it was computed from
    /// (a marker's or a parameter's), or none. An address computation's own tag does not
    /// outlive the value, so an owning pointer (a buffer's address written into its header)
    /// is stored with no loan, and a later load of it starts a new one.
    pub fn stored(&self, mut t: u32) -> u32 {
        while t != 0 && self.tag(t).kind == Kind::Derived {
            t = self.tag(t).parent;
        }
        t
    }

    /// The receiver of a generated collection method is a whole global: if its tag is a
    /// marker's loan, a destructor the method runs may change the global by name without
    /// invalidating it (RFC-0013 §7.2 rule 2; ADR-0023 decision 4).
    pub fn open(&mut self, t: u32) {
        if t != 0 && self.tag(t).kind != Kind::Derived && self.tag(t).line != 0 {
            self.tags[t as usize - 1].open = true;
        }
    }

    /// Whether slot `i` of `o` is dead (past a length, its scope ended, its destructor ran).
    pub fn is_dead(&self, o: usize, i: usize) -> bool {
        self.dead.contains(&(o, i))
    }

    /// The array an address with tag `t` lies in, if the loan tracker bounded it.
    fn bound_of(&self, t: u32) -> Option<(usize, usize, usize)> {
        match t {
            0 => None,
            _ => match self.tag(t).bound {
                0 => None,
                k => Some(self.extents[k as usize - 1]),
            },
        }
    }

    fn set_bound(&mut self, t: u32, b: (usize, usize, usize)) {
        let k = match self.extent_ix.get(&b) {
            Some(&k) => k,
            None => {
                self.extents.push(b);
                let k = self.extents.len() as u32;
                self.extent_ix.insert(b, k);
                k
            }
        };
        self.tags[t as usize - 1].bound = k;
    }

    /// The address with tag `t` was computed from one with tag `parent` (`elem.addr`,
    /// `field.addr`, a `borrow.*` marker, a parameter's new tag); `array` is the array it is
    /// the start of or lies in (object, first slot, end), if the instruction made one.
    /// `field.addr` of an array field bounds its result to that field (`FixedVec`'s data, whose
    /// `len` follows), whatever its parent's bound. `elem.addr` into an array keeps its
    /// parent's bound if it has one, and takes the array's only if not: lowering steps through
    /// a nested array with the inner array's pointer (`[[0u16; 5]; 4]` is filled by one loop
    /// of 20 over a `[u16; 5]` pointer), so an inner array is bounded only by [`Dbg::narrow`].
    pub fn bound(
        &mut self,
        t: u32,
        parent: u32,
        array: Option<(usize, usize, usize)>,
        field: bool,
    ) {
        if t == parent || t == 0 {
            return;
        }
        let up = self.bound_of(parent);
        if let Some(b) = if field { array.or(up) } else { up.or(array) } {
            self.set_bound(t, b);
        }
    }

    /// Bound the address with tag `t` by `own`, the array it is known to point at, as well as
    /// by the bound it has (#251): the tighter of the two. A reference parameter of array type
    /// (`&[u32; 2]` into `g.m[0]`) keeps no more than its own array of the bound it inherits
    /// (all of `g.m`), and an inner array indexed in the source (`g.m[i]`, its index checked)
    /// no more than itself.
    pub fn narrow(&mut self, t: u32, own: (usize, usize, usize)) {
        if t == 0 {
            return;
        }
        let b = match self.bound_of(t) {
            Some((o, lo, hi)) if o == own.0 => {
                let lo = lo.max(own.1);
                (o, lo, hi.min(own.2).max(lo))
            }
            _ => own,
        };
        self.set_bound(t, b);
    }

    /// Whether `f` passes the value `i` to a `bounds.check` as its index: an `elem.addr` with
    /// that index is the source's own indexing, not one of lowering's walks (#251; a repeat
    /// literal `[[e; M]; N]` is filled through `elem.addr` with an unchecked constant 0, then
    /// one flat loop). Found once per function.
    pub fn index_checked(&mut self, f: &Func, i: &str) -> bool {
        if !self.checked.contains_key(&f.name) {
            let set = f
                .blocks
                .iter()
                .flat_map(|b| &b.insts)
                .filter_map(|inst| match &inst.op {
                    crate::ir::Op::BoundsCheck(i, _) => Some(i.clone()),
                    _ => None,
                })
                .collect();
            self.checked.insert(f.name.clone(), set);
        }
        self.checked[&f.name].contains(i)
    }

    /// The calls that made these `&mut` tags returned.
    pub fn end_unique(&mut self, ts: &[u32]) {
        self.live_unique.retain(|u| !ts.contains(u));
    }
}
