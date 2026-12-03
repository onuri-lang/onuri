# ADR-0027: cg-spirv's first subset and its interim choices (before RFC-A and RFC-B)

- **Status:** Accepted
- **Date:** 2026-12-04
- **Decided by:** the AI/GPU-lane author under ADR-0007 principles 2 and 6. Each decision is an interim backend form that RFC-A (draft RFC-0015, #157) or RFC-B replaces, or a stricter-than-needed refusal that a later rule can loosen, so each is easy to reverse.
- **Decides:** what the first `cg-spirv` lowers, the kernel ABI its tests use, and how it refuses what it cannot lower safely, before RFC-A and RFC-B are accepted
- **Required by:** ADR-0025 decisions 3, 4 (the RFC gate: "Before RFC-A is accepted, `cg-spirv` builds the module writer … lowering of the IR subset that needs no core change … hand-written IR kernels run through `spirv-val` and lavapipe from the first PR"), 5 (exactness rule), 7 (driver-disagreement row) and 8 (evidence)

## Context

ADR-0025 lets `cg-spirv` start before RFC-A on the IR subset that needs no core change. Three things a SPIR-V module must fix are still open design items of the two RFCs:

- **The kernel ABI** (RFC-B item 1): how slices and scalars reach the kernel.
- **The workgroup size** (RFC-A item 6): SPIR-V fixes `LocalSize` in the module, while `Machine::launch` takes it at run time.
- **Control flow and barriers** (RFC-A items 2 and 7): SPIR-V requires structured control flow, and a workgroup barrier in uniform control flow. IR v0 promises neither.

The frontend's L1 kernel cannot be the first input. Its buffers are `ptr<f32, private>` (G2), and it uses `add.trap`, `mul.trap` and `bounds.check` (device traps, RFC-A item 3). The first oracle corpus is therefore hand-written IR.

The first oracle run found a driver defect in the NVIDIA driver 580.178.04 on the GTX 1050 Ti. Its `OpSRem` returns the unsigned remainder (the result of `OpUMod`) whenever an operand is negative. This holds for positive and negative divisors, for constant and dynamic divisors, and for both integer signednesses. For example, −46 `OpSRem` 3 gives 0, −7 `OpSRem` 2 gives 1, and a dynamic −1 `OpSRem` 7 gives 3.

- **The specification:** `OpSRem` is "the remainder whose sign matches the sign of Operand 1".
- **The module is valid:** `spirv-val` accepts it, and lavapipe computes it as specified.
- **The other opcodes:** `OpSDiv`, `OpUDiv` and `OpUMod` are correct on both devices.
- **The record:** `bench/results/2026-12-04/gpu/`. The minimal module is `srem_probe` in `cg-spirv/tests/vulkan.rs`, in both integer signednesses, with a dynamic divisor and the constants 3 and −3.
- **`OpSMod`:** the review of #158 also found that `OpSMod` disagreed with floored semantics on both drivers. `cg-spirv` never emits it.

## Decision

### 1. The subset, and `unsupported_spirv` for everything else

`cg-spirv` lowers `handler(kernel)` functions under `cap(gpu)`. The subset is listed in `cg-spirv/src/lower.rs`:

- `i32`, `u32`, `bool` and `f32` values;
- `.wrap` integer arithmetic;
- division and remainder by a constant that cannot trap;
- shifts by a constant below 32;
- comparisons;
- the float operations of ADR-0025 decision 5, with `NoContraction`;
- `elem.addr`, `load`, `store` and `atomic.rmw add`;
- the `gpu.*` instructions;
- `br`, `cond_br` and `ret`.

Every other construct is the compile error `unsupported_spirv`, naming the instruction and the function. No construct falls back to the host (G1, VALUES red flag). A trap of any kind is outside the subset until RFC-A item 3 decides device traps. So are `fdiv`, float-to-integer `fcvt` and `atomic.load`/`atomic.store`: IR v0's parser drops the order and scope of the last two, so G7's exact scope mapping is impossible for them. Calls are outside it too; only kernel bodies lower for now.

To revert: lift a row by lowering it, with a corpus program that covers it on both devices.

### 2. Interim kernel ABI (until RFC-B item 1)

- The `k`-th `ptr<T, global>` parameter is the storage buffer at descriptor set 0, binding `k`: a `Block` struct whose member 0 (`Offset 0`) is a runtime array of `T` with `ArrayStride 4`.
- The scalar parameters, in order, are the 4-byte members of one push-constant `Block`, at offsets 0, 4, 8, ….
- A kernel buffer must be `ptr<T, global>`. A `private` or `host` pointer parameter is `unsupported_spirv`, never reinterpreted (G2).
- **At most 32 scalar parameters.** That is 128 bytes, Vulkan's guaranteed minimum `maxPushConstantsSize`. A kernel with more is `unsupported_spirv`.
- **No overlap.** The host binds a distinct, non-overlapping buffer to each binding. The buffers carry no `Aliased` decoration, so the device may assume they do not alias. A host that bound one buffer range twice would break that assumption. The test host never does.

Only the test host uses this ABI. No Onuri program depends on it yet.

To revert: RFC-B item 1 replaces it. The test host's `Vk::run` and the decoration test in `cg-spirv/tests/encoding.rs` follow.

### 3. The workgroup size is a lowering option (until RFC-A item 6)

`cg_spirv::Options::local_size` gives `LocalSize x y 1` for every kernel of the module. The test launches the interpreter with the same size.

To revert: when RFC-A item 6 puts the size in the kernel, the option goes, and `lower` reads the attribute.

### 4. Structured control flow is recovered, or refused

`cg-spirv/src/cfg.rs` recovers SPIR-V constructs from the dominator and post-dominator trees:

- Every merge block is a fresh synthetic block.
- Block parameters live in `Function` variables, not `OpPhi`s.
- A loop's break paths and return tails are taken into the loop construct.

A graph that needs code duplication is `unsupported_spirv` naming the block: an irreducible cycle, a loop with two continuing exits, or a join shared by two selections. The frontend's `while`/`if` output and the corpus shapes all structure.

To revert: RFC-A item 7 decides between a structured-IR guarantee and a backend structurizer. If it picks the guarantee, the refusals become verifier errors.

### 5. Barriers only where uniformity is proven (until RFC-A item 2)

A workgroup `OpControlBarrier` in non-uniform control flow is undefined in Vulkan, and the interpreter catches barrier divergence only at run time. `cg-spirv/src/uniform.rs` therefore accepts a barrier only where a conservative analysis proves workgroup-uniform control flow. The analysis treats as uniform:

- values: constants, scalar parameters, `gpu.workgroup_id`, pure operations on uniform values, and stack slots written only uniformly;
- control flow: no enclosing selection on a non-uniform value, and no loop exit or `return` taken non-uniformly.

Every other barrier is `unsupported_spirv`, citing G3. The rule is stricter than any rule RFC-A is likely to choose. L1's integer variant and the tree reduction pass it.

To revert: replace the analysis with RFC-A item 2's verifier rule once accepted. The rejection tests in `cg-spirv/tests/errors.rs` move to the verifier's tests.

### 6. Signed remainder without `OpSRem` (a driver-disagreement record)

This is the driver-disagreement case of ADR-0025 decision 7:
- lavapipe and NVIDIA give different results for one module;
- the interpreter agrees with lavapipe;
- the module is valid, and its meaning is the specification's (`OpSRem`: "the remainder whose sign matches the sign of Operand 1");
- the minimal reproducing module is `srem_probe`.

The backend avoids the defect instead of declaring the NVIDIA device unsupported:

- **Signed remainder:** a signed `rem` by a constant `y` (not 0 or −1) lowers as `x − (x / y) · y`, with `OpSDiv`, `OpIMul` and `OpISub`. That equals the IR's truncating remainder for every `x`, including `i32::MIN`. The review of #158 checked every sign combination. `rem` by −1 is the constant 0, and `div.wrap` by −1 is `OpSNegate`.
- **Signedness:** IR `i32` values use `OpTypeInt 32 1`, the form shader compilers emit. A signed type does not avoid the defect, which shows on both signednesses.

The corpus programs `int_ops_i32` and `branches` catch a regression on either device. The probe keeps reporting what each driver does.

**Not a per-case ADR of decision 7.** That row covers a program counted as unsupported on one device. Here every corpus program passes on both devices, so this ADR records the workaround in its place. Any upstream report to NVIDIA is an external action, so it is Lumina's (ADR-0017).

To revert: lower signed `rem` to `OpSRem` once the probe prints "all cases correct" on every device the lane uses.

### 7. `spirv-val` and the Vulkan host as oracles

- **`spirv-val`.** It comes from the distribution's `spirv-tools` package, as ADR-0025 decision 8 says: `apt-get download`, then `dpkg -x`, never installed and never linked. On the agents' machine that package is Pop!_OS's `spirv-tools 2024.4~rc2-1pop1~1753883409~22.04~82ea4be` (SPIRV-Tools v2024.4). Its SHA-256 is in the record.
- **Running tests.** Tests find the tool through `ONURI_SPIRV_VAL` and the ICD through `ONURI_VK_ICD` (passed to the loader as `VK_DRIVER_FILES`), or `ONURI_VULKAN=1` for the loader's default.
- **Fixed lines.** Each test prints a fixed pass line or a fixed "skipped" line.

To revert: none needed; these are test oracles (CONSTITUTION 2.5).

### 8. Uninitialised device memory is a known gap

On the device, a load from shared memory (`gpu.shared_alloc`) or a stack slot (`stack.alloc`) before any store gives an undefined value. In the interpreter it is an error.

No corpus program reads uninitialised memory, because the interpreter would reject it. But a lowered kernel that does so is not checked on the device.

RFC-0015 (RFC-A, #157) proposes a zeroing prologue that closes the gap.

To revert: none needed; RFC-A's rule replaces this note.

## Consequences

- `cg-spirv` joins the workspace (ADR-0025 Consequences).
- The first lane stop line is met at this commit: a `cg-spirv` module that passes `spirv-val` and runs on lavapipe, within 15 sessions (ADR-0025 decision 7). The record is in `bench/results/2026-12-04/gpu/`.
- **Criterion 5b, partly.** Every module of the tests passes `spirv-val`. The corpus has 19 programs, not yet 100, and every one passes on lavapipe and on the GTX 1050 Ti. The coverage test holds. The `irsmith` `gpu` profile is not started.
- **Criterion 5c, partly.** L1's `i32` variant matches the interpreter exactly at (33, 17, 9), (64, 64, 64) and (257, 129, 65) on both devices. At 1024³ it matches a test-side reference that is checked against the interpreter. The `f32` L1 and L2 wait for RFC-A, because they use the frontend.
- **Not started:** VALUES' stage-2 rows (5a), the GPU programs of `tests/adversarial`, and `cg-x64`'s dynamic form (5d).
