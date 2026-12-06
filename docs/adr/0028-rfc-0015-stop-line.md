# ADR-0028: RFC-0015 after pass 3: a closed v0 device profile, mandatory defensive lowering, a mechanized gate

- **Status:** Accepted on 2026-12-07 as amended by [ADR-0046](0046-rfc-0015-security-objections.md) (the decision agent, for Lumina; CONSTITUTION 6.7). Judge run 2 did not refute the revision. The security part (decision 3, and decision 7) was routed to Lumina under ADR-0017 and came to the decision agent under ADR-0044 decision 8. ADR-0046 changes three things here: the global extent is `min(OpArrayLength, len)` (decision 2); rows (a)–(d) of RFC-0015 §12 also bind the test host (decision 3, objection 5); the second row of decision 6 and the items of decision 7 go to the decision agent, not to Lumina.
- **Date:** 2026-12-04
- **Decided by:** (agent) the coordinator, under ADR-0017 decision 2, step 1, after consulting an advisor. Text drafted by the AI/GPU lane's RFC author.
- **Judge runs:**
  1. **Refuted, ground 3** (three defects), no ground 1, with a security note. Model `claude-fable-5-1`; judge prompt `onuri-lang/harness` `agents/judge/AGENT.md@1fdd88a`; on the first version at `960aa46`. Verdict: `debates/stop-lines/0028/judge.md`.
     - **3a.** The gate's property ("if the verifier accepts") needs `check::gpu`, rules G/S, trapped mode and the zero-fill. RFC-0015 §16.3 placed all of these after acceptance, while §16.1 called the gate "test code" before it.
     - **3b.** The gate had no number (CONSTITUTION 3.3).
     - **3c.** Decision 6 row 1 had no number, and it removed the judged per-case ADR that ADR-0025 decision 7 requires, without amending it.
     - **Security note.** Row T10's out-of-binding access was skipped silently on the device, so the launch succeeded while the interpreter's run failed.

     The revision at `5c217bc` answers all three and the security note (decisions 3, 5 and 6), uses "answered" for the objections, and gives decisions 1 and 3 real revert notes. The coordinator made each choice.
  2. **Not refuted (upheld), no ground, security: none new.** Model `claude-fable-5-1`; judge prompt `onuri-lang/harness` `agents/judge/AGENT.md@1fdd88a`; on the revision at `5c217bc`; a re-check of run 1. Verdict: `debates/stop-lines/0028/judge2.md`.
     - Run 1's 3a–3c and its security note are answered. Run 1's T10 residue is answered on paper by the `extent` trap and stays routed to Lumina.
     - Its defects D1–D7 are text gaps, all fixed in this revision:
       - D1: where the `cg-spirv` half of the device leg lives;
       - D2: one PR vs one PR per step;
       - D3: a stale memory-safety sentence;
       - D4: whether gate findings count for decision 6;
       - D5: R7 and the zero-cost text vs the `extent` trap;
       - D6: harness pins;
       - D7: wording and the Amends list.
