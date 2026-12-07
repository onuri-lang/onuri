# ADR-0039: Two NVIDIA driver defects found by the `gpu` profile: a local array and a loop that runs once (issue #183)

- **Status:** Accepted
- **Date:** 2026-12-06
- **Decided by:** the AI/GPU-lane author under ADR-0007 principles 2 and 6. Each decision is a backend form that changes no meaning, or a stricter refusal, so each is easy to reverse.
- **Judge run:** none. ADR-0025 decision 7's driver-disagreement row asks for a per-case ADR under ADR-0017 decision 2 when a program is counted as unsupported on a device. No program is: as in ADR-0027 decision 6, every program passes on both devices with the workarounds, and this ADR records them. If the coordinator reads the row as applying, the judge run is theirs to start; this ADR carries what the row asks for (the specification text and a minimal module for each defect).
- **Decides:** what `cg-spirv` does about the 11 mismatches of the first `gpu` campaign on the NVIDIA driver 580.178.04 (issue #183), three hardenings the review of #184 asked for, and the two refused shapes of issue #173
- **Required by:** ADR-0025 decision 7 (driver-disagreement row); ADR-0033 Consequences ("The cause is not isolated, and no workaround is made without it"); ADR-0007 principle 2 (a silently wrong result is blocked before merge)
- **Precedent:** ADR-0027 decision 6 (`OpSRem`)

## Context

The first campaign of the `irsmith` `gpu` profile (ADR-0033; 10,000 kernels, seeds 1 to 10000) agreed with the interpreter on lavapipe 10000 times, and on the GTX 1050 Ti with the NVIDIA driver 580.178.04 9989 times. Every module passed `spirv-val --target-env vulkan1.2`. The 11 kernels that differed were seeds 6, 302, 501, 1188, 2183, 2311, 2608, 2666, 4353, 6495 and 8099.

The review of #184 reduced seed 501 by hand to a valid kernel of 16 instructions, and found that the reduced kernel in the record (`nvidia-seed-501.min.oir`, made by the test's reducer) was not a valid module. This ADR's work found that the 11 are two defects:

- **Ten kernels (all but seed 1188): a local array.** They agree once the array has an initializer (decision 1).
- **Seed 1188: a loop that runs once.** Its reduced kernel has no array at all (decision 2).

In both, lavapipe and the interpreter agree, the module is valid, and the driver's result contradicts the SPIR-V specification's text for the instructions involved. The driver is closed, so the cause inside it is not known. What is known is which modules it gets wrong and which neighbours it gets right.

**Where the evidence is.** The record is `bench/results/2026-12-06/gpu-smith-adr-0039/`. The pinned kernels are `driver_cases` in `cg-spirv/tests/common/corpus.rs`. They are corpus programs, so the oracle runs each on every device. `cg-spirv/tests/vulkan.rs` also runs each one as `cg-spirv` lowered it before this ADR, and prints what the driver does then (the probes; reported, not gated).

## Decision

### 1. Every `stack.alloc` array gets a zero initializer

**The defect.** The kernel `nv_local_array_seed_501` (16 instructions, 21 invocations):

```
    %arr = stack.alloc [i32; 1]
    %c1 = const u32 0
    %p2 = elem.addr %arr, %c1
    store %p2, %s0            ; %s0: i32, a push constant, 0xffffffd3
    %c71 = const i32 0
    %x72 = and %s0, %c71      ; an index that is not a constant, and is 0
    %p70 = elem.addr %arr, %x72
    %v73 = load %p70
    store %own, %v73          ; the invocation's own slot of `out`
```

The interpreter and lavapipe give `0xffffffd3` in all 21 words. The NVIDIA driver gives 0 in all 21.

**The specification.** `OpStore`: "Store through a pointer." `OpLoad`: "Load through a pointer." `OpAccessChain`: "Create a pointer into a composite object." The module stores a value into element 0 of a `Function` variable and loads element 0 again; the load must give the stored value.

**What triggers it** (each line was run on the device):

- **Differs:** a one-element `i32` or `u32` array; the index `and %s0, 0`, `rem %l, 1` or `and %l, 0`; a store through the same dynamic pointer; an array of 2 or 4 elements of which only element 0 is written. The variable in storage class `Private` differs too.
- **Still differs when only the stored value is rewritten:** `OpCopyObject` of the push-constant load, a copy through a scalar `Function` variable, a second `OpLoad` of the push constant at the store, `x + 0`, and a pair of `OpBitcast`s. So copying the push constant at entry, the first idea in issue #183, does not help.
- **Agrees:** a literal constant index; a stored value that is a constant, a buffer load or derived from the local id (review of #184); an array of 2 or 4 elements that are all written; a `gpu.shared_alloc` array (storage class `Workgroup`).
- **Agrees with one change to the variable:** an initializer, `OpConstantNull` of the array type.

**The workaround.** The `Function` variable of every `stack.alloc` array has the initializer `OpConstantNull` (`cg-spirv/src/lower.rs`, `kernel`). A scalar `stack.alloc` has none: it has no index.

- **Why it is correct on every driver.** `OpVariable`: "Initializer is optional. If Initializer is present, it will be the initial value of the variable's memory content." A defined program writes an element before it reads it (ADR-0027 decision 8; the interpreter refuses a read of unwritten memory), so the initial value is never observed.
- **It is not RFC-0015's zeroing rule.** No kernel may rely on the zero. A read before a write is still an error on the interpreter and still outside what the tests cover. Shared memory has no initializer (Vulkan allows none there).
- **Result:** the ten kernels agree, and the seven pinned kernels of this shape that differ without the initializer agree with it (three more, with every element written, agree either way).

**No refusal is needed.** Had no lowering removed the defect, the shape (a non-constant index into a `stack.alloc` array) would have been `unsupported_spirv`. It lowers.

To revert: drop the initializer when the probe line `cg-spirv probe a local array without an initializer` says "all cases correct" on every device the lane uses.

### 2. `gpu.local_id` is the constant 0 in a dimension of size 1

**The defect.** The kernel `nv_loop_once_eq_not` (12 instructions, one invocation, `LocalSize 1 1 1`):

```
    %l = gpu.local_id 0       ; 0
    %v = not %l               ; 0xffffffff
    br ^h(%z)                 ; %z = 0
^h(%i: u32):
    %c = lt %i, %one
    cond_br %c, ^b, ^x
^b:
    %i1 = add.wrap %i, %one
    %q = eq %i, %v            ; 0 == 0xffffffff
    %r = zext.i32 %q
    store %po, %r
    br ^h(%i1)
```

The interpreter and lavapipe store 0. The NVIDIA driver stores 1.

**The specification.** `OpNot`: "Complement the bits of Operand." `OpIEqual`: "Integer comparison for equality." The counter is 0 in the only iteration, and the complement of the local id 0 is all ones, so the comparison is false.

**What triggers it** (each line was run on the device):

- **Differs:** `eq`, `ne`, `ge`, `lt` and `le` between the counter and the value, with the value as `not %l`, `xor %l, 0xffffffff` or `0xffffffff - %l`. Every result is the one for a counter equal to the value. Seed 1188's own reduction (`nv_loop_once_seed_1188`) has the loop nested in a loop that runs three times and carries the result out through block parameters.
- **Agrees:** the same comparison outside a loop; a loop that runs 2, 3 or 4 times; a workgroup of 4 invocations; the value as the constant `0xffffffff`, as `not` of a constant 0, as `%l + 0xffffffff`, as `not` of the workgroup id or of a buffer word, or loaded from a buffer; a comparison with the counter's next value `%i1`.
- **It is the dimension's size that matters, not the value.** With a workgroup of 4 by 1, `not` of the local id in y differs (`nv_loop_once_local_id_y`), while `not` of `%l >> 2` or of `%l / 4` in x, which are 0 too, agrees. The product of the local id and the workgroup id differs (`nv_loop_once_mul_workgroup_id`). In hand-written SPIR-V, the local id computed as `GlobalInvocationId - WorkgroupId * 1` differs, and `GlobalInvocationId` itself (0 here, but not known to be) agrees.
- **The loop's form does not matter.** The condition in the header block or after it, the stores in the body or in the continue block, `OpPhi` in place of variables, a `break` from a selection: all differ. An initializer on the block parameters' variables changes nothing.
- **Agrees with a loop control:** `Unroll` or `DontUnroll` in place of `None`. The others, where they promise nothing false (`MinIterations 0`, `IterationMultiple 1`, `MaxIterations 0xffffffff`, `PeelCount` and `PartialCount` of 0, 1 and 2), still differ.

So the driver goes wrong where it knows that a component of the local id is 0 because the workgroup has size 1 there, in a loop it knows runs once, when it chooses for itself what to do with the loop. A constant 0 in the same place is handled correctly.

**The workaround.** `gpu.local_id d` is lowered as the constant 0 where the workgroup has size 1 in dimension `d` (`cg-spirv/src/lower.rs`, `local_id_is_zero`). The built-in is read only in a dimension of size more than 1. The IR has no other built-in that depends on the local id (no global id), so no kernel reaches the driver with the value the defect needs.

- **Why it is correct on every driver.** Vulkan, `LocalInvocationId`: each component is less than the workgroup's size in that dimension. With size 1 it is 0. The size is the module's own `LocalSize`, which `cg-spirv` writes.
- **Result:** seed 1188 agrees, and the nine pinned kernels of this shape, which all differ when the built-in is read, agree.

**Why not a loop control.** It was this change's first form, and both controls that remove the defect fail on Mesa's llvmpipe 25.1.5 (LLVM 15.0.7), on valid modules that run with `None`:

- **`DontUnroll`: SIGSEGV.** The first such kernel is seed 967 of the profile. A reduced kernel is `cg-spirv/tests/common/lavapipe_dont_unroll_seed_967.oir`. It is a corpus program, so a later change of the loop control meets it; no test runs its crashing form, because the crash would end the test process.
- **`Unroll`: the compiler does not finish.** Seeds 1 to 10000 of the profile ran. After decision 7 widened the profile, seed 284 did not compile in 14 minutes (with `None` or `DontUnroll`: under a second).

So every `OpLoopMerge` keeps the loop control `None`, as before this ADR. `tests/encoding.rs` pins it.

**No refusal is needed**, as in decision 1.

To revert: read the built-in in every dimension when the probe line `cg-spirv probe the built-in local id in a dimension of size 1` says "all cases correct" on every device the lane uses.

### 3. What the evidence shows, and what it cannot

- **Shown:** the 11 kernels and the 19 pinned kernels agree on both devices; two campaigns of 10,000 kernels (the original seeds 1 to 10000, and the fresh seeds 10001 to 20000) have 0 mismatches on lavapipe and on the GTX 1050 Ti, and so has a third with the profile of decision 7. The numbers are in the record.
- **One kernel of the fresh range crashes lavapipe** (seed 16991): 9999 of its 10,000 agree there, and the GTX 1050 Ti agrees on all. The crash is Mesa's and older than this ADR: the module is valid and crashes llvmpipe 25.1.5 as `cg-spirv` lowered it before (loop control `None`, no initializer, the built-in local id). It is not a wrong result, so nothing is refused for it; a campaign that meets it ends without a result, and the seed is then found by running the range in parts. Its cause is not isolated. A reduction is in the record (`lavapipe-crash-seed-16991.min.oir`). It may be the crash `DontUnroll` makes frequent (decision 2).
- **Not shown:** that the two changes remove the defects' cause. They remove every mismatch found. For decision 2 in particular, the driver may go wrong for another value it knows; none was found (constants, the workgroup id, buffer words and expressions that are 0 for another reason all agree). A defect that shows in about 1 of 1,000 generated kernels (decision 1) or 1 of 10,000 (decision 2) may have forms a campaign of this size does not make.
- **So the driver stays under test.** The smoke run and the oracle corpus run on the GTX 1050 Ti in every local device run, and a campaign on that device is recorded beside each lavapipe campaign (ADR-0033 decision 5). A new mismatch is a new case of ADR-0025 decision 7's row.
- **Reporting to NVIDIA** is an external action, so it is Lumina's (ADR-0017 exceptions). The two minimal modules are in the first campaign's record (`bench/results/2026-12-06/gpu-smith/`).

To revert: none needed; this is a statement of limits.

### 4. `cg-spirv` refuses an ill-typed kernel itself

The reducer of `tests/smith.rs` once put a `u32` constant where a `bool` block argument was expected. The verifier accepted the kernel. `cg-spirv` kept the parameter in a `bool` variable and emitted an `OpStore` of the `u32` into it: a module `spirv-val` rejects, for which the interpreter, lavapipe and the NVIDIA driver gave three different answers (review of #184).

`cg-spirv`'s scan now refuses, with `unsupported_spirv` and a message that starts "ill-typed":

- a block argument whose type is not the parameter's, or an edge with another number of arguments;
- a `cond_br` condition that is not `bool`;
- a binary operation or a comparison whose operands have two types;
- a `store` or `atomic.rmw` of a value that is not the pointee's type.

These are the types the interpreter requires at run time (`interp.rs`, `Op::Bin`). The check does not depend on what the verifier checks: the verifier's type rules are being completed in another change, and when they land the same kernels are refused earlier, as verifier errors. The test `ill_typed_kernels_are_refused_whatever_the_verifier_accepts` holds either way.

To revert: remove the checks when the verifier refuses every one of these kernels and a test in `interp` pins that.

### 5. The reducer keeps only valid kernels, and every interpreter run has a wall-clock limit

- **A candidate must be a valid test.** The reducer's `differs` refuses a candidate that does not parse, fails the verifier, is refused by `cg-spirv` (which includes decision 4's types), fails `spirv-val` (when `ONURI_SPIRV_VAL` is set), or does not run to its end on the interpreter. It replaces an instruction only by a constant of the destination's type.
- **One invocation first.** The reducer first tries the launch with one invocation, where no race is possible. The file it writes says whether what is left has one invocation or was not checked for races.
- **A wall-clock limit.** The interpreter's step meter counts instructions, not terminators, so a kernel that spins in `^l: br ^l` never spends its step budget and never reaches the meter's deadline check. `common::interp_guarded` therefore runs the interpreter on its own thread and gives the run up after a limit (60 s in the smoke run and a campaign, 30 s in the reducer). The interpreter cannot be stopped from outside, so such a thread runs on until the test process ends; after 4 abandoned runs no other is started. The meter itself is not changed here; it is tracked separately. (Superseded by ADR-0042: the meter now ends such a kernel, and `interp_guarded` is the interpreter's own step budget and deadline, with no thread.)
- **A value of the wrong kind in a buffer** is an error of the run, not a panic (`common::word`).

To revert: when the interpreter's meter counts terminators, the thread and the limit can go, and the step budget alone bounds a run.

### 6. Issue #115's positive kernel runs on a device

The table kept in device memory (ADR-0033 decision 4) is now the corpus program `table_in_device_memory`, so the oracle runs it on a device when one is configured. `tests/errors.rs` still checks that the `rodata` form is refused and that the two forms mean the same on the interpreter.

To revert: none needed.

### 7. The two structured shapes of issue #173 lower, and the profile makes them

ADR-0033 decision 3 left two shapes out of the profile because `cfg::structure` refused them. Both now lower (`cg-spirv/src/cfg.rs`):

- **A `return` inside one arm of a selection whose other paths join.** When the arms of a conditional branch have no common block because a path returns, the merge is the one block that the branch immediately dominates and that is entered from two places (`join_after`). The returning path ends inside its arm. With no such block, or more than one, the graph is refused as before.
- **A loop with both a `break` and a `return`.** A loop with two ways out keeps one as its exit and takes the other into the loop as a tail. The exit is now the one most branches of the loop go to, because every `break` may go to the merge block, while a tail is laid out inside one arm.

Neither change gives another layout to a graph that structured before, except a loop whose two ways out are entered equally often, where either choice is a valid layout.

- **Tests:** four corpus programs (`issue_173_cases`), run on every device; the minimal kernels of the issue in `tests/errors.rs`, which now must lower.
- **The profile** makes an early return anywhere a statement may be (`irsmith/src/gpu.rs`). So a seed no longer gives the kernel it gave before: the campaigns of decisions 1 to 3 were run on the commit before this change, and one more on the commit with it. The record names both.
- **Uniformity is unchanged:** a `return` taken in non-uniform control flow still makes every barrier of the kernel refused (`uniform.rs`), whatever the layout.

To revert: restore the two restrictions in the profile and the refusals' test; the layout code can stay.

## Consequences

- **Issue #173** can close: both shapes lower and the profile covers them.
- **Issue #183** can close: both causes are isolated, each has a minimal valid module, a workaround and a probe.
- **The record of the first campaign is corrected.** `bench/results/2026-12-06/gpu-smith/nvidia-seed-501.min.oir` was not a valid module (the reducer had put `const u32 0` into `bool` block parameters, so its difference proved nothing). It is replaced by the valid 16-instruction kernel, `nvidia-seed-1188.min.oir` is added, and the record's README says so.
- **The oracle corpus** grows from 19 to 44 modules (criterion 5b asks for 100): the 19 pinned kernels, issue #115's table, the kernel that crashes llvmpipe with `DontUnroll`, and the four of issue #173.
- **Criterion 5b** still counts lavapipe only. On the GTX 1050 Ti the smoke run and the oracle now pass.
- **Three driver workarounds are now in the lowering:** no `OpSRem` (ADR-0027 decision 6), the array initializer and the constant local id. Each has a probe that says when it can go.
- **`cg_spirv::Options` has a field for the probe**, `builtin_local_id_of_size_1`, which no other caller sets.
- **Defects in Mesa are recorded too** (decisions 2 and 3): llvmpipe 25.1.5 crashes on valid modules with `DontUnroll`, does not finish compiling one with `Unroll`, and crashes on one of 30,000 with `None`. `cg-spirv` emits `None`. The last one is open: a campaign on lavapipe can end in a crash of the driver. Reporting them upstream is Lumina's, like the NVIDIA ones.
- Dissent: none recorded.
