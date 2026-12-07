# ADR-0042: The interpreter's meter ends every run: a cycle of blocks without instructions is charged, and a run's time and memory have stated bounds

- **Status:** Accepted
- **Date:** 2026-12-07
- **Decided by:** the author of the fix for #191 under ADR-0007 principles 2 and 6 (agent); reported after the fact (ADR-0017)
- **Applies to:** `interp::Machine` (`step_limit`, `deadline`, `mem_limit`, `OBJ_RECORD_SLOTS`, `Val::Ptr`'s shared pointee type, `Loc::Obj`'s generation), `pilot::grade` (the child's memory limit; compiling in a child), `front::consts::CONST_LEAVES_LIMIT`, `front::lower::TYPE_NODES_LIMIT`, `ir::Module::std_colls`, spec/ir-v0.md section 7 ("Budgets"), ADR-0020 decision 6 (what a step is), ADR-0039 (the wall-clock guard of the gpu smith), `tests/adversarial` (the `// steps:` marker)
- **Required by:** #191; #196 item 3; review round 1 of PR #197 (decisions 3, 6, 7, 8 and "The bounds"); review round 2 of PR #197 (decisions 9, 10, 11; decision 6 and "The bounds" corrected); #211 (decision 12)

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
- **`Machine::mem_limit`** (default `MEM_SLOTS` = 2^25 slots; a slot is 40 bytes of host memory since decision 11, 80 before) bounds the slots of all objects whose storage is held, globals included (review round 2: a `global var G: [u8; 2000000000]` was allocated in `Machine::new` without the check and aborted the process; it is now the `memory limit` error of `Machine::new`), plus `OBJ_RECORD_SLOTS` = 1 per object for its record (about 56 bytes), live or freed. A freed heap object keeps its record as a tombstone, so a loop of `heap.alloc` and `heap.free` grew the host's memory by about 56 bytes a turn with nothing to end it but the step budget; the records now count (`the_records_of_freed_objects_count_toward_the_memory_limit`). Reusing the record of a freed object was not chosen: a pointer names an object by its index and has no generation, so a dangling pointer would reach the new object and `use after free` would go unseen. The most heap operations of a reference case are 18,826 (`kvlog/a-map`), so no reference comes near. An allocation that would pass it ends the run with the runtime error `memory limit: …`, before anything is allocated. This is what bounds the part that is still kept: the stack objects of calls that returned (giving those back would change what a dangling pointer to a local reads, which tests and the fuzzer's classes rely on). Amended by decision 12: they are given back now, with a generation per record. The largest reference of the pilot holds 4,371,094 slots; the default heap limit (2^24) fits under it with as much again for the stack.
- **The grader's child process has an address-space limit**: `ulimit -v` (RLIMIT_AS) of `pilot::ONURI_CHILD_MEM_BYTES` = 4 GiB, set by `/bin/sh` before it execs the case runner (Unix only; the crate has no `libc` and no `unsafe` for a `setrlimit` call). A child that dies is the failure of its case: `crashed (for example, the stack overflowed, or the process passed its memory limit of 4096 MiB)`. The limit is above the interpreter's own (at most 2^25 units of at most 56 bytes, 1.9 GB, plus the runner's 512 MB stack), so a submission meets the clean error first, and the address-space limit is for whatever the interpreter does not count. Since decision 9 the compile of a graded submission runs in a child under the same limit.
- **In-process grading is not for untrusted submissions.** `pilot::grade` without `pilot::isolate_onuri_runs` compiles and runs in the caller's process: the compile is bounded only by the frontend's limits (decision 10), a run in time and in interpreter slots, but an abort or what the interpreter does not count (values, a host's own buffers) is the caller's. The `pilot` and `bench-hidden` binaries isolate (the stage-2 sandbox runs those binaries); the tests that grade in process grade the repository's own references and hand-made mutants of them. Round 1 said the isolated binaries were safe; the review of round 2 showed that their own process still compiled and checked the submission with no limit (a 171-byte program took it to 6.5 GB). Decision 9 moves that into a child.

Measured (release, `/usr/bin/time`): the `Vec` loop above, 60 turns: 12,307,816 KB before, 318,224 KB after. The same in IR text (`heap.alloc_n u32, 4194304` and `heap.free` in a loop, 60 turns): 12,559,796 KB before, 331,460 KB after. A loop of calls that each keep a 100,000-slot local ends with `memory limit` at 33,500,336 slots held and 2,623,576 KB.

To revert: in `Op::HeapFree` keep the slots; make `mem_room` return `Ok` always (or drop its call in `Machine::new` for globals; set `OBJ_RECORD_SLOTS` to 0 for the records); spawn the case runner directly in `pilot::limited_command`.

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

### 9. A graded submission is compiled and checked in a child process

The round-2 review: `grade_onuri` ran `compile_with`/`compile_package` and `check::check` in the grader's own process before any child started, with no limit. `const T: [u32; 16000000] = [7; 16000000];` took it to 6.5 GB in 8.8 s (`[u8; 2000000000]` aborted it at once), and twenty lines of nested structs took `oir check` 37.8 s and 2.4 GB.

- After `isolate_onuri_runs`, `grade_onuri` writes the submission to its temp directory and runs `exe __onuri-compile <cand> <file|dir>` (`compile_onuri_child`) under the same `ulimit -v` as a case (`limited_command`) and a wall-clock limit of its own (`ONURI_COMPILE_TIMEOUT` = 30 s; `set_onuri_compile_timeout`). The child (`compile_child`, reached through `run_case_if_child`, so the `pilot` and `bench-hidden` binaries need no change) compiles and checks exactly as an in-process grade does (`compile_checked`: a package through `compile_package` and its own check, which names the file, a single file through `compile_with`, then `check::check`) and writes `ok` or `error` and the first diagnostic's JSON, then `end`. The grade's error is that JSON, the same text as before: the references and mutants graded through the old and the new `pilot grade` give byte-identical lines.
- A child killed at the time limit is `compile exceeded the time limit of N s`; one that died with Rust's `memory allocation of … failed` on its stderr (read up to 1 MiB, like its report) is `compile exceeded the memory limit of N MiB`; any other death is `compile crashed (for example, the stack overflowed, or the process passed its memory limit of N MiB)`. Each is a grade with `compiled: false` and every case failed; the grader goes on.
- Each case's child compiles again to run (as before, when the parent's compile came first): a submission is compiled once more than it has cases, the same count as before. Keeping the compiled module in the parent would mean compiling there; sending IR to the children would need a serialised form the interpreter does not have.
- The parent reads a case's results only up to `RUN_REPORT_BYTES` = 64 MiB (a case whose output is larger fails with `the program wrote more output than the grader reads`); it read them whole, and a program can write output until its child's 4 GiB run out.
- What the parent still does with a submission's bytes: `load_submission` reads its files (a file, or the `.onu` files of a directory, refusing links) into memory, unbounded by the grader (the agent harness writes them); `grade_onuri` decides from the file names alone whether it is a package, and writes the files into the temp directory; `grade_report` prints the error text a child sent back. It parses, compiles and checks nothing. Without `isolate_onuri_runs` (tests, library use) the parent compiles as before.

To revert: in `grade_onuri`, drop the call of `compile_onuri_child` and compile with `compile_checked` before the `CASE_RUNNER` branch.

### 10. The frontend bounds what one source line can make it build

Defence in depth behind decision 9, as compile errors with a rule:

- **`CONST_LEAVES_LIMIT` = 2^16** scalar values (and texts) per const, counted from its type before anything is folded (nested arrays, struct fields and an enum's largest variant in full; `const_too_large`). A const is folded value by value into frontend expressions (about 600 bytes each) and its array becomes IR `rodata` with one literal per scalar, so the work is inherent in the representation; folding `[v; k]` without materialising it would still leave `k` literals in IR. The largest const in the repository (`pilot/reference`, `tests`, `selfhost`, `litmus`, the hidden references) holds 256 values (`kvlog/a-map/crc.onu`).
- **`TYPE_NODES_LIMIT` = 2^14** parts per type (scalars, arrays, structs, pointers, function pointers; a struct counts its fields' parts each time it is a field, as IR spells it; `type_too_large`), checked in `fits_target`, which every declaration and every written type passes, so `S(i) { a: S(i-1), b: S(i-1) }` fails at the first level past it (`S13`) after at most twice the limit of work. The largest type in the repository has 98 parts (`cg-x64/tests/oracle/async_unit_option.onu`).
- **Objects.** `object_too_large` (2^31 bytes) stays the language's limit. What a 2^31-byte object could reach unchecked was the interpreter's allocation of a global; it is under `mem_limit` now (decision 6). The other places an object is made are checked already: `stack.alloc` and `heap.alloc*` (`mem_room`, `HEAP_OBJ_SLOTS`), `rodata` (by decision 10's const limit; a text literal by the source's size). The largest object in the repository is 65,536 slots (`litmus/compiler/lexer.onu`), the largest global 396 slots (`transport/a`).

To revert: set either constant to `u64::MAX` (both are one named constant with a test: `interp/tests/compile_limits.rs`).

### 11. A pointer step costs the same for a type of any size

`Val::Ptr` carried its pointee type by value, so every `get` of a pointer copied the type, and `field.addr` summed the slots of the fields before the one it took (`slots` over each), `elem.addr` the slots of the element: per instruction, work in the size of the type, none of it counted toward the deadline. With the nested structs above and a loop calling `fn f(p: &S7) -> u8 { return p.a.a…a; }`, a 1 s deadline was met after 6.0 s at depth 8 and 80 s at depth 12.

- The pointee is an `Arc<Ty>` (an `Arc`, not an `Rc`, so that `Val` stays `Send`). `TyCache` gives one per type an instruction names (by its address in the module, borrowed for the machine's life) and keeps every `Arc` it made, so that address names its type. Per kept type it measures a `Shape` once: its slots, an array's element type, each field's slot offset, byte offset (for a foreign address) and type, and its byte size. `field.addr`, `elem.addr`, `stack.alloc`, `heap.alloc*`, `global.addr` and `inttoptr` read the shape; a struct written by name only is resolved once per name. A pointer a host made (`alloc_array`, the JNI host) is measured each time, in the size of the host's type.
- Measured (`a_pointer_step_through_a_large_struct_costs_no_more_than_through_a_small_one`, test profile): with a 1 s deadline, depth 3: 7,947,095 steps in 1.04 s; depth 8: 8,257,247 in 1.11 s; depth 12: 7,484,708 in 1.00 s. Depth 16 is a compile error (decision 10). No step count changed (Evidence, round 2).
- This was chosen over counting type work toward the deadline: that would have bounded the time past the deadline but left every such instruction slow, and a type-size cap small enough to make it cheap would have refused ordinary programs.

To revert: make `pointee` a `Ty` again and compute offsets with `slots` per step (`Op::FieldAddr`, `Op::ElemAddr`, `new_obj`, `heap_obj`).

### 12. A call's stack objects are given back when it returns (#211; amendment, 2026-12-07)

Decided by the author of the fix for #211 under ADR-0007 principles 2 and 6 (agent); reported after the fact (ADR-0017). Decision 6 kept the stack objects of every call that returned, and counted them toward `mem_limit`. The independent step-cost check (`docs/status/step-cost-check-2026-12-07.md`) found that this ends correct programs well inside their step budget: the frontend's std collection functions allocate their locals with `stack.alloc` in every call, so a `push`/`pop` loop ended with `memory limit` after 165,674,957 steps, a 3-word struct local after 260,046,831, `Vec::swap` after 392,095,622 and a heap sort of 10^6 elements after 710,377,603, all under the default budget of 2·10^9.

- **Release.** `Memory` keeps the stack objects of the running calls on a stack (`Memory::stack`); `Machine::exec` notes its height before the call and gives back everything above it when the call returns, also when it traps (`Memory::release`): the slots are dropped and no longer count. A launch gives back a kernel invocation's objects when its workgroup ends.
- **Records and generations.** A pointer names its object by the index of its record and, now, by the record's generation (`Loc::Obj`'s `epoch`, a `u32` that fits in what was padding: `Val` stays 40 bytes). A released record's generation moves on at once, and the record goes on a free list (`Memory::spare`) that the next allocation of any kind takes before it makes a new record. Every access goes through `Memory::resolve`, which compares the two generations first: a pointer of an older generation is the runtime error `use after return (a stack object of a call that returned)` (`interp::USE_AFTER_RETURN`), before it can read, write or free anything. `field.addr` and `elem.addr` copy the generation, `copy.bytes`, `heap.free` and the hosts go through `resolve`; `Memory::extent` gives `None` and `heap_held_by_globals` skips such a pointer. A pointer is never an integer in the interpreter (`inttoptr` makes only device addresses), so no pointer can be made with a generation it was not given.
- **Why it is sound.** Two objects held by one record never share a generation: generations only grow, and a record whose generation would pass `u32::MAX` is retired (kept as a tombstone, never reused; an access is still `use after return`). So a pointer reaches exactly the object it was made for, or that object is gone and the access traps. The records are bounded: at most the objects held at once, plus heap tombstones (decision 6), plus one per 2^32 reuses of a record.
- **What changes for a program.** Before, a stale pointer to a returned call's object read the last value written there (the object was kept): a program of IR text could read a dead local. Now that access is `use after return`. Checked source cannot hold such a pointer (a reference to a local cannot leave its function, `source_cannot_return_a_reference_to_a_local`), and no program of the repository does. The debug checks (the fuzzer's runs, the loan tracker) keep their own handling: they free a returned call's objects themselves, keep their records and report `debug check: use after scope end` as before; nothing is released or reused under them. No step count changes: release and reuse are not instructions and charge nothing.
- **Chosen over** giving each record back without a generation (a dangling pointer would reach the new object unseen: the reason decision 6 gave for keeping them), keeping one tombstone record per returned object (bounded only by `mem_limit`: a loop of 10^9 calls would still end on it), and making the generated std functions allocate no stack objects (a user function with an addressed local would still keep one per call).

Evidence (release build, `main` at `c74f3a6` before, this change after; steps counted with no budget, as `pilot::onuri_steps_per_case` counts them):

| Set | Before | After |
|---|---|---|
| Every case of every Onuri reference under candidate A (`pilot/reference`: 25 single-file programs that compile under A, the 7 active stage-2 tasks, `kvlog/a`, `kvlog/a-map`) | 238,996,645 steps | 238,996,645, every case identical (967 lines compared as text); largest cases `kvlog/a-map` 58,029,201, `kvlog/a` 25,519,971 |
| 3-word struct local, 10^7 calls | `memory limit` at 260,046,831 steps | ends, 310,000,012 steps, 3 slots held |
| `push`/`pop`, 10^7 turns | `memory limit` at 165,674,957 | ends, 296,250,065, 9 slots held |
| `Vec::swap` on 1,000 elements, 2·10^7 swaps | `memory limit` at 392,095,622 | ends, 387,516,916, 16 slots held |
| Heap sort of 10^6 `u32` in a `Vec` | `memory limit` at 710,377,603 | ends sorted, 1,301,567,018, 30 slots held |

The same four programs at the sizes of `the_programs_of_211_finish_under_a_small_memory_limit` take the same steps before (no memory limit) and after. Time of all cases of each stage-2 reference, in process, two alternating passes on a loaded machine: within ±8% either way, no direction (e.g. `kvlog/a` 25.80 and 25.93 s before, 25.93 and 25.97 s after; `regex` 2.72 and 2.66 s before, 2.80 and 2.54 s after). Runs that make many calls are faster: the first pass of the 100,000-call programs took 1.63 to 3.98 s before and 0.77 to 1.87 s after (no allocation of a new record per call).

Self-attack (ADR-0052): a stale pointer was used to read or write the object that reuses its record in three ways, each in IR text, since checked source cannot form one: returned by the call and passed to a call whose own stack object took the record; stored into a heap object and loaded back by such a call; passed down to a callee that kept it in a global, and written through by a later call. Before this change the first two read the dead object's last value (7) and the third wrote into the dead object; a reuse of records without generations would have handed each of them the new object (value 99; not built, by construction of `resolve`); now each is `use after return`. Also covered: pointers stepped from a stale one (`elem.addr`, `field.addr`), `copy.bytes` from one, a heap object that takes the record (the stale pointer neither reads it nor `heap.free`s it), and a record at the last generation (retired). With the release switched off in `exec`, 5 of the 8 tests of `interp/tests/stack_objects.rs` fail (the three attacks read 7 or 99 again; the #211 programs and the 10^7 calls meet `memory limit`).

- **Per-object side tables.** A table keyed by an object must name the object, not only its record. `Machine::atomic_scopes` (G7) is keyed by `(record, generation, slot)`: keyed by record alone, a workgroup-scope atomic on workgroup 1's private local found workgroup 0's entry for the same record and failed G7 (review round 1 of #219; `a_workgroup_atomic_on_a_reused_record_is_not_shared_between_workgroups`). The other tables keyed by a record index belong to the debug checks (`Dbg::last`, `dead`, `scope_freed`, `vids`, the frames), and nothing is reused under them. The hosts' tables (JNI objects and references, MMIO registers, files and connections, Web nodes) are keyed by their own handles, not by memory records. The shared-memory map of a workgroup (`GpuCtx::shared`) holds pointers, which carry their generation.

To revert: delete the `self.mem.release(mark)` calls in `Machine::exec`, `Machine::launch` and `Machine::launch_groups`. The generations then never move on, every record is new again, and `Loc::Obj`'s generation and the `atomic_scopes` key may stay. The spec's section 7 sentence goes back with it, and so does the wording of `mem_room`'s error (wording only). These tests then fail and go with it: in `interp/tests/stack_objects.rs`, the three attacks, the #211 programs, the 10^7 calls, the trapping export, the 1000-workgroup launch and the kernel stale pointer; in `interp/tests/meter.rs`, the 60 calls of a 100,000-slot local under 2^22 (`the_memory_limit_ends_a_run_that_keeps_too_much`); and in `fuzz-borrow/tests/fuzz_borrow.rs`, the normal-run half of `a_stack_object_is_freed_when_its_call_returns`.

## The bounds

What a metered run is promised, exactly. `S` is the steps charged, `I` the instructions run (`I ≤ S` for a module without std collection calls; a std call is at least one step and runs the instructions of the frontend's generated code for it), `B` the largest number of blocks of a function that ran, `A` the largest number of arguments of a call or a branch and of cases of a `switch`.

- **Branches.** A frame's count of free branches starts again only after an instruction of that frame, so a frame takes at most `B × (its instructions + 1)` free branches, and a run at most `B × (2I + 1)` (a frame is entered by a call, which is an instruction, or from outside). Every other branch is a step. The bound is reached: the loop of `K` empty `if`s takes `2K` free branches per 3 steps.
- **Time under a step budget alone.** `time ≤ c × (I × (1 + 2B) × (1 + A) + slots allocated + slots copied)`. Slots copied are charged (8 per step). Slots allocated are not: one `heap.alloc_n` is one step and up to 2^22 slots (about 0.25 s of clearing memory here), so the worst program under a budget of `S` steps takes about `S / 2` such allocations. Measured: 3,000 steps of the loop of 2,000 `if`s take 0.08 s (31 s before), 1,000 steps of a ring of 300,000 empty blocks 0.09 s (not ended after 300 s before). **A step budget bounds work, not seconds: a run of a program that is not trusted needs a deadline.** For source programs `B` and `A` are bounded by the size of the source text.
- **Time under a deadline.** The clock is read at least once per 2^20 units of instructions plus work (decision 3), and a unit is one instruction, one branch target lookup, one argument, one `switch` case or one slot. So a run ends at most that much work after its deadline, plus the one instruction in progress (at most one object of 2^22 slots allocated or copied, or one call of the host). Measured (`interp/tests/meter.rs`, test profile, loaded machine): a 1 s deadline ended the loop of 300 `if`s after 1.06 s and the loop of 2,000 after 1.02 s (212 s before, for 300).
- **Not covered by either:** a `call_extern` runs the host's code, and a host bounds its own loops (the audit below); `Machine::new` (verifying and pruning the module) runs before any limit and is linear in the module for the checks measured here, with no guarantee for a hostile module; in the grader it runs in the case's child, under its time and address-space limits. A unit of work is one instruction since decision 11 also for pointer steps through large types (before, an instruction through a type of `n` parts did work in `n` that was not counted).
- **Compiling** (decision 9): in the grader, in a child under 30 s and the 4 GiB address-space limit; in any process, a const holds at most 2^16 values and a type at most 2^14 parts (decision 10). Nothing else bounds the frontend's time: other programs that are slow or large to compile within those limits exist (an enum of 20,000 variants matched in full, `Vec`s nested 300 deep, 50,000 chained functions; "Evidence, round 2"), and only the child's limits end them.
- **Steps reported.** A run that ends on its budget reports the steps charged, which pass the budget by one instruction: 1 step, or for a `copy.bytes` up to 2^19 (`a_large_copy_passes_the_budget_by_its_size`).
- **Memory.** At most `mem_limit` units (default 2^25) of a slot (40 bytes) or an object's record (about 56 bytes, freed objects included; a returned call's records are reused, decision 12): at most 1.9 GB in objects, globals included; plus the interpreter's values: one environment per live frame, at most `CALL_DEPTH_LIMIT` (65,536) frames deep, each as large as its function's values; plus the type cache of decision 11 (linear in the types the module writes). A graded child: 4 GiB of address space, for its compile too.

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

- **The frontend has no time limit of its own** (decision 10 bounds two causes, not all): in the grader the child's 30 s and 4 GiB end it; a caller that compiles untrusted source in process has no bound. Each use of a const also copies its folded value (up to 2^16 expressions).
- **The grader's process reads the submission's files whole** (`load_submission`); their size is bounded by whatever wrote them, not by the grader.

- **A step budget alone does not bound seconds** ("The bounds"): the factor `B`, and allocations of up to 2^22 slots per step. Callers that run programs they did not write and set only a step limit (`irsmith`, `fuzz-borrow`, the Web tests) rely on their generators for that; the pilot grader sets a deadline.
- **`gpu.shared_alloc` objects are never given back** (not changed by decision 12): one object per workgroup and `shared_alloc`, kept until the run ends. A kernel with `gpu.shared_alloc [u32; 256]` over 1000 workgroups holds about 16,000 slots at the end, and under the default limit about 2^17 such workgroups meet `memory limit`. Giving them back at the end of each workgroup, as its stack objects are, is the natural fix; it needs no other change, since `atomic_scopes` names objects (decision 12).
- **Freed heap objects keep their records** (tombstones, decision 6), so a run that allocates and frees on the heap many millions of times can still meet `mem_limit` by its records alone (one unit each). The stack objects of calls that returned no longer count: they are given back and their records reused (decision 12, #211). A record is retired after 2^32 reuses, one unit per 2^32 calls.
- **`step_limit` is per call from outside** (`call_export`, `call_at`, `run_entry`): a host script that makes many calls has many budgets. `launch` adds to the current count. `mem_limit` is per machine.
- **No address-space limit outside Unix**, and none in process. Outside Unix the compile child (decision 9) has only its time limit.
- **A results file** can grow on disk until the child's memory ends the child (the parent reads at most 64 MiB of it, decision 9).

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
