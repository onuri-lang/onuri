# ADR-0028: RFC-0015 after pass 3: a closed v0 device profile, mandatory defensive lowering, a mechanized gate

- **Status:** Proposed. The ADR-0017 judge run is pending. The security part (decision 3, and decision 7 item 1) goes to Lumina (ADR-0017 decision 2: "A security objection goes to Lumina").
- **Date:** 2026-12-04
- **Decided by:** (agent) the coordinator, under ADR-0017 decision 2, step 1, after consulting an advisor. Text drafted by the AI/GPU lane's RFC author.
- **Judge runs:** none yet. The judge writes its verdict to `debates/stop-lines/0028/judge.md`, and this header then names the model, the judge prompt's commit and the verdict.
- **Required by:** ADR-0025 decision 7, "RFC acceptance" row ("RFC-A or RFC-B has a blocking finding after 3 adversarial passes → a per-case ADR under ADR-0017 decision 2, which decides scope or the next step. It cannot accept an RFC while a blocking finding is open (CONSTITUTION 6.2)"); CONSTITUTION 3.4
- **Amends:** RFC-0015 (PR #157), at `1356158`: §3.1 (new), §5.2, §6.3, §8.3, §8.6, §11, §12, §13, §14, §15.1, §16
- **Applies to:** PR #157

## Context

RFC-0015 (RFC-A of ADR-0025) went through three adversarial passes and one security review:
- **Pass 1** (`6c89226`): 5 blocking findings, applied.
- **Pass 2** (`0c507e7`): 4 new blocking findings, applied.
- **Pass 3** (`1356158`): 3 new blocking findings and 11 non-blocking ones:
  - **B1:** an `atomic.store` racing with a commuting `atomic.rmw` on one location was not flagged `order_dependent`;
  - **B2:** an `elem.addr` below a `field.addr` can run past its inner range. The interpreter's flattened slots and SPIR-V's per-dimension access chains then address different elements;
  - **B3:** the index classification ignored `copy.bytes` spans.
- **Security review** (CONSTITUTION 6.6): 5 objections:
  1. the extent-guard elision on global memory trusted the length argument or a `bounds.check` against it;
  2. guard granularity: the whole span `[off, off+n)`, `copy.bytes`, atomics, 64-bit and unsigned offsets, per-dimension access;
  3. uninitialized private memory (the LeftoverLocals class, CVE-2023-4969; background);
  4. pointers loaded from global memory into kernels;
  5. missing RFC-B boundary rows: exact descriptor ranges, initialized bytes, trap-record isolation, reset and host validation, borrows until the fence including concurrent launches; read-back validation and the code split as RFC-B duties.

  It also gave hardening notes:
  - non-termination as a known denial of service, with device loss as a `Result`;
  - `OpAtomicLoad` for `trap_phase`;
  - the prologue barrier is not a phase;
  - a single-attempt compare-exchange;
  - phase-counter wrap;
  - the `trap_phase` word in the 16 KiB limit;
  - outbound leftovers;
  - guard canary probes per device, and `robustBufferAccess` as a second layer;
  - wider division probes.

**The pattern** (the advisor's reading, which the coordinator adopts). Each pass's blockers sat where an open IR surface met closed, pattern-based rules: `field.addr` chains, `copy.bytes` spans, atomic kinds, pointer-typed memory. Each fix closed the reported form, and the next pass found an adjacent form. Another round of patching would repeat this.

**What the litmus programs need.** The author compiled L1 (candidates A, B, C), L2 and every kernel variant in `interp/tests/gpu_l1.rs` and `gpu_l2.rs` on `main` at `6aa5cf0` (a scratch program over `front::compile_with`, which also covers candidate B, which `oir dump` cannot select). In every kernel:
- there is no `field.addr`, `copy.bytes`, `atomic.load`, `atomic.store`, `inttoptr` or volatile access;
- the parameters are `ptr<f32>` with `u32` lengths, and `u32` scalars;
- the one atomic is L2's `atomic.rmw add`, with an unused result;
- private slots are scalars.

So a profile that excludes the open forms costs L1 and L2 nothing.

**Vulkan.** `robustBufferAccess` is a required feature: "If Vulkan 1.0 is supported, robustBufferAccess must be supported if VK_KHR_portability_subset is not advertised". That is the Vulkan Specification, chapter "Features", section "Feature Requirements" (docs.vulkan.org/spec/latest/chapters/features.html, read 2026-12-04), which states it for "all Vulkan graphics implementations".

## Decision

### 1. Scope: a closed v0 device profile

Under `cap(gpu)` the verifier accepts only:
- **Kernel parameters:** scalars, and pointers `ptr<S, global>` to a scalar element type `S`, each with its `u32` length.
- **Pointers in memory:** no pointer-typed `load` or `store`, except through promotable private slots.
- **Address arithmetic:** on `global` and `shared` memory, `elem.addr` only; no `field.addr` in v0.
- **Inner indices:** every index into a fixed-size inner dimension is a constant in range, or is dominated by a `bounds.check` on that dimension.
- **Bulk copies:** no `copy.bytes` on `global` or `shared` memory.
- **Atomics:**
  - only commuting `atomic.rmw` (`add` in IR v0), with its result unused, and one operation kind per object per phase;
  - no `atomic.load`, `atomic.store` or `atomic.cmpxchg` under `cap(gpu)`;
  - float `add` stays flagged `order_dependent` and is used by L2a only.
- **Private memory:** zero-initialized, on the interpreter and the device.

Everything else is a named error (`gpu_form` from the verifier, or `unsupported_spirv`), with an issue and an open item in RFC-0015 §8.6.

RFC-0015 §5.2 (b), R4, attack T10 and §13.1 are restated so they claim no more than this: "IR from any producer is either rejected by the profile or the rules hold for it".

**ADR-0007 principle 3.** Principle 3 asks for precision "when code is actually safe but a checker cannot tell". The excluded forms are a *capability gap*: the RFC has no rule yet that says when they are safe, such as a span guard for `field.addr`, span classification for `copy.bytes`, or an oracle for atomic reads. They are not code that is safe and that an imprecise checker rejects. The RFC already treats such gaps this way: `fdiv` was `unsupported_spirv` until a correct sequence existed (ADR-0025 decision 5), `f64` stays `unsupported_spirv` (RFC-0015 §10.2), and the ticket pattern is rejected (attack R31).

To revert: re-admit a form by an RFC-0015 amendment with its own adversarial pass.

### 2. Defensive lowering is mandatory in v0

- **One access form.** `cg-spirv` uses one flat-offset access form into runtime arrays (and into one-dimensional arrays for the other spaces).
- **Whole-span guards.** Every `global`, `shared`, `constant` and private-array access, atomics included, is guarded on its whole span `[off, off + size)`, as unsigned 64-bit.
- **No elision on global memory.** Guards on `global` memory are never elided in v0, and never on the strength of the host's length or of a `bounds.check` against it. The global extent is the `OpArrayLength` of the binding. `shared`, `private` and `constant` guards may be elided only from static facts.
- **R7.** RFC-0015's R7 is amended: the guards are not zero-cost.
- **Canary probes.** Guard canary probes run per device. A disagreement makes the device unsupported for all kernels.
- **Second layer.** `robustBufferAccess` is enabled as a second layer (Context).

To revert: an ADR showing that guard elision on global memory is sound, with its own adversarial pass.

### 3. The five security objections are closed explicitly, and the hardening notes adopted

| Objection | Closed by |
|---|---|
| 1. elision trusting the length or a `bounds.check` | decision 2 (no elision on global; `OpArrayLength`, not the length) |
| 2. guard granularity | decision 2 (whole span, unsigned 64-bit, atomics, one flat form) and decision 1 (no `copy.bytes` or `field.addr` on `global`/`shared`) |
| 3. uninitialized private memory | decision 1 (zero-initialized `stack.alloc`) |
| 4. pointers loaded from global memory | decision 1 (closed parameter types; no pointer-typed load or store except promotable slots) |
| 5. RFC-B boundary rows | RFC-0015 §12: (a) exact descriptor ranges, (b) initialized bytes, (c) trap-record isolation, reset and host validation, (d) borrows until the fence, including concurrent launches, all required of RFC-B; (e) read-back validation and (f) the code split as RFC-B duties |

The hardening notes are adopted as listed in Context (RFC-0015 §6.3, §6.5, §9.1, §13.1, §14.2).

To revert: by Lumina, who decides the security part.

### 4. Pass 3's non-blocking findings

All 11 are applied inside the profile (RFC-0015 §15.1). Item 7 (global guard elision) is answered by decision 2, which removes the elision. Item 8 (`NonPrivatePointer` on `OpCopyMemory`) only applies to `private` memory, because decision 1 excludes `copy.bytes` on `global` and `shared` memory.

To revert: none needed; these are corrections inside the profile.

### 5. A gate before pass 4: a mechanized adversary

- **Generator:** the `irsmith` `gpu` profile, small-scope exhaustive and random, on 2 workgroups × 2–4 invocations.
- **Interpreter:** a schedule-permutation mode (forward, reverse, random), with outputs compared across schedules, and a span-aware exact race detector.
- **Device:** a lavapipe differential on hand-written profile IR.
- **Property:** if the verifier accepts a kernel, then it has no race and no out-of-bounds access, its result is the same under every schedule, and the interpreter equals lavapipe.

Zero failures are required. Then one adversarial pass 4, and a security re-review limited to the profile (RFC-0015 §16.1).

To revert: drop the gate by a new ADR.

### 6. The new stop line

| Signal | Action |
|---|---|
| A blocking finding in pass 4, inside the profile | Narrow the profile again |
| The narrowing would break L1/L2 (RFC-0015 R5) or ADR-0003's kernel-aliasing condition | Lumina |

To revert: a new ADR with another line.

### 7. For Lumina

1. The resolutions of the five security objections (decision 3; CONSTITUTION 6.6). Acceptance of RFC-0015 waits on her; the gate of decision 5 does not.
2. The reading of ADR-0003's kernel-aliasing condition that RFC-0015 §14.3 already lists. It is not changed here, but decision 6 names it as a reason to escalate.

Nothing else here amends a decision of hers.

## Consequences

- RFC-0015 is revised in PR #157, in the same commit as this ADR.
- The implementing PRs open one issue per excluded form (RFC-0015 §8.6 item 3).
- `irsmith` gains the generator of decision 5 before pass 4, and the interpreter gains its schedule-permutation mode as test infrastructure.
- `cg-spirv` work before acceptance (ADR-0025 decision 4) already stays inside the profile.

Dissent: none recorded.
