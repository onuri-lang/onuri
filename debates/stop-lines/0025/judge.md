```
verdict: refuted
ground: 3 (primary), 2 (secondary); no ground 1
model: claude-fable-5-1
prompt: onuri-lang/harness agents/judge/AGENT.md@1fdd88a
ADR: ADR-0025@595d938 (PR #152, docs/adr/0025-open-ai-gpu-domain.md)
security: decision 4's cg-x64 dynamic executable form adds PT_INTERP/GOT/PLT with no hardening requirement stated (full RELRO: PT_GNU_RELRO + DF_BIND_NOW; no DT_RPATH/DT_RUNPATH; DT_NEEDED limited to libvulkan.so.1 by the ELF validator). A hardening requirement, not a shown hole; it attaches only to the 5d host path, which is already waiting on Lumina's 2.1 reading, so it can be answered together with that item. 5b/5c work does not touch it.
re-check of: none
```

# Judge verdict on ADR-0025 (open AI/GPU; Web to maintenance)

Verdict: **REFUTED**, on ground 3 (a claim the criteria depend on is contradicted by the evidence they rest on) and ground 2 (one stop-line row lets a possibly wrong result pass as a "pinned driver defect"). **No ground 1**: nothing in the ADR decides what CONSTITUTION or ADR-0017 reserves for Lumina; the two reserved items (opening the domain; the 2.1 reading) are hers and are left to her. The opening itself is lawful. The refutation is about the measurement rules, and the fixes are small and local; a one-round revision should uphold.

Sources: CONSTITUTION.md@ad10444; ADR-0004, ADR-0007, ADR-0009, ADR-0010, ADR-0017, ADR-0021, ADR-0024@ad10444; rfcs/0010-stage-2-scope.md@ad10444 §3.1–3.2; rfcs/0011-boundary-types.md@ad10444 §4.5–4.6, §9; spec/ir-v0.md@ad10444 §4 (Floats), §7 (`host.gpu`); interp/src/interp.rs@ad10444 (lines 675–677, 1524–1535); interp/tests/gpu_l1.rs, gpu_l2.rs@ad10444; litmus/ai-gpu/l2-reduce.a.onu@ad10444; cg-x64/src/lib.rs@ad10444 line 2; domains/server/VALUES.md@ad10444; domains/ai-gpu/VALUES.md@ad10444; docs/status/2026-12-03.md@ad10444; README.md@ad10444 lines 42–43; Vulkan Specification, appendix "Vulkan Environment for SPIR-V", section "Precision and Operation of SPIR-V Instructions" (docs.vulkan.org/spec/latest/appendices/spirvenv.html, read 2026-12-04); the agents' machine (libvulkan.so.1.3.280, lvp_icd.json, nvidia_icd.json, GTX 1050 Ti driver 580.178.04, no spirv-val/vulkaninfo/nvcc: the Context's machine claims are confirmed).

## (1) Lawfulness under CONSTITUTION 3.1 — upheld, with two clarity gaps

- 3.1: "a third domain opens only after one of the open domains has met its criteria." Web's 2a–2e are recorded as met (status 2026-12-03, README line 43). Lumina opened the domain herself ("오 열어보자"); opening is hers under ADR-0017 exclusions and the ADR says so. Lawful.
- "Open" vs "maintenance": CONSTITUTION does not define it, but RFC-0010 §3.1's table distinguishes open / maintenance / closed, and ADR-0010 decision 1 and its revert note treat "moves to maintenance" as leaving the open set. ADR-0025 decision 1 states clearly that the open domains are Android and AI/GPU and Web is in maintenance with RFC-0010 §3.2's terms. Two open domains: the count holds. Clear enough.
- **Gap A (attribution).** The ADR writes "Web's move to maintenance follows from her decision" and does not mark it (agent). Her quoted words only open AI/GPU. If the recommendation she accepted said Web goes to maintenance, quote that sentence; if not, mark decision 1's Web half (agent) and list it under "for her to confirm or revert". It is the only arithmetic consistent with 3.1 (Android has not met its criteria), and it is reversible, so this is not a refutation, but the record must say who decided it.
- **Gap B (dependency on an unconfirmed reading).** "Web met its criteria" rests on 2d being "met at the IR level" (ADR-0021 Consequences, an agent reading; status page lists ADR-0021 under "For Lumina to confirm or revert"). ADR-0010's 2d text does not mention the frontend, so the reading is defensible; but if Lumina reverts ADR-0021's reading, the 3.1 precondition for this ADR fails. The ADR must name this dependency in Context and in "Waiting on Lumina" so she sees both at once.

