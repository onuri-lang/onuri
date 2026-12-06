# ADR-0042: The interpreter's meter ends every run: a cycle of blocks without instructions is charged, and a run's time and memory have stated bounds

- **Status:** Accepted
- **Date:** 2026-12-07
- **Decided by:** the author of the fix for #191 under ADR-0007 principles 2 and 6 (agent); reported after the fact (ADR-0017)
- **Applies to:** `interp::Machine` (`step_limit`, `deadline`, `mem_limit`), `pilot::grade` (the child's memory limit), `ir::Module::std_colls`, spec/ir-v0.md section 7 ("Budgets"), ADR-0020 decision 6 (what a step is), ADR-0039 (the wall-clock guard of the gpu smith), `tests/adversarial` (the `// steps:` marker)
- **Required by:** #191; #196 item 3; review round 1 of PR #197 (decisions 3, 6, 7, 8 and "The bounds")

## Context

A metered run charges instructions (`Machine::meter`, ADR-0020 decision 6). A terminator cost nothing and was never a point where the budget or the deadline was looked at. So a cycle of blocks without instructions ran forever under any `step_limit` and any `deadline`:

```
^l:
    br ^l
```

The verifier and every backend accept it, and the frontend emits exactly this for `#[entry] fn main() { loop { } }`. With `step_limit = 1000` and a 1 s deadline the program was still running after 3 minutes (#191). Everything that runs a program it did not write relies on the meter to get the run back: the pilot grader (`pilot::grade`: a budget and a deadline), `irsmith::run::interp` and its reducer, `fuzz-borrow`, the Web host tests, cg-wasm's litmus and cg-spirv's gpu smith, which had grown a thread that it gave up on after a wall-clock limit (ADR-0039), leaving the interpreter running on it.

The step counts are recorded: the stage-2 budgets are set from them (ADR-0020), tests pin them, and task texts state them to the agents.

## Decision

### 1. A branch that repeats a block without an instruction is one step

Each frame counts the branches (`br`, `cond_br`, `switch`) it takes in a row with no instruction between them. While the count is at most the function's number of blocks, nothing is charged. Past it, every further branch is one step, with the budget check and the deadline check of an instruction, until the frame runs an instruction again (`Machine::idle_branch`, `Machine::idle_step`).

- **No existing count changes.** A path that enters no block twice has at most as many branches as the function has blocks. So a run is charged differently from before only when some block was entered twice with no instruction in between, which is a turn of a cycle that does nothing.
- **Such a cycle is not always endless.** Block parameters can permute values until a `switch` leaves: `^l(%w, %x, %y, %z): switch %w, ^l(%x, %y, %z, %w), 1: ^out` leaves after at most three turns. It cannot be declared divergent, so it is charged, for the branches past the function's block count only (`an_empty_cycle_that_leaves_is_charged_only_past_its_first_repeat`). The frontend emits no such cycle today: the counts of every program measured are identical (below).
- **"No instruction ran" is read from a counter that already exists.** The machine's `raw` grows with every instruction of every frame (it paces the deadline check). A frame remembers `raw` at its last branch; an unchanged `raw` at the next one means that no instruction ran in between, in this frame or in one it called (a call is an instruction). So an instruction costs nothing more than before, and a branch of a metered run costs two compares and two increments. An unmetered run does nothing of this.
- **The loan tracker's markers are not instructions** (`run_frame_loans`): they do not move `raw`, so a cycle of blocks that hold only markers is charged like an empty one, and the tracker's frame loop passes the meter on to its branches.
- **Std frames are charged too.** A std collection function's instructions are not steps (ADR-0020), but a cycle without instructions in one would be the same hang; none has one.

The spinning program above now ends with `timed out: step budget of N steps exceeded` after `N + 3` branches, and with `timed out: wall-clock deadline exceeded` at the first deadline check after the deadline.

To revert: remove the call of `idle_branch` from `Machine::terminate`. Every count of a program that ends stays what it is; `loop { }` hangs metered runs again, so the thread guard of decision 4 must come back with it.

### 2. A kernel invocation that runs no instruction is one step of its launch

`Machine::launch` runs `groups × size` invocations, and the host chooses the grid. An invocation of an empty kernel (or the `ret` after a kernel's last `gpu.barrier`) ran no instruction, so a large grid outran both limits. Each such invocation phase is now one step. No kernel step count is recorded anywhere (the gpu smith's budget is a limit only); a kernel whose every invocation runs an instruction keeps its count.

To revert: remove the `idle_step` call from `Machine::launch_groups`.

### 3. The deadline is paced by work, not by instructions

The deadline was read every 2^20 instructions. Much of a run's time is not instructions: an instruction that is slow by size (a `heap.alloc_n` or a `copy.bytes` of up to 2^22 slots), and above all the branches decision 1 leaves free: a loop body of `K` empty `if`s takes about `2K` branches for 3 steps, so with `K = 300` a 1 s deadline was met after 212 s. A second counter, `work` (`Memory::work`), now grows by:

- one per slot allocated (`stack.alloc`, `heap.alloc*`, `gpu.shared_alloc`, a host's buffers) or copied (`copy.bytes`);
- one per branch of a metered frame, charged or not, plus its block arguments and, for a `switch`, its cases;
- the arguments of every call;
- one per marker of the loan tracker, and one per slot whose loan state a marker or a write resets (`dbg_deep_write`).

The clock is read whenever instructions plus work passed 2^20 since the last read (`Machine::check_limits`, `Machine::read_deadline`), at an instruction or at a branch. `raw` stays the count of instructions: decision 1 reads it. Steps are not affected: neither counter is a step count.

To revert: drop the `work` additions (`Memory::alloc`, `copy.bytes`, `idle_branch`, `call`, `run_frame_loans`, `dbg_deep_write`) and compare `raw` alone in `check_limits`.

### 4. cg-spirv's wall-clock guard is the meter

`common::interp_guarded` sets `step_limit` and `deadline` and runs the kernel on the calling thread; a panic of a malformed case is caught there. The thread, the abandoned-run counter and `MAX_ABANDONED` are gone, and with them #196 item 3: the counter was global and permanent, so after four runs given up every later `differs` of the reducer was refused unrun and a reduction could be labelled "NOT reproduced" for a kernel that did reproduce. A run that times out has now ended, and the next one is judged on its own.

To revert: restore `interp_guarded` from `994fa4e` (only needed if decision 1 is reverted).

### 5. The adversarial corpus can hold programs that do not end

`// steps: N` (`; steps: N` in IR text) runs a program on the interpreter only, under a budget of `N` steps, and records the end and the steps counted. The backends have no budget, so they are lowered and not run. Topic `tests/adversarial/meter/`.

To revert: delete the topic and the marker (`steps_of` in `tests/adversarial/lib.rs`).

### 6. Memory: freed storage is given back, a run has a memory limit, and a graded child has an address-space limit

The interpreter kept the slots of every object for the whole run, freed or not, and `heap_limit` counts live heap slots only. `while … { let v: Vec<u32> = Vec::with_capacity(4000000); }` held 12.3 GB after 60 turns, and nothing ended it: the process was killed by the machine, or took the machine with it.

- **`heap.free` gives the storage back.** The object stays as a tombstone (`freed`): every later access is still `use after free`, a second free too, because `Memory::resolve` looks at `freed` before the slots. Under the debug checks (`enable_debug_checks`, which the loan tracker needs) the slots are kept, since those checks read the contents of freed objects; such runs are the fuzzer's, with small budgets.
- **`Machine::mem_limit`** (default `MEM_SLOTS` = 2^25 slots; a slot is 80 bytes of host memory, so 2.5 GiB) bounds the slots of all objects whose storage is held. An allocation that would pass it ends the run with the runtime error `memory limit: …`, before anything is allocated. This is what bounds the part that is still kept: the stack objects of calls that returned (giving those back would change what a dangling pointer to a local reads, which tests and the fuzzer's classes rely on). The largest reference of the pilot holds 4,371,094 slots; the default heap limit (2^24) fits under it with as much again for the stack.
- **The grader's child process has an address-space limit**: `ulimit -v` (RLIMIT_AS) of `pilot::ONURI_CHILD_MEM_BYTES` = 4 GiB, set by `/bin/sh` before it execs the case runner (Unix only; the crate has no `libc` and no `unsafe` for a `setrlimit` call). A child that dies is the failure of its case: `crashed (for example, the stack overflowed, or the process passed its memory limit of 4096 MiB)`. The limit is above the interpreter's own (2.5 GiB of slots plus the runner's 512 MB stack), so a submission meets the clean error first, and the address-space limit is for whatever the interpreter does not count.
- **In-process grading is not for untrusted submissions.** `pilot::grade` without `pilot::isolate_onuri_runs` runs cases in the caller's process: bounded in time and in interpreter slots, but an abort or what the interpreter does not count (values, a host's own buffers) is the caller's. The `pilot` and `bench-hidden` binaries isolate (the stage-2 sandbox runs those binaries); the tests that grade in process grade the repository's own references and hand-made mutants of them.

Measured (release, `/usr/bin/time`): the `Vec` loop above, 60 turns: 12,307,816 KB before, 318,224 KB after. The same in IR text (`heap.alloc_n u32, 4194304` and `heap.free` in a loop, 60 turns): 12,559,796 KB before, 331,460 KB after. A loop of calls that each keep a 100,000-slot local ends with `memory limit` at 33,500,336 slots held and 2,623,576 KB.

To revert: in `Op::HeapFree` keep the slots; make `mem_room` return `Ok` always; spawn the case runner directly in `pilot::run_onuri_child`.

### 7. The fixed cost of a std collection function goes by a mark of the frontend, not by the name alone

`std_call_cost` found the functions by name (`@Vec<…>.m`, `@drop.Vec<…>`), so IR text that defined `@Vec<u32>.spin` with a loop of instructions was not charged for them and escaped every step budget. `ir::Module::std_colls` is set by the frontend only; like `c_library` it is not part of the IR text format, so `parse` gives `false` and such a module is metered instruction by instruction, whatever its functions are called. Nothing in the repository meters IR text that holds frontend-generated collection code (the counts below are identical), and a printed module read back would now be charged per instruction: a budget that is larger, never one that is escaped. `call_indirect` to a std collection function now pays the same call cost as a direct call (it paid none; the frontend emits no such call).

So `irsmith check`/`reduce` and the corpus runner need no name filter: they run parsed text, which has no exemption.

To revert: build `std_costs` without the `module.std_colls` filter.

### 8. No branch, call or address searches the module; a launch checks its workgroup first

A branch searched the function's blocks for its label, so a function of `B` blocks cost `B` string compares per branch: with 2,000 `if`s, 3,000 steps took 31 s, and a ring of 300,000 empty blocks did not reach its second lap in 300 s. Now:

- branch targets are resolved once per function, when it first runs (`Machine::targets`: block indexes by block and target position), so a branch is an array read;
- `call`, `func.addr`, `call_indirect`, `global.addr`, `Machine::fn_at` and `Machine::export_at` use maps built in `Machine::new` (they searched the functions or the globals);
- the verifier's check of block arguments (`check.rs`, `fnptr_flow` over jumps) uses a label map: it was quadratic in the blocks too (2.0 s for 30,000 blocks, now 0.06 s; 300,000 blocks verify in 0.75 s);
- `Machine::launch` refuses a workgroup of more than `WORKGROUP_INVOCATIONS` = 2^16 invocations (`size[0] × size[1]`) before it builds them: they are all alive at once between barriers, and 16,384 × 16,384 aborted the process on a 20 GiB allocation. The number of workgroups is not limited: they run one after another and each invocation is charged (decision 2).

To revert: each lookup is local (`terminate`, `callee`, `Op::FuncAddr`, `Op::GlobalAddr`, `call_indirect`); the cap is one check in `launch`.

## The bounds

What a metered run is promised, exactly. `S` is the steps charged, `I` the instructions run (`I ≤ S` for a module without std collection calls; a std call is at least one step and runs the instructions of the frontend's generated code for it), `B` the largest number of blocks of a function that ran, `A` the largest number of arguments of a call or a branch and of cases of a `switch`.

- **Branches.** A frame's count of free branches starts again only after an instruction of that frame, so a frame takes at most `B × (its instructions + 1)` free branches, and a run at most `B × (2I + 1)` (a frame is entered by a call, which is an instruction, or from outside). Every other branch is a step. The bound is reached: the loop of `K` empty `if`s takes `2K` free branches per 3 steps.
- **Time under a step budget alone.** `time ≤ c × (I × (1 + 2B) × (1 + A) + slots allocated + slots copied)`. Slots copied are charged (8 per step). Slots allocated are not: one `heap.alloc_n` is one step and up to 2^22 slots (about 0.25 s of clearing memory here), so the worst program under a budget of `S` steps takes about `S / 2` such allocations. Measured: 3,000 steps of the loop of 2,000 `if`s take 0.08 s (31 s before), 1,000 steps of a ring of 300,000 empty blocks 0.09 s (not ended after 300 s before). **A step budget bounds work, not seconds: a run of a program that is not trusted needs a deadline.** For source programs `B` and `A` are bounded by the size of the source text.
- **Time under a deadline.** The clock is read at least once per 2^20 units of instructions plus work (decision 3), and a unit is one instruction, one branch target lookup, one argument, one `switch` case or one slot. So a run ends at most that much work after its deadline, plus the one instruction in progress (at most one object of 2^22 slots allocated or copied, or one call of the host). Measured (`interp/tests/meter.rs`, test profile, loaded machine): a 1 s deadline ended the loop of 300 `if`s after 1.06 s and the loop of 2,000 after 1.02 s (212 s before, for 300).
- **Not covered by either:** a `call_extern` runs the host's code, and a host bounds its own loops (the audit below); `Machine::new` (verifying and pruning the module) runs before any limit and is linear in the module for the checks measured here, with no guarantee for a hostile module.
- **Steps reported.** A run that ends on its budget reports the steps charged, which pass the budget by one instruction: 1 step, or for a `copy.bytes` up to 2^19 (`a_large_copy_passes_the_budget_by_its_size`).
- **Memory.** At most `mem_limit` slots (default 2^25, 2.5 GiB) in objects, plus the interpreter's values: one environment per live frame, at most `CALL_DEPTH_LIMIT` (65,536) frames deep, each as large as its function's values. A graded child: 4 GiB of address space.

## Why not something simpler

- **Charge every terminator.** Complete and obvious, but every count changes (one more per block executed): the budget `kvlog`'s task text states (600,000,000 steps, about 10 times its natural reference, ADR-0020), the default budget, the calibration table of `print_onuri_reference_steps` and the count pinned in `interp/tests/obj_types.rs` would all have to be measured again, and results graded under the old and the new count would no longer be comparable. It would give the tighter bound (branches ≤ steps); the design chosen pays for unchanged counts with the factor `B` above.
- **Look at the budget and the deadline on every branch (or back edge) without charging.** That makes the deadline work (decision 3 does exactly this), but a loop that charges nothing never reaches a step limit, and most callers set only a step limit (`irsmith`, `fuzz-borrow`, the Web tests, the gpu smith's budget). A second, uncharged limit ("at most N branches in a row") would end the pure spin but turn a long path without instructions into an error, which the block count as threshold avoids. It would not bound the free branches better than decision 1 does: both leave up to `B` of them per instruction.
- **Reject the program.** The verifier cannot: the cycle with block parameters above ends. A lint for the source `loop { }` without `break` would not cover IR text or generated programs.
- **A wall-clock guard in each harness** (the thread of ADR-0039): the thread cannot be stopped, every harness has to remember it, the result depends on the machine's load, and the grader's own deadline stays without effect.

## What was audited

Every way a run makes progress, and what bounds it:

| Path | Bound |
|---|---|
| An instruction of a user frame | one step each (`meter`) |
| An instruction of a std collection frame (frontend-generated only, decision 7) | not a step (ADR-0020); counted in `raw`, so the deadline bounds it |
| `br`, `cond_br`, `switch` | decision 1 for the budget; every one counts toward the deadline (decision 3) and costs no search (decision 8) |
| `ret`, `trap` | end the frame; a frame is entered by a call |
| `call`, `call_indirect` | an instruction; depth is bounded by `CALL_DEPTH_LIMIT` (65,536), so recursion with nothing but the call spends the budget first, or traps `stack overflow` when only a deadline is set |
| `copy.bytes` with a huge count | the copy stops at the end of the object (at most `HEAP_OBJ_SLOTS` = 2^22 slots for a heap object); charged by size after it; deadline by decision 3 |
| `heap.alloc*` | at most 2^22 slots each and 2^24 live (`heap_limit`); deadline by decision 3; freed storage is given back and all held storage is under `mem_limit` (decision 6) |
| `stack.alloc` | entry block only, so once per call; kept after the call returns, under `mem_limit` |
| The loan tracker's markers (`run_frame_loans`) | not instructions; work for the deadline (decision 3); a cycle of marker-only blocks is charged (decision 1) |
| `critical.enter`/`critical.exit`, atomics | instructions; no loop in the interpreter (nothing waits) |
| Interrupts (`Host::poll_irq`) | polled once before an instruction; a handler is a call. No interrupt is delivered inside a cycle without instructions (that was so before, too) |
| `call_extern`: `Ext::Interrupts`, `Ext::Reenter`, `Ext::Call` | one instruction; the host returns a finite list (at most `rx_burst` interrupts) or one function to call |
| `wfi`, the async scheduler's idle loop | the scheduler is IR; waiting is a `call_extern` (`net_wait`: `AsyncNetHost::stall_limit`; `wfi`: the host halts when nothing is pending) |
| `host.jni` | natives are called by the driver (`call_native`, `call_c`, `jni_on_load`), each with its own budget (`call_at` resets it); JNI functions the program calls are bounded by their buffers (`room`, `cstr_at`); the host calls no native from inside a JNI function, so there is no re-entry loop |
| `host.native_activity`, `host.web` | driven by the test's script, one `call_export`/`call_at` per event, each with its own budget; their loops over program memory stop at the end of the object |
| `host.gpu` (`launch`) | decision 2; the workgroup size is checked first (decision 8); a kernel that spins: decision 1; through `gpu.barrier`: an instruction per turn |
| The debug checks (`exec_dbg`) | per call, bounded by the call's parameters |

## Known limits (documented here, not fixed; no issue is filed yet)

- **A step budget alone does not bound seconds** ("The bounds"): the factor `B`, and allocations of up to 2^22 slots per step. Callers that run programs they did not write and set only a step limit (`irsmith`, `fuzz-borrow`, the Web tests) rely on their generators for that; the pilot grader sets a deadline.
- **The stack objects of calls that returned are kept** until the run ends, so memory grows with calls up to `mem_limit`. A long honest run with large locals in a hot callee can meet the limit: 2^25 slots is 335 calls of a function with a 100,000-slot local. None of the references comes near (4,371,094 slots at most).
- **`step_limit` is per call from outside** (`call_export`, `call_at`, `run_entry`): a host script that makes many calls has many budgets. `launch` adds to the current count. `mem_limit` is per machine.
- **No address-space limit outside Unix**, and none in process.

## Evidence

Measured on `main` without this change (`2287067`, before) and with it (after), release build, same machine:

**Step counts** (metered with no limit, each case of each program run on both builds and the per-case counts compared as text):

| Set | Runs | Steps, before | Steps, after |
|---|---|---|---|
| Pilot and stage-2 Onuri references (`pilot/reference`: 34 programs under candidate A, every case of `pilot::cases(task, true)`; `kvlog/a-map` included) | 956 | 238,996,645 | 238,996,645, every case identical |
| Every `.onu` and `.oir` with an entry under `tests/adversarial` (without `meter/`), `interp/tests`, `cg-x64/tests`, `litmus`, `domains`, `selfhost` (limit 20,000,000 steps, the pilot host) | 2,014 that ran to an end or a trap, 2,032 lines | 8,017,173 | 8,017,173, every line identical |
| `irsmith` programs, seeds 1 to 2,500, every case (IR text built by the generator, `run::interp`'s budget) | 12,500 | | every count and result identical |
| `fuzz-borrow` programs, seeds 1 to 2,500 (`run_source`: the loan tracker and the debug checks on, 200,000 steps) | 2,500 verdicts, 1,289 metered runs | | every verdict and every count identical |
| Three CPU-heavy programs (nested loops; `fib(30)`; `Vec` and `Map` in a loop) | 3 | 21,347,979; 14,808,952; 7,815,345 | the same |

No program of these sets was hanging before (none has a cycle without instructions), and none is charged for a branch now. A branch can only be charged inside a cycle of blocks that all have no instruction; a scan of the IR (`oir dump`) finds no such cycle in the 34 pilot references (987 functions, std collection code included) nor in the 15 Onuri references of the hidden tasks (`onuri-harness/bench-hidden/reference`, 71 functions), so no input changes their counts. The hidden tasks' cases themselves were not run. The test that pins a count passes unchanged (`a_struct_local_loop_keeps_its_result_and_its_metered_steps`: 506,010 steps), and so do the budget tests of `interp/tests/stage2.rs`.

**Time** (release, user seconds, 7 runs each, alternating builds; load average 3 to 7; minimum to maximum, median in brackets):

| Program | `oir run` (unmetered), before | after | Metered, before | after |
|---|---|---|---|---|
| nested loops | 2.22 to 3.12 (2.25) | 2.22 to 2.48 (2.25) | 2.28 to 2.94 (2.33) | 2.27 to 2.47 (2.31) |
| `fib(30)` | 2.33 to 2.93 (2.35) | 2.38 to 2.56 (2.41) | 2.35 to 2.49 (2.41) | 2.42 to 3.19 (2.46) |
| `Vec` and `Map` | 2.97 to 3.13 (3.00) | 2.95 to 3.13 (2.98) | 3.01 to 3.15 (3.05) | 3.00 to 4.40 (3.05) |

Loops and collections are unchanged. The call-heavy program is 2% to 3% slower (minimum and median), metered or not: each call now fetches its function's branch targets and checks the memory limit before its `stack.alloc`s.

## Tests

`interp/tests/meter.rs`: the issue's program under a budget, under the issue's settings and under a deadline alone; the frontend's `loop { }`, `while true { }` and a spinning callee; cycles of two and three blocks through `br`, `cond_br` and `switch`; a cycle carrying block parameters; a cycle with block parameters that leaves (free up to the block count, charged past it); a loop with instructions and an empty block (count unchanged, with a budget, with a deadline alone, and no count unmetered); chains of empty calls; launches of an empty kernel, of spinning kernels and of a kernel with instructions; large copies against a past deadline. Review round 1: `loop { }` under the loan tracker (budget and deadline); loops of 300 and 2,000 empty `if`s (a past deadline ends them within 2^20 units of work, a 1 s deadline within the test's 6 s, 3,000 steps within 10 s); rings of 30,000 and 300,000 empty blocks (1,000 steps and a 1 s deadline); a launch with a 16,384 × 16,384 workgroup is an error; a freed heap object gives its storage back and is still `use after free`; the memory limit; a function of IR text named like a std method is metered; a large copy passes the budget by its size. `interp/tests/pilot_memory.rs`: a submission that asks for more memory than the child may have fails its case (`crashed … memory limit of 1024 MiB`), and the grader goes on. `cg-spirv/tests/errors.rs`: the guard ends a spinning kernel by budget eight times in a row and by deadline. `irsmith/tests/smoke.rs`: a program that spins is a timeout of `run::interp`, and the reducer refuses it without running a backend. `tests/adversarial/meter/`: 15 programs.
