# ADR-0033: The `irsmith` `gpu` profile: defined by construction, compared in `cg-spirv`'s tests

- **Status:** Accepted
- **Date:** 2026-12-06
- **Decided by:** the AI/GPU-lane author under ADR-0007 principles 2 and 6. Each decision is a test-side choice or a refusal that a later rule can loosen, so each is easy to reverse.
- **Decides:** how the differential fuzzing of ADR-0025 criterion 5b is built before RFC-A (draft RFC-0015, #157) is accepted, what the backend does with issue #115 meanwhile, and what is done with what the fuzzer found
- **Required by:** ADR-0025 decision 3, criterion 5b ("Differential fuzzing"), and decision 8 (the `gpu-lavapipe` job's "`irsmith` `gpu` smoke run"); ADR-0027 Consequences ("The `irsmith` `gpu` profile is not started")

## Context

ADR-0025 criterion 5b asks for three things: an oracle corpus of 100 programs, a `gpu` profile of `irsmith` with a recorded campaign of at least 10,000 programs and 0 mismatches on lavapipe, and a 200-program smoke run in CI. After #158 the corpus had 19 programs and the profile was not started.

Of the next steps open without RFC-0015, the profile was chosen first, by ADR-0007 principle 2. A silently wrong result is the defect that must be blocked before merge, and 19 hand-written kernels cannot show that the lowering has none. A generator can, and it also tells which shapes the backend refuses. Widening the hand-written corpus toward 100 is cheaper once the generator shows where the subset is thin.

ADR-0025 does not say three things the profile needs:

- **Where the comparison runs.** `irsmith` compares backends through `irsmith::run::Backend`. The Vulkan host is test-only code in `cg-spirv/tests/common/vk.rs` (ADR-0027 decision 7).
- **What "verifier-valid IR under `cap(gpu)`" may contain.** The host profiles need no filter, because IR v0 defines every result. On a device, five things have no defined result today: a trap, an access outside a buffer, a read of unwritten memory, a data race, and a barrier in non-uniform control flow (ADR-0027 decisions 1, 5 and 8). The verifier accepts all five, and the interpreter does not detect a race (`interp.rs`, `launch_groups`). RFC-0015 proposes rules for all of them and is not accepted.
- **What a refusal by `cg-spirv` means for a generated kernel.**

Issue #115 is in the same position. A kernel may take the address of `rodata` (a const table, a text literal), which is host memory. The issue offers two ways: reject it, or lower it to device constant data. RFC-0015 item 4 proposes the lowering with a new `constant` address space, which is a language-surface question this lane must not pre-empt.

## Decision

### 1. The generator is in `irsmith`, the comparison is a `cg-spirv` test

- `irsmith::gpu::generate(seed)` gives a kernel as IR text with its buffers, scalars, grid and workgroup size. It uses no Vulkan and does not depend on `cg-spirv`.
- `cg-spirv/tests/smith.rs` runs each kernel on the interpreter and, when a device is selected, through the test-only Vulkan host, and compares every buffer word for word. `irsmith` is a dev-dependency of `cg-spirv`.
- The smoke run is 200 kernels with seeds 1 to 200, part of `cargo test -p cg-spirv`. So the `gpu-lavapipe` job of ADR-0025 decision 8 needs no extra command for it. `ONURI_GPU_SMITH_N` and `ONURI_GPU_SMITH_SEED` set the size and the first seed of a campaign.
- Without a device the test still checks that every kernel verifies, lowers and runs to the end on the interpreter, and with `ONURI_SPIRV_VAL` that every module is valid. It prints a fixed pass line or a fixed "skipped" line for each part, as the other `cg-spirv` tests do.
- `irsmith show-gpu SEED` prints a kernel with its launch. A failing seed is also written to `target/tmp/gpu-smith/`.
- **Bounded.** The run in `cargo test` is always 200 kernels and takes seconds. Each kernel's launch on the interpreter has a budget of 50,000,000 steps, so a kernel that does not end is an error and is never sent to a device. A campaign is an explicit run with `ONURI_GPU_SMITH_N`.
- **Reducer.** With `ONURI_GPU_SMITH_REDUCE=1` the first four mismatching kernels are shrunk line by line, for at most 120 s each. A loop's counter is never touched, so a candidate still ends. The interpreter still checks bounds and unwritten memory in a candidate, but not races, so a reduced kernel is read before it is trusted. (ADR-0039 decision 5 adds: a candidate must verify, be well typed and pass `spirv-val`; one invocation is tried first; every interpreter run has a wall-clock limit.)

To revert: move the comparison into `irsmith::run` as a `Backend` once a Vulkan host exists outside tests (RFC-B). The generator does not change.

### 2. A generated kernel is defined by construction

The profile makes only kernels that have one meaning on a device, by these rules (`irsmith/src/gpu.rs`, module comment):

- **No trap:** `.wrap` arithmetic, `div`/`rem` by a constant that cannot trap, shifts by a constant below 32.
- **No access outside an object:** an index is the invocation's own slot, a constant in range, or a value reduced into range.
- **No read of unwritten memory:** stack slots are filled in the entry block, and shared memory before the first barrier.
- **No data race:**
  - the output buffer is touched only at the invocation's own slots;
  - the input buffers are only read;
  - the accumulator buffer is only updated with `atomic.rmw add`, and the old value it returns there is never used, because it depends on the schedule;
  - shared memory alternates between a read phase (any element, no writes) and a write phase (own element, and atomic adds to the shared counter), separated by barriers.
- **Barriers only in uniform control flow,** by a rule that is inside what `cg-spirv/src/uniform.rs` proves.
- **Integer types only,** as criterion 5b says. `bool` is used for conditions and logic.

These rules are the generator's own and say nothing about the language. They are stricter than any rule RFC-0015 proposes, so its acceptance cannot make a generated kernel invalid.

The interpreter cannot check the race rule, because it runs the invocations of a phase in id order. The rule holds by construction only.

To revert: when RFC-0015's rules and the interpreter's race detector exist, the generator may also make kernels the rules accept and the detector passes, and drop its own restrictions one by one.

### 3. A refusal of a generated kernel fails the test; two refused shapes are left out and tracked

The profile stays inside the subset ADR-0027 decision 1 lists. A kernel that `cg-spirv` refuses with `unsupported_spirv` fails the smoke run, as a rejection does in the host profiles (`irsmith/tests/smoke.rs`).

The first runs found two shapes of structured control flow that `cg-spirv/src/cfg.rs` refuses:

1. a `return` inside one arm of a selection whose arms otherwise join;
2. a loop whose body has both a `break` and a `return`.

Both are compile errors, never a wrong module. They are shipped and tracked under ADR-0007 principle 2:

- **Issue:** #173.
- **Pinned:** `structured_shapes_that_are_still_refused` in `cg-spirv/tests/errors.rs` holds a minimal kernel for each. It fails when one starts to lower.
- **Blocked meanwhile:** by the refusal itself. The profile makes neither shape, so the fuzzer does not cover them on a device.

To revert: when `cfg::structure` lays the two shapes out, move the two kernels to the oracle corpus and remove the two restrictions in `irsmith/src/gpu.rs` (`arms`, `broke`, `returned`). (Done in ADR-0039 decision 7.)

### 4. Issue #115: the backend refuses the address; the language rule stays with RFC-0015

- `global.addr` in a kernel is `unsupported_spirv`, with a message that names G2 and issue #115. It was already refused as "not in cg-spirv's subset"; the refusal is now explicit and tested (`host_rodata_and_globals_are_refused_in_kernels_issue_115` in `cg-spirv/tests/errors.rs`).
- The test has a typed table, a text literal and an address that is never read. Its positive counterpart is the same table in a stack slot, which lowers and gives the interpreter the same results.
- The verifier and the interpreter are not changed. A kernel that reads `rodata` still passes `check` and runs on the interpreter.
- Issue #115 stays open. Its decision is between a verifier error and device constant data, and that is RFC-0015 item 4.

This closes the safety hole for the only device backend: no module that `cg-spirv` emits reads a host address.

To revert: when RFC-0015 item 4 is accepted, replace the refusal with its lowering (or with the verifier's error), and move the test with it.

### 5. Campaign records

A campaign is recorded in `bench/results/<date>/gpu-smith/` with the commit, the device records, the commands and the unedited pass lines, as ADR-0025 decision 8 asks for a GPU run. A campaign on the GTX 1050 Ti is recorded beside the lavapipe one. Criterion 5b counts only the lavapipe campaign.

To revert: none needed; these are records.

## Consequences

- **Criterion 5b, the fuzzing part.** The profile exists, the smoke run is in `cargo test -p cg-spirv`, and the first campaign is recorded in `bench/results/2026-12-06/gpu-smith/`: 10,000 kernels, 0 mismatches on lavapipe, every module valid. The part is met when the smoke run is in the `gpu-lavapipe` CI job, which does not exist yet (human-owned CI).
- **A disagreement on the GTX 1050 Ti.** The same campaign on the NVIDIA driver 580.178.04 has 11 mismatches in 10,000. The interpreter agrees with lavapipe and every module is valid, so this is the driver-disagreement case of ADR-0025 decision 7. The cause is not isolated, and no workaround is made without it. It is tracked in issue #183 with a reduced kernel. It is not masked: the smoke run fails on that device at seed 6. Criterion 5b counts lavapipe. (Later: ADR-0039 isolates two driver defects behind the 11 and works around both; the reduced kernel first recorded was not a valid module and is replaced.)
- **Still open in 5b:** the corpus has 19 programs, not 100.
- **What the profile cannot see.** A barrier's memory semantics and an atomic's ordering are not observable on a device that runs the invocations of a workgroup in a fixed order. Changing the barrier's semantics operand changed no result on lavapipe in an early run. Float kernels, calls and traps are outside the profile until an ADR adds them (criterion 5b; RFC-0015).
- **Sensitivity check.** Four wrong lowerings were put into `lower.rs` one at a time, and the 200-kernel smoke run on lavapipe was repeated: a logical shift for a signed `shr` (7 kernels differ), an unsigned comparison for a signed `le` (10), swapped operands of the `OpSelect` on a two-edge branch (36), and a dropped offset in a two-step `elem.addr` (173).
- **A hang while this was built.** The first reducer had no bound. It made a candidate whose loop counter was a constant, and the interpreter, which has no step budget unless one is set, ran it for three hours. The step budget and the reducer's two limits in decision 1 come from that.
- Dissent: none recorded.