## (2) Criteria 5a–5e — ground 3: the exactness rule depends on a claim the Vulkan spec contradicts

The exactness rule (decision 5, applied to 5b's oracle and fuzzing and to 5c) says: "`f32`: bit-exact, 0 ULP ... Every float operation is correctly rounded, and nothing else may change the result" and "A difference outside these rules is a silently wrong result: it blocks merge."

Evidence against it:
- IR v0 has `fdiv` as a correctly-rounded instruction (spec/ir-v0.md §4: "fadd fsub fmul fdiv round to the operand width"), and the interpreter is correctly rounded for all four (f64 compute then `round_to` f32; double rounding is innocuous for +,−,×,÷ at 53 ≥ 2·24+2 bits).
- Vulkan, "Precision and Operation of SPIR-V Instructions": OpFAdd, OpFSub, OpFMul, OpFmaKHR and conversions are "Correctly rounded"; **OpFDiv is "2.5 ULP"**; OpFRem/OpFMod inherit from a division. So a valid, correctly lowered module with one `fdiv` may legally differ from the interpreter on either driver, and the rule labels that "a silently wrong result" that "blocks merge".
- Same appendix: without the `SignedZeroInfNanPreserve` execution mode an implementation "may assume the NSZ, NotInf, and NotNaN flags" (ignore the sign of zero; assume no Inf/NaN), and denormals "may be flushed to zero" without `DenormPreserve`. The ADR records the float-controls feature bits (decision 8) but never requires declaring the execution modes. The inputs clause ("no intermediate denormal") covers L1/L2 but cannot cover `irsmith`'s random kernels, which will produce -0.0, Inf, NaN and denormals.

Consequence: 5b's "irsmith gpu profile, ≥10,000 programs, 0 mismatches, bit-exact" is not achievable as written for float kernels, and 5b's oracle "covering every IR instruction cg-spirv supports" can be met vacuously by not supporting `fdiv` (G1 makes it a compile error, L1/L2 do not divide, so nothing forces it). Either the lane blocks on correct code, or it quietly narrows the instruction set. Both are what ground 3 names: the criterion depends on "every float operation is correctly rounded" on the device, and the evidence shows the opposite for division.

Other criterion findings (not refutations; fix in the same revision):
- **5c L2a bound.** Both `got` and `ref` (the interpreter's grid-order sum) are rounded sums of the same exact partials; each is within γ·Σ|pᵢ| of the exact sum, so |got − ref| can reach 2γ·Σ|pᵢ|. As written the check can falsely fail a correct kernel. Also say whose partials pᵢ are (the interpreter's; they equal the device's under the fixed-order rule). Note honestly that with signed inputs the bound is absolute and loose (γ ≈ 9.3e-4, Σ|pᵢ| up to ~2e6), so L2a is an "runs within bound" check and correctness is carried by L2b/L2c; that is already the ADR's reasoning, but 5c should say it.
- **5c L2a vacuous pass.** "A device without `shaderBufferFloat32AtomicAdd` ... is recorded as unsupported" lets L2a count as met with zero devices running it. Require L2a to pass on at least one of the two devices (and record which) for 5c.
- **5c/5d real-GPU evidence** is a local run recorded by the same lane. Acceptable in the absence of a GPU runner (as `a64-sim` was), but require the record to include the raw pass-line output and the exact command (`ONURI_VK_ICD=... cargo test ...`) so a second agent can reproduce it at that commit.
- 5a, 5e, the 1024³ reference-in-kernel-order check, the `i32` matmul variant and the 8 KiB module cap are measurable and honest. 5d is correctly gated on Lumina's 2.1 confirmation.
- Budget: the ADR moves Web's 4–5 seats to AI/GPU. Agents per lane in ADR-0010 decision 4 were Lumina's decision; this ADR amends her number. Total ~15 and Android unchanged, so it is within ADR-0007 principle 5, but it must be flagged as amending a Lumina decision in "for her to confirm or revert".

## (3) Stop lines — ground 2 on one row; the rest are real numbers

- "First valid module: 15 sessions" and "Lane progress: 40 sessions" are real counts that would trigger. Define "item" in the 40-session row as a whole lettered criterion (5b, 5c, 5d or 5e), not a sub-bullet, or one bullet met resets the clock indefinitely.
- **Driver disagreement row (ground 2).** "lavapipe and the NVIDIA driver give different results..., 3 fix attempts show the module is valid and correct → Record the case; a test pins it as a known driver defect." This lets the lane itself declare that the device disagreeing with the interpreter is wrong, and then pass. Nothing requires independent judgment, and the pinned program would count toward 5b/5c on that device. That is a route by which a miscompile that happens to agree with one driver ships as a "known driver defect" (ADR-0007 principle 2), and it quietly widens agent authority past the fix-attempts row, which sends every unresolved mismatch to a per-case ADR under ADR-0017. Fix: the action becomes "a per-case ADR under ADR-0017 decision 2 that shows why the module is correct (spec citation plus a minimal repro); until then the program counts as unsupported, not passing, on the disagreeing device; upstream reporting stays Lumina's (external action)".
- "RFC acceptance: blocking finding after 3 passes → per-case ADR": consistent with ADR-0017, provided the per-case ADR cannot accept the RFC with the finding open (CONSTITUTION 6.2 stands). Say so in one clause.
- "Kernel size", "CI time", "Usage" (numbers given), "Missing CI", "Maintenance", "Constitution" (needs-human) are consistent with ADR-0017's exclusions. No other widening found.

## (4) Zero dependencies (2.1) — upheld

- `spirv-val` and lavapipe as test oracles: CONSTITUTION 2.5 ("Official tools are oracles, not dependencies"); neither is linked or shipped. Fine. The test-only Rust host over hand-written FFI is test code like the Node.js host (2c). Fine.
- Linking `libvulkan.so.1` in a shipped Onuri program is a reading of 2.1 and is reserved (ADR-0017 exclusions). The ADR leaves it to Lumina and does not count 5d until she confirms. Correct. Proceeding with 5b/5c meanwhile follows the ADR-0010 decision 10 precedent. Note: "Lumina's design note (outside the repository)" is not a citable source under CONSTITUTION 5.4 and should be presented as context, not evidence.
- The `cg-x64` dynamic executable form does not conflict with anything decided: RFC-0011 §4.6 already decides "SysV AMD64 on cg-x64 if needed" and "Imports are dynamic (DT_NEEDED, .dynsym, PLT/GOT)"; ADR-0004's "static ELF, no libc" and server VALUES' "one static binary" are the stage-1 deliverable and a preference, not an S1–S8 hard constraint; the ADR requires import-free programs to stay byte-identical, with a test. The reading of RFC-0010 §3.2 (lane work in a maintained backend treated like core work) is an RFC reading, reversible, and marked (agent). Fine. See the security line for the hardening requirement.

## (5) Decided by the ADR but belonging to Lumina — none beyond the attribution gaps

The opening and the 2.1 reading are correctly hers. Gap A (Web to maintenance attribution) and the agents-per-lane amendment (section 2 above) are the only places where the ADR states a Lumina-level number or consequence without marking it for her confirmation. Neither is ground 1.

## Minimal changes that would make it uphold

1. **Exactness rule (decision 5):** list the operations it covers (`fadd fsub fmul fneg`, comparisons, `fcvt`: all "correctly rounded" in Vulkan). For `fdiv` (and anything inheriting from it), choose one: (a) `cg-spirv` emits a correctly-rounded division sequence and the oracle stays bit-exact; or (b) `fdiv` under `cap(gpu)` is `unsupported_spirv` until RFC-A decides; or (c) results through `fdiv` are compared within the Vulkan bound (2.5 ULP) and the ADR says so. Require `cg-spirv` to declare `SignedZeroInfNanPreserve` and `DenormPreserve` (f32) when the device reports the feature bits, and define the `irsmith` gpu profile's float comparison (integers exact; floats either excluded from the first profile, or compared with NaN canonicalised and denormal operands excluded); cite the Vulkan appendix.
2. **Driver disagreement row:** action = per-case ADR under ADR-0017 decision 2 with a spec citation and repro; the program counts as unsupported, not passing, on the disagreeing device until then; upstream report is Lumina's.
3. **L2a:** bound 2γ·Σ|pᵢ| with pᵢ the interpreter's partials; L2a must pass on at least one of the two devices; state that L2b/L2c carry the exact check.
4. **40-session row:** "item" = a whole lettered criterion.
5. **Context / Waiting on Lumina:** name the dependency on ADR-0021's 2d reading; quote or mark (agent) the Web-to-maintenance half of decision 1; flag the agents-per-lane change as amending ADR-0010 decision 4 (Lumina's); demote the design note to context.
6. **Decision 4 (dynamic form):** one sentence requiring full RELRO (`PT_GNU_RELRO` + `DF_BIND_NOW`), no `DT_RPATH`/`DT_RUNPATH`, and an ELF-validator check that the only `DT_NEEDED` is `libvulkan.so.1`; answers the security line.

Items 1–2 are the refutation; 3–6 are corrections the same revision should carry. Read-only run: nothing was pushed or commented.
