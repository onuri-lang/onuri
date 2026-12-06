# ADR-0042: The interpreter's meter ends every run: a cycle of blocks without instructions is charged

- **Status:** Accepted
- **Date:** 2026-12-07
- **Decided by:** the author of the fix for #191 under ADR-0007 principles 2 and 6 (agent); reported after the fact (ADR-0017)
- **Applies to:** `interp::Machine` (`step_limit`, `deadline`), spec/ir-v0.md section 7 ("Budgets"), ADR-0020 decision 6 (what a step is), ADR-0039 (the wall-clock guard of the gpu smith), `tests/adversarial` (the `// steps:` marker)
- **Required by:** #191; #196 item 3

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
- **"No instruction ran" is read from a counter that already exists.** The machine's `raw` grows with every instruction of every frame (it paces the deadline check). A frame remembers `raw` at its last branch; an unchanged `raw` at the next one means that no instruction ran in between, in this frame or in one it called (a call is an instruction). So an instruction costs nothing more than before, and a branch of a metered run costs a compare and an increment. An unmetered run does nothing of this.
- **Std frames are charged too.** A std collection function's instructions are not steps (ADR-0020), but a cycle without instructions in one would be the same hang; none has one.

The spinning program above now ends with `timed out: step budget of N steps exceeded` after `N + 3` branches, and with `timed out: wall-clock deadline exceeded` at the first deadline check after the deadline.

To revert: remove the call of `idle_branch` from `Machine::terminate`. Every count of a program that ends stays what it is; `loop { }` hangs metered runs again, so the thread guard of decision 4 must come back with it.

### 2. A kernel invocation that runs no instruction is one step of its launch

`Machine::launch` runs `groups × size` invocations, and the host chooses the grid. An invocation of an empty kernel (or the `ret` after a kernel's last `gpu.barrier`) ran no instruction, so a large grid outran both limits. Each such invocation phase is now one step. No kernel step count is recorded anywhere (the gpu smith's budget is a limit only); a kernel whose every invocation runs an instruction keeps its count.

To revert: remove the `idle_step` call from `Machine::launch_groups`.

### 3. The deadline is paced by work, not by instructions

The deadline was read every 2^20 instructions. An instruction that is slow by size (a `heap.alloc_n` or a `copy.bytes` of up to 2^22 slots) is still one instruction, so a loop of them could pass its deadline by hours. `raw` now also grows by one per slot allocated (`stack.alloc`, `heap.alloc*`, `gpu.shared_alloc`) or copied (`copy.bytes`), and the deadline is read every 2^20 units of it (`Machine::check_limits`). Steps are not affected: `raw` was never a step count.

To revert: drop the three `self.raw += …` lines (`heap_obj`, `new_obj`, `copy.bytes`).

### 4. cg-spirv's wall-clock guard is the meter

`common::interp_guarded` sets `step_limit` and `deadline` and runs the kernel on the calling thread; a panic of a malformed case is caught there. The thread, the abandoned-run counter and `MAX_ABANDONED` are gone, and with them #196 item 3: the counter was global and permanent, so after four runs given up every later `differs` of the reducer was refused unrun and a reduction could be labelled "NOT reproduced" for a kernel that did reproduce. A run that times out has now ended, and the next one is judged on its own.

To revert: restore `interp_guarded` from `994fa4e` (only needed if decision 1 is reverted).

### 5. The adversarial corpus can hold programs that do not end

`// steps: N` (`; steps: N` in IR text) runs a program on the interpreter only, under a budget of `N` steps, and records the end and the steps counted. The backends have no budget, so they are lowered and not run. Topic `tests/adversarial/meter/`.

To revert: delete the topic and the marker (`steps_of` in `tests/adversarial/lib.rs`).

## Why not something simpler