- **Routing to Lumina (ADR-0017 decision 2, step 3).** Run 1's security line was not `none`, so the case went to Lumina "before work continues". Run 1's Routing paragraph split the case (ground 3 to revision, security to Lumina), and the coordinator followed it. The coordinator's reading, that gate work may proceed on the unmerged implementation PR meanwhile, is put to her explicitly; her answer is pending (decision 7 item 3).
- **Required by:** ADR-0025 decision 7, "RFC acceptance" row ("RFC-A or RFC-B has a blocking finding after 3 adversarial passes → a per-case ADR under ADR-0017 decision 2, which decides scope or the next step. It cannot accept an RFC while a blocking finding is open (CONSTITUTION 6.2)"); CONSTITUTION 3.4
- **Amends:** RFC-0015 (PR #157), at `1356158`: §3 (R2, R4, R7), §3.1 (new), §5.2, §6.3, §6.4, §6.5, §8.3, §8.6, §9.1, §11, §12, §13, §14, §15.1, §16
- **Applies to:** PR #157

## Context

RFC-0015 (RFC-A of ADR-0025) went through three adversarial passes and one security review. The review records, as delivered to the coordinator, are `debates/rfc-0015/pass3.md` (pass 3) and `debates/rfc-0015/security-6.6.md` (the 6.6 review), with an index in `debates/rfc-0015/README.md` (CONSTITUTION 5.4):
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

This is a scope cut at a crossed stop line: CONSTITUTION 3.3 (a stop line is where "scope is cut") and ADR-0025 decision 7 (the per-case ADR "decides scope or the next step"). Under `cap(gpu)` the verifier accepts only the forms below. RFC-0015 §3.1 lists them as an explicit **instruction whitelist**: anything it does not name is `gpu_form`, including instructions IR gains later, such as `bitcast` or a pointer `select`.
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

**ADR-0007 principle 3: a recorded debt.** Some excluded forms are safe programs that a more precise checker could admit, for example a struct buffer written at `c[gid].x`, or a `copy.bytes` into an own strided range. Excluding them is principle 3's "reject now, relax later". The cut rests on the constitution and ADR-0025 decision 7, not on principle 3. ADR-0007's Consequences say the constitution wins. The debt is recorded per form in RFC-0015 §8.6 item 3, each with an issue.

To revert: restore RFC-0015's scope as it was at `1356158`, and reopen pass 3's B1–B3 as open blocking findings. That re-crosses ADR-0025 decision 7's row.

### 2. Defensive lowering is mandatory in v0

- **One access form.** `cg-spirv` uses one flat-offset access form into runtime arrays (and into one-dimensional arrays for the other spaces).
- **Whole-span guards.** Every `global`, `shared`, `constant` and private-array access, atomics included, is guarded on its whole span `[off, off + size)`, as unsigned 64-bit.
- **No elision on global memory.** Guards on `global` memory are never elided in v0, and never on the strength of the host's length or of a `bounds.check` against it. The global extent is `min(OpArrayLength, len)`: the `OpArrayLength` of the binding, cut to the length argument, which can only shrink it (amended by ADR-0046 decision 1; was "the `OpArrayLength` of the binding"). `shared`, `private` and `constant` guards may be elided only from static facts.
- **R7.** RFC-0015's R7 is amended: the guards are not zero-cost.
- **Canary probes.** Guard canary probes run per device. A disagreement makes the device unsupported for all kernels.
- **Second layer.** `robustBufferAccess` is enabled as a second layer (Context).

To revert: an ADR showing that guard elision on global memory is sound, with its own adversarial pass.

### 3. The five security objections are answered explicitly, and the hardening notes adopted

A mapping by the coordinator *answers* an objection. Closure is the security re-review's (decision 5) and Lumina's.

| Objection | Answered by |
|---|---|
| 1. elision trusting the length or a `bounds.check` | decision 2 (no elision on global; `OpArrayLength`, not the length). Also judge run 1's security line on row T10: a guard failure in an untrapped invocation records a trap of a new kind `extent` (lowest index or first-wins, as other traps), so the launch fails as the interpreter's run does, instead of succeeding silently (RFC-0015 §6.3) |
| 2. guard granularity | decision 2 (whole span, unsigned 64-bit, atomics, one flat form) and decision 1 (no `copy.bytes` or `field.addr` on `global`/`shared`) |
| 3. uninitialized private memory | decision 1 (zero-initialized `stack.alloc`) |
| 4. pointers loaded from global memory | decision 1 (closed parameter types; no pointer-typed load or store except promotable slots) |
| 5. RFC-B boundary rows | **Deferred to RFC-B (hard requirement).** RFC-0015 §12: (a) exact descriptor ranges, (b) initialized bytes, (c) trap-record isolation, reset and host validation, (d) borrows until the fence, including concurrent launches, all required of RFC-B; (e) read-back validation and (f) the code split as RFC-B duties |

The hardening notes are adopted as listed in Context (RFC-0015 §6.3, §6.5, §9.1, §13.1, §14.2).

To revert: Lumina reopens any of the five objections, or the `extent` trap; acceptance of RFC-0015 then waits on its new resolution.

### 4. Pass 3's non-blocking findings

All 11 are applied inside the profile (RFC-0015 §15.1). Item 7 (global guard elision) is answered by decision 2, which removes the elision. Item 8 (`NonPrivatePointer` on `OpCopyMemory`) only applies to `private` memory, because decision 1 excludes `copy.bytes` on `global` and `shared` memory.

To revert: none needed; these are corrections inside the profile.

### 5. A gate before pass 4: a mechanized adversary, against the real implementation

**Where it runs** (answers judge run 1, 3a). The gate runs against the code that would ship. That code is built on one implementation PR, which stays unmerged and lands only together with RFC-0015's acceptance. This respects CONSTITUTION 6.2 (nothing core merges before its RFC is accepted) and ADR-0025 decision 4 (lowering the frontend's L1/L2 output waits for acceptance). The PR holds:
- in `check::gpu`: the analysed form, uniformity, G3, the space rules, and the profile's whitelist;
- rules G and S;
- in the interpreter: the span-aware race detector, bindings, zero-fill of shared and private memory, and trapped mode (with the `extent` trap, propagation at barriers, and the step budget);
- the `cg-spirv` parts the device leg needs: trapped-mode lowering, the unelided whole-span guards with the `extent` record, `trap_phase`, the zeroing prologue, and a test host that binds, resets and reads the trap record (ADR-0027 line 43 keeps traps outside `cg-spirv`'s merged subset until RFC-A decides them; ADR-0025 decision 4);
- as test infrastructure on the same PR: `irsmith`'s `gpu` generator and the schedule-permutation mode.

"One PR" may be a stack of PRs, one per step; every PR in the stack stays unmerged and lands with acceptance (judge run 2, D1, D2).

RFC-0015 §16.1 and §16.3 now say the same: built before acceptance, merged after.

**Numbers** (answers 3b; CONSTITUTION 3.3).
- **Small-scope exhaustive:** every profile kernel of up to 6 IR instructions in the body, over the whitelist, on grids of 2 workgroups × {2, 4} invocations. The literal alphabet and the signature set are pinned and recorded.
- **Random:** at least 10,000 programs that the verifier *accepts* (as ADR-0025 5b), with the accepted count recorded.
- **Schedules:** forward, reverse and 8 random seeds per program.
- **Device leg on lavapipe:** every row P1–P9, T10, M1–M4 and T1–T6 of RFC-0015 §13.2, as hand-written profile IR. P8 is exercised by a fault-injected probe result. T5 compares trap records only.
- **Property violations: 0.**

The property: if the verifier accepts a kernel, then it has no race and no unrecorded access outside an object or binding; its result is the same under every schedule (except launches flagged `order_dependent`); and the interpreter equals lavapipe.

Then one adversarial pass 4, and a security re-review on the RFC as narrowed.

To revert: drop the gate by a new ADR.


### 6. The stop line after this ADR (answers judge run 1, 3c)

ADR-0028 **does not amend ADR-0025 decision 7.** That row governs: each blocking finding after pass 3 goes to a judged per-case ADR under ADR-0017 decision 2, which may narrow the profile.

This ADR adds a number for RFC-0015 only:

| Signal | Action |
|---|---|
| The first blocking finding inside the profile after this revision: from pass 4, the security re-review, or a rule defect the gate finds (judge run 2, D4) | A judged per-case ADR, which may narrow once more: at most **one** further narrowing for RFC-0015 |
| A second blocking finding inside the profile, or a narrowing that would break L1/L2 (RFC-0015 R5) or ADR-0003's kernel-aliasing condition | The decision agent (amended by ADR-0046 decision 8; was "Lumina") |

To revert: a new ADR with another number.


### 7. For Lumina (decided by the decision agent in ADR-0046, 2026-12-07)

All three items below are decided: item 1 by ADR-0046 decisions 1–5, items 2 and 3 by its decision 7. The text is kept as written.

1. The answers to the five security objections and the `extent` trap that answers judge run 1's security line (decision 3; CONSTITUTION 6.6). Acceptance of RFC-0015 waits on her. The gate of decision 5 does not wait, because its implementation PR stays unmerged.
2. The reading of ADR-0003's kernel-aliasing condition that RFC-0015 §14.3 already lists. It is not changed here, but decision 6 names it as a reason to escalate.

3. The coordinator's reading of ADR-0017 decision 2 step 3: gate work may proceed on the unmerged implementation PR while the case is hers (judge run 2). Pending her answer.

Nothing else here amends a decision of hers.

## Consequences

- RFC-0015 is revised in PR #157, in the same commit as this ADR.
- The implementing PRs open one issue per excluded form (RFC-0015 §8.6 item 3).
- The implementation PR of decision 5 is built before pass 4 and stays unmerged until acceptance. It may be a stack of PRs, all unmerged. It includes the `cg-spirv` parts the device leg needs, which therefore do not merge before acceptance either (ADR-0027 line 43; ADR-0025 decision 4). `irsmith`'s generator and the interpreter's schedule-permutation mode are test infrastructure on it.
- `cg-spirv` work before acceptance (ADR-0025 decision 4) already stays inside the profile.

Dissent: none recorded.
