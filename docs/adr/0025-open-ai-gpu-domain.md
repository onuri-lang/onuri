# ADR-0025: Open the AI/GPU domain: criteria, budget and stop lines

- **Status:** Accepted
- **Date:** 2026-12-04
- **Decided by:**
  - Lumina, in chat on 2026-12-04: "오 열어보자" ("Oh, let's open it"). She was replying to the coordinator's recommendation of the same day, written in Korean. It recommended opening AI/GPU, the only core domain not yet opened, and moving Web to maintenance: "Web은 자문 도메인이라 유지보수로 돌려도 무리가 없음" ("Web is an advisory domain, so moving it to maintenance poses no problem"). Opening a domain is hers (ADR-0017 decision 2, exclusions).
  - Web's move to maintenance was part of the recommendation she accepted, and CONSTITUTION 3.1 requires it: only two domains may be open, and Android has not met its criteria (decision 1). Her reply did not name Web separately, so the move is still listed for her to confirm or revert ("Waiting on Lumina").
  - (agent) Everything else, drafted by the coordinator under ADR-0007 principles 4 and 6, as ADR-0010 was: the terms of Web's maintenance, Web's backlog, SPIR-V first, the graduation criteria, the budget, the stop lines, the CI needs, the RFCs to write and the readings in decision 10. Lumina can revert any of them (ADR-0017 decision 2, step 4).
- **Judge runs** (ADR-0017 decision 2):
  1. **Refuted, ground 3 (primary) and ground 2, no ground 1, with a security note.** Model `claude-fable-5-1`; judge prompt `onuri-lang/harness` `agents/judge/AGENT.md@1fdd88a`; on the first version at `595d938`. Verdict: `debates/stop-lines/0025/judge.md`.
     - Ground 3: the exactness rule claimed every float operation correctly rounded, but Vulkan's `OpFDiv` is not.
     - Ground 2: the driver-disagreement row could let a possibly wrong result pass as a pinned driver defect.
     - The security note asks for hardening of `cg-x64`'s dynamic form.

     This revision applies all six of the judge's changes: decision 5's exactness rule, `fdiv`, execution modes, `irsmith` profile, L2a bound and evidence records; decision 7's driver-disagreement, lane-progress and RFC rows; decision 4's hardening; the attribution, the ADR-0021 dependency and the design note. A re-check by a fresh judge follows.
  2. **Refuted, ground 3, no ground 1, no security note.** Model `claude-fable-5-1`; judge prompt `onuri-lang/harness` `agents/judge/AGENT.md@1fdd88a`; on the revision at `4a7bad1`; a re-check of run 1. Verdict: `debates/stop-lines/0025/judge2.md`.
     - Run 1's grounds are answered.
     - The new ground: the revision required `DenormPreserve 32`, which neither device reports (measured through the loader). That made every float kernel unsupported on both devices, so 5b's float half, 5c and 5d could not be met.
     - The run also found the rounding mode unfixed, since no `RoundingModeRTE` was required.
- **Decided by Lumina after the second refutation** (2026-12-04, chat, in Korean: "판정 제안대로 수정하고", "revise as the judge proposed"; ADR-0017 decision 2, step 3).
  - Decision 5's execution-mode bullet is replaced by run 2's proposed bullet, verbatim: require `SignedZeroInfNanPreserve 32` and `RoundingModeRTE 32`; declare `DenormPreserve 32` when a device reports it, but do not require it; record the three bits per device.
  - Run 2's notes are taken too: partial sums are "deterministic", not "exact"; per-add rounding of `OpAtomicFAddEXT` is stated as a device assumption; 5b's oracle canonicalises NaN before comparison.
