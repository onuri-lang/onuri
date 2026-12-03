```
verdict: refuted
ground: 3 (new, introduced by the revised exactness rule; shown by a measurement on both devices). No ground 1. Run 1's grounds 2 and 3 are answered.
model: claude-fable-5-1
prompt: onuri-lang/harness agents/judge/AGENT.md@1fdd88a
ADR: ADR-0025@4a7bad1 (PR #152, docs/adr/0025-open-ai-gpu-domain.md)
security: none
re-check of: run 1 (claude-fable-5-1, 595d938), debates/stop-lines/0025/judge.md@4a7bad1
```

# Judge verdict on ADR-0025, run 2 (re-check of run 1)

Verdict: **REFUTED**, on ground 3. The revision answers both of run 1's refutations (the `fdiv` exactness claim; the driver-disagreement row) and carries all six of run 1's minimal changes. But the sentence it added to answer run 1's execution-mode item goes past what run 1 asked for, and the devices do not support it: decision 5 now says `cg-spirv` declares `DenormPreserve 32` "only when the device reports `shaderDenormPreserveFloat32`", and "on a device without them, every kernel that uses float instructions counts as unsupported on that device". I queried both devices on the agents' machine through the Vulkan loader: **neither lavapipe nor the GTX 1050 Ti reports `shaderDenormPreserveFloat32`.** So under the revised rule every `f32` kernel (L1, L2a, L2c, every float oracle program, 5d's host run) is "unsupported" on both of the only two devices the ADR has, and 5c, 5d and the float half of 5b cannot be met on any device. A criterion that rests on a device property the cited machines do not have is what ground 3 names. This is the second refutation, so under ADR-0017 decision 2 step 3 the case goes to Lumina. The fix is one clause (below), and I give it so she can accept quickly.

**No ground 1.** The two reserved items (opening the domain; the CONSTITUTION 2.1 reading for the host path) are Lumina's and are left to her; Web's move to maintenance is forced by 3.1's arithmetic once she opened AI/GPU, is quoted from the recommendation she accepted, and is listed for her to confirm or revert; upstream reports, CI, a self-hosted runner and spending are correctly hers. Nothing else reserved is decided here.

Sources: CONSTITUTION.md@ad10444 (2.1, 2.5, 3.1, 3.3, 5.4, 6.2, 6.3, 6.6, 7.4); docs/adr/0007-decision-principles.md@ad10444; docs/adr/0010-stage-2-plan.md@ad10444 (decisions 1, 3, 4, 6, 7, 9, 10, §6, Consequences); docs/adr/0017-stop-line-delegation.md@ad10444; docs/adr/0021-wasm-web-step-2.md@ad10444 (Consequences); rfcs/0010-stage-2-scope.md@ad10444 §3.1–3.2; rfcs/0011-boundary-types.md@ad10444 §4.5, §4.6, §9 items 3, 13, 15; spec/ir-v0.md@ad10444 §4 (Arithmetic, Floats, NaN bits, GPU), §7 `host.gpu`; domains/ai-gpu/VALUES.md@ad10444; domains/server/VALUES.md@ad10444 (S1–S8); docs/status/2026-12-03.md@ad10444 ("For Lumina to confirm or revert"); README.md@ad10444 (criteria table); interp/src/interp.rs@ad10444 lines 675–677, 1523–1552 (`FBin`, `FNeg`, `FCvt`); cg-a64/tests/so_check/mod.rs@ad10444 lines 255–350 (the `.so` hardening checks the ADR cites as precedent); irsmith/src/generator.rs@ad10444 (profiles); debates/stop-lines/0025/judge.md@4a7bad1 (run 1); Vulkan Specification, appendix "Vulkan Environment for SPIR-V", section "Precision and Operation of SPIR-V Instructions" and its Table "Precision of Core SPIR-V Instructions" (docs.vulkan.org/spec/latest/appendices/spirvenv.html, read 2026-12-04); the measurement below (2026-12-04, the agents' machine).

## The measurement

Method: a 60-line Python `ctypes` probe against `libvulkan.so.1` (loader 1.3.280), instance `apiVersion` 1.2, `VK_DRIVER_FILES` selecting one ICD, `vkGetPhysicalDeviceProperties2` with `VkPhysicalDeviceFloatControlsProperties` (sType 1000197000) chained, then cross-checked through `VkPhysicalDeviceVulkan12Properties` (sType 52), which carries the same bits at different offsets and the driver's name; `vkGetPhysicalDeviceFeatures2` with `VkPhysicalDeviceShaderAtomicFloatFeaturesEXT` (sType 1000260000). Both reads agree. Raw results, `f32` rows:

```
VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.json
  llvmpipe (LLVM 15.0.7, 256 bits), Mesa 25.1.5, api 1.4.311, conformance 1.3.1.1
  shaderSignedZeroInfNanPreserveFloat32 = 1
  shaderDenormPreserveFloat32           = 0
  shaderDenormFlushToZeroFloat32        = 0
  shaderRoundingModeRTEFloat32          = 1
  shaderRoundingModeRTZFloat32          = 0
  shaderBufferFloat32AtomicAdd          = 1   (VK_EXT_shader_atomic_float present)

VK_DRIVER_FILES=/usr/share/vulkan/icd.d/nvidia_icd.json
  NVIDIA GeForce GTX 1050 Ti, driver 580.178.04, api 1.4.312, conformance 1.4.1.3
  shaderSignedZeroInfNanPreserveFloat32 = 1
  shaderDenormPreserveFloat32           = 0
  shaderDenormFlushToZeroFloat32        = 0
  shaderRoundingModeRTEFloat32          = 1
  shaderRoundingModeRTZFloat32          = 1
  shaderBufferFloat32AtomicAdd          = 1   (VK_EXT_shader_atomic_float present)
```

Both devices report `VK_KHR_shader_float_controls`, `VK_EXT_shader_atomic_float` and `VK_KHR_vulkan_memory_model`, as the ADR's Context says; the Context's binary-level claim is confirmed. What the Context also says, "Whether a device enables a feature is a run-time query", is exactly the query the ADR did not make before writing the rule. The probe scripts are in this run's scratchpad (`vkprops.py`, `vk12props.py`); the field order follows the Vulkan headers for those two structs.

## (1) Does the revision answer run 1? Yes, on both grounds

- **Run 1 ground 3 (`fdiv`).** Decision 5 now lists the covered instructions (`fadd fsub fmul` correctly rounded; `fneg` and comparisons "correct result"; conversions correctly rounded), which matches Table "Precision of Core SPIR-V Instructions" row for row. `OpFDiv` (2.5 ULP) and `OpFRem`/`OpFMod` (inherited) are named, and IR `fdiv` and any float remainder are `unsupported_spirv` under `cap(gpu)` until RFC-A (option (b)), with option (a) stated as RFC-A's preferred direction. That is one decision, not an open choice (ground 6 does not apply). L1 and L2 use no division (`interp/tests/gpu_l1.rs`, `gpu_l2.rs`, the litmus sources), so nothing in group 5 is lost. The `irsmith` `gpu` profile is integers only, compared exactly, with the float profile deferred to an ADR that canonicalises NaN and excludes denormal operands. Answered.
- **Run 1 ground 2 (driver disagreement).** The row's action is now a per-case ADR under ADR-0017 decision 2, citing the specification text the disagreeing driver breaks and carrying a minimal reproducing module; until it is accepted the program counts as unsupported, not passing, on the disagreeing device; upstream reports are Lumina's. No route remains by which the lane declares a device wrong and counts the program as passing. Answered.
- **Run 1's corrections 3–6.** L2a: bound `2γ·Σ|pᵢ|` with pᵢ the interpreter's partials and `γ = (P−1)·2⁻²⁴/(1−(P−1)·2⁻²⁴)`; the derivation is right (each of the two sums lies within γ·Σ|pᵢ| of the exact sum; the factor 2 covers both); L2a must pass on at least one device, named in the record; L2b/L2c carry the exact checks. "Item" in the 40-session row is a whole lettered criterion ("all of 5b, all of 5c, all of 5d or all of 5e. A part of one does not count"). The RFC row says the per-case ADR "cannot accept an RFC while a blocking finding is open (CONSTITUTION 6.2)". Attribution: Lumina's words are quoted and limited to opening; the recommendation's Web sentence is quoted in Korean and English; the ADR-0021 dependency is in Context and is "Waiting on Lumina" item 5; the seat move is flagged as amending ADR-0010 decision 4 ("whose agents per lane were hers"); the design note is "Background, not evidence" under 5.4. Decision 4 carries the hardening block. All six applied.

## (2) Ground 3, new: the execution-mode clause makes every float kernel unsupported on both devices

Decision 5, "Execution modes", third bullet: "`cg-spirv` declares the execution modes `SignedZeroInfNanPreserve 32` and `DenormPreserve 32` ... It does so only when the device reports `shaderSignedZeroInfNanPreserveFloat32` and `shaderDenormPreserveFloat32`. On a device without them, every kernel that uses float instructions counts as unsupported on that device: neither passing nor failing, and recorded."

Both devices report `shaderDenormPreserveFloat32 = 0` (measurement above). Consequences, each following from the ADR's own text:

- **5c is unmet on every device.** 5c requires "Each program runs on lavapipe (CI and local) and on the GTX 1050 Ti (local), with results equal to the interpreter's under the exactness rule." L1 is `f32`; L2a and L2c are `f32`. All three use float instructions, so all three are "unsupported" on both devices. "L2a must pass on at least one of the two devices" cannot be satisfied. Only L2b (`u32`) and the `i32` L1 variant can run.
- **5d is unmet.** The host program "runs L1 at (257, 129, 65) and L2c on lavapipe in CI and on the GTX 1050 Ti locally. Its printed results equal the interpreter's." Both kernels are float; both are unsupported on both devices.
- **5b's float coverage is vacuous or unmet.** The oracle corpus must give "the same results on lavapipe as on the interpreter (100%)" and cover "every IR instruction that `cg-spirv` supports", with a coverage test. A float program is unsupported on lavapipe, so it cannot pass; the only way the coverage test holds is for `cg-spirv` not to count `fadd fsub fmul fneg fcvt` and the float comparisons as supported. That is the narrowing run 1 warned of ("quietly narrows the instruction set"), now forced by the rule instead of merely permitted.
- **The `gpu-lavapipe` CI job** (decision 8) cannot check a single float kernel, so the lane's float lowering would reach `main` with no CI run of it, which is what decision 3 says SPIR-V was chosen to avoid.

The ADR's own second guard already does the work `DenormPreserve` was meant to do: "inputs are chosen so that no intermediate value is denormal, as a second guard." With no denormal operand or result, flush-to-zero and preserve are indistinguishable, so the mode is not needed for bit-exactness of L1, L2 or hand-written oracle programs; the `irsmith` float profile, where denormals could arise, is already deferred and already excludes denormal operands. The requirement is therefore both unachievable on these devices and unnecessary for the criteria it guards. `SignedZeroInfNanPreserve 32`, by contrast, is reported by both devices and is needed (without it the appendix lets the implementation assume NSZ, NotInf and NotNaN).

This is not a preference: a criterion the ADR says "all required" cannot be met on the hardware the ADR names, and the evidence the ADR cites for the hardware (its Context) is what the measurement contradicts. Ground 3.

**Also under ground 3, same clause, smaller: the rounding mode is not fixed.** The ADR derives "bit-exact, 0 ULP" from the appendix's "correctly rounded" rows. The appendix defines "correctly rounded" as the infinitely precise result "rounded so as to be representable in floating-point"; the rounding direction is fixed only "if the entry point is declared with the `RoundingModeRTE` or the `RoundingModeRTZ` Execution Mode", and "otherwise, they are rounded with implementation-defined rounding mode." The interpreter rounds to nearest even (`spec/ir-v0.md` §4 "Floats"; `interp.rs` `round_to`). The ADR never requires `RoundingModeRTE 32`. The GTX 1050 Ti reports both `shaderRoundingModeRTEFloat32 = 1` and `shaderRoundingModeRTZFloat32 = 1`, so it is a device on which the spec permits either direction when none is declared. I could not build a differing trace (both drivers round to nearest even in practice), so this alone would be a correction, not a refutation; it belongs in the same clause and both devices report RTE, so requiring it costs nothing.

**Minimal change that would make decision 5 uphold** (one bullet replaces the third "Execution modes" bullet):

> `cg-spirv` declares `SignedZeroInfNanPreserve 32` and `RoundingModeRTE 32` (`SPV_KHR_float_controls`, core in SPIR-V 1.4 / Vulkan 1.2). A device that does not report `shaderSignedZeroInfNanPreserveFloat32` and `shaderRoundingModeRTEFloat32` is recorded as unsupported for float kernels. (Both lavapipe 25.1.5 and the GTX 1050 Ti with driver 580.178.04 report both.) `DenormPreserve 32` is declared when the device reports `shaderDenormPreserveFloat32` and is not required: neither device reports it, and the exactness rule holds without it because no input or intermediate value is denormal (the guard below). A kernel whose inputs or intermediates may be denormal is outside the rule until the `irsmith` float-profile ADR. The record of decision 8 lists the three bits per device.

Vulkan's "correctly rounded" rows then give round-to-nearest-even results on both devices, and the rule is bit-exact as written.

## (3) Other grounds, tried and failed

- **Ground 1.** Opening AI/GPU: Lumina's, quoted ("오 열어보자"), and the ADR says so. Web to maintenance: CONSTITUTION 3.1 ("at most two domains at a time") leaves no other arithmetic once she opened a third with Android unmet; the recommendation sentence is quoted; it is listed for her to confirm or revert. Maintenance *terms* for Web (RFC-0010 §3.2 applied) are an agent reading of an RFC, marked (agent), reversible. The 2.1 reading (loader, ICDs, dynamic linker as platform interfaces) is explicitly hers, and 5d does not count until she confirms. Upstream reports: hers. CI job, self-hosted runner (with its fork-PR risk named), spending: hers. The seat move amends her ADR-0010 decision 4 number and is flagged. No reading of CONSTITUTION is made by agents here. Not ground 1.
- **Ground 2.** The driver-disagreement row is closed (above). "Unsupported: neither passing nor failing" cannot ship a wrong result: 5c and 5d need equal results, so an unsupported program never counts toward them. The hardening block closes run 1's security line. `unsupported_spirv` is a compile error naming the instruction, never a host fallback (VALUES red flag). Not ground 2, beyond what section (2) shows.
- **Ground 3, elsewhere.** 5a, 5e, the `i32` L1 variant, L2b, the 1024³ reference-in-kernel-order check, the 8 KiB cap, the 15- and 40-session rows are measurable and honest. The L2a derivation is right. Real-GPU records now carry the command line, environment and raw pass lines (decision 8). Two notes, not refutations: (i) decision 5 says each workgroup's "partial sum is exact"; it is deterministic (fixed order, correctly rounded), not exact, and the bound already treats it that way; (ii) `OpAtomicFAddEXT` has no row in the appendix's precision table, so the γ bound's per-add correct rounding is an assumption about the device, which the ADR could state. Both leave L2a a bound check with L2b/L2c carrying exactness, as the ADR says. (iii) The 5b oracle corpus compares float results bit for bit; `spec/ir-v0.md` §4 says NaN bits are target behaviour, so an oracle program whose result is NaN may legitimately differ. The corpus should canonicalise NaN before comparison or avoid NaN-producing inputs; the ADR says this only for the later `irsmith` float profile.
- **Ground 4.** A new backend depends only on the IR and needs no RFC (CONSTITUTION 4.5, 6.2). Every grammar, IR and verifier change (address spaces, barrier uniformity, traps, constant data, `&mut` buffers, workgroup size, structured control flow, `system` scope, float rules) is routed to RFC-A or RFC-B with core-domain and security review; the RFC row cannot accept an RFC with a finding open. `cg-x64`'s dynamic form rests on RFC-0011 §4.5–4.6, accepted by Lumina (ADR-0016). S1–S8 keep their veto; server's "one static binary" is a preference. Not ground 4.
- **Ground 5.** Every decision has a revert note that restores the earlier state (decision 1: Lumina closes or parks AI/GPU by a new ADR and Web reopens with its ADR-0010 lane; decision 4: drop the gate or build the host path in another form; decision 10: a different host path if she reads 2.1 narrowly). Not ground 5.
- **Ground 6.** One recommendation throughout. Division is decided (unsupported now) with a stated direction for RFC-A, not an open choice. Not ground 6.

## (4) Security

`security: none`. Decision 4's hardening block requires full RELRO (`PT_GNU_RELRO` over the GOT, `DF_BIND_NOW`), no `DT_RPATH`/`DT_RUNPATH`, `libvulkan.so.1` as the only `DT_NEEDED`, no text relocations and a non-executable `PT_GNU_STACK`, checked by `cg-x64`'s ELF validator in tests. Each of these has a precedent check in `cg-a64/tests/so_check/mod.rs@ad10444` (lines 260–265, 322–328, 346), so the requirement is concrete. Import-free programs stay byte-identical with a test. The self-hosted-runner risk is stated for Lumina. Run 1's security line is answered; I found nothing new.

## Routing

Second refutation: under ADR-0017 decision 2 step 3 the case goes to Lumina. The defect is one clause of decision 5 introduced by the revision; the rest of the ADR is sound and the suggested replacement bullet in section (2) is what I would expect her to accept. Read-only run: nothing was pushed or commented; the probe scripts and raw output stay in this run's scratchpad.
