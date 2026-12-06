# ADR-0035: RFC-0013 §11.4's dynamic loan tracker: what it models, where it gets its loans, and what it leaves out

- **Status:** Accepted
- **Date:** 2026-12-06
- **Decided by:** the core-lane author of issue #175 under ADR-0007 principles 2, 4 and 6 (agent); reported after the fact (ADR-0017)
- **Applies to:** RFC-0013 §11.4, §11.7, §14.6; ADR-0032 decision 5 (which this completes); issues #175 and #181 (items 2, 3, 4 and 6)
- **Required by:** the review of #178: #175 is an entry condition of RFC-0013 stage 4 (M2). From M2 the IR check alone decides each lifted loan, so the ground truth it is fuzzed against must see the class that plain memory checks miss.

## Context

After stage 3 the run-time ground truth of `oir-fuzz-borrow` was physical only: a use after free, a read past a shrunk length, a dead frame, and alias stamps on reference parameters (`interp::dbg`, #133), plus the mode in which every growth of a `Vec` reallocates. A view into a slot that was moved out and filled again (`remove` or `swap_remove`, then `push`), a view used after its owner was moved, and a read of a value whose destructor ran while its frame is still live raise none of these: every slot the stale view touches is allocated and holds a value. That is the class RFC-0013 §11.4 names.

§11.4 describes the tracker in three lines (each pointer carries its loan and parents; each action of §5.4 invalidates the loans §5.5 says it conflicts with; a dereference of an invalidated loan is an error) and leaves how to build it open. These are the choices.

## Decision

### 1. Loans come from the marked IR, run as it is

In tracker mode the interpreter runs each source function's **marked** IR (the IR with the six markers of §4.3 still in place, as `borrowck::with_marked` captures it) instead of the erased function of the module. A `borrow.shared`, `borrow.unique` or `borrow.two_phase` marker makes a loan tag with its kind and source line; `move` and `storage.dead` are run-time events. A function is swapped only when erasing its markers gives exactly the module's function (`borrowck::loan_funcs`; a test checks it), so the program that runs is the program that was compiled.

**Every source function is run this way** (review round 1, below). The first version left three kinds out and ran them as plain IR, where the tracker sees no `borrow.*` loan, no `move`, no deep write of a call, and a view stored in a holder loses its tag:

- *A function with a `call_indirect`.* The interpreter finds that instruction's static type by the instruction's address in the module (the class check of ADR-0022), and the marked copy is another object. `Machine::enable_loan_tracker` now gives each `call_indirect` of a marked function the type of the module's (same instructions, same order).
- *A task's poll function.* Its marked IR is captured before `keep_across_await`, which inserts the instructions that compute a view of a text literal again after an `await` and renames those uses, and before the function is marked `nonblocking`. So erasing the markers never gave the module's function, for any `async fn`.
- *A function the frontend rewrites later* (found while fixing the two above; the first version left these out without saying so): a root with an entry guard, a function with a bracketed foreign call, an export with null-checked function-pointer parameters (the entry block is split), and any function with a function-pointer type in an instruction, whose source-only part the frontend erases last.

For these `borrowck::loan_funcs` puts the markers back into the module's function (`borrowck::remark`): the marked instructions are matched in order with the module's (same up to operand names; in the block of the same label and the blocks the rewrite split off it), each marker stays before the instruction it was before, and an operand keeps its marked name (`%bk.N`, the loan) wherever the module's instruction still has the value it stands for. The result is used only if erasing its markers gives the module's function exactly, the same test as before.

**What cannot be followed is counted.** A source function for which that test fails runs as plain IR and is listed in `LoanFuncs::untracked`. `oir-fuzz-borrow` reports, per campaign, `untracked_programs` and `untracked_functions`, keeps each such program (`untracked-<seed>.onu`), and splits the programs only the IR check accepts that ran clean into `ir_only_clean_tracked` (evidence) and `ir_only_clean_untracked_not_evidence` (not evidence). `run` names the functions. The tests require zero on the corpora, in the smoke campaign and on 1,200 generated programs; the campaigns of §14.6 had zero. Generated functions (collection methods, drop glue, a task's `start` and `cancel`, the entry wrapper) have no markers by design and are followed by their address tags; they are not "untracked".

Besides the markers, every `elem.addr` and `field.addr`, and every owning pointer loaded from memory, makes a tag of its own, child of the pointer it was computed from (§5.2: every pointer value is a loan). So generated functions, which have no markers, are tracked too.

- **Why not tags on erased IR only.** After erasing, a `let q = r;` reborrow and its parent are one SSA value, and a `move` leaves no instruction (`let w = v;` copies nothing). Without the markers the tracker cannot see either.
- **Why not a separate model of loans (as Miri's).** §11.4 asks for "a second implementation of the rules": the tracker shares §5.4 and §5.5 with the static check and applies them to what runs, and the physical checks stay independent of both.
- **To revert:** drop `Machine::enable_loan_tracker` and `borrowck::loan_funcs`; the fuzzer then runs with the physical checks alone (`fuzz::physical_checks_only` is that mode today).

### 2. The rule: a write invalidates every loan it does not go through

Each slot remembers its last write and the tag it went through. An access through a tag is a `dynamic loan violation` when the slot was written, after that tag or one of its ancestors was made, through a pointer not derived from that tag. Reads invalidate nothing (ADR-0029). These count as writes of everything under their pointer, the buffers of the `Vec`s it holds included (§5.4's deep access):

- a `move` marker;
- a call's `&mut` and by-value resource arguments, as the call side table names them, and a `&mut` parameter at function entry. So `v.remove(0)` ends every view of `v` whichever slots it touches, and `v.push(9)` into spare capacity ends them too;
- emptying a slot (below).

A `borrow.*` marker on a pointer whose loan is already invalid is a violation as well (a reborrow uses its parent), and so is passing one as a `&mut` or by-value argument.

**A deep write checks before it stamps** (review round 1). A stamp records "written through this loan", so it must not be put on a slot that was written through another path since the loan was made: that erases the only record of the conflict. Every slot a deep write covers is therefore checked against the pointer's loan first, in both places a `&mut` argument is stamped: at the call (the slots of the pointee, the whole extent of a view when the callee's parameters name its length, and the buffers the value owns, a `Map`'s index table included), and at the callee's entry, where the parser's parameter list gives a view's length whatever the caller was. The first version checked only the slots the pointer itself points at, so `let s = &mut a[0..4]; a[2] = 7; touch(s);` ran clean.

Loan **kinds** are modelled only as "a write through a shared loan is a fault". Not modelled: E0505 (a unique loan moved while a loan derived from it is live), the reservation of a two-phase loan (a write during it shows up as a stale receiver at the call), `suspend`, and E8. A program that breaks only those is not caught by the tracker; the static rules for them have their own tests.

### 3. Poisoned slots

A slot is dead (reading it is a fault until it is written again) after its `storage.dead` marker; after the destructor or drop glue called on it returned (a destructor that drop glue calls is not the end: the glue drops the fields after it); and, inside a std collection method, past the length the method has stored at the moment it calls a destructor (the element was moved out; §7.2 rule 2). The middle one needs no marker: the fuzzer names the destructors (`#[drop(f)]`, from the parser) and drop glue is `@drop.T`. Emptying a slot is a write through the pointer whose owner emptied it, so every other loan on the slot is invalid from then on, also after the slot is filled again.

A `move` does not poison: `let w = v;` gives the same slot another name. It invalidates loans (decision 2).

### 4. Two places where the tracker follows the static check's own exemptions

- **A whole global as the receiver of a generated collection method.** `G.clear()` may run a destructor that changes `G` by name. The static check exempts this receiver from rule B (ADR-0023 decision 4), because the generators hold nothing across the destructor call (§7.2 rule 2). The tracker does the same: that receiver's loan is not invalidated by a write through another path. The loans it was made from still are, and so is any pointer the method computed before the destructor ran and used after it. The second part is the run-time check of §7.2 rule 2 that §7.2 asks §11.4 for.
- **Ownership.** An owning pointer (the address of a heap object, carrying no marker's or parameter's loan) that is stored through a pointer makes the object, and the heap objects it owns in turn, count as written through that pointer. So a growth that fills the new buffer before it stores its address, and a `Vec` built and then moved into a field, do not invalidate the loans the buffer is reached through afterwards (§5.1, "ownership moves carry no loan"; §5.4, `heap.alloc`).

Both were found as false faults on accepted programs (the #71 re-entrant `clear` suite; every `Map::insert` that grows), which is how the "no false fault" condition is meant to work.

- **To revert either:** `Dbg::open` and `Memory::dbg_adopt` in `interp`; the tracker then faults on those programs.

### 5. Debug and fuzz mode only

Nothing here runs unless `Machine::enable_debug_checks` and `Machine::enable_loan_tracker` are called; the tracker has its own frame loop, so the normal one is unchanged, and no back end sees a marker or a tag. In a build with the cargo feature `test-loan-tracker` of `onuri-interp`, `ONURI_TEST_LOAN_TRACKER` in the environment turns the tracker on (without marked IR or parameter names) for every `Machine`, so that the whole test suite can be run under it once. Nothing enables the feature: the `oir` binary as built by default does not read the variable (the first version did, on every `Machine::new`; `interp/tests/loan_tracker_env.rs`). The tracker models candidate A's loans: hand-written IR that keeps two element pointers of one array, and candidate C's reference-counted classes, which alias by design, fault under it and are not its subject (RFC-0013 §14.6 item 3 lists what that run showed).

### 6. The rest of §11.4's physical list, and what is still missing

- New: in the tight-growth mode a `Map`'s index table moves at every growth (it only did when the table had to double).
- Still missing, not blocking stage 4's entry: the test of a wrong `#[no_reentry]` mark (no extern has the attribute, issue #176), and the 175 files of #71's later probes, which are not in the repository (ADR-0032 decision 4).
- Not covered by markers: generated functions (decision 1), and anything across an `await`: a task keeps no pointer across one, so no tag is carried over, and `a2` (§8.1) is the static rule, whose agreement test is now per lost pointer. Inside one poll, a task's poll function is tracked like any other function.

### 7. Three follow-ups of #178's review that ride along (issue #181)

- **Item 2.** The `a2` agreement test asks, for each pointer `keep_across_await` loses, that the IR check finds that pointer's own loan live across a `suspend` (`loans::a2_loans_of`), not one report per poll function.
- **Item 4.** E8's exit rule has IR tests for a pointer stored and reloaded after the exit, a write after the exit, an exit inside a loop, and the handler side. If `check::critical_depths` fails for a function the rule applies to, the check now reports `internal_critical_depths` instead of running with the rule off. `check::check` rejects such a module anyway, so no program's verdict changes.
- **Items 3 and 6.** The joined-view program of the review is a corpus program with a `disagree.txt` entry, and §14.5 item 9's numbers are replaced by the ones measured on this branch (§14.6).

### 8. Review round 1 (PR #182)

An independent review found two holes in the tracker itself, both blocking because the tracker is the ground truth of stage 4, and four smaller points.

- **A stale `&mut` loan passed unnoticed when its first use was a call argument** (decision 2, "A deep write checks before it stamps"). Five programs that both checkers reject ran clean and now fault, with two controls: `fuzz-borrow/tests/data/tracker/mut_*` and `fixedvec_mut_view_arg_stale.onu`.
- **The classes were invisible in an `async fn` and in a function with an indirect call** (decision 1, "Every source function is run this way"). Six programs: `async_*.onu`, `indirect_*.onu`. The same exclusion silently covered guarded roots and functions with a function-pointer type; all are tracked now, and what is not would be counted.
- `ONURI_TEST_LOAN_TRACKER` is behind a cargo feature (decision 5).
- A `Map`'s index table is part of a deep write (decision 2). No view of the source language points into it; a generated method's pointer does.
- The four E8 cases of decision 7, item 4, are four tests.
- `att109b_y01` and `att109r_r03` are not holes of a checker. Their stale view arises only when the test host breaks the documented host contract (`spec/syntax-v0.md`, the runtime imports): in `y01` the host re-enters the export `grow` from the runtime import `output`, which a host outside a C library must not do; in `r03` it enters `ex`, a function the program does not export, from `ext_call` inside a destructor. The corpus keeps them as programs a conforming host runs clean.

The stricter tracker found no program that a checker accepts and it faults (§14.6 item 8).

## Consequences

- The ground truth of `oir-fuzz-borrow` (`run`, `fuzz`, `fuzz --shadow`), of `disagree.txt`'s entries and of the #71 suite is: the physical checks, the loan tracker, and both again with tight growth. A clean run counts as evidence about loans only when no function of the program was untracked (decision 1); every campaign prints that count.
- RFC-0013 §11.4 and §14.6 say what the tracker is; `fuzz-borrow/tests/data/tracker/` holds the programs that the physical checks run clean and the tracker faults.
- A fault of the tracker on a program the IR check accepts is from now on an IR-check hole or a tracker bug, and either blocks (ADR-0007 principle 2). None is known.
- Stage 4's entry still needs issue #174 (length loans, §5.9).

Dissent: none recorded.
