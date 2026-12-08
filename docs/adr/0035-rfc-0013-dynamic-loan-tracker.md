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

For these `borrowck::loan_funcs` puts the markers back into the module's function (`borrowck::remark`). Each rewrite reports what it did to a function after the capture (`borrowck::rewrote`, kept in `MarkedFunc::rewrite`): every instruction it inserted, and every fresh name with the value it replaced at a use. The match is exact against that report (review round 2, decision 9): an instruction of the module's function is skipped only if the report lists it as inserted; every other one is, in order, the next captured instruction (in the block of the same label and the blocks the rewrite split off it), with the same destination, line and operation, and with each operand either the captured one or a name the report gives as its replacement. There is no search and no "same up to operand names". Each marker stays before the instruction it was before, and an operand keeps its marked name (`%bk.N`, the loan) unless the rewrite replaced it. The result is used only if erasing its markers gives the module's function exactly **and** a post-condition holds that is checked on the result alone (`borrowck::remark_holds`): every `%bk.N` a marker defines is used by exactly the instructions and terminators whose captured form used it. Otherwise the function is untracked and counted.

What the rewrites insert, all of it reported: `keep_across_await`: `%keep.N` (a constant, a literal's `global.addr`, an `elem.addr` or `field.addr` on it, a load of a spilled integer), `%keep.slot.x = field.addr %task.st, k` at the end of the entry block, and `store %keep.slot.x, %x` right after the definition of `%x`, and it renames the lost operand to `%keep.N` at its use; `guard_calls`: `%guard.pN`, `%guard.oldN`, `%guard.oneN` and two `atomic.store %guard.pN, …` around the call; `guard_roots`: `%guard.p`, `%guard.v`, `%guard.z`, `%guard.on` in the entry block, which it splits (`guard.trap`, `guard.ok`); the null checks of function-pointer parameters: one `%null.j = fnptr.is_null` per parameter in a chain of blocks split off the entry. `erase_source_types` inserts nothing (the captured function's types are erased the same way before the comparison), and marking a poll function `nonblocking` changes no instruction. An operand the rewrite replaced is a view of a text literal computed again or an integer; the first points into read-only static data that no write reaches, so the loan a marker gave it could never have been invalidated, and running that use without the marker's name loses nothing.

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

Passing a pointer whose loan is already invalid as a `&mut` or by-value argument is a violation as well (a deep write, below). **A `borrow.*` marker checks no slot** (review round 3; it used to check the one slot its operand points at). The loan it makes is a child of its operand's loan and is ended wherever the parent is, slot by slot, so an access through the reborrow is checked against the parent too and nothing is laundered. The marker cannot do better: its operand is the place the view is formed from, before the range is applied, so it does not know which slots the new view covers. Checking the operand's first slot was wrong in both directions: `&mut s[2..4]` of a stale `s` whose slot 2 was written passed (slot 0 was checked), and `&mut s[0..0]` where `s` is the empty view `&mut p.x[2..2]` faulted in a sound program when `p.y` was written, because an empty view at the end of `p.x` points at `p.y`.

**A deep write checks before it stamps** (review round 1). A stamp records "written through this loan", so it must not be put on a slot that was written through another path since the loan was made: that erases the only record of the conflict. Every slot a deep write covers is therefore checked against the pointer's loan first, in both places a `&mut` argument is stamped: at the call (the slots of the pointee, the whole extent of a view when the callee's parameters name its length, and the buffers the value owns, a `Map`'s index table included), and at the callee's entry, where the parser's parameter list gives a view's length whatever the caller was. The first version checked only the slots the pointer itself points at, so `let s = &mut a[0..4]; a[2] = 7; touch(s);` ran clean.

**The model is per slot, and that is all it is.** Three consequences that follow from the rule and were not written down (review round 2); each is consistent with §5.4 and §5.5 as the tracker applies them, and each means a clean run says less than "the static rule would accept":

- *A stale `&mut` used only on slots not written since runs clean.* The conflict is recorded on the slot that was written. With `let s = &mut a[0..4]; a[2] = 7;` (rejected by both checkers): `s[0] = 1` runs clean, because slot 0 was not written through another path. So do `let q = &mut s[0..2]; q[0] = 1;`, `let q = s; q[0] = 1;` and `let q = &mut s[2..4]; q[1] = 1;`: a reborrow is no access, and the reborrow is then used on clean slots only. It faults when slot 2 is touched through the stale loan, directly (`s[2] = 1`) or through any reborrow of it (`let q = &mut s[2..4]; q[0] = 1;`, `let q = s; q[2] = 1;`), and when `s` or a reborrow that covers slot 2 is handed to a call as `&mut` (a deep write checks every slot under the pointer first).
- *A stale view stored in a holder is checked when it is dereferenced, not when the holder is passed.* A holder is passed as a pointer to the struct; the view inside it is a pointer value in memory, with its tag. Passing the holder is no use of that view (unless the parameter is `&mut` or by value, which is a deep write of what the holder owns, not of what its views point at). The fault comes at the first access through the view loaded from the holder.
- *A zero-length view covers no slot.* A deep write of a view of length 0 checks nothing and a reborrow checks nothing, so a stale empty view is never a fault, and neither is a sound one whose pointer happens to be the address of a neighbouring field (`&mut p.x[2..2]`). No read or write goes through it either.

These are limits of the ground truth, not of the static check: the IR check rejects the stale forms of all three shapes, and the tracker is asked only never to run clean a program that reads or writes through a loan a conflicting action has ended *at the slot it touches*.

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

### 9. Review round 2 (PR #182)