- **Charge every terminator.** Complete and obvious, but every count changes (one more per block executed): the budget `kvlog`'s task text states (600,000,000 steps, about 10 times its natural reference, ADR-0020), the default budget, the calibration table of `print_onuri_reference_steps` and the count pinned in `interp/tests/obj_types.rs` would all have to be measured again, and results graded under the old and the new count would no longer be comparable. Nothing is gained for programs that end.
- **Look at the budget and the deadline on every branch (or back edge) without charging.** That makes the deadline work, but a loop that charges nothing never reaches a step limit, and most callers set only a step limit (`irsmith`, `fuzz-borrow`, the Web tests, the gpu smith's budget). A second, uncharged limit ("at most N branches in a row") would end the pure spin, but not a loop that runs one instruction every N branches: that one takes N² branches to spend a budget of N.
- **Reject the program.** The verifier cannot: the cycle with block parameters above ends. A lint for the source `loop { }` without `break` would not cover IR text or generated programs.
- **A wall-clock guard in each harness** (the thread of ADR-0039): the thread cannot be stopped, every harness has to remember it, the result depends on the machine's load, and the grader's own deadline stays without effect.

## What was audited

Every way a run makes progress, and what bounds it:

| Path | Bound |
|---|---|
| An instruction of a user frame | one step each (`meter`) |
| An instruction of a std collection frame | not a step (ADR-0020); counted in `raw`, so the deadline bounds it; see "Known limits" |
| `br`, `cond_br`, `switch` | decision 1 |
| `ret`, `trap` | end the frame; a frame is entered by a call |
| `call`, `call_indirect` | an instruction; depth is bounded by `CALL_DEPTH_LIMIT` (65,536), so recursion with nothing but the call spends the budget first, or traps `stack overflow` when only a deadline is set |
| `copy.bytes` with a huge count | the copy stops at the end of the object (at most `HEAP_OBJ_SLOTS` = 2^22 slots for a heap object); charged by size after it; deadline by decision 3 |
| `heap.alloc*` | at most 2^22 slots each and 2^24 live (`heap_limit`); deadline by decision 3 |
| `stack.alloc` | entry block only, so once per call |
| `critical.enter`/`critical.exit`, atomics | instructions; no loop in the interpreter (nothing waits) |
| Interrupts (`Host::poll_irq`) | polled once before an instruction; a handler is a call. No interrupt is delivered inside a cycle without instructions (that was so before, too) |
| `call_extern`: `Ext::Interrupts`, `Ext::Reenter`, `Ext::Call` | one instruction; the host returns a finite list (at most `rx_burst` interrupts) or one function to call |
| `wfi`, the async scheduler's idle loop | the scheduler is IR; waiting is a `call_extern` (`net_wait`: `AsyncNetHost::stall_limit`; `wfi`: the host halts when nothing is pending) |
| `host.jni` | natives are called by the driver (`call_native`, `call_c`, `jni_on_load`), each with its own budget (`call_at` resets it); JNI functions the program calls are bounded by their buffers (`room`, `cstr_at`); the host calls no native from inside a JNI function, so there is no re-entry loop |
| `host.native_activity`, `host.web` | driven by the test's script, one `call_export`/`call_at` per event, each with its own budget; their loops over program memory stop at the end of the object |
| `host.gpu` (`launch`) | decision 2; a kernel that spins: decision 1; through `gpu.barrier`: an instruction per turn |
| The debug checks (`exec_dbg`) | per call, bounded by the call's parameters |

## Known limits (documented here, not fixed; no issue is filed yet)

- **A function with a std collection name is not charged per instruction.** `std_call_cost` goes by name (`@Vec<…>.m`, `@Map<…>.m`), so hand-written IR that defines `@Vec<u32>.spin` with a loop of instructions is bounded by the deadline but not by the step budget. Source programs cannot define such a function (the frontend generates those names). A run of untrusted IR text should set a deadline, as the pilot grader does.
- **Memory.** The interpreter keeps the slots of freed and returned objects, so a metered run's memory grows with its steps (up to 2^22 slots per step). A budget bounds time, not memory; the pilot runs cases in child processes.
- **`step_limit` is per call from outside** (`call_export`, `call_at`, `run_entry`): a host script that makes many calls has many budgets. `launch` adds to the current count.

## Evidence

Measured on `994fa4e` (before) and on this change (after), release build, same machine:

**Step counts** (metered with no limit, each case of each program run on both builds and the per-case counts compared as text):

| Set | Runs | Steps, before | Steps, after |
|---|---|---|---|
| Pilot and stage-2 Onuri references (`pilot/reference`: 34 programs under candidate A, every case of `pilot::cases(task, true)`; `kvlog/a-map` included) | 967 | 238,996,645 | 238,996,645, every case identical |
| Every `.onu` and `.oir` with an entry under `tests/adversarial`, `interp/tests`, `cg-x64/tests`, `litmus`, `domains`, `selfhost` (limit 20,000,000 steps, the pilot host) | 2,013 that ran to an end or a trap, 2,030 lines | 8,017,165 | 8,017,165, every line identical |
| Three CPU-heavy programs (nested loops; `fib(30)`; `Vec` and `Map` in a loop) | 3 | 21,347,979; 14,808,952; 7,815,345 | the same |

No program of either set was hanging before (none has a cycle without instructions), and none is charged for a branch now. A branch can only be charged inside a cycle of blocks that all have no instruction; a scan of the IR (`oir dump`) finds no such cycle in the 34 pilot references (987 functions, std collection code included) nor in the 15 Onuri references of the hidden tasks (`onuri-harness/bench-hidden/reference`, 71 functions), so no input changes their counts. The hidden tasks' cases themselves were not run. The test that pins a count passes unchanged (`a_struct_local_loop_keeps_its_result_and_its_metered_steps`: 506,010 steps), and so do the budget tests of `interp/tests/stage2.rs`.

**Time** (release, user seconds, 5 runs each, alternating builds; the machine was loaded, load average 18 to 32):

| Program | `oir run` (unmetered), before | after | Metered, before | after |
|---|---|---|---|---|
| nested loops | 4.13 to 4.28 (median 4.26) | 4.19 to 4.30 (4.25) | 2.73 to 4.28 (4.21) | 2.82 to 4.32 (4.31) |
| `fib(30)` | 4.64 to 4.81 (4.74) | 4.56 to 4.88 (4.77) | 3.81 to 4.74 (4.65) | 4.27 to 4.82 (4.75) |
| `Vec` and `Map` | 5.56 to 5.70 (5.60) | 5.57 to 5.65 (5.62) | 5.34 to 5.84 (5.77) | 5.17 to 5.89 (5.72) |

The ranges overlap in every column; the medians differ by at most 0.10 s (about 2%), in both directions.

## Tests

`interp/tests/meter.rs`: the issue's program under a budget, under the issue's settings and under a deadline alone; the frontend's `loop { }`, `while true { }` and a spinning callee; cycles of two and three blocks through `br`, `cond_br` and `switch`; a cycle carrying block parameters; a cycle with block parameters that leaves (free up to the block count, charged past it); a loop with instructions and an empty block (count unchanged, with a budget, with a deadline alone, and no count unmetered); chains of empty calls; launches of an empty kernel, of spinning kernels and of a kernel with instructions; large copies against a past deadline. `cg-spirv/tests/errors.rs`: the guard ends a spinning kernel by budget eight times in a row and by deadline. `irsmith/tests/smoke.rs`: a program that spins is a timeout of `run::interp`, and the reducer refuses it without running a backend. `tests/adversarial/meter/`: 12 programs.
