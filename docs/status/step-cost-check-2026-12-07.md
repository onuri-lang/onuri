# Independent check of the Onuri step-cost table (ADR-0020 decision 6), 2026-12-07

ADR-0048 confirmed ADR-0020 on one condition: "The Onuri step-cost table of decision 6 was derived by the deciding agent, for one language only. Before a run counts for criterion 4, an agent who did not write it checks the table against measured compiled cost and records the comparison". ADR-0053 decision 5 makes this check a blocker of the full run (not of the probe or the pilot). This is that record. The checker did not write the table, the meter or any reference. Nothing in the table, the meter or any limit was changed; every change proposed below is a decision for others.

Checked on `main` at `c74f3a6` (#210), in a fresh worktree. Read: ADR-0020, ADR-0042, ADR-0048 (row 0020), ADR-0053, spec/ir-v0.md section 7, `interp::std_call_cost` and its doc comment, `Machine::meter`/`charge_moved`/`idle_branch`/`run_frame` (`interp/src/interp.rs`), the generated collection code (`interp/src/front/colls.rs`), `pilot.rs` (`DEFAULT_ONURI_STEPS`, `onuri_steps_per_case`, `onuri_wall_limit`), `stage2/mod.rs`, `bench::limits`, the tests that touch step counts (`interp/tests/meter.rs`, `obj_types.rs`, `stage2.rs`, `tests/adversarial/meter/`), issues #136 and #148.

**Verdict: the table stands with these changes.** The step count is deterministic, and every operation a source program can run is charged (no unbounded work per step). On `kvlog`, the only task that states a step limit, the solution styles measured differ by at most 2.3 times against a head-room of 10.3 times, so no correct style measured fails and the naive variants still do what ADR-0020 says. Before the full run counts, three defects need a decision (issues below): a correct program can fail with `memory limit` well inside its step budget, because the stack objects of every call are kept, std collection calls included (#211); the 7 active tasks state no step limit, so their Onuri limit is in practice the 30 s wall clock of the case child, which is not deterministic (#214); and the table's documented costs differ from what is charged, and no test pins any entry (#213). `Map::remove` is charged O(len) (#212); this does not change a `kvlog` result but makes a natural program with many removes quadratic in steps.

## Method

All measurements on one machine (8 cores), shared with other agents' builds: load average 15 to 21 throughout. Times are therefore noisy (repeat runs differ by up to 20%); step counts are not. Programs ran under `ulimit -v 8388608` and `timeout -s KILL`.

**Tool.** A scratch binary (not committed; `onuri-interp` as a path dependency, built `--release` and in the default dev profile) that compiles a source file or package with `front::compile_with`/`front::modules::compile_dir` (candidate A, as the grader does), runs it on `interp::Machine` with `host::TaskHost` and `step_limit = Some(u64::MAX)` (metered, no budget: the same counting as `pilot::onuri_steps_per_case`), and prints `Machine::steps()`, the wall time of `run_entry`, and an FNV hash of the output words. It has four modes:
- `prog FILE INPUT`: steps with the table; the same module with `Module::std_colls = false`, which ADR-0042 decision 7 meters per instruction (so its count is the number of IR instructions run, std frames included); and the unmetered time.
- `task TASK DIR`: steps and time of each case of `pilot::cases(TASK, true)` (all cases, hidden included); with `RAW=1`, per instruction.
- `par TASK DIR K`: every case on `K` threads at once in one process, each thread starting at a different case; reports whether the `K` per-case step vectors are equal.
- `elf FILE OUT`: lowers the module with `cg_x64::lower::lower`, to time compiled Onuri.

**Compiled cost.** Two compilers: Rust (`rustc -O -C target-cpu=native`, std `Vec` and `HashMap`, whose default hasher is SipHash-1-3, the same as the generated `Map`), and cg-x64 (the repository's x86-64 backend, which compiles the generated std IR as it is). The unit of comparison is the time of one IR instruction of the arithmetic loop below in each: Rust 2.566 ns per 20-instruction iteration = **0.128 ns per step**, cg-x64 22.2 ns per iteration = **1.11 ns per step**. Rust folds that loop to a few machine operations, so its unit is about half a cycle; the table's own unit ("an add, a compare, a load, a store") lies between the two.

**Micro programs** (all read `n` and parameters with `input(i)`; full text in the appendix):
- `arith`: `s = ((s & 65535) * 31 + (i & 1023)) ^ (s >> 3)` in a `while` loop, 20 steps a turn. The reference "ordinary arithmetic step".
- `vec_push`, `loop_only`, `push_pop`, `vec_front` (`k` inserts at index 0 into a `Vec<u32>` of `n`, or `remove(0)` + `push`), `arr_front` (the same shift by hand over a fixed array).
- `map_ops` (`Map<u32, u32>`: `n` inserts then `n` gets or removes, keys `i *% 2654435761` or given), `hmap_ops` (the same over a hand-written open-addressing table of 2^18 slots with a multiplicative hash and tombstones).
- `bfs_std` (`Vec<Vec<u32>>` adjacency, `Vec` queue and distances) and `bfs_arr` (a linked edge list over fixed arrays), both on the same generated graph.
- `heapsort` (in-place heap sort of a `Vec<u32>` with `Vec::swap`) and `heapsort_arr` (the same over a fixed array).
- Attack-sized: `alloc_loop` (`Vec::with_capacity(4000000)` per turn), `arr_copy` (assigning a 100,000-word struct), `local_init` (a function with `var a = [0u32; 100000]`), `drop_vec` (`clear` of 10^6 elements, with and without a destructor), `map_bigkey` (a `Map` whose key is a struct of 512 `u32`s), `small_local_calls` (a function with a 3-word struct local), `swaps` (`Vec::swap` in a loop), `map_get_loop` (`Map::get` of one key in a loop), and IR text `ir_alloc.oir` (`heap.alloc_n u32, 4194304` and `heap.free`, 20 turns) and `ir_copy.oir` (`copy.bytes` of 2^22 slots, 20 turns).
- Colliding keys for `Map`: a 20-line Rust program reimplements `map_hash` (SipHash-1-3 keyed by `interp::MAP_SEED` and `MAP_SEED ^ 0x9e3779b97f4a7c15`, over the key widened to 64 bits) and lists the first 2,000 `u32` keys whose hash has the low 12 bits zero, so that all of them share one probe chain in a table of 4,096 slots. The 46-fold increase in instructions below (106,479,263 against 2,312,416 for random keys) confirms that the reimplementation matches.

**Reference runs.** `task` over `pilot/reference/<task>/a` for the 7 active tasks, `kvlog/a`, `kvlog/a-map`, and `kvlog-a-arr`: a copy of `kvlog/a` made for this check whose sorted live-key list is a fixed `[u32; 2048]` shifted by hand instead of a `Vec<u32>` with `insert`/`remove` (a third, more hand-rolled style). Its output hash equals `a`'s and `a-map`'s on all 61 cases.

## (a) Determinism

| Set | Runs compared | Result |
|---|---|---|
| 7 active tasks, Onuri reference `a`, all cases | release 1 thread; debug 4 threads at once; release 6 threads at once | every per-case count equal (totals: minidb 531,346; linker 3,699,784; regex 1,885,533; billing 774,424; router 764,276; transport 1,739,104; sched 1,693,617) |
| `kvlog/a-map`, 61 cases | release 1 thread; debug 3 threads; release 6 threads | equal (total 138,457,379) |
| `kvlog/a`, 61 cases | release 1 thread; debug 3 threads | equal (total 85,426,192) |
| Micro programs | every `prog` run repeated 2 to 3 times (metered, per instruction) | equal |

Commands: `stepmeter task T DIR`, `stepmeter par T DIR K` (release and dev builds). The counts are also those of ADR-0020 and ADR-0042 (below). What is not deterministic is everything that ends a run by the clock: the deadline (1,800 s in-process for a task with a budget) and the case child's 30 s, which for the active tasks is the real limit (finding 2). The in-process and child paths run the same `run_onuri_case`; they were not compared here beyond that.

**Verdict on (a): deterministic.**

## (b) Completeness: what is charged, and the worst ratio

What a metered run charges, from the code:
- **User frames** (every function that is not frontend-generated `Vec`/`FixedVec`/`FixedString`/`Map`/`FixedMap` code, text library and `Ring` included): 1 step per instruction; `copy.bytes` 1/8 per word more. Branches are free up to the function's block count per instruction (ADR-0042 decision 1). `stack.alloc` and an allocation are 1 step whatever their size.
- **Std frames**: only three things: a `store` (1/8 step: one word moved), `copy.bytes` (1/8 per word), and `heap.alloc*`/`heap.free` (20). Loads, compares, arithmetic, address computations, `stack.alloc` and branches are free. A call of a std function costs its table entry, from any frame.

So every loop of the generated code is charged at least 1/8 step per turn, because each one stores a counter or a probe position (`range`, `find`, `place`, `rebuild`, the doubling loop of `reserve_total`, `truncate` with a destructor, `FixedMap`'s scan); no source program runs unbounded work per step. The work per charged step is bounded but can be large; measured against the arithmetic loop (0.21 µs per step here, from `arith` at 10^6 and 2·10^6 turns: 20,000,012 and 40,000,012 steps, 4.3 to 4.5 s and 7.5 to 7.9 s):

| Operation (program, input) | Steps attributed | Seconds | µs per step | × arithmetic |
|---|---|---|---|---|
| `copy.bytes` of 2^22 slots ×20 (`ir_copy.oir`) | 10,485,826 | 4.54 | 0.43 | 2 |
| Struct assignment, 100,000 words ×1,000 (`arr_copy 1000` − `arr_copy 0`) | 25,019,000 | 6.84 | 0.27 | 1.3 |
| `[0u32; 100000]` local initialiser (`local_init 1000`) | 268,011,069 | 60.3 | 0.22 | 1.1 |
| `clear` of 10^6 elements with a destructor (`drop_vec 1000000,1` − `…,0`) | 7,250,000 | 2.35 | 0.32 | 1.5 |
| `clear` + drop of 10^6 `u32` (no destructor) | 14 | ~0 | | |
| `Vec::push` with growth (`vec_push 1000000` − `loop_only 1000000`) | 10,512,916 | 10.8 | 1.03 | 5 |
| `Map` insert + get, 10,000 keys (`map_ops 10000,0`) | 5,147,230 | 3.62 | 0.70 | 3.3 |
| `Map` insert + remove, 2,000 keys (`map_ops 2000,1,R`) | 195,706,374 | 146.4 | 0.75 | 3.6 |
| `kvlog/a-map`, largest case | 58,029,201 | 42.9 | 0.74 | 3.5 |
| `kvlog/a`, largest case | 25,519,971 | 9.3 | 0.37 | 1.7 |
| `Vec::insert(0)` into 100,000, ×200 (`vec_front 100000,200,0` − `…,0,0`) | 5,009,050 | 63.6 | 12.7 | **60** |
| `Map` with 2,000 colliding keys, extra over random keys (`map_ops 2000,0,C` − `…,R`) | 836,332 | 23.7 | 28.3 | **135** |
| `Map` with a 512-word key, 200 inserts + 200 gets (`map_bigkey 200` − `…0`) | 151,333 | 9.16 | 60.5 | **290** |
| `Vec::with_capacity(4000000)` per turn ×20 (`alloc_loop 20,4000000`; 1,771 steps with capacity 4 too) | 1,771 | 3.49 | 1,970 | **9,400** |
| IR text only: `heap.alloc_n` of 2^22 + `heap.free` ×20 (`ir_alloc.oir`) | 84 | 5.27 | 62,800 | 300,000 |

**Worst ratio from source: about 9,400 times**, `Vec::with_capacity` of 4,000,000 elements (the interpreter clears 160 MB per allocation; the charge is the call costs and 20 for the allocation, as for compiled code, which takes 97 ns for the same loop turn in Rust because the pages are never touched). This is real time, not a wrong count: as steps it matches compiled cost. From IR text the same allocation is 1 step (300,000 times), but submissions are source. Among operations that do work a compiled program also does, the worst are the wide key (290 times; issue #148 already tracks it: the hash and the compare are free loads inside std) and a collision chain (135 times: each probe is charged 1/8 step, for about 15 instructions). Neither lets a program of the wrong complexity pass a case it should fail: a collision chain is still charged per probe, so quadratic stays quadratic, with a constant about 120 times smaller; and colliding keys need inputs built against the fixed, public `MAP_SEED`, which the grader's fixed cases are not.

What these ratios mean for a limit: a step budget does not bound seconds (ADR-0042 says so). Under `kvlog`'s 600,000,000 steps, a natural program runs about 450 s at the `a-map` rate here, within the 1,800 s deadline; a program that spent its budget on `Vec::insert` shifts would need about 7,600 s and end on the deadline, not the budget. For the active tasks the 30 s child limit comes first (finding 2).

Free branches (ADR-0042 decision 1) are the user-frame counterpart: up to `B` per instruction; ADR-0042 measured 3,000 steps of a loop of 2,000 empty `if`s in 0.08 s (27 µs per step, about 125 times). They do no data work.

**Verdict on (b): complete** (every source-level operation is charged; the factors are bounded by key size, allocation size and block count).

## Compiled cost (the condition of ADR-0048)

Rust: `rustc -O`, best of 5, pinned to one core. cg-x64: `stepmeter elf` then the binary with the same inputs, pinned to one core, minus the run with `n = 0`. "In steps" divides by the unit above (0.128 ns Rust, 1.11 ns cg-x64).

| Operation | Charged (steps) | Rust ns | Rust in steps | cg-x64 ns | cg-x64 in steps |
|---|---|---|---|---|---|
| `Vec::push` (the statement, growth amortised) | 10.5 | 4.15 | 32 | 42 | 38 |
| `Map::get` of a `u32`, hit | 104 | 14 (10^3 keys) to 84 (10^6) | 109 to 656 | | |
| `Map` insert + get, amortised | about 495 | 189 (10^6 keys) | 1,480 | 2,270 (10^6 keys) | 2,050 |
| `Map::remove` at about 1,000 entries | about 97,600 | 153 (10^6 keys) | 1,200 | 364,000 (2,000 keys) | 331,000 |
| `Vec::insert(0)` into 100,000 | 25,008 | 13,460 | 105,000 | 1,880,000 | 1,690,000 |
| The same shift by hand (`arr_front`) | 2,102,111 | | | 2,620,000 | 2,360,000 |
| Copy of 100,000 words | 12,500 | 15,360 | 120,000 | | |
| `Vec::with_capacity(4000000)` + push + drop | about 88 | 97 | 760 | | |

Read against Rust (an optimising compiler, which the table says it models), the entries are within a factor of 1 to 10 below compiled cost, and none is above it, except `Map::remove`, which is charged about 80 times what Rust's `HashMap::remove` costs: the generated `remove` rebuilds the whole index (`map_get_remove`, "ponytail"), and the meter charges that faithfully. cg-x64 runs the generated IR as written, so its costs follow the instruction counts: there `Vec::insert` costs 1,690,000 steps' worth and is charged 25,008, while the hand shift is charged at about its cg-x64 cost. This is the asymmetry behind finding 4: user code is charged like a non-optimising compiler, std like an optimising one.

Not investigated (outside the table): cg-x64's `bfs_std` took 71.9 s against 0.19 s for `bfs_arr` and 20.8 s in the interpreter.

## (c) Fairness between solution styles

| Same work | Std style (steps) | Hand-rolled (steps) | Std ÷ hand |
|---|---|---|---|
| `Map` insert + lookup, 10,000 keys | 5,147,230 | 1,676,882 | 3.07 |
| `Map` insert + lookup, 2,000 random keys | 929,710 | 352,982 | 2.63 |
| `Map` insert + remove all, 2,000 random keys | 195,706,374 | 372,910 | **525** |
| 200 inserts at the front of 100,000 elements (shift only) | 5,009,050 | 420,422,300 | **1/84** |
| BFS, 100,000 nodes, 300,000 edges | 51,869,330 | 46,586,663 | 1.11 |
| Heap sort, 100,000 | 108,262,304 | 121,609,151 | 0.89 |
| Heap sort, 1,000,000 | fails: `memory limit` at 710,377,603 | 1,463,567,858 (passes under 2·10^9) | |
| `kvlog`, largest case (`a-map` / `a` / `kvlog-a-arr`) | 58,029,201 | 25,519,971 / 28,868,971 | 2.27 / 2.01 |

Head-room of each stage-2 task's limit over its references (largest case; all cases of `pilot::cases(task, true)`):

| Task | Stated limit | Reference (largest case, steps) | Limit ÷ reference |
|---|---|---|---|
| `kvlog` (candidate, not active) | 600,000,000 | `a-map` 58,029,201; `a` 25,519,971; `kvlog-a-arr` 28,868,971 | 10.3; 23.5; 20.8 |
| minidb | none (`DEFAULT_ONURI_STEPS` 2·10^9; child 30 s) | 21,159 (0.01 s) | 94,500 (wall: about 3,000) |
| linker | none | 220,184 (0.12 s) | 9,080 (wall: about 250) |
| regex | none | 375,963 (0.19 s) | 5,320 (wall: about 160) |
| billing (maintenance) | none | 34,718 (0.02 s) | 57,600 (wall: about 1,500) |
| router (maintenance) | none | 37,323 (0.02 s) | 53,600 (wall: about 1,500) |
| transport | none | 144,281 (0.08 s) | 13,900 (wall: about 375) |
| sched | none | 126,952 (0.08 s) | 15,800 (wall: about 375) |

Of the 7 active public tasks none states a limit. The hidden tasks are in `onuri-lang/harness` and were not checked here (this record may not carry their content); the same computation should be recorded there for any hidden task that states a budget.

**Reading.** The style factor is up to 84 in one direction (hand shifting against `Vec::insert`) and up to 525 in the other (`Map::remove` against a table with tombstones, at 2,000 entries; it grows with the map). Either alone exceeds `kvlog`'s 10.3-times head-room. On `kvlog` itself the three styles measured lie within 2.3 times, so none fails: the hand shift touches at most 2,048 keys, and `a-map` removes only when a key's last record goes. A natural `kvlog` that removed a `Map` entry on every DEL would pay about 96 steps per live key per DEL (1/8 of `GEN`'s commands are DELs): about 60 million more steps at 500 live keys over 10,000 commands, still under the limit. A task with larger maps (a performance task) would not have that margin. The other active tasks state no budget, so steps do not decide them at all (finding 2).

## (d) The table's entries

| Entry | Documented | Tested (a test fails if it changes) | Justified | Recomputed |
|---|---|---|---|---|
| `len` … 1, `get`/`set` 2, `new` 2 | doc comment of `std_call_cost` | no | one line each | not measurable alone |
| `push`/`try_push`/`pop` 3 | yes | no: `meter.rs` asserts only that one `push` program takes under 100 steps | "a capacity check, a store, the length update" | **a `push` call is charged 3 + 4 (it always calls `grow`) + 1/4 (two stores) = 7.25**, plus the caller's instructions: a `v.push(x)` statement costs 10.5 |
| `insert`/`remove`/`swap`/`swap_remove` 4, "inserting into a `Vec<u32>` of `n` elements 4 + n/8" (also in ADR-0020 decision 6 and issue #136) | yes | no | yes | **8 + n/4**: `insert` also calls `grow` (4), and each element shifted stores the element and the loop counter (2 words). Measured 25,045 per insert into 100,000 (with the caller's 37) |
| `truncate`/`clear` 2, drop glue 4 | yes | no | yes | 14 steps for `clear` + drop of 10^6 `u32` |
| `grow`, `reserve`… 4 | yes | no | yes | |
| `Map` `hash` 90 | yes | no | "1 compression and 3 finalization rounds of 14 ALU operations, plus set-up and the final XORs" | the generated code and SipHash-1-3 run **5** rounds for one word (message, length block, 3 finalisation): 70 + about 15 set-up = 85 to 90. The number holds; the text's 4 rounds would give about 70 |
| `Map` `find` 8, `place`/`get`/… 6 | yes | no | yes | `Map::get` = 6 + 8 + 90 = 104 holds (+1/8 per probe). `Map::insert` calls `hash` twice (`find`, then `place`): about 210 without growth, about 380 to 400 amortised |
| `Map::remove` | 6 ("the rebuild of the index … charged per entry") | no | not as compiled cost | about 104 + 96·len + table/4 per call |
| `STD_HEAP_OP_COST` 20 | yes | no | "about what a compiled allocator call costs" | a small malloc/free pair is 15 to 20 ns, 120 to 150 Rust-unit steps; 20 is in the unit of "simple operations", not of Rust's folded loop |
| `WORDS_PER_STEP` 8 | yes | `meter.rs` (`a_large_copy_passes_the_budget_by_its_size`, 2^22 slots = 2^19 steps) | "a cache line per cycle-sized step" | Rust's copy of 100,000 `u32`: 15.4 µs, about one word per Rust-unit step, 2 to 4 per cycle |
| `DEFAULT_ONURI_STEPS` 2·10^9 | yes | `stage2.rs` (`time_limits_come_from_the_text_and_apply_in_process`) | "far above what any task needs" | holds (largest active reference 375,963) |
| `kvlog` 600,000,000 | task text, ADR-0020 | the references pass under it (`stage2.rs`, 10 times loose) | "about 10 times `a-map`" | `a-map` 58,029,201 (ADR: 58.0 million), `a` 25,519,971 (25.5 million), `a` per instruction 28,234,918 (28.2 million): all three as ADR-0020 states. `a-map` per instruction: 139,608,257 (case 59). The naive variant (159 million) is not in the repository and was not re-measured |

**Verdict on (d):** every entry is documented and has a stated reason; the numbers that ADR-0020 derives recompute, except the `Vec::insert` and `push` formulas (charged about twice and 2.4 times what they say) and the round count in the `hash` text. **No test pins any entry of the table**: the only std-related step assertion is `steps < 100` for one `push`; the pinned count of `obj_types.rs` (506,010) uses no collection; the adversarial `// steps:` corpus has none either. A change of any number passes CI unless it moves a reference past a 10-times limit.

## (e) What ADR-0042 changed, and statements now false

ADR-0042's changes left every count of every program measured the same (its Evidence; confirmed here: `a`, `a-map` and the 7 active references give ADR-0020's numbers). Free branches are not charged; pacing by work affects only when the clock is read; neither changes a step. The memory changes do change outcomes:
- `mem_limit` counts the stack objects of calls that returned, and the record of every object. ADR-0042 lists this as a known limit for "large locals in a hot callee". It is wider: **the generated std functions allocate their locals with `stack.alloc` in the entry block of every call** (`grow`'s capacity, buffer and counter slots, `find`'s and `place`'s probe position, `swap`'s temporary, every `range` counter), so each call keeps 1 to 3 slots plus their records for the rest of the run. Measured: `small_local_calls` ends with `memory limit` after about 8.4 million calls at 260,046,831 steps; `push_pop` (a `push` and a `pop` per turn, about 6 units kept per turn) at 165,674,957 steps; `swaps` (`Vec::swap`, 2 units) at 392,095,622 steps; the heap sort of 10^6 elements at 710,377,603 steps, while the array version ends at 1,463,567,858. All of these are inside the default budget (2·10^9), and the first three inside `kvlog`'s (6·10^8). The task texts state no memory limit. (Not new with ADR-0042: before it, the same runs grew until the case child's 4 GiB ended them; ADR-0042 made the end a clean, deterministic error.)

Statements found false or out of date:
1. ADR-0020 decision 6 (and the `std_call_cost` doc comment, issue #136): "`Vec::insert` into `n` elements costs 4 + n/8" (charged 8 + n/4) and `push`/`pop` "3" (a `push` is 7.25 with the `grow` call it always makes).
2. The doc comment's derivation of `hash` 90 ("1 compression and 3 finalization rounds"): 5 rounds run.
3. ADR-0020 decision 2 and decision 6: "a wall-clock deadline … checked every 2^20 instructions". Since ADR-0042 decision 3 it is read every 2^20 units of instructions plus work. Decision 6's amendment note covers only the terminator change.
4. ADR-0020 decision 2, "**Onuri gets a step budget, not a wall clock**", and `bench/stage2/README.md`, "Onuri gets a deterministic step budget": true only for tasks that state one. For the 7 active tasks the case child is killed after 30 s (`onuri_wall_limit(false)`), and 2·10^9 steps take about 400 s at the rates measured here, so the wall clock decides. ADR-0020 does record "a child process of a task without a stated budget keeps its 30 s"; what is not recorded anywhere is that this makes the active set's Onuri limit a wall clock.
5. Issue #136, "So grading no longer penalizes natural code": `Map::remove` is charged O(len) (section (c)), and natural `Map` code is 2.3 to 3.1 times the steps of a hand-written table (this one is expected: SipHash costs that compiled too).
6. ADR-0042 "Known limits", "A long honest run with large locals in a hot callee can meet the limit": small locals and ordinary std calls meet it too (above).

No statement of ADR-0042's "The bounds" was found false.

## Findings, ranked

Ranked by whether they can turn a correct program into a failure, or let a program of the wrong complexity pass, under a step limit.

1. **A correct program can fail with `memory limit` inside its step budget** (issue #211). Every call keeps its stack objects; std collection calls keep 2 to 6 units each. Thresholds measured: 165.7 million steps (`push`/`pop` loop), 260 million (a 3-word struct local), 392 million (`Vec::swap`), 710 million (heap sort of 10^6). No reference comes near (ADR-0042: 4,371,094 slots at most), but a correct submission written differently can, and a submission written in the natural std style meets it first.
2. **For the 7 active tasks, Onuri's limit is the case child's 30 s wall clock**, not a step budget (issue #214). It depends on the machine and its load, and the time per step varies by operation: 1.7 times the arithmetic rate (`kvlog/a`) to 3.5 times (`a-map`) to 60 times (`Vec::insert`) and 9,400 times (large `with_capacity`). The references have 160 to 3,000 times wall-clock head-room on this loaded machine, so the risk is to correct submissions that are std-heavy or allocation-heavy, not to the references.
3. **`Map::remove` is charged O(len)**, about 96 steps per entry of the map (issue #212): 525 times a hand-written table at 2,000 entries, about 80 times Rust's compiled cost per call at 1,000. Within `kvlog`'s head-room; quadratic in a task with large maps.
4. **Style asymmetry** (no issue: it is the design of decision 6): user code is charged per IR instruction, std code by an optimising-compiler model, so a hand-written element shift costs 84 times `Vec::insert`'s steps for the same work. On `kvlog` it does not matter (`kvlog-a-arr` 28.9 million against `a`'s 25.5 million); a task whose limit is calibrated on a `Vec::insert`-heavy natural reference could fail a correct hand-written one. ADR-0020's rule of about 10 times the natural reference covers styles within 10 times only.
5. **Under-charges that keep the complexity** (no new issue): a collision probe is 1/8 step (135 times the arithmetic wall rate), a wide key (#148, 290 times), a large allocation (9,400 times, real time only). None lets a wrong-complexity program pass the fixed cases.
6. **Documentation and tests** (issue #213): the `push`/`insert` formulas and the `hash` derivation text are wrong; no test pins any entry.

## Changes this check asks for (decisions for others)

For "the table stands with these changes":
1. Decide #211 before the full run: free the stack objects of a returned call (as `heap.free` already does, keeping a tombstone), or stop the generated std functions from allocating per call, or state a memory bound in the task texts. Until then, any Onuri result that ends in `memory limit` should be checked by hand before it counts as a failure.
2. Decide #214: state step budgets for the active tasks (about 10 times a natural reference, as for `kvlog`), or record that their Onuri limit is a 30 s wall clock and fix the grading machine's load.
3. #213: correct the formulas in the doc comment and ADR-0020 decision 6 (or change the charges to match them, which changes recorded counts), and add a test that pins the cost of each table entry, so that a change of a recorded number is visible.
4. #212 may wait for a task with large maps; until then a task author should check that a natural reference that removes from a `Map` stays within the 10-times rule.

## Issues filed

- #211: stack objects of every call are kept until the run ends; a correct program meets `memory limit` inside its step budget (std collection calls too).
- #212: `Map::remove` is charged O(len) steps (the index rebuild), about 80 times compiled cost per call at 1,000 entries.
- #213: std step-cost table: documented `push`/`insert` costs and the `hash` derivation differ from what is charged; no test pins any entry.
- #214: the active stage-2 tasks state no step budget, so their Onuri limit is the case child's 30 s wall clock.
- A comment on #148 adds the collision-probe measurement (1/8 step per probe, with the public fixed seed).

## Appendix: programs and commands

Commands (the scratch tool as described under "Method"; `R` and `C` are the 2,000 random and colliding keys, comma-separated):

```
stepmeter prog arith.onu 1000000            # 20,000,012 steps
stepmeter prog vec_push.onu 1000000         # 16,512,939
stepmeter prog loop_only.onu 1000000        # 6,000,023
stepmeter prog vec_front.onu 100000,200,0   # 6,667,509 (100000,0,0: 1,658,459)
stepmeter prog arr_front.onu 100000,200     # 421,722,324 (100000,0: 1,300,024)
stepmeter prog map_ops.onu 10000,0          # 5,147,230;  hmap_ops: 1,676,882
stepmeter prog map_ops.onu 2000,0,$R        # 929,710;    hmap_ops: 352,982
stepmeter prog map_ops.onu 2000,1,$R        # 195,706,374; hmap_ops: 372,910
stepmeter prog map_ops.onu 2000,0,$C        # 1,766,042 (106,479,263 instructions)
stepmeter prog bfs_std.onu 100000,300000    # 51,869,330; bfs_arr: 46,586,663
stepmeter prog heapsort.onu 100000          # 108,262,304; heapsort_arr: 121,609,151
stepmeter prog heapsort.onu 1000000         # memory limit at 710,377,603; heapsort_arr: 1,463,567,858
stepmeter prog small_local_calls.onu 10000000  # memory limit at 260,046,831
stepmeter prog push_pop.onu 10000000        # memory limit at 165,674,957
stepmeter prog swaps.onu 1000,20000000      # memory limit at 392,095,622
stepmeter task kvlog pilot/reference/kvlog/a-map   # max 58,029,201 (case 60)
RAW=1 stepmeter task kvlog pilot/reference/kvlog/a # max 28,234,918
stepmeter par kvlog pilot/reference/kvlog/a-map 6  # all_equal true
```

The programs (headers `extern fn input_len() -> u32; extern fn input(i: u32) -> u32; extern fn output(v: u32);` omitted):

```
// arith.onu
#[entry] fn main() { let n = input(0); var s = 7u32; var i = 0u32;
    while i < n { s = ((s & 65535) * 31 + (i & 1023)) ^ (s >> 3); i = i + 1; } output(s); }

// vec_front.onu: k inserts at 0 (mode 0) or remove(0) + push (mode 1) on a Vec of n
#[entry] fn main() { let n = input(0); let k = input(1); let mode = input(2);
    var v: Vec<u32> = Vec::new(); var i = 0u32; while i < n { v.push(i); i = i + 1; }
    var j = 0u32; var s = 0u32;
    while j < k { if mode == 0 { v.insert(0, j); } else if mode == 1 { s = s + v.remove(0); v.push(j); }
        else { v.push(j); s = s + v.remove(v.len() - 1); } j = j + 1; }
    output(v.len() + s); }

// arr_front.onu: the same shift by hand
global var a: [u32; 300000] = [0u32; 300000];
#[entry] fn main() { let n = input(0); let k = input(1); var len = 0u32;
    while len < n { a[len] = len; len = len + 1; }
    var j = 0u32; while j < k { var p = len; while p > 0 { a[p] = a[p - 1]; p = p - 1; }
        a[0] = j; len = len + 1; j = j + 1; } output(len + a[0]); }

// map_ops.onu: n inserts, then n gets (mode 0) or removes (mode 1); keys given after 2 words
#[entry] fn main() { let n = input(0); let mode = input(1); let given = input_len() > 2;
    var m: Map<u32, u32> = Map::new(); var i = 0u32;
    while i < n { var key = i *% 2654435761; if given { key = input(2 + i); } let _ = m.insert(key, i); i = i + 1; }
    var s = 0u32; i = 0;
    while i < n { var key = i *% 2654435761; if given { key = input(2 + i); }
        if mode == 1 { match m.remove(&key) { Some(v) => { s = s +% v; } None => {} } }
        else { match m.get(&key) { Some(v) => { s = s +% v; } None => {} } }
        i = i + 1; }
    output(s); output(m.len()); }

// hmap_ops.onu: the same over a hand-written table
global var ks: [u32; 262144] = [0u32; 262144];
global var vs: [u32; 262144] = [0u32; 262144];
global var st: [u32; 262144] = [0u32; 262144];   // 0 empty, 1 full, 2 tombstone
const MASK: u32 = 262143;
fn slot_of(key: u32) -> u32 { var h = key *% 2654435769; h = h ^ (h >> 15); return h & MASK; }
fn put(key: u32, v: u32) { var p = slot_of(key); var tomb = 0xffffffffu32;
    while st[p] != 0 { if st[p] == 1 && ks[p] == key { vs[p] = v; return; }
        if st[p] == 2 && tomb == 0xffffffffu32 { tomb = p; } p = (p + 1) & MASK; }
    if tomb != 0xffffffffu32 { p = tomb; } ks[p] = key; vs[p] = v; st[p] = 1; }
fn find(key: u32) -> u32 { var p = slot_of(key);
    while st[p] != 0 { if st[p] == 1 && ks[p] == key { return p; } p = (p + 1) & MASK; }
    return 0xffffffffu32; }
// main: as map_ops, with find + put for insert, find for get, st[p] = 2 for remove

// small_local_calls.onu
struct P { a: u32, b: u32, c: u32 }
fn f(i: u32) -> u32 { var p = P { a: i, b: i + 1, c: i + 2 }; p.b = p.a + p.c; return p.b; }
#[entry] fn main() { let k = input(0); var i = 0u32; var s = 0u32;
    while i < k { s = s +% f(i); i = i + 1; } output(s); }

// push_pop.onu
#[entry] fn main() { let k = input(0); var v: Vec<u32> = Vec::new(); var i = 0u32; var s = 0u32;
    while i < k { v.push(i); match v.pop() { Some(x) => { s = s +% x; } None => {} } i = i + 1; }
    output(s); }

// heapsort.onu (heapsort_arr.onu: the same over global var v: [u32; 2000000], swapping by hand)
fn sift(v: &mut Vec<u32>, start: u32, end: u32) { var root = start;
    while 2 * root + 1 < end { var child = 2 * root + 1;
        if child + 1 < end && v[child] < v[child + 1] { child = child + 1; }
        if v[root] < v[child] { v.swap(root, child); root = child; } else { return; } } }
#[entry] fn main() { let n = input(0); var v: Vec<u32> = Vec::new(); var x = 1u32; var i = 0u32;
    while i < n { x = x *% 1103515245 +% 12345; v.push(x >> 4); i = i + 1; }
    var s = n / 2; while s > 0 { s = s - 1; sift(&mut v, s, n); }
    var e = n; while e > 1 { e = e - 1; v.swap(0, e); sift(&mut v, 0, e); }
    var ok = 1u32; i = 1; while i < n { if v[i - 1] > v[i] { ok = 0; } i = i + 1; } output(ok); }
```

`bfs_std`/`bfs_arr`, `alloc_loop`, `arr_copy`, `local_init`, `drop_vec`, `map_bigkey`, `swaps`, `map_get_loop`, the two IR files and the Rust programs (compiled-cost bench, collision finder) follow the descriptions under "Method"; they are short and can be provided on request.

After #212 (PR #248, 2026-12-08): `Map::remove` is now O(1) expected, so the `kvlog/a-map` figures in this record (largest case 58,029,201) are stale. The largest case is now 44,610,244 steps, and `kvlog`'s 600,000,000-step limit, set at about 10 times `a-map`, is now about 13.4 times it (the limit is unchanged). The tables above are kept as measured on 2026-12-07. No other number here was re-measured; in particular the `Map` insert + remove row (195,706,374) is not restated.