One blocking finding, in `borrowck::remark` itself. A marked store could be attached to the wrong instruction and its loan dropped, while "erase the markers and compare" still held, so nothing was counted as untracked. In a poll function, `keep_across_await` inserts the spill `store %keep.slot.t32, %t32` right after the definition of `%t32`; when the next captured instruction was a marked store on the same source line whose value operand the rewrite renamed (`store %bk.2, %t6` became `store %n, %keep.5`), the exact match failed and the fallback took the first instruction on that line that was the same "up to operand names": the spill. The merge then kept the module's operands, so `%bk.2` was used by nothing. A write through a stale `&mut` ran clean (`fuzz-borrow/tests/data/tracker/async_stale_mut_store_beside_a_spill.onu`).

The fix is decision 1's exact match and post-condition: the rewrites report their insertions and renames, `remark` matches against the report with no fallback, and `remark_holds` checks the result independently. A marker the tracker meets whose operand has no value in the frame is no longer skipped silently: `Machine::loan_markers_skipped` names the function, and `oir-fuzz-borrow` counts it with the untracked ones (no program compiled by the frontend has one; the corpora and the campaigns show zero). Decision 2 now states the per-slot model.

The reproducer and its two controls fault; the safe twin is accepted by both checkers and runs clean. The stricter tracker again faults on no program that a checker accepts.

### 10. Review round 3 (PR #182)

- **A reborrow of an empty view was a false fault** (B1). Decision 2: a `borrow.*` marker checks no slot. The text of round 2 said a stale loan faults "when it is reborrowed"; it did only when the parent's first slot was the one written. Each sentence of decision 2's list is now a case of `a_loan_is_checked_at_the_slots_touched_and_a_reborrow_touches_none` (`fuzz-borrow/tests/fuzz_borrow.rs`): the sound program and two variants run clean and pass the IR check; its twin of length one is rejected by both checkers and faults.
- `borrowck::remark_holds` also checks that the instructions of one marked block keep their order within a block of the rewritten function.
- `Machine::loan_markers_skipped` has a test (`a_marker_the_tracker_skips_makes_its_function_untracked`).
- `oir-fuzz-borrow fuzz` exits with failure when it found a hole, an internal error, an untracked function, an IR-check hole or a reference mismatch.
- The comment of `the_tracker_follows_a_guarded_root` says what the test shows.

### 11. Issue #201 items 2 and 3, and an array bound (ADR-0049 entry condition 4)

The checks of #201 run beside the tracker (`interp::dbg`, module docs, "Drop accounting and what a method's own code does"); ADR-0045 decision 5 lists them. Closing items 2 and 3 changed three things:

- **An own-store shrink poisons the slots above it.** A store of exactly one less used to leave the slot at the new length live in every collection method, as if each moved an element out; a mutant `insert` that stored length 0 into a one-element vector and then read element 0 ran clean. The exemption is now only for `pop`, `truncate`, `swap_remove` and `remove`; since #251 only for `pop` and `truncate`, because `remove` and `swap_remove` move the element out before they store the length. Drop glue of a collection is watched like a method, with no exemption.
- **`copy.bytes` from a dead slot is a read.** Only a slot dead by its collection's length was checked; a value dead by its destructor or a scope end, or never written (`grow` copying a fresh buffer's slots past the length), only passed its deadness to the destination. Now a copied value none of whose slots holds a value is a stale read. A value with one live slot is still a value, so an enum whose unused payload was dropped is not a fault.
- **An `elem.addr` stays in its array** (#222's review, reported on #201). With the tracker on, an address inside an array carries the array's slots (set by `field.addr` of an array field, and by `elem.addr` from a pointer to an array that is not itself inside a bounded array: lowering walks a nested array through the inner array's pointer), and so does every address derived from it; an access outside them is a fault even inside the same object. Without the tracker there are no tags, so the physical-only mode does not have this check. Since #251 (the follow-ups of #245's review) the bound also crosses a call: a reference parameter of a source function, which gets a new tag, keeps the bound of the address passed to it, or, if it is a reference to an array, the tighter of that bound and its own array. And an inner array indexed in the source (an `elem.addr` to an inner array whose index the function bounds-checks, `g.m[i]`) is its own bound; lowering's flat fill of a nested array starts from an unchecked constant index and keeps the outer bound. A pointer loaded from memory still starts unbounded. Reproducers and controls: `fuzz-borrow/tests/data/tracker251`.

Item 1 (double and lost drops) was closed by the drop accounting of ADR-0045 decision 5; nothing here changes it. Reproducers and controls: `fuzz-borrow/tests/data/tracker201`; each test fails with its check switched off. Nothing here runs outside the debug checks: no metered step count or result changes (the 956 cases of the pilot and stage-2 Onuri references: 238,996,645 steps, every case's count and output identical).

## Consequences

- The ground truth of `oir-fuzz-borrow` (`run`, `fuzz`, `fuzz --shadow`), of `disagree.txt`'s entries and of the #71 suite is: the physical checks, the loan tracker, and both again with tight growth. A clean run counts as evidence about loans only when no function of the program was untracked (decision 1); every campaign prints that count.
- RFC-0013 §11.4 and §14.6 say what the tracker is; `fuzz-borrow/tests/data/tracker/` holds the programs that the physical checks run clean and the tracker faults.
- A fault of the tracker on a program the IR check accepts is from now on an IR-check hole or a tracker bug, and either blocks (ADR-0007 principle 2). None is known.
- Stage 4's entry still needs issue #174 (length loans, §5.9).

Dissent: none recorded.