- **Required by:** CONSTITUTION 3.1 (a third domain opens only after an open domain meets its criteria) and 3.3 (budget, criteria and stop lines by ADR before work starts); ADR-0010 Consequences ("A third domain may open once Android or Web meets its criteria (CONSTITUTION 3.1), by a new ADR")
- **Amends:** ADR-0010 decision 1 (Web leaves the open domains), decision 4 (Web's agents move to AI/GPU) and decision 6 (the usage row); RFC-0010 §3.1 (domain table) and §3.2 (maintenance now covers Web)

## Context

**Web met its criteria.** Criteria 2a–2e of ADR-0010 are all met (`docs/status/2026-12-03.md`, README criteria table at `ad10444`). 2d is met at the IR level: the frontend's typed handles are a core item (3a), not a Web criterion (ADR-0021 Consequences).
- **This rests on an agent reading.** "2d is met at the IR level" is ADR-0021's reading, made by agents and listed for Lumina to confirm or revert (status page 2026-12-03).
- If she reverts it, Web has not met 2d, CONSTITUTION 3.1's precondition for a third domain fails, and this ADR's decision 1 must be reopened ("Waiting on Lumina").

Android has not met its criteria (status page: 1b partly met, 1c in progress; #151 landed the JNI round trip under ADR-0024 since). Core and benchmark are not met.

**What exists for AI/GPU today.** All of it runs on the reference interpreter only.
- `domains/ai-gpu/VALUES.md`: hard constraints G1–G7, L1 (tiled matrix multiply) and L2 (two-level reduction of 1,000,000 `f32`). Its "1+" rows ask for SPIR-V and/or PTX on a real GPU, with GFLOPS and bandwidth against a CUDA baseline recorded.
- Litmus sources: `litmus/ai-gpu/l1-matmul.a.onu`, `l1-matmul.b.onu`, `l2-reduce.a.onu`.
- Tests:
  - `interp/tests/gpu_l1.rs`: L1 matches a naive multiply bit for bit at 64×64×64, 257×129×6, 33×17×9 and 17×33×5;
  - `interp/tests/gpu_l2.rs`: L2 matches a host reference in the kernel's order, bit for bit; the 1,000,000-value run is `#[ignore]`, about a minute;
  - G1, G3 and G7 negative tests in both files.
- IR (`spec/ir-v0.md` §4 "GPU" and §7 `host.gpu`):
  - `gpu.local_id`, `gpu.workgroup_id` (dimensions 0 and 1), `gpu.barrier`, `gpu.shared_alloc`;
  - atomics with an order and a scope (`workgroup device system`);
  - `ptr<T, space>` with `private global shared host`.
- `cap(gpu)` today:
  - `check.rs` rejects heap allocation, recursion, function pointers and `call_indirect` under `gpu` (G1);
  - the interpreter reports barrier divergence at run time only (G3: "a static verifier check comes later");
  - the interpreter reports a `workgroup`-scope atomic on memory several workgroups update (G7).
- Gaps, each recorded in the repository:
  - **G2:** address spaces are not enforced (`spec/ir-v0.md` §7, `host.gpu`). The frontend lowers L1's kernel buffers to `ptr<f32, private>`, not `global` (`oir dump litmus/ai-gpu/l1-matmul.a.onu` at `ad10444`).
  - **Constant data:** `rodata` reachable from a kernel (#115, open; RFC-0012 §4.1: "a host `rodata` pointer is never valid on the device").
  - **Traps:** RFC-0005 §4.8: "Where a backend has no trap (SPIR-V), its fallback is visible in source and in the trace". L1's IR has `add.trap`, `mul.trap` and bounds checks.
  - **`&mut` buffers across invocations:** an open design item, written in the comment of `l2-reduce.a.onu`.
  - **GPU host API:** RFC-0011 §9 item 3 (`size_t`), item 13 (GPU host APIs as a later `c` binding) and item 15 (a SPIR-V/PTX row in the layout test, "added when the GPU domain opens").
- **No backend lowers `gpu.*`.** `cg-x64` rejects it (`cg-x64/src/lower.rs`). `cg-x64` writes static ELF files with no dynamic section (`cg-x64/src/lib.rs`), so it cannot call a shared library today. `cg-a64` writes `DT_NEEDED` imports for its `.so` form.

**Background, not evidence.** Lumina's private design note (outside the repository, CONSTITUTION 8.3) puts AI/GPU at "SPIR-V, PTX, AMD GPU machine code". It treats the driver as an OS interface, and its core litmus for the domain is "a GPU matrix-multiply kernel". The note has no `document-id@commit`, so under CONSTITUTION 5.4 it is background only: no decision below rests on it.

**Machines.**
- **The agents' machine (x86-64)** has:
  - the Vulkan loader `libvulkan.so.1` 1.3.280;
  - Mesa lavapipe, a CPU Vulkan implementation (`mesa-vulkan-drivers` 25.1.5, `lvp_icd.json`);
  - an NVIDIA GeForce GTX 1050 Ti with driver 580.178.04 and its Vulkan ICD (`nvidia_icd.json`), plus `libcuda.so.1` and the PTX JIT library.
- Both drivers' binaries name `VK_EXT_shader_atomic_float`, `VK_KHR_shader_float_controls` and `VK_KHR_vulkan_memory_model`. Whether a device enables a feature is a run-time query.
- The machine has no `spirv-val`, no `vulkaninfo` and no CUDA toolkit (`nvcc`).
- GitHub-hosted runners have no GPU. Ubuntu's archive has `mesa-vulkan-drivers` (lavapipe), `libvulkan1` and `spirv-tools` (`spirv-val`).

Each decision below has a "To revert" note (ADR-0007).

## Decision

### 1. AI/GPU opens; Web moves to maintenance; Android stays open

The open domains are **Android** and **AI/GPU**. **Web** joins embedded and server in maintenance, with RFC-0010 §3.2's terms:
- **Allowed:**
  - bug fixes, security fixes to the generated shim included;
  - oracle upkeep: `cg-wasm`, the `wasm-node` job and the shim tests stay green when the IR or the frontend changes;
  - CI upkeep that a human makes.
- **Core work that touches Web stays allowed.** In particular, criterion 3a's typed handles (RFC-0011 core steps 2–3) produce 2d's bindings through the frontend and change `cg-wasm` (ADR-0021 Consequences). That is core work, not a Web feature.
- **Not allowed:**
  - new Web features: new DOM members, allowlist entries, event types or shim kinds;
  - new litmus programs.
- **Agents:** Web has no standing agents (decision 6). Maintenance fixes come from the lane whose change caused them, or from core, as for embedded and server (ADR-0010 decision 4).
- **Tier unchanged:** Web stays advisory (CONSTITUTION 6.3) and still gives opinions on major core decisions. Its "Web promotion" stop line (ADR-0010 §6) stays in force.

Android keeps its lane, criteria and budget (ADR-0010).

To revert: Lumina closes AI/GPU, or moves it to maintenance, by a new ADR, and Web reopens with its ADR-0010 lane. CONSTITUTION 3.1 allows this because Web has met its criteria. Opening or closing a domain is Lumina's (ADR-0017).

### 2. Web is "criteria met", not complete

2a–2e are met. Web is not a finished product. The backlog below is recorded so that it is not lost. None of it is stage-2 Web work.

| Item | Where it goes |
|---|---|
| Frontend typed handles produce the 2d bindings (RFC-0011 core steps 2–3) | Core, criterion 3a (stays a stage-2 criterion) |
| A real-browser run (headless Chromium or Firefox) | A CI job a human may add; recorded as a measurement (ADR-0010 criterion 2, last paragraph) |
| A real application beyond L1 and L2 (several views, routing, a form, persistent state) | When Web reopens |
| Size and speed beyond the litmus: ADR-0010 decision 9's reference figures (an L1 `.wasm` from `clang` or `rustc`, one speed figure) are not recorded yet (`bench/results/` has none) | Measurement lane, any time; a figure, not a gate |
| Wasm threads, `SharedArrayBuffer`, Wasm GC and JS Promise Integration | Excluded by W1, W6 and W10 today; only by RFC |

To revert: none needed; this is a list.

### 3. SPIR-V first; PTX and AMD machine code later

The first device target is **SPIR-V for Vulkan compute**. PTX and AMD machine code are not in this ADR's criteria. Each comes later, by a new ADR, once group 5 is met or a measurement shows SPIR-V cannot reach the ideal on a device.

Why, under ADR-0007 principle 1:
- **Ideal: a portable target.** One SPIR-V module runs on NVIDIA, AMD, Intel, Arm and Qualcomm GPUs, and on lavapipe on a CPU.
- **Fast progress: testable today.** SPIR-V is the only device format that CI can check, with `spirv-val` and lavapipe. Locally, the same module runs on two different drivers: lavapipe and NVIDIA. PTX runs only on NVIDIA hardware. That is one local device and no CI path, so a miscompile could reach `main` unseen (ADR-0007 principle 2).
- **AMD:** there is no AMD GPU on the machine, and none in CI.
- **What waiting costs:** throughput features that only PTX exposes (some warp-level and tensor-core operations). VALUES L1 and L2 do not need them.
- **PTX is not cheap enough to add now, even as text.** Its float and atomic rules, the CUDA driver API host path and the validation through the driver's JIT form a second backend, with its own oracle. That doubles group 5's work for one device.
- `libcuda.so.1` and the PTX JIT library are present locally, so a later PTX lane has a run path.

The backend is a new crate, **`cg-spirv`**, written in Rust like the other backends (ADR-0002). It depends only on the IR (CONSTITUTION 4.5). It writes SPIR-V binary directly (CONSTITUTION 2.3), with no shader compiler and no SPIRV-Tools library linked in (2.1).

To revert: a new ADR adds PTX to group 5 (its own oracle and a local NVIDIA run), or replaces SPIR-V with PTX if SPIR-V is shown not to reach a criterion.

### 4. Lane and sequencing

| Lane | Deliverable |
|---|---|
| **AI/GPU** | `cg-spirv` (module writer, IR lowering, kernel ABI), a test-only Vulkan host in Rust, the GPU oracle corpus, the L1/L2 runs, and the Onuri host path (criterion 5d). It also writes the two RFCs of decision 9, with the core lane reviewing. |

**The RFC gate.** Each step waits for what it needs:
- **Before RFC-A is accepted,** `cg-spirv` builds:
  - the module writer, with type and constant tables;
  - lowering of the IR subset that needs no core change: integer `.wrap` and float arithmetic, comparisons, loads and stores through kernel parameters, `gpu.local_id`, `gpu.workgroup_id`, `gpu.barrier`, `gpu.shared_alloc`, atomics with their scopes;
  - hand-written IR kernels run through `spirv-val` and lavapipe from the first PR.
- **After RFC-A is accepted:** lowering the frontend's L1 and L2 output. That output needs device traps and address spaces.
- **After RFC-B is accepted:** the Onuri host program (5d). Until then, tests launch kernels through the test-only Rust host.
- **The test-only Rust host** (`cg-spirv/tests`) calls the Vulkan loader through hand-written FFI declarations, with no crates. It is test code, like the Node.js test host (2c) and the native C test host (1b), and never part of the toolchain or of a shipped program (CONSTITUTION 2.5).

**`cg-x64` and the GPU host.**
- The host program runs on x86-64 Linux. `cg-x64` therefore gains a **dynamic executable form**: `PT_INTERP` (the system dynamic linker), `DT_NEEDED`, `.dynsym` and GOT/PLT for `#[import(c = "…")]` functions, and SysV AMD64 calls. RFC-0011 §4.5 and §4.6 already decide these forms ("SysV AMD64 on `cg-x64` if needed"; "Imports are dynamic … never linked from an archive").
- This is AI/GPU lane work in a shared backend, under the rule for core work that touches a maintained backend (decision 10).
- A program with no import keeps today's static form, byte for byte. A test checks this on every `cg-x64` oracle and litmus image.
- **Hardening of the dynamic form** (required; checked by `cg-x64`'s ELF validator in tests):
  - full RELRO: `PT_GNU_RELRO` covers the GOT, and `DF_BIND_NOW` is set (`DT_FLAGS`), so every import binds at load and the GOT is read-only afterwards;
  - no `DT_RPATH` and no `DT_RUNPATH`, so libraries are found only on the system's search path;
  - the only `DT_NEEDED` entry is `libvulkan.so.1`. Any other entry fails the test;
  - no text relocations, and a non-executable stack (`PT_GNU_STACK` R+W), as for `cg-a64`'s `.so` (1d).

To revert: drop the gate (lower the frontend's output before RFC-A, with traps rejected), or build the host path in another form by a new ADR.

### 5. Graduation criteria (group 5, AI/GPU; all required)

AI/GPU graduates on these criteria (CONSTITUTION 3.1). Stage 2 still graduates on ADR-0010's groups 1–4 (decision 10).

**Exactness rule.** It applies to every comparison below.
- **Integers:** exact.
- **`f32`:** bit-exact, 0 ULP, wherever the kernel fixes the order of operations.
- **Which operations it covers.** The rule rests on the Vulkan specification's appendix "Vulkan Environment for SPIR-V", section "Precision and Operation of SPIR-V Instructions". That section gives these instructions as correctly rounded or exact:
  - `OpFAdd`, `OpFSub` and `OpFMul` (IR `fadd`, `fsub`, `fmul`): correctly rounded;
  - `OpFNegate` (IR `fneg`) and the float comparisons: exact;
  - conversions (IR `fcvt`): correctly rounded.

  Only these float instructions may appear in a kernel under group 5.
- **Division.** `OpFDiv` is not correctly rounded there (2.5 ULP), and `OpFRem` and `OpFMod` inherit their precision from division.
  - So under `cap(gpu)`, IR `fdiv` and any float remainder are `unsupported_spirv` until RFC-A decides (option (b)).
  - RFC-A's preferred direction, under ADR-0007 principle 1, is option (a): emit a correctly rounded division sequence, so that division keeps the bit-exact rule.
- **Execution modes.** Nothing else may change the result:
  - every float instruction carries the `NoContraction` decoration, so no driver fuses `a*b + c` into an FMA;
  - no fast-math mode is declared (G4);
  - `cg-spirv` declares `SignedZeroInfNanPreserve 32` and `RoundingModeRTE 32` (`SPV_KHR_float_controls`, core in SPIR-V 1.4 / Vulkan 1.2). A device that does not report `shaderSignedZeroInfNanPreserveFloat32` and `shaderRoundingModeRTEFloat32` is recorded as unsupported for float kernels. (Both lavapipe 25.1.5 and the GTX 1050 Ti with driver 580.178.04 report both.) `DenormPreserve 32` is declared when the device reports `shaderDenormPreserveFloat32` and is not required: neither device reports it, and the exactness rule holds without it because no input or intermediate value is denormal (the guard below). A kernel whose inputs or intermediates may be denormal is outside the rule until the `irsmith` float-profile ADR. The record of decision 8 lists the three bits per device.
    - Measured on 2026-12-04 through the loader (judge run 2's probe), `f32` bits:

      | Device | `shaderSignedZeroInfNanPreserveFloat32` | `shaderRoundingModeRTEFloat32` | `shaderDenormPreserveFloat32` |
      |---|---|---|---|
      | lavapipe (llvmpipe, Mesa 25.1.5) | 1 | 1 | 0 |
      | GTX 1050 Ti, driver 580.178.04 | 1 | 1 | 0 |

      Both devices also report `shaderBufferFloat32AtomicAdd = 1`.
  - inputs are chosen so that no intermediate value is denormal, as a second guard.
- **Atomic float sums:** where the device chooses the order, the bound in 5c applies.
- A difference outside these rules is a silently wrong result: it blocks merge (ADR-0007 principle 2).

**5a. Values and review.**
- `domains/ai-gpu/VALUES.md` gets a "stage 2 (ADR-0025)" row for L1 and L2 with 5c's checks. Each G row names the test that checks it on SPIR-V, or the decision that defers it (decision 10: `f16`, `bf16` and vectors).
- The other core domains (Android, embedded, server) review it for conflicts with their hard constraints; Web gives an advisory opinion. The review is recorded in VALUES.md, as Web's was (criterion 2a).
- G1–G7 are the checklist the AI/GPU reviewer applies to every `cg-spirv` PR and to every core RFC (CONSTITUTION 6.3).

**5b. Valid SPIR-V and the GPU oracle.**
- `cg-spirv` emits a SPIR-V compute module from Onuri IR, for every `handler(kernel)` function and the `cap(gpu)` functions it reaches, after `ir::prune`.
- **Validation.** Every module emitted by any test passes `spirv-val --target-env vulkan1.2`. Required: 100%. `spirv-val` is an independent oracle (CONSTITUTION 2.5): it comes from the distribution's `spirv-tools` package and is never linked or shipped. The version is recorded with each run.
- **Oracle corpus.** At least 100 kernel programs, covering every IR instruction that `cg-spirv` supports, give the same results on lavapipe as on the interpreter (100%). Float results are compared bit for bit after NaN is canonicalised, because NaN bits are target behaviour (`spec/ir-v0.md` §4). Inputs that would produce NaN may also simply be avoided. Each program writes its results to a buffer; the grids include 1×1 and multi-workgroup cases. Where they fit, the stage-1 and stage-2 oracle programs are reused (those with no heap, no recursion and no function pointers). A coverage test holds, as for the other backends (`oracle_covers_every_supported_instruction` in `cg-a64`).
- **Differential fuzzing.** `irsmith` gains a `gpu` profile: kernels of verifier-valid IR under `cap(gpu)`.
  - The first profile uses **integer types only**, compared exactly. Floats are excluded. They are added later by an ADR, with NaN results canonicalised before comparison (`spec/ir-v0.md` §4: NaN bits are not specified) and denormal operands excluded.
  - A campaign of at least 10,000 programs shows 0 mismatches on lavapipe and is recorded.
  - A fixed-seed smoke run of 200 programs runs in the CI job (decision 8).

**5c. Litmus on two Vulkan implementations.** Each program runs on lavapipe (CI and local) and on the GTX 1050 Ti (local; decision 8), with results equal to the interpreter's under the exactness rule.
- **L1, tiled matrix multiply** (`f32`, 4×4 tiles in shared memory, two barriers per tile step, the VALUES L1 kernel):
  - compared with the interpreter at (m, n, k) = (64, 64, 64) and (257, 129, 65). The second is not a multiple of the tile in any dimension;
  - at 1024 × 1024 × 1024 (device only; the interpreter is too slow), compared bit-exact with a test-side reference that adds in the kernel's order. That reference is checked equal to the interpreter at the two smaller sizes;
  - an `i32` variant (entries in [-8, 8], so no overflow at k ≤ 1024) is compared exactly at the same sizes;
  - inputs: `f32` values in ±[2^-4, 2] and 0, not all exactly representable in fewer bits, so a change in addition order shows.
- **L2, two-level reduction of 1,000,000 values.** Its second shape:
  - a 1-D grid of 15,625 workgroups, where L1 has a 2-D grid;
  - a shared-memory tree with a barrier inside a loop;
  - device-scope atomics (G7);
  - in L2c, two dependent dispatches.

  Three variants:
  - **L2a, `f32` with an atomic add at `device` scope** (the VALUES L2 kernel as written):
    - Each workgroup's tree has a fixed order, so its partial sum is deterministic: each step is correctly rounded in a fixed order, which is not the same as exact. The order in which the device adds the P = 15,625 partials is not fixed.
    - Device assumption: each `OpAtomicFAddEXT` is a correctly rounded `f32` add. The appendix's precision table has no row for it, so the bound rests on this assumption about the device. A device that broke it would show up as an L2a bound failure, and the driver-disagreement row would apply.
    - Bound: |got − ref| ≤ 2γ·Σ|pᵢ|.
      - pᵢ are the interpreter's workgroup partials, and ref is the interpreter's grid-order sum.
      - γ = (P−1)·2⁻²⁴ / (1 − (P−1)·2⁻²⁴).
      - Each of the two sums, the device's in its order and ref in grid order, lies within γ·Σ|pᵢ| of the exact sum of the pᵢ (the standard bound for recursive summation in any order). The factor 2 covers both.
    - The kernel needs `shaderBufferFloat32AtomicAdd` (`VK_EXT_shader_atomic_float`). A device without it gets a structured launch error, never a host fallback (VALUES red flag), and that device's L2a is recorded as unsupported.
    - L2a must pass on at least one of the two devices; the record names which. The exact checks of L2 are L2b and L2c; L2a checks only the bound.
  - **L2b, `u32` with an atomic add at `device` scope.** Exact. Core SPIR-V, so every device runs it.
  - **L2c, `f32` as a two-kernel pipeline.** The first kernel writes each workgroup's partial to a buffer. The second reduces the partials with the same tree, after a dependency between the two dispatches. Bit-exact, with no extension.

  Why this L2: VALUES already names the reduction, and the interpreter tests it. L2a keeps VALUES' kernel and G7. L2b and L2c give exact checks that L2a's float atomics cannot. L2c is also the first multi-dispatch host path, which 5d needs.
- **Size.** Each `.spv` is at most **8 KiB**: L1's, and each of L2a, L2b and L2c. Such a module holds only the kernels and the functions they reach. For scale: L1's kernel is 154 IR instructions today (`oir dump`).
- **Recorded figures, not gates:**
  - L1 GFLOPS at 1024³ and L2 GB/s on the GTX 1050 Ti;
  - a CUDA baseline if a human installs the CUDA toolkit (decision 10);
  - each module's size and the host program's size.

**5d. Host launch through the OS interface.**
- An Onuri host program, compiled by `cg-x64` in its dynamic form (decision 4), runs L1 at (257, 129, 65) and L2c on lavapipe in CI and on the GTX 1050 Ti locally. Its printed results equal the interpreter's.
- The executable's only `DT_NEEDED` entry is the Vulkan loader `libvulkan.so.1`, and its `PT_INTERP` is the system dynamic linker. It uses no library besides the loader, and no third-party code (CONSTITUTION 2.1, as read in decision 10).
- Transfers between host and device appear only where the source writes them (G6): a kernel launch takes device buffers only, and passing a host slice to a launch is a compile error.
- 5d counts as met only after Lumina confirms decision 10's reading of 2.1 (see "Waiting on Lumina").

**5e. `cap(gpu)` and the device rules are enforced.** Each item is checked by tests on `main`:
- **G1:**
  - today's rejections (heap, recursion, function pointers, boundary forms) stay;
  - every IR construct that `cg-spirv` does not lower is a compile error naming the instruction and the function (`unsupported_spirv`). There is no host fallback;
  - one negative program per rejected class.
- **G2:**
  - kernel buffer parameters lower to `ptr<T, global>`, `shared var` to `shared`, locals to `private`;
  - under `cap(gpu)` the verifier rejects mixing them, with one conformance test per illegal mix;
  - the address spaces map to SPIR-V storage classes `StorageBuffer`, `Workgroup` and `Function`.
- **G3:**
  - a `gpu.barrier` reachable under non-uniform control flow is a compile-time error;
  - L1 and L2 are accepted;
  - the divergent variants in `gpu_l1.rs` and `gpu_l2.rs` are rejected statically (today they fail at run time).
- **G4:** `f32` and integer semantics hold under the exactness rule (`NoContraction`; no fast-math). `f16`, `bf16` and vectors are deferred (decision 10).
- **G5:** the `#[layout(c)]` layout test gains a SPIR-V row (RFC-0011 §9 item 15). For each scalar-only struct, the `Offset` decorations `cg-spirv` emits equal the host offsets.
- **G6:** as in 5d.
- **G7:** each atomic's scope maps exactly to the SPIR-V `Scope` operand (`workgroup` → `Workgroup`, `device` → `Device`), checked by an encoding test. Vulkan allows no `CrossDevice` scope, so `system` is `unsupported_spirv` until RFC-A gives it a mapping.
- **Constant data:** #115 is closed. A `const` or `rodata` reached from a kernel lowers to device constant data or is rejected (RFC-0012 §4.1).
- **Traps:** a device trap behaves as RFC-A decides. The fallback is visible in source and in the trace (RFC-0005 §4.8), with one test per trap kind (overflow, bounds, division by zero).

To revert: a later ADR changes a criterion (ADR-0007 principle 4). The README table follows it.

### 6. Budget

| Item | Value |
|---|---|
| Money | USD 0 extra: Lumina's Claude Max subscription only (ADR-0007 principle 5). No cloud GPU. The GPU is the one on Lumina's machine |
| Standing agents | About 15 at once, unchanged (ADR-0010 decision 4) |
| Android | 6: 4 build, 2 review (unchanged) |
| AI/GPU | 4–5: 3 build, 1–2 review. Web's seats move here |
| Core | 3 (unchanged). RFC-A and RFC-B are drafted by the AI/GPU lane and reviewed by core and the domains |
| Measurement | 2 (unchanged) |
| Web, embedded, server | No standing agents (decision 1) |
| CI | GitHub Actions, with the job of decision 8, added by a human |

Reviewers never review a design they argued for in the same round (CONSTITUTION 7.1). The harness records these worker counts (CONSTITUTION 7.6); this ADR is the decision it needs.

To revert: a new ADR with other numbers; the harness follows it.

### 7. Stop lines

| Signal | Threshold | Action |
|---|---|---|
| First valid module | 15 AI/GPU work sessions without one `cg-spirv` module that passes `spirv-val` and runs on lavapipe | Stop the lane; write a new ADR |
| Lane progress | 40 AI/GPU work sessions with no whole lettered criterion met: all of 5b, all of 5c, all of 5d or all of 5e. A part of one does not count | Stop the lane; write a new ADR |
| RFC acceptance | RFC-A or RFC-B has a blocking finding after 3 adversarial passes | A per-case ADR under ADR-0017 decision 2, which decides scope or the next step. It cannot accept an RFC while a blocking finding is open (CONSTITUTION 6.2) |
| Fix attempts | The same oracle mismatch, validation error or class of review finding is unresolved after 3 fix attempts | A per-case ADR under ADR-0017 decision 2 (a fourth attempt only through it) |
| Driver disagreement | lavapipe and the NVIDIA driver give different results for one module, the interpreter agrees with one of them, and 3 fix attempts show the module is valid and correct | A per-case ADR under ADR-0017 decision 2. It cites the specification text the disagreeing driver breaks and carries a minimal reproducing module. Until that ADR is accepted, the program counts as unsupported on the disagreeing device, not as passing. Any upstream report is an external action, so it is Lumina's (ADR-0017 exceptions) |
| Kernel size | A litmus `.spv` is over 8 KiB once the program is otherwise correct | A per-case ADR (scope or budget) |
| CI time | The job of decision 8 takes more than 15 minutes on 2 `main` runs in a row | Shrink device-only sizes in CI (the VALUES sizes stay for local runs) by a per-case ADR |
| Usage | Weekly limit reached before half the week, 2 weeks in a row | About 10 agents: Android 4, AI/GPU 3, core 2, measurement 1 (replaces ADR-0010's row) |
| Missing CI | The job of decision 8 is absent when the first PR that needs it is ready | needs-human (CI is human-owned; ADR-0017 exclusion) |
| Maintenance | Embedded, server or Web needs a change beyond decision 1 and RFC-0010 §3.2 | needs-human |
| Constitution | The lane needs an amendment or a reading not covered here | needs-human |

A "work session" is one agent run on one issue, as logged in its PROGRESS.md (ADR-0001). Sessions count from this ADR's merge. Rows marked "needs-human" are reserved for Lumina by ADR-0017. Every other crossed line is settled by ADR-0017's procedure.

To revert: a new ADR with other thresholds.

### 8. Runners and CI needs

**Local runs.** The agents' machine has lavapipe and the GTX 1050 Ti (Context).
- **Choosing the device.** Tests take the ICD file from `ONURI_VK_ICD` and pass it to the loader as `VK_DRIVER_FILES` (`/usr/share/vulkan/icd.d/lvp_icd.json` or `nvidia_icd.json`).
- **`spirv-val` locally.** It needs no root: `apt-get download spirv-tools`, then `dpkg -x` into a directory of its own. The run records the package version and its SHA-256. Tests find it through `ONURI_SPIRV_VAL`.
- **Real-GPU evidence.** A criterion of 5c or 5d counts on the GTX 1050 Ti only with a local run at the commit that claims it. The run is recorded in `bench/results/<date>/gpu/` with:
  - the commit, the device name, the driver version and the Vulkan API version reported;
  - the float-controls bits (`shaderSignedZeroInfNanPreserveFloat32`, `shaderRoundingModeRTEFloat32`, `shaderDenormPreserveFloat32`) and the atomic-float feature bit;
  - the exact command line and environment variables, and the raw output of the pass lines, unedited;
  - the figures of 5c.

  With these, a second agent can rerun the same commit and command and compare.

**CI.** CI configuration is owned by humans (CONSTITUTION 7.4). No agent edits `.github/`. A human needs to add:

| Job | What it runs | For |
|---|---|---|
| `gpu-lavapipe` | On `ubuntu-24.04`: `apt-get install mesa-vulkan-drivers libvulkan1 spirv-tools`; `VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.json`, `ONURI_VULKAN=1`, `ONURI_SPIRV_VAL=spirv-val`; `cargo test --release -p cg-spirv` (validation, oracle, litmus, host path), the `irsmith` `gpu` smoke run, and `cargo test --release -p onuri-interp --test gpu_l2 -- --ignored` (the interpreter's 1,000,000-value reference) | 5b, 5c on lavapipe, 5d on lavapipe |

Like `qemu-thumb`, the job prints fixed pass lines and greps for each, so that a skipped test cannot pass silently. The lines are listed in the first `cg-spirv` PR that runs on Vulkan, for example `cg-spirv spirv-val: N modules, N valid` and `cg-spirv lavapipe oracle: PASS`. Budget: 15 minutes (decision 7).

**Not needed for graduation:** a self-hosted runner with the GPU. A real GPU stays a local, recorded run unless Lumina sets up such a runner (see "Waiting on Lumina").

To revert: none needed; this lists requests, not decisions.

### 9. Interaction with the core: RFCs to write next

Core changes go through an RFC (CONSTITUTION 6.2). The AI/GPU lane writes two, in this order. Numbers are assigned when they are written. Both get the core-domain review and the security review (6.3, 6.6).

**RFC-A, device code.** Grammar, IR and verifier changes for `cap(gpu)`:
1. **Address spaces (G2):** how the frontend gives kernel buffers `global`, `shared var` `shared` and locals `private`, and the verifier rule against mixing them under `gpu`.
2. **Barrier uniformity (G3):** a static rule for which control flow is uniform (depending only on kernel scalars, workgroup ids and constants), checked by the verifier.
3. **Traps on a device** (RFC-0005 §4.8):
   - what happens to the invocation that traps and to the rest of its workgroup at the next barrier, since an early return before a barrier is undefined in Vulkan;
   - the trap record (code and location) in a device buffer the backend adds;
   - how the host and the trace report it.
4. **Constant data under `gpu`** (#115; RFC-0012 §4.1): device constant data and its address space.
5. **A kernel's `&mut` buffer across invocations:** the open item in `l2-reduce.a.onu`. Plain writes only at indices that differ between invocations, and shared updates only through scoped atomics, or another rule, and how each is checked.
6. **Workgroup size as part of the kernel:** SPIR-V fixes `LocalSize` in the module, while `Machine::launch` takes it at run time. An attribute such as `#[workgroup(4, 4)]`, an IR attribute, and the interpreter's check that a launch uses it.
7. **Control flow:** whether IR guarantees a reducible control-flow graph for `cap(gpu)` functions, so that `cg-spirv` can build SPIR-V's structured merge blocks, or the backend structures any graph.
8. **`system` scope on Vulkan (G7):** Vulkan allows no `CrossDevice` scope, so `system` needs a mapping (device scope plus host availability operations) or stays rejected.
9. **Float rules on a device (G4):** `NoContraction` and rounding as IR-level promises; denormals (flush or preserve, `VK_KHR_shader_float_controls`) and how const folding follows the device mode (RFC-0012 §4.1).

**RFC-B, GPU host API and kernel ABI.**
1. **The kernel ABI:** slices become storage buffers and their lengths; scalars go in push constants or a uniform block; binding order.
2. **Device buffers:** typed device buffers as resources with explicit upload and download (G6), freed at drop.
3. **Launch and ordering:** launch, the ordering between dispatches (L2c), and errors (`VkResult` to `Result`).
4. **Vulkan as a `c` binding** (RFC-0011 §4.5, §4.6): `usize` for `size_t` (§9 item 3), entry points from `vkGetInstanceProcAddr`/`vkGetDeviceProcAddr` (§9 item 13), and the SPIR-V layout row (§9 item 15).
5. **The interpreter's model:** how `host.gpu` models the API, so that a host program runs on the interpreter and natively with the same output (5d).

**Not now:** `f16`, `bf16` and vector types (G4) in the frontend and interpreter, which have `f32` and `f64` only (`spec/ir-v0.md` §4, "Floats"). This RFC comes when a litmus or a measurement needs them.

**Already decided, no new RFC:** `cg-x64`'s dynamic form and SysV calls (RFC-0011 §4.5, §4.6). A new backend depends only on the IR (CONSTITUTION 4.5) and needs no RFC.

To revert: none needed; this lists RFCs to write. Each RFC is decided by its own ADR.

### 10. Readings (ADR-0007 principle 4)

- **VALUES' "1+" rows.**
  - "SPIR-V (Vulkan) and/or PTX run on a real GPU" is met by SPIR-V on the GTX 1050 Ti.
  - "GFLOPS vs CUDA baseline recorded" and "Bandwidth vs CUDA baseline recorded" are figures, not gates. The CUDA baseline is recorded if a human installs the CUDA toolkit locally. That costs no money, but it needs root on Lumina's machine. Until then the GFLOPS and GB/s are recorded alone.
  - CUDA, like `clang` in ADR-0010 decision 9, is a reference only (CONSTITUTION 2.5).
- **G4.** For group 5, G4 covers `f32`, `f64` where the device supports it, and the fixed-width integers. `f16`, `bf16` and vectors are deferred to the RFC of decision 9, "Not now". L1 and L2 use none of them.
- **`cg-x64` in maintenance.** RFC-0010 §3.2 allows "core work that touches them". This ADR reads lane work of an open domain the same way: the AI/GPU lane may add the dynamic form to `cg-x64`, but only that form. Two conditions hold:
  - every server oracle and litmus image stays byte-identical;
  - S1–S8 keep their veto.
- **Stage 2's graduation is unchanged.** ADR-0010: "Stage 2 as a whole graduates when all four groups are met." Group 5 is AI/GPU's own criteria (CONSTITUTION 3.1). If stage 2 graduates first, AI/GPU stays open into the next stage with group 5. The next stage's plan, which is Lumina's to open (ADR-0017), keeps or changes it.
- **The host path and CONSTITUTION 2.1** ("only interfaces the operating system or platform provides").
  - The coordinator reads three things as platform interfaces: the Vulkan loader (`libvulkan.so.1`), the installed Vulkan drivers (ICDs) and the system dynamic linker. The C library is loaded into the process as their dependency; the program imports nothing from it. (Lumina's private design note treats the driver as an OS interface. That is background, not a source, under CONSTITUTION 5.4.)
  - lavapipe and `spirv-val` are used only to test (2.5).
  - This is a reading of the constitution, so it is Lumina's (ADR-0017 exclusions). Work on 5b and 5c proceeds; 5d counts only after she confirms.

To revert: each reading is changed by a new ADR. If Lumina reads 2.1 as excluding the loader, 5d is rewritten around a different host path, for example the kernel driver interface, by a new ADR.

## Consequences

- `domains/ai-gpu/VALUES.md` gets its stage-2 rows and its review (5a) in the lane's first PR.
- **README:**
  - the status line names Android and AI/GPU as open, and embedded, server and Web in maintenance;
  - the criteria table gains group 5;
  - Web's row says "criteria met; in maintenance (ADR-0025)".

  The next status page does the same.
- RFC-0010 §3.1's table and ADR-0010 decisions 1, 4 and 6 get a note pointing here when they are next edited.
- **The harness** (CONSTITUTION 7.6): the AI/GPU builder and reviewer workers of decision 6, and Web's seats removed. That change is made in `onuri-lang/harness` and cites this ADR. `expert-ai-gpu` exists already.
- `cg-spirv` joins the workspace in its first PR.
- `irsmith` gains the `gpu` profile, and `tests/adversarial` gains GPU attack programs (G1–G3, G7). The reviewers of the lane add to it (`docs/process/adversarial-corpus.md`).
- The issues for RFC-A and RFC-B are opened with this ADR's lists.

Dissent: none recorded.

## Waiting on Lumina

Only the items ADR-0017 reserves for her. Work does not wait on them, except where an item says so.

1. **The reading of CONSTITUTION 2.1 for the host path** (decision 10). Are the Vulkan loader, the installed drivers and the dynamic linker, with the C library they load, platform interfaces? Criterion 5d does not count until she confirms.
2. **The `gpu-lavapipe` CI job** (decision 8). CI configuration is human-owned (CONSTITUTION 7.4). The "Missing CI" stop line triggers if it is absent when the first PR that needs it is ready.
3. **A self-hosted GPU runner, optional.** It would run the GTX 1050 Ti run in CI. The risk is a security setting: on a public repository, a self-hosted runner can run code from pull requests on her machine unless workflows from forks are restricted. Until she decides, real-GPU runs stay local and recorded.
4. **Spending: nothing to decide now.** No cloud GPU and no paid runner is planned. Any such spending is hers (ADR-0007 principle 5, ADR-0017).

5. **ADR-0021's reading of 2d** (Context). This ADR depends on it. If she reverts it, Web has not met its criteria, the CONSTITUTION 3.1 precondition fails, and decision 1 is reopened.

**For her to confirm or revert after the fact** (ADR-0017 decision 2, step 4):
- Web's move to maintenance (decision 1). It was in the recommendation she accepted, but her reply did not name it.
- The move of Web's agent seats to AI/GPU (decision 6). It amends ADR-0010 decision 4, whose agents per lane were hers.
- Every other decision marked (agent) above.
