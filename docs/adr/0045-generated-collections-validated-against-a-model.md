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

From "the reading is recorded in an ADR; the rule runs in `front::loans` …" to: **the generated collections are validated to N elements with adversarial re-entry and drop accounting, and the mutation survivors that change behaviour are 0.** N is 3 in CI and 4 in a manual run (`--n 4`); no workflow runs the deep variant (`--n 4 --deep`, an ignored test); it completes in about 17 minutes on 8 threads (decision 3). Raising N is free, lowering it needs an ADR.

**Where this stands.** Agreement: met (decision 3). Survivors: not 0. Every survivor of the two sampled campaigns after the review of #208 is listed with its reason; 20 of each change behaviour, all at sizes the interpreter cannot allocate or on a path no driver takes, and 4 or 5 of them are covered by no test (decision 4). #174 stays open for that, for the scope shape and the independent model of ADR-0049 (below), and for an exhaustive campaign. The campaign was re-run and its survivors re-read after #201 items 2 and 3 (decision 4, "After #201"): 92 of the 589 survivors are now killed, all read before as equivalent or equivalent in effect; the 20 behaviour-changing ones per seed are unchanged.

### 3. The validation (`fuzz-borrow/src/model.rs`, `fuzz-borrow/tests/model.rs`)

Test-only, no solver, no new dependency.

