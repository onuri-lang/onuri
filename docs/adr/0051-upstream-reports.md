# ADR-0051: Upstream reports: the NVIDIA driver defects and the lavapipe crash are reported

- **Status:** Accepted on merge (takes effect when ADR-0044 is on `main`)
- **Date:** 2026-12-07
- **Decided by:** the decision agent (for Lumina), under CONSTITUTION 6.7 and ADR-0044 decision 5 (outside and irreversible actions)
- **Applies to:** ADR-0027 decision 6 (`OpSRem`); ADR-0039 decisions 1–3; issues #183 and #196 item 1; `bench/results/2026-12-06/gpu-smith/` and `gpu-smith-adr-0039/`; `docs/upstream/`

## Context

`cg-spirv` works around three defects of the NVIDIA Linux driver 580.178.04 on a GeForce GTX 1050 Ti, each found by comparing the device with the reference interpreter and with lavapipe:
1. `OpSRem` gives a wrong result for negative operands (ADR-0027 decision 6; probe `srem_probe`);
2. a value stored to a one-element `Function` array and loaded back through a non-constant index reads as 0 (ADR-0039 decision 1; `cg-spirv/tests/common/corpus.rs@e9e67d4` `driver_cases`, the case `nv_local_array_seed_501`). Note: the record's `nvidia-seed-501.min.oir` as first written, made by the test's reducer, was not a valid module (ADR-0039 Context); the record's README says the file was later replaced by the hand-reduced kernel, but this ADR rests on the corpus case;
3. inside a loop that runs once, a comparison with `not` of a `LocalInvocationId` component whose workgroup size is 1 gives the wrong result (ADR-0039 decision 2; `cg-spirv/tests/common/corpus.rs@e9e67d4` `driver_cases`, the case `nv_loop_once_eq_not`, which the record's README names as seed 1188's kernel).

One valid module crashes Mesa's lavapipe (llvmpipe, Mesa 25.1.5, LLVM 15.0.7) with SIGSEGV (ADR-0039 decision 3; #196 item 1; `lavapipe-crash-seed-16991.min.oir`). Its cause is not isolated.

ADR-0017 kept upstream reports with Lumina as outside actions. ADR-0044 decision 5 brings the decision to the decision agent. A report cannot be taken back once posted.

## Decision

### 1. The project reports all four

Why:
- Each workaround's "To revert" waits on the driver being fixed (ADR-0027 decision 6, ADR-0039 decisions 1 and 2). Without a report nothing moves them.
- ADR-0039 decision 3: the workarounds remove every mismatch found, and it is not shown that they remove the cause. The vendor can say what the cause is; that is evidence the project cannot get another way.
- The defects are silent wrong results in valid SPIR-V. Other users of the drivers meet them too.
- Why not acting is worse than an irreversible post: the cost of a report is its text being public under Lumina's name. It contains no private data beyond the machine's GPU, driver and distribution versions. Decision 3 keeps system logs out unless she adds them.

### 2. The texts are in `docs/upstream/`, and are not ready to send until each has its package

- `docs/upstream/nvidia-580.178.04-spirv-miscompiles.md` (defects 1–3, one report with three sections);
- `docs/upstream/mesa-lavapipe-crash-seed-16991.md`.

The minimal kernels in the repository are Onuri IR. A driver maintainer cannot run them. **Before a report is sent, a builder adds a package for it under `docs/upstream/<report>/`:**
1. the SPIR-V module as `cg-spirv` emits it with the workaround switched off (binary and `spirv-dis` text), with the `spirv-val` version that passed it;
2. a standalone host of one C file that uses only the Vulkan API: it loads the module, binds the buffers, dispatches, and prints got and expected. No Onuri code and no Rust;
3. the output of that host on the affected driver and on the other one;
4. for the lavapipe crash, a backtrace from `gdb` or the fault line of the kernel log.

The package is test-side work. The texts mark every value the package must fill with `TO FILL FROM THE PACKAGE`; a report with such a mark left in it is not sent. The decision agent did not run the kernels and states no figure the records do not hold.

A report is sent only if the standalone host reproduces the defect. If it does not, the defect may be in how the test host drives the device; that goes back to the AI/GPU lane as a finding, and no report is sent.

### 3. Sending needs Lumina's hand

- **Mesa:** an issue at `gitlab.freedesktop.org/mesa/mesa` needs a login to a GitLab account. The machine has no authenticated tool for it.
- **NVIDIA:** the driver's own `nvidia-bug-report.sh` names `linux-bugs@nvidia.com` and the developer forum, and asks for that script's output, and the script refuses to run unless it is root. Both the account and the `sudo` password are hers. The log lists the machine's hardware and loaded modules; whether to attach it is her choice, and the report is useful without it.

So "send" is on the list for Lumina (ADR-0044 decision 5, items 1 and 2), once per report, when its package exists. She may also decide not to send; the texts then stay as records.

### 4. After sending

The link to each report is added to its file and to ADR-0039's and ADR-0027's "To revert" notes. The probes of `cg-spirv/tests/vulkan.rs` keep printing what each driver does, so a fix shows up in the next local device run.

## Consequences

- #183's and #196 item 1's question "whether to report" is answered: yes.
- Two builder tasks: the two packages. Neither blocks any criterion.
- Measurements: none new.

Dissent: none recorded.

## To revert

Before sending: delete `docs/upstream/` and mark this ADR superseded. After sending: a report cannot be withdrawn; it can be closed with a note.
