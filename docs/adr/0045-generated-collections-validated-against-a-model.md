# ADR-0045: RFC-0013 §5.9 has no static rule in v0: the generated collection functions are validated against a reference model

- **Status:** Accepted, as the implementation record of ADR-0049 decisions 1 and 2 (an agent decision under ADR-0007 principle 4; reported after the fact, ADR-0017). ADR-0049 governs where the two differ; "Differences from ADR-0049" lists every point.
- **Date:** 2026-12-07
- **Decided by:** the coordinator, after an idea round that Lumina asked for on 2026-12-07 ("give an agent for fresh ideas a turn, and go with the one that looks best of several"). Lumina also stated that a criterion may be changed freely when an ADR records it. Written by the core-lane agent that took over PR #186.
- **Replaces:** ADR-0036, which was never merged (ADR-0048: withdrawn). Its decisions 1 to 5 and 7 go with the rule; its decision 6, the mutation mode, is decision 4 here. "The record of ADR-0036" below keeps what it tried and why it failed.
- **Applies to:** issue #174 (its "done when" is reworded, decision 2); PR #186 (closed, its kept parts land with this ADR); issues #200 and #201; RFC-0013 §5.9, §7.2 rule 2, §14.7
- **Related:** ADR-0049 (the decision agent's confirmation of the same choice, with amendments; it reached `main` while this work was under way).

## Context

RFC-0013 §5.9 gives an integer loaded from memory and used as a bound a "length loan" and makes a write of that path while the loan is live an error. Read literally it rejects the generators' own `pop` and `truncate` (issue #174). PR #186 built a reading as a static rule in `front::loans` (ADR-0036). Two soundness reviews each found mutants of generated methods that the rule accepted and that fault at run time: two in round 1, eight in round 2 ("The record of ADR-0036" below).

Three facts decide what to do instead.

1. **A stale length that justifies an unchecked access exists only in code the compiler writes.** A safe source program cannot hold one: an index is checked against the length read at the access (`let n = v.len(); v.pop(); v[n - 1]` traps), and a view is a pointer whose own loan (§5.2) conflicts with any shrinking call. The six unsafe programs of `tests/adversarial/length_loans` are rejected by the IR check with the old checker off and no length rule (`a_stale_length_in_source_is_rejected_by_the_pointer_rules_alone`). So §5.9 never guarded user code against itself. It guarded user code against a wrong generator.
2. **User code runs inside generated functions in few places.** A recorder in the debug checks (`Machine::record_drop_sites`, `oir-fuzz-borrow dropsites`) logged every user destructor entered while a generated function's frame is live, on the corpora (2,070 files, 536 accepted and run) and on 6,000 generated programs (1,084 run). The only sites: `FixedVec.truncate` and `Vec.truncate` (which `clear` and `pop`-and-drop go through), and the drop glue (`drop.FixedVec`, `drop.Vec`, `drop.Map` through `drop.Vec`, `drop.FixedMap` through `drop.FixedVec`). A destructor that re-enters the collection being changed, by name, was seen under `FixedVec.truncate` only (a global `Vec` or `Map` cannot hold resources, RFC-0012 §4.7.1; drop glue of a global was seen re-entering another global only).
3. **A default-deny static rule needs the generators' invariants.** The unchecked accesses of the generators fall into eight shapes. Five are local (a checked read; `len - 1` behind `sub.trap`; a loop counter with a constant offset; a write into capacity reserved by `grow`; a fresh buffer). Three are not: `Map.find` indexes the entries with `table[slot] - 1`, `Map.place` takes its index as a parameter, and `Map.insert`, `get` and `remove` use what `find` returned. Those are data-structure invariants. A rule that accepts them is a proof system for the std collections, and a rule that does not cannot accept the generators.

The generated functions are a finite set. The direct way to show a finite set of functions correct is to run them on every small state against a model.

## Decision

### 1. No static length-loan rule in v0

The rule `length_loan_conflict`, RFC-0013 §5.9.1 and the changed sentence of §6.2 are withdrawn. RFC-0013 §5.9 stays in the RFC as accepted text that is not implemented, and §7.2 rule 2 stands as accepted: that generated methods hold nothing across a destructor "stays a property of the generator". No amendment of the memory model is made here. §14.7 of the RFC is an "as implemented" note only.

- **To revert (option A):** revive the static rule from the branch `core/rfc13-length-loans` (PR #186, closed; the branch is kept, with ADR-0036's text). It needs an RFC amendment and a clean adversarial pass.
- **To add later (fallback D), if the validation of decision 3 ever lets a wrong generator through:** split the generated code into leaves and drivers, with quiescence at re-entry points. A generated method reaches no non-generated function except through a listed driver; in a driver, no value derived from the receiver is live across a call of user code; a header integer is dead after a call whose summary writes that field. This is a rule about a short list of functions, not about every program.

### 2. Issue #174's "done when" is reworded

From "the reading is recorded in an ADR; the rule runs in `front::loans` …" to: **the generated collections are validated to N elements with adversarial re-entry and drop accounting, and the mutation survivors that change behaviour are 0.** N is 3 in CI and 4 in a manual run (`--n 4`); no workflow runs the deep variant (`--n 4 --deep`, an ignored test), and it has not completed a full run (decision 3). Raising N is free, lowering it needs an ADR.

**Where this stands.** Agreement: met (decision 3). Survivors: not yet shown to be 0. Every survivor that was read changes nothing a program can observe, but not every survivor was read (decision 4 has the numbers). #174 stays open for that.

### 3. The validation (`fuzz-borrow/src/model.rs`, `fuzz-borrow/tests/model.rs`)

Test-only, no solver, no new dependency.

- **Drivers.** One source program per configuration: a collection kind (`Vec`, `FixedVec`, `Map`, `FixedMap`, `FixedString`, `Ring`) with an element class (a scalar; a two-slot struct; a resource; `Option` of a resource; a nested collection, `Vec<Vec<u32>>` or `FixedVec<FixedVec<Conn, 2>, N>`), as two instances so that the second has another length than the first. The heap kinds also run in the tight growth mode, with an injected maximum capacity of N (`borrowck::test_only_max_cap`, for the `max_cap` paths of `grow`, `reserve` and `Map.rebuild`), and under a heap limit that lets the first buffer in and refuses the next (the failure paths of `try_push`, `try_reserve`, `try_insert`). The fixed kinds also run as globals. A driver reads commands from a tape and calls the method each names.
- **Cases.** For every state up to N elements (and a "stale" variant in which a slot above the length once held a value): every method the kind has that a driver calls (the methods not driven are listed below), with every argument in range and one past it, on either instance. Each case of a driver with locals runs twice: once with a final dump of both collections, once leaving them to their drop glue.
- **Not driven:** `Vec::try_with_capacity`, `Vec::with_capacity`, `Map::capacity`, `Map::with_capacity`, `Map::new_unseeded`, `Map::with_capacity_unseeded` and `FixedString::capacity`. `Ring` has no generated function, so it has agreement cases only and no mutants.
- **Re-entry.** In a driver with globals whose elements have destructors, at each destructor call a case makes, a scripted destructor performs every public method on the same global (arguments up to N + 1) and some on the second global; the deep variant (not run by any workflow) performs every sequence of two.
- **The model** is plain Rust: element ids in order, a capacity, a drop log. It is compared with the run on: every result, the final contents of both instances, the order of every destructor call (so each value is dropped exactly once, in the model's order), how the run ended (done, or a trap the language allows), and the heap slots live at the end (a leak). Every run is under the debug checks with the drop accounting of decision 5.
- **Where it runs.** On the interpreter. The x64 back end is not added: the functions under test are IR, the back ends run the same IR and are compared with the interpreter by the adversarial corpus (`tests/adversarial`, five back ends) and the differential fuzzers, and a second pass would test code generation, which is not the question here.

**Numbers** (release build, 8 threads, x86-64 desktop):

| Variant | Drivers | Runs | Disagreements | Time |
|---|---|---|---|---|
| CI (`cargo test -p onuri-fuzz-borrow --test model`, N = 3, with the mutant sample of decision 4) | 74 | 94,732 | 0 | 3 min 13 s inside the full workspace run (test profile; about 15 CPU-minutes) |
| N = 4 (`oir-fuzz-borrow model --n 4`) | 74 | 151,099 | 0 | 1 min 46 s (10 CPU-minutes) |
| Deep (`--n 4 --deep`; the ignored test; no workflow runs it) | 47 of 74 finished | 3,596,495 | 0 | not finished: see below |

The deep variant has not completed a full run. It was stopped after 25 minutes on 8 threads with 43 of 74 drivers done (2,343,875 runs). The N = 4 figure quoted above is from the non-deep run (`--n 4`). The global drivers with destructors were then run one each: `FixedVec<Res>` 694,536 runs in 20 min, `FixedVec<Option<Res>>` 512,795 in 17 min, `FixedMap<Res>` 22,745 and `FixedMap<Option<Res>>` 22,544 in under 2 min each, all agreeing, with every two-command re-entry script. `FixedVec<FixedVec<Conn, 2>, 4>` as a global did not finish in 25 minutes, and 26 other drivers (mostly `Map`) were not reached. The whole variant is an hour or more of an 8-core machine; its exact size is not measured.

- **To revert:** delete the two files; #174 is open again as written.

### 4. Teeth: mutants the validation must kill (kept from ADR-0036 decision 6)

A validation that passes says little unless it fails on wrong generators.

- **The holes of the reviews** are fixed regression mutants: `fuzz-borrow/tests/data/holes/` holds the two of round 1 (three scripts) and the eight of round 2 (fourteen scripts) as edit scripts of a generated function, with the programs they were found on. `the_model_kills_the_holes_of_the_reviews` applies each to the driver with that function and requires a case that disagrees with the model. All seventeen are killed with at most two elements.
- **The mutation mode** `oir-fuzz-borrow mutate --model` changes one generated function of a driver in one of sixteen ways (a shrinking store or call before an access, the same with the index laundered through a slot or `not(not(i))` or the base one step away, a hoisted or dropped length load, a length store moved behind a call, another header field for the length, a `grow` call, a deleted store, copy or bounds check, a constant off by one, a comparison off by one) and runs the driver's suite. A mutant no case kills is a survivor and is written out. `the_generated_collections_agree_with_the_model_and_their_mutants_do_not` runs a fixed sample in CI.
- **`generated_writes_shared`** (issue #200, found by the mutation mode) stays in the IR check: a generated function has no source signature to be checked against, so a body that may write through an argument its call lends as shared is an error at the call.
- The mode's first form (`oir-fuzz-borrow mutate PATH…`: does the IR check reject the mutant, does it fault under the debug checks) is kept as a report. With no static rule, "accepted and faults" is expected there.

**Numbers.**

- **The holes of the reviews:** 17 of 17 killed for every N from 2 to 4. With one element the two `swap` scripts of round 1 survive (a `swap` needs two elements to show a stale one); the other fifteen are killed with one. So the smallest N that kills them all is 2. A script takes under 3 s at N = 2 and at most 26 s at N = 4 (one thread).
- **The mutation campaign** (`mutate --model --n 4 --per 160 --seed 45000`, 20 families of drivers; a mutant is run on every driver that has the mutated function): 2,081 mutants, **1,828 killed, 253 survivors**.

| Kind | Mutants | Killed | Survived |
|---|---|---|---|
| `shrink_store` | 313 | 240 | 73 |
| `shrink_call` | 143 | 140 | 3 |
| `hoist_load` | 90 | 6 | 84 |
| `drop_reload` | 4 | 0 | 4 |
| `store_after_call` | 18 | 11 | 7 |
| `wrong_field` | 113 | 101 | 12 |
| `grow_call` | 64 | 63 | 1 |
| `launder_slot` | 137 | 136 | 1 |
| `launder_not` | 134 | 131 | 3 |
| `detour_base` | 135 | 134 | 1 |
| `cap_check` | 60 | 59 | 1 |
| `drop_store` | 226 | 219 | 7 |
| `drop_copy` | 191 | 189 | 2 |
| `const_bump` | 264 | 261 | 3 |
| `drop_check` | 50 | 50 | 0 |
| `flip_cmp` | 139 | 88 | 51 |

- **The survivors, by function:** `Vec.grow` 130 (43 `flip_cmp`, 36 `hoist_load`, 34 `shrink_store`, 17 others), `Map.rebuild` 35, drop glue 30 (`drop.FixedVec` 19, `drop.Vec` 10, `drop.Result` 1), `Map.reserve_total` 17, `Map.insert`, `try_insert`, `remove`, `find` and `reserve` 20, `FixedMap.insert` and `remove` 12, `Vec.truncate` and `reserve` 5, `FixedVec.truncate` and `push` 4.
- **What the survivors are.** The CI sample (N = 3, 16 a family: 230 mutants, 189 killed, 41 survivors) was read one by one; `fuzz-borrow/tests/data/model/survivors.txt` lists each with its reason. 29 are **equivalent** (a `>` made `>=` where `grow` takes the larger of two capacities; a load moved to the entry of a function that never writes that field; a store to a field the function stores again before it returns; a store moved behind a call that does not read it). 3 are **unobservable**: the length store of `Vec.truncate` moved behind the destructor call, which is the shape #71 fixed. Only a destructor that reaches the vector by name can tell, and a `Vec` of resources cannot be a global (RFC-0012 §4.7.1); the same change to `FixedVec.truncate` is killed by the re-entry cases. 5 are **dead in the drivers that have that function text** (a path after a failed allocation in the drivers with an injected `max_cap`, which run with no heap limit; the copy loop of the inner vectors of the nested family). 4 are **not read** (`Map.rebuild`: three stores of zero to a header field, one hoisted load).
- **One survivor that is a real loss and that no functional test can see:** `drop_store` in `Map.rebuild` (6 survivors, one site in every `Map` family) deletes the store of the map's seed, so every map hashes with seed 0. Results and contents are the same; the defence against chosen keys (ADR-0030) is gone. The model has nothing to compare it with. A test that two maps get different seeds from a host that hands out different ones would kill it.
- **Not done:** the 253 survivors of the campaign were grouped (above), not read one by one. The groups that the CI sample does not hold (`hoist_load` in `Map.insert`, `try_insert`, `remove` and `find`; `flip_cmp` in `Map.reserve`, `reserve_total`, `Vec.reserve` and `Vec.truncate`; `wrong_field` in `Vec.grow`; the laundered shrinks in `Vec.grow`; a deleted or zeroed length store in the `push` of the inner `FixedVec<Conn, 2>` of the nested family) and the four unread ones of the sample are the open findings. A next step that would shrink the list without reading: judge a mutant by every family that has the mutated function, not only the one it was drawn from, so that a path dead in one role (the inner vectors) is run where it is live.

### 5. The run-time oracle gains drop accounting (issue #201)

In `interp::dbg`, enabled like the rest of the debug checks (`Machine::enable_debug_checks`; the shipped `oir` never enables them, and metered steps are unchanged):

- every resource value has an identity that follows it through `copy.bytes`, and a destructor that runs on a value it already ran on is a **double drop**, with or without the loan tracker;
- a collection's drop glue that returns while a slot below the length it read holds a value that was not dropped is a **lost drop**;
- a method's own store that lowers its receiver's length by more than one poisons the slots between (the function's own `truncate`-like shrink);
- `copy.bytes` from a slot that holds no value is a stale read.

Round 2's eighth hole, which every earlier form of the oracle called clean, is a double drop in both modes (`the_debug_checks_fault_on_the_holes_of_the_reviews`).

## Differences from ADR-0049

ADR-0049 was written by the decision agent in parallel and confirms the same choice with amendments. This implementation differs from it in these points, which are for the decision agent to accept or to send back:

- **Scope shape** (ADR-0049 decision 2: every sequence of up to 4 method calls on up to 3 elements). This validation reaches every state up to N elements by a setup and then runs every single method on it (every pair in the deep variant, which no workflow runs), with re-entry scripts of one command (two in the deep variant). States are covered exhaustively; call sequences of length 3 and 4 are not.
- **Who wrote the model** (decision 2: an agent that has not read the generators, from RFC-0007). This model was written by the agent that had read them. The mutation results are the evidence that it does not copy their mistakes; an independent second model is owed.
- **"0 unkilled behaviour-changing mutants"** (decision 2): not shown yet (decision 4 above).
- **One pull request** (decision 1: each kept part as its own). #186 is closed; the kept parts and the validation are one pull request, because the validation's tests use the mutation mode and the oracle, and the mutation mode's judge is the model.
- **The pre-#71 `truncate` and the edited `swap`** are must-kill mutants of the validation, as decision 1 says (`r1_h1_*`, `r1_h2_*`), not IR tests of the check.
- **Debug checks:** the model runs enable the debug checks but not the loan tracker, where ADR-0049 asks for both.
- **Global drop glue:** no driver drops a whole global in place, so global drop glue under re-entry is not run.
- **Campaign shape:** the mutation campaign is a sample per family, not every method with all its mutation kinds, and ill-formed draws are skipped (in the four Map families 72 of each 160 draws).
- **Condition 2's claim test:** the two `Fixed`-type forms of RFC §6.3 (ADR-0049 condition 2) were checked by hand and are not in the claim test, and the claim test accepts any IR error rather than `borrow_conflict` specifically.
- **Not done here:** decision 3 (no elided bounds check on a length that may have changed, with its measurement), decision 4 (the RFC amendment by its process; this ADR adds an "as implemented" note only), and the converse of `generated_writes_shared` (entry condition 3).

## Known gaps found in review

- Capacity-limit boundary cases use `0x7fff_ffff` rather than each element's real maximum, so `need > maxc` to `>=` survives on the plain text.
- Map index-table sizing is invisible at N <= 4 (the smallest table has 8 slots).
- Two failure paths no driver reaches: in tight mode `Map.rebuild` zeroes the table size before its `try` allocation, and `grow` on the `max_cap` text sets the capacity to 0 before allocating.
- Survivor keys are positional and hold no hash of the function text.
- Nothing ties `Vec.truncate`'s safety to the rule that forbids a global `Vec` of resources.
- The CI mutant sample changes whenever a generator or the lowering changes.

## The record of ADR-0036 (PR #186, not merged)

ADR-0036 read §5.9 as a static rule, `length_loan_conflict`: a length loaded from a collection's header that still bounds an access (through a dominating `bounds.check`, a comparison with the index, or as the index itself) may not be changed by anything but the function's own store of that length moved by a constant; and in a generated collection method nothing about the receiver is kept across a call that may change it by name. Its text is on the branch `core/rfc13-length-loans`.

- **Round 1** found two mutants of generated methods that the rule accepted and that fault at run time: H1, the `truncate` of before #71 (the length read once and compared with a counter kept in a stack slot), and H2, a shrink between the `bounds.check` of `swap` in one block and its accesses in the next. The fix added dominance walks, values carried through slots, comparisons as bounds and per-field callee summaries.
- **Round 2** found eight more, each a mutant that the fixed rule accepted and that faults: (1) the capacity used as the bound of a check; (2) the base of an access one `elem.addr …, 0` away from the header; (3) a sibling header's length in a nested collection; (4) an index read back from a slot after the shrink; (5) a check against a value derived from the length that is not the length; (6) `grow` after the function's own store of the length; (7) an index carried past the shrink through a slot, a dead comparison or `not(not(i))`; (8) a `truncate` that walks forward and drops in place, which the run-time oracle of the time also called clean.
- **What the two rounds showed.** Each fix made the rule recognise one more way of writing the same wrong generator. Fact 3 of Context is why a default-deny version does not get out of that.
- **Kept from it:** the mutation mode (decision 4), `generated_writes_shared`, the per-field summaries (`Summary::writes_fields`, which no rule reads for lengths now), the twelve programs of `tests/adversarial/length_loans`, and the ten holes as scripts.

## Consequences

- #174 stays open until the criterion of ADR-0049 is met (see the list in the comment on issue #174 dated 2026-12-07). #200 is met for the direction it names; #201's three items are met in the oracle.
- Stage 4 (M2) no longer waits for a length rule. It leans on fact 1 of Context; the test named there fails if that fact stops being true.
- **Checked for stage 4** with the view forms a test build can enable (the old checker off): `&fv[0..h(&mut fv)]` on a `FixedVec` and `for x in &fv` with a body that clears `fv` (the loop reads the length once and has no bounds check, O6) are rejected by the IR check with `borrow_conflict`, by the view pointer's loan; `fv[h(&mut fv)]` is accepted and checked against the length read after `h` (it traps); `let n = h(&mut fv); &fv[0..n]` traps at the range check. No source verdict depends on a length rule. Views of `Vec` and `Map` do not lower in any test mode yet ("cannot be viewed"), so the same check for the heap kinds is owed when stage 4 enables them.
- The generators carry a proof obligation that only tests discharge. A new generated method needs a command in the drivers and a line in the model, or the mutation test fails on its mutants.

## To revert

Mark this ADR superseded and take option A or fallback D of decision 1.