- **Drivers.** One source program per configuration: a collection kind (`Vec`, `FixedVec`, `Map`, `FixedMap`, `FixedString`, `Ring`) with an element class (a scalar; a two-slot struct; a resource; `Option` of a resource; a nested collection, `Vec<Vec<u32>>` or `FixedVec<FixedVec<Conn, 2>, N>`), as two instances so that the second has another length than the first. The heap kinds also run in the tight growth mode, with an injected maximum capacity of N (`borrowck::test_only_max_cap`, for the `max_cap` paths of `grow`, `reserve` and `Map.rebuild`), and under a heap limit that lets the first buffer in and refuses the next (the failure paths of `try_push`, `try_reserve`, `try_insert`). The fixed kinds also run as globals. A driver reads commands from a tape and calls the method each names.
- **Cases.** For every state up to N elements (and a "stale" variant in which a slot above the length once held a value): every method the kind has that a driver calls (the methods not driven are listed below), with every argument in range and one past it, on either instance. Each case of a driver with locals runs twice: once with a final dump of both collections, once leaving them to their drop glue.
- **Not driven:** nothing a driver can call (since the follow-up of the review of #208, section "Coverage added after the review of #208" below). `Ring` has no generated function, so it has agreement cases only and no mutants.
- **Re-entry.** In a driver with globals whose elements have destructors, at each destructor call a case makes, a scripted destructor performs every public method on the same global (arguments up to N + 1) and some on the second global; the deep variant (not run by any workflow) performs sequences of two of the commands that change a collection.
- **The model** is plain Rust: element ids in order, a capacity, a drop log. It is compared with the run on: every result, the final contents of both instances, the order of every destructor call (so each value is dropped exactly once, in the model's order), how the run ended (done, or a trap the language allows), and the heap slots live at the end (a leak). Every run is under the debug checks with the drop accounting of decision 5 and the loan tracker of RFC-0013 §11.4 (`Machine::enable_loan_tracker`, from the driver's marked IR; it costs about 5 % of the run time).
- **Where it runs.** On the interpreter. The x64 back end is not added: the functions under test are IR, the back ends run the same IR and are compared with the interpreter by the adversarial corpus (`tests/adversarial`, five back ends) and the differential fuzzers, and a second pass would test code generation, which is not the question here.

**Numbers** (release build, 8 threads, x86-64 desktop shared with another agent's builds; after the follow-up of the review of #208):

| Variant | Drivers | Runs | Disagreements | Time |
|---|---|---|---|---|
| CI (`cargo test -p onuri-fuzz-borrow --test model`, N = 3, with the mutant sample of decision 4 and the review scripts) | 103 | 169,642 | 0 | 4 min 32 s for the test file alone (test profile; 25 CPU-minutes; it was 3 min 13 s and about 15 CPU-minutes at #208) |
| N = 4 (`oir-fuzz-borrow model --n 4`) | 103 | 245,877 | 0 | 2 min 56 s (22 CPU-minutes) |
| Deep (`--n 4 --deep`; the ignored test; no workflow runs it) | 103 | 1,447,023 | 0 | 16 min 56 s (116 CPU-minutes); the longest driver, `FixedVec<FixedVec<Conn, 2>, 4>` as a global, 12 min on one thread |

The deep variant is bounded since the follow-up: the second command of a two-command case, and both commands of a two-command re-entry script, come from `followups` (the commands that change the collection, each with an argument at the front and one at the back), and two-command scripts run at the first and the last destructor call of a command. `--shard I/M` (and `MODEL_SHARD=I/M` for the ignored test) runs the drivers whose index is I modulo M. At #208 the unbounded variant did not finish (stopped after 25 minutes with 43 of 74 drivers).

- **To revert:** delete the two files; #174 is open again as written.

### 4. Teeth: mutants the validation must kill (kept from ADR-0036 decision 6)

A validation that passes says little unless it fails on wrong generators.

- **The holes of the reviews** are fixed regression mutants: `fuzz-borrow/tests/data/holes/` holds the two of round 1 (three scripts) and the eight of round 2 (fourteen scripts) as edit scripts of a generated function, with the programs they were found on. `the_model_kills_the_holes_of_the_reviews` applies each to the driver with that function and requires a case that disagrees with the model. All seventeen are killed with at most two elements.
- **The mutation mode** `oir-fuzz-borrow mutate --model` changes one generated function of a driver in one of sixteen ways (a shrinking store or call before an access, the same with the index laundered through a slot or `not(not(i))` or the base one step away, a hoisted or dropped length load, a length store moved behind a call, another header field for the length, a `grow` call, a deleted store, copy or bounds check, a constant off by one, a comparison off by one) and runs the driver's suite. A mutant no case kills is a survivor and is written out. `the_generated_collections_agree_with_the_model_and_their_mutants_do_not` runs a fixed sample in CI.
- **`generated_writes_shared`** (issue #200, found by the mutation mode) stays in the IR check: a generated function has no source signature to be checked against, so a body that may write through an argument its call lends as shared is an error at the call.
- The mode's first form (`oir-fuzz-borrow mutate PATH…`: does the IR check reject the mutant, does it fault under the debug checks) is kept as a report. With no static rule, "accepted and faults" is expected there.

**Numbers.**

- **The holes of the reviews:** 17 of 17 killed for every N from 2 to 4. With one element the two `swap` scripts of round 1 survive (a `swap` needs two elements to show a stale one); the other fifteen are killed with one. So the smallest N that kills them all is 2. A script takes under 3 s at N = 2 and at most 26 s at N = 4 (one thread).
- **The mutation campaign at #208** (`mutate --model --n 4 --per 160 --seed 45000`, 20 families of drivers; a mutant is run on every driver of its family that has the mutated function): 2,081 mutants, **1,828 killed, 253 survivors**.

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
- **What the survivors were at #208.** The CI sample then (N = 3, 16 a family: 230 mutants, 189 killed, 41 survivors) was read one by one; `fuzz-borrow/tests/data/model/survivors.txt` lists each with its reason. 29 are **equivalent** (a `>` made `>=` where `grow` takes the larger of two capacities; a load moved to the entry of a function that never writes that field; a store to a field the function stores again before it returns; a store moved behind a call that does not read it). 3 are **unobservable**: the length store of `Vec.truncate` moved behind the destructor call, which is the shape #71 fixed. Only a destructor that reaches the vector by name can tell, and a `Vec` of resources cannot be a global (RFC-0012 §4.7.1); the same change to `FixedVec.truncate` is killed by the re-entry cases. 5 are **dead in the drivers that have that function text** (a path after a failed allocation in the drivers with an injected `max_cap`, which run with no heap limit; the copy loop of the inner vectors of the nested family). 4 are **not read** (`Map.rebuild`: three stores of zero to a header field, one hoisted load).
- **One survivor that is a real loss and that no functional test can see:** `drop_store` in `Map.rebuild` (6 survivors, one site in every `Map` family) deletes the store of the map's seed, so every map hashes with seed 0. Results and contents are the same; the defence against chosen keys (ADR-0030) is gone. The model has nothing to compare it with. A test that two maps get different seeds from a host that hands out different ones would kill it.
- **Not done:** the 253 survivors of the campaign were grouped (above), not read one by one. The groups that the CI sample does not hold (`hoist_load` in `Map.insert`, `try_insert`, `remove` and `find`; `flip_cmp` in `Map.reserve`, `reserve_total`, `Vec.reserve` and `Vec.truncate`; `wrong_field` in `Vec.grow`; the laundered shrinks in `Vec.grow`; a deleted or zeroed length store in the `push` of the inner `FixedVec<Conn, 2>` of the nested family) and the four unread ones of the sample are the open findings. A next step that would shrink the list without reading: judge a mutant by every family that has the mutated function, not only the one it was drawn from, so that a path dead in one role (the inner vectors) is run where it is live.

**The campaign after the review of #208** (section 6 has the drivers it added). The bookkeeping changed:

- **A mutant is judged on every driver of every family that has its function text** (the copy loop of the inner vectors of `Vec<Vec<u32>>` is the outer one of `Vec<u32>`), and a mutant drawn by two families is run once. 9 and 11 mutants of the two campaigns were killed only by another family.
- **Ill-formed draws are counted and replaced**, so each family gets its 160 well-formed mutants where it has them; the counts are reported by kind (`ill_formed_by_kind`): 1,331 and 1,330 draws, all of the six kinds that insert a call or a check (`grow_call` 355, `shrink_call` 254, `cap_check` 254, the three laundered forms about 155 each).
- **Survivor keys hold a hash of the function text** (`mutate::text_hash`) and name the drawing family's driver whose name sorts first; the CLI writes `survivors.txt` (keys) and `killed.txt` (each kill with the driver that made it). The CI test does not run a listed survivor again (`MODEL_RERUN_KNOWN=1` does): the key pins the text it was read on.

| Kind | Mutants (seed 45000) | Killed | Survived | Mutants (seed 46000) | Killed | Survived |
|---|---|---|---|---|---|---|
| `cap_check` | 60 | 60 | 0 | 59 | 59 | 0 |
| `const_bump` | 351 | 349 | 2 | 350 | 349 | 1 |
| `detour_base` | 157 | 157 | 0 | 160 | 160 | 0 |
| `drop_check` | 50 | 50 | 0 | 50 | 50 | 0 |
| `drop_copy` | 194 | 194 | 0 | 192 | 192 | 0 |
| `drop_reload` | 4 | 0 | 4 | 4 | 0 | 4 |
| `drop_store` | 274 | 274 | 0 | 274 | 274 | 0 |
| `flip_cmp` | 192 | 123 | 69 | 190 | 110 | 80 |
| `grow_call` | 62 | 62 | 0 | 61 | 61 | 0 |
| `hoist_load` | 103 | 6 | 97 | 103 | 6 | 97 |
| `launder_not` | 158 | 158 | 0 | 159 | 159 | 0 |
| `launder_slot` | 165 | 165 | 0 | 165 | 165 | 0 |
| `shrink_call` | 169 | 168 | 1 | 165 | 165 | 0 |
| `shrink_store` | 423 | 324 | 99 | 423 | 327 | 96 |
| `store_after_call` | 28 | 21 | 7 | 28 | 21 | 7 |
| `wrong_field` | 166 | 153 | 13 | 168 | 156 | 12 |
| **all** | **2,556** | **2,264** | **292** | **2,551** | **2,254** | **297** |

Survivors by function (seed 45000 / 46000): `Vec.grow` 149 / 150, `Map.rebuild` 37 / 31, `drop.FixedVec` 25 / 36, `Map.reserve_total` 16 / 15, `drop.Vec` 11 / 14, `FixedMap.insert` 9 / 9, `Map.find`, `Map.remove` 8 / 8 each, `Map.insert`, `Map.try_insert`, `Map.reserve`, `Vec.truncate` 4 / 4 each, `FixedMap.remove` 4 / 4, `Vec.reserve` 4 / 3, `FixedVec.truncate` 2 / 2, `FixedVec.remove` 2 / 1, `FixedVec.push` 1 / 0. The `drop_store` survivors of the seed (6 at #208) are now killed by the seed probe, the `FixedVec<Conn, 2>.push` ones of the nested family by its full third `push`.

**Every survivor is listed with its reason** in `fuzz-borrow/tests/data/model/campaign_survivors.txt` (589 lines at #208; 497 after #201, below). Each shape was read on its first instance and the others matched to it by their changed lines and the definitions of their operands; three that matched no shape were read one by one. By class (45000 / 46000): **equivalent** 257 / 263; **equivalent in effect** (the change writes or copies only storage no operation reads before writing it: `grow`'s copy loop bounded by the old capacity, `FixedVec.remove`'s shift one slot further, which on a full `FixedVec<Conn, 4>` reads the `len` field after the array, `FixedMap.insert` copying one slot too many into the result's `Err` payload) 12 / 11; **unobservable** (`Vec.truncate`'s length store behind the destructor call, pinned to `global_holds_resource` and, for a `Vec` inside a fixed global, to the integer-elements rule of fixed globals) 3 / 3; **real**, 20 / 20:

- 16 / 15 are the two limit comparisons of the generator at the element's real maximum (`grow`'s `need > max` and `Vec.reserve`'s `add > max - len` made `>=`), which the interpreter cannot allocate. The generator lines are pinned natively for `Vec` by `try_reserve_at_the_real_maximum_capacity_succeeds` (x64), and the same mutations of the `max_cap` texts are killed.
- 4 / 4 are `Map.reserve`'s `add > max - len` made `>=` at a map's real maximum: not tested anywhere (the index table would be zero-filled, 4 GiB).
- 0 / 1 is the capacity of a `Vec<Vec<u32>>` zeroed before a `try` allocation: no nested driver runs under a heap limit (the model does not count the inner vectors' buffers). The same edit on every other element type is killed (`holes208/a2_*`).

**The CI sample now** (N = 3, 16 well-formed mutants a family; after #212's `Map::remove` (PR #248), which redrew it, and #201, below): 304 mutants, 260 killed, 44 survivors, each listed in `survivors.txt` (42 equivalent; one `Vec.truncate` store behind the destructor call, unobservable; one `Vec.reserve` limit comparison at the real maximum, real and pinned natively); 183 ill-formed draws replaced. With #248's draw and the checks before #201 it was 257 killed and 47 survivors.

**After #201** (items 2 and 3 and the array bound of decision 5; ADR-0049 entry condition 4). The classes above were relative to the debug checks of the time: "equivalent in effect" and several "equivalent" survivors (a length zeroed and stored again, the drop glue's own-store shrinks) were reads of dead or never-written slots and shrinks that poisoned nothing, and `elem.addr` was not bounded to an array inside its object (reported on #201). With those checks in place the CI sample and both campaigns were run again with the same commands and seeds, and every survivor was compared with its listed key:

| | Mutants | Killed | Survivors before | Survivors after | Killed now, by class before |
|---|---|---|---|---|---|
| CI sample (N = 3, 16 a family, seed 45000), as drawn before #248 | 304 | 265 | 42 | 39 | equivalent: 1 (`drop.FixedVec<FixedVec<Conn, 2>, 3>` storing length 0); equivalent in effect: 2 (`grow`'s copy bounded by the capacity, for `Vec<Option<Conn>>` and for `Map<Scalar>`'s entries) |
| CI sample, as #248 redrew it | 304 | 260 | 47 | 44 | equivalent: 1 (the same glue mutant); equivalent in effect: 2 (`grow`'s copy bounded by the capacity, for `Vec<Option<Conn>>` and for `Map<Res>`'s entries) |
| Campaign, seed 45000 (N = 4, 160 a family) | 2,556 | 2,306 | 292 | 250 | equivalent: 30 (29 own-store shrinks in `drop.FixedVec` and `drop.Vec`; one length zeroed and stored again in `FixedVec<Conn, 2>.push`); equivalent in effect: 12 (9 `grow` copies; `FixedMap.insert` copying one slot more; `FixedVec.remove` shifting once more, two forms) |
| Campaign, seed 46000 | 2,551 | 2,304 | 297 | 247 | equivalent: 39 (own-store shrinks in drop glue); equivalent in effect: 11 (9 `grow` copies; `FixedMap.insert`; `FixedVec.remove`) |

No survivor changed class otherwise, no new survivor appeared, and the draws are the same (183, 1,331 and 1,330 ill-formed). The class "equivalent in effect" is now empty: its 23 campaign entries and the CI entries of both draws are all killed. The campaigns were run on the generators before #248; #248 changed only `Map::remove`, whose campaign survivors are all equivalent and none of which #201's checks killed. The campaign survivors by class after #201 (45000 / 46000): **equivalent** 227 / 224; **unobservable** 3 / 3; **real** 20 / 20 (unchanged, listed above). `campaign_survivors.txt` lists the 497 that remain. The kinds that lost survivors: `shrink_store` (99 → 69 and 96 → 57), `wrong_field` (13 → 4 and 12 → 3), `const_bump` (2 → 0 and 1 → 0), `flip_cmp` (69 → 68 and 80 → 79). The killed shapes are must-kill scripts (`fuzz-borrow/tests/data/tracker201/model`, `the_model_kills_the_blind_spot_mutants_of_201`).

Two of the shapes killed change no output: drop glue that zeroes the length of the value it drops, and `push` zeroing the length and storing it again before anything reads it. The checks count them as faults because a lower length ends the elements it uncovers (decision 5): no generator stores a lower length and then raises it again, and allowing that would let a mutant that reads in between pass. The remaining classes are relative to the debug checks as they now stand.

**So ADR-0049's "0 unkilled behaviour-changing mutants" is not met on the sampled campaign**: 20 behaviour-changing mutants per seed survive the model; of them 16 / 15 (seed 45000 / 46000) are covered by the native test and 4 / 5 by nothing. The criterion is not weakened here.

### 5. The run-time oracle gains drop accounting (issue #201)

In `interp::dbg`, enabled like the rest of the debug checks (`Machine::enable_debug_checks`; the shipped `oir` never enables them, and metered steps are unchanged):

- every resource value has an identity that follows it through `copy.bytes`, and a destructor that runs on a value it already ran on is a **double drop**, with or without the loan tracker;
- a collection's drop glue that returns while a slot below the length it read holds a value that was not dropped is a **lost drop**;
- a method's own store that lowers its receiver's length poisons the slots between at once (the function's own `truncate`-like shrink). Since #201 was closed out (ADR-0049 entry condition 4), a store of exactly one less is exempt only in the methods that move an element out after lowering the length (`pop`, `truncate`, where the slot at the new length is the element being moved; until #251 also `swap_remove` and `remove`, which move the element first and need no exemption: `tracker251/model` has four mutants that store the length first and survived it), and drop glue of a collection is watched like a method (it never lowers the length of the value it drops, so any lower length it stores kills the elements it would drop next);
- `copy.bytes` from a slot that holds no value is a stale read: first for a slot past its collection's length, and since #201 for any source value none of whose slots holds a value (every slot dead for any reason, or never written, as a fresh buffer's slots past the length). A value with one live slot is a value (an enum whose unused payload was dropped is still its tag), and the spare capacity of a fixed collection copied whole is not looked at;
- with the loan tracker, an address inside an array stays bounded to that array, and so does every address computed from it (`elem.addr`, `field.addr`, a `borrow.*` marker): an access through it outside the array is a fault even inside the same object (`FixedVec`'s `len` after its data; #222's review, reported on #201). The bound is set by `field.addr` of an array field and by `elem.addr` from a pointer to an array that no bound covers yet. Lowering fills `[[0u16; 5]; 4]` by one loop of 20 over the inner array's pointer (`cg-x64/tests/oracle/trap_bounds_2d.onu` and `alg_matrix.onu` were false faults of a first version that bounded every inner array), so since #251 an inner array is its own bound only where the source indexes it: an `elem.addr` to an inner array whose index the function passes to a `bounds.check` (`g.m[i]`; lowering's fill starts from an unchecked constant 0). Also since #251 a reference parameter of a source function keeps the bound of the address passed to it, and one of array type (`&[u32; 2]`) no more of it than its own array (a view of `p.x` passed to a function may not reach `p.y`). A pointer loaded from memory still starts unbounded. Computing an address outside is not a fault (an empty view at an array's end points at the next field).

`fuzz-borrow/tests/data/tracker201` has a must-detect program edit for each (`the_debug_checks_see_the_blind_spots_of_201`) and controls that must run clean, and `tracker251` the same for the bounds of #251 (`the_debug_checks_bound_arrays_across_calls_and_inner_arrays_251`); `tracker201/model` has the campaign survivors the checks now kill (`the_model_kills_the_blind_spot_mutants_of_201`). Each test fails with its check switched off.

Round 2's eighth hole, which every earlier form of the oracle called clean, is a double drop in both modes (`the_debug_checks_fault_on_the_holes_of_the_reviews`).

### 6. Coverage added after the review of #208 (issue #174, comment of 2026-12-07)

The review of #208 named four mutants on paths no driver reached as "real bugs on that path". **None is a bug of the generators on `main`:** each is a mutant (a changed generator) that would be a real loss there, and that the validation could not see. On `main`, `grow` and `Map.rebuild` allocate first and write the header after (`interp/src/front/colls.rs`, `vec_grow` and `map_rebuild`); the new drivers below run those paths and agree with the model. No generator changed, so no recorded number changed (expect files, step counts, sizes). Each mutant is now a must-kill edit script in `fuzz-borrow/tests/data/holes208/`, with `# on` lines naming the drivers that reach it (`the_model_kills_the_mutants_of_the_review_of_208`):

| Item of #174 | Mutant | What reaches it now |
|---|---|---|
| 2 | `Map.rebuild` zeroes the table size before its `try` allocation (survivor 218 of the review) | heap limits that admit the grown entries and refuse the index table, plain (`12 (e + 1) + 8` slots) and tight (`9 (e + 1) + 8`); the tight one survived every earlier driver |
| 2 | `grow` on the `max_cap` text zeroes the capacity before it allocates (survivors 81, 113) | the `max_cap` drivers again under the heap limits (`Vec<..> max 6 heap 6`, `tight max N heap ..`); it survived every earlier driver |
| 3 | `need > maxc` made `>=` | the `max_cap` text at its boundary (killed before, now a must-kill script). At the real maximum (2^31 bytes) the interpreter cannot tell (it refuses any object past `HEAP_OBJ_SLOTS`, 2^22 slots, so both forms fail): `try_reserve_at_the_real_maximum_capacity_succeeds` in `cg-x64/tests/oracle.rs` runs `try_reserve(max)` and `max + 1` natively for 1-, 4- and 8-byte elements (an untouched `mmap`), and fails with the mutant. The `Map` form is not tested at its real maximum: its index table of 2^30 slots is zero-filled (4 GiB) |
| 4 | the index table sized for `need` instead of `2 * need` (hand mutant m6) | the fill scope: every heap driver also runs every command at `FILL` = 8 elements (when N < 8), so a table of 8 fills and `find` of an absent key would not end; the step budget makes that a failure |
| 5 | the seed store in `Map.rebuild` deleted; an unseeded map reading the seed | the seed probe of `model::validate`: on every `Map` driver the cases with many entries run again under two other host seeds; the output must not change, the instructions run (`Machine::instructions`, which counts inside std frames) must change for some seeded map and must not change for a map built by `Map::new_unseeded` or `Map::with_capacity_unseeded` |

Also added:

- **Constructors.** A heap driver's first instance is built by `make(c, n)`: `new`, `with_capacity(n)`, `Vec::try_with_capacity(n)` (with its `Err` arm), `Map::new_unseeded()`, `Map::with_capacity_unseeded(n)`, with every size argument (0, 1, 2, 4, 5, 8, 9, the limit and one past it, `u32::MAX`), then a few elements. `Map::capacity` and `FixedString::capacity` are commands, and a `Map`'s dump prints its capacity (a failed `try` that left a wrong capacity shows there).
- **`drop.Result`'s `Err` arm.** `let _ = g.push(x)` on a `FixedVec` and `let _ = g.insert(k, x)` on a `FixedMap` (the result is dropped at the end of its block, with the value given back); the inner `FixedVec<Conn, 2>` of the nested family is filled past its capacity in `mk`, so its `push`'s full path runs too.
- **A whole global dropped in place.** `FixedVec` and `FixedMap` globals of elements with destructors also run as an `assign` driver: `G = FixedVec::new()` drops the old value in place while each destructor runs every command on the other global (a destructor that may reach `G` itself makes the assignment an error, ADR-0040, so that form has nothing to run).
- **The loan tracker** in every model run (above).
- **`a_global_vec_of_resources_stays_illegal_until_it_is_driven`** fails if a global `Vec` or `Map` of resources compiles while the model has no global `Vec`/`Map` driver whose destructors re-enter: the "unobservable" survivors of `Vec.truncate` rest on `global_holds_resource`.
- **The claim test** (`a_stale_length_in_source_is_rejected_by_the_pointer_rules_alone`) requires `borrow_conflict` from the IR check for each unsafe program, and has the two Fixed-type forms of RFC-0013 §6.3 (`fixed_for_body_clears`, `fixed_global_for_body_callee_clears`, besides `view_bound_calls_clear`). The row's `for c in &G` over `FixedVec<Conn, 8>` does not lower in any test mode before stage 4 (views of non-plain elements, RFC-0007 §11), so the global form is over `u32`; the resource form is owed with stage 4, as for `Vec` and `Map` views.
- **Mutation bookkeeping** (decision 4): see "The campaign after the review of #208" there.

## Differences from ADR-0049

ADR-0049 was written by the decision agent in parallel and confirms the same choice with amendments. This implementation differs from it in these points, which are for the decision agent to accept or to send back:

- **Scope shape** (ADR-0049 decision 2: every sequence of up to 4 method calls on up to 3 elements). This validation reaches every state up to N elements by a setup and then runs every single method on it (every pair in the deep variant, which no workflow runs), with re-entry scripts of one command (two in the deep variant). States are covered exhaustively; call sequences of length 3 and 4 are not.
- **Who wrote the model** (decision 2: an agent that has not read the generators, from RFC-0007). This model was written by the agent that had read them. The mutation results are the evidence that it does not copy their mistakes; an independent second model is owed.
- **"0 unkilled behaviour-changing mutants"** (decision 2): not shown yet (decision 4 above).
- **One pull request** (decision 1: each kept part as its own). #186 is closed; the kept parts and the validation are one pull request, because the validation's tests use the mutation mode and the oracle, and the mutation mode's judge is the model.
- **The pre-#71 `truncate` and the edited `swap`** are must-kill mutants of the validation, as decision 1 says (`r1_h1_*`, `r1_h2_*`), not IR tests of the check.
- **Debug checks:** the model runs enable the debug checks and the loan tracker, as ADR-0049 asks (since the follow-up of #208).
- **Global drop glue:** a whole global dropped in place runs with destructors that reach the other global (the `assign` drivers). One reaching the global being dropped is rejected by ADR-0040, so it has no run.
- **Campaign shape:** the mutation campaign is a sample per family (160 well-formed mutants), not every method with all its mutation kinds; ill-formed draws are counted and replaced (decision 4).
- **Condition 2's claim test:** requires `borrow_conflict` and has the two `Fixed`-type forms of RFC §6.3 (section 6); the resource-element form of the global row does not lower before stage 4.
- **Not done here:** decision 3 (no elided bounds check on a length that may have changed, with its measurement), decision 4 (the RFC amendment by its process; this ADR adds an "as implemented" note only), and the converse of `generated_writes_shared` (entry condition 3).

## Known gaps found in review

The review of #208 found six; their state after the follow-up (section 6):

- Capacity-limit boundary at each element's real maximum: the `max_cap` text is checked at its boundary on the interpreter; the plain text's `Vec` boundary natively on x64. **Open:** the `Map` boundary at its real maximum (4 GiB index table), and the boundary on the other back ends.
- Map index-table sizing: covered by the fill scope (8 entries).
- The two failure paths (tight `Map.rebuild` with a refused table; `grow` on the `max_cap` text with a refused buffer): driven; neither was a bug on `main`, both mutants are must-kill scripts.
- Survivor keys: hold a hash of the function text.
- `Vec.truncate` and the rule against a global `Vec` of resources: tied by a test.
- **Open:** the CI mutant sample still changes whenever a generator or the lowering changes (the keys now say so: a changed text makes new keys, which the test runs and must find killed or listed).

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
