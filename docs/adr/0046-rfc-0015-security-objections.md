# ADR-0046: RFC-0015: the five security objections and ADR-0028, decided

- **Status:** Accepted on merge (takes effect when ADR-0044 is on `main`)
- **Date:** 2026-12-07
- **Decided by:** the decision agent (for Lumina), under CONSTITUTION 6.7 and ADR-0044 decision 2, rules 3 and 4
- **Applies to:** PR #157 (RFC-0015 device code, ADR-0028); pushed to that branch as `3eda42f`
- **Amends:** ADR-0028 (status; decisions 2, 3, 6, 7); RFC-0015 §6.3, §12, §13.2 (row T10b), §14.2 item 6, §14.3, §16.2
- **Sources:** `debates/rfc-0015/security-6.6.md`, `docs/adr/0028-rfc-0015-stop-line.md`, `rfcs/0015-device-code.md`, all at `461d809` on `rfc/device-code`

## Context

The security review of RFC-0015 (CONSTITUTION 6.6) raised five objections, "each fixable with a small text change", and six hardening notes. ADR-0028 mapped each objection to an answer in the RFC and held the result for Lumina, because ADR-0017 kept security objections with her. ADR-0044 decision 8 brings them to the decision agent. Lumina's instruction for this class: safety first, accept the cost; measure it and win it back later by precision (ADR-0044, answer 1).

None of the five is shown by a reproducer: nothing of RFC-0015 is implemented. Each is a design objection, so each is the decision agent's to decide (CONSTITUTION 6.7). All five ask for more hardening, and none conflicts with L1 or L2 (ADR-0028 Context: every litmus kernel fits the closed profile unchanged).

## Decision

### 1. Objection 1 (guard elision that trusts the length): upheld; the extent is `min(OpArrayLength, len)`

- Guards on `global` memory are never elided in v0, and never on any fact about the length argument or a `bounds.check` against it (RFC-0015 §6.3, as ADR-0028 decision 2 wrote).
- **Changed here:** the guard's extent is `min(OpArrayLength, len)`, computed once per buffer at kernel entry. ADR-0028 used `OpArrayLength` alone. The review asked for the minimum, in these words: "Guards may only be merged, as `ext = min(OpArrayLength, len)`".
- Why the change: the interpreter's binding is `[ptr, ptr + len)` (RFC-0015 §11). With `OpArrayLength` alone, the device's extent equals that binding only if the host bound exactly the slice, which is RFC-B's row (a) and does not exist yet. A store between `len` and the bound range would then succeed on the device and trap on the interpreter: a silently different result. The minimum removes the dependence. The length can only shrink the extent, so nothing is trusted from the host.
- A guard failure in an untrapped invocation records an `extent` trap (ADR-0028 decision 3). Confirmed. New attack row T10b pins the case above.

Cost: one compare and select per buffer per invocation at entry, and an unelided compare per `global` access. Not measured: nothing is implemented. **The implementing PR records L1's GFLOPS at 1024³ on the GTX 1050 Ti with the guards and with a test-only build without them**, in the device record of ADR-0025 decision 8. Winning it back is ADR-0028 decision 2's revert path: an ADR that shows an elision sound, with its own adversarial pass.

To revert: restore "the extent is `OpArrayLength`" in RFC-0015 §6.3 and ADR-0028 decision 2, and remove row T10b. RFC-B's row (a) then carries the equality again.

### 2. Objection 2 (guard granularity): upheld as answered

Whole-span unsigned 64-bit guards on every access including atomics; one flat-offset access form; `copy.bytes` and `field.addr` on `global` and `shared` memory outside the profile (RFC-0015 §3.1, §6.3). The four cases (a)–(d) of the objection are each covered: (a) by the flat form and checked inner indices, (b) by the unsigned 64-bit compare, (c) by the whole span and the exclusion of `copy.bytes`, (d) by guarding atomics.

Cost: the excluded forms are safe programs a sharper checker could admit (a struct buffer written at `c[gid].x`). That is a debt under ADR-0007 principle 3, recorded per form in RFC-0015 §8.6 item 3 with an issue each.

To revert: readmit a form by an RFC amendment with its own adversarial pass.

### 3. Objection 3 (uninitialized private memory): upheld as answered

`stack.alloc` under `cap(gpu)` starts zeroed on the interpreter and the device. `main` already gives every `stack.alloc` array an `OpConstantNull` initializer (ADR-0039 decision 1); RFC-0015 makes the zero a rule that kernels may rely on.

Cost: a zero fill per private array per invocation. Recorded with decision 1's measurement.

To revert: a definite-initialization verifier rule in its place (the review's alternative), by RFC amendment.

### 4. Objection 4 (pointers loaded from memory): upheld as answered

Kernel parameters are scalars and `ptr<S, global>` to a scalar `S` with a `u32` length. No pointer-typed load or store except through a promotable private slot (RFC-0015 §3.1).

Cost: no buffer of structs and no nested slices in v0 (the same debt list as decision 2).

To revert: by RFC amendment with an adversarial pass.

### 5. Objection 5 (RFC-B boundary rows): upheld, and they bind the test host now

- Rows (a)–(d) are required of RFC-B, which cannot be accepted without them; (e) and (f) are its duties (RFC-0015 §12).
- **Changed here:** the review said RFC-B must enforce these "before the first launch". The first host that launches a kernel is the test-only host of `cg-spirv/tests`, which exists today (ADR-0027 decision 7). So rows (a)–(d) bind it from RFC-0015's implementation PR on: exact descriptor ranges, zero-filled fresh buffers, a trap record with its own binding that is reset and validated, and no reuse of a buffer before the fence. A test checks each.

Cost: test-host work in the implementation PR; no cost in a shipped program.

To revert: remove the paragraph "The test host is the first launch" from RFC-0015 §12; the rows then bind RFC-B only.

### 6. The hardening notes

Adopted as ADR-0028 decision 3 lists them. One is decided separately:

- **Outbound leftovers** (note 4: data an Onuri kernel leaves in shared or private memory for later work on the device). Zeroing at kernel exit stays **open for v0** (RFC-0015 §14.2 item 6). It needs one more barrier after the last phase, and trapped invocations must still reach it; that is new surface in the part of the RFC where every pass so far found its blocking findings.
- In its place, a probe: the device record gains a **leftover probe**, run by the test host. An Onuri kernel fills its shared and private memory with a pattern; then a hand-written listener module (test code) reads its own uninitialized memory. If the listener reads the pattern on a device, that is a hole shown by a reproducer. Zeroing at exit then becomes mandatory on that device before any kernel counts as supported there (CONSTITUTION 6.7).
- Why not zero now, given "safety first": no reproducer exists on either device of ADR-0025, and the listener is a foreign program, which RFC-0015 §13.1 puts outside the threat model. The probe turns the open question into a measurement on each device.
- **Non-termination** (note 1) stays an accepted, documented denial of service: termination is undecidable; device loss is a `Result` (RFC-0015 §13.1).

To revert: make exit zeroing part of the profile by RFC amendment; the probe then becomes its test.

### 7. ADR-0028 is accepted; the three items it held for Lumina

ADR-0028 is Accepted as amended by decisions 1 and 5. Judge run 2 did not refute its revision (`debates/stop-lines/0028/judge2.md`).

1. **The answers to the five objections and the `extent` trap:** decisions 1–5.
2. **ADR-0003's kernel-aliasing condition** is met by a third means, a static rule on IR (RFC-0015 §8). Confirmed. ADR-0003 named two means for one goal, data-race freedom in safe code. A static rule gives an agent a compile error where the two named means give a view type to learn or an `unsafe` block to get right, so it serves "agents write it correctly" best. The confirmation holds only if the gate of ADR-0028 decision 5 reports zero violations: pass 3 found two of its three blocking findings in this rule (B1, B3).
3. **Gate work proceeds** on the unmerged implementation PR. Confirmed: nothing merges and nothing is accepted before the passes (CONSTITUTION 6.2).
4. **`f64` stays `unsupported_spirv`** (RFC-0015 §10.2, §14.3 item 2). Confirmed: a refusal is safe, and the Vulkan appendix promises only single-precision accuracy for double.

To revert: reopen an item by a `decision-needed` request; acceptance of RFC-0015 then waits on it.

### 8. Escalations in ADR-0028 decision 6 go to the decision agent

"A second blocking finding inside the profile, or a narrowing that would break L1/L2 or ADR-0003's kernel-aliasing condition" came to Lumina. It comes to the decision agent (ADR-0044 decision 8). The limit of one further narrowing stays.

To revert: none needed beyond ADR-0044's.

## What RFC-0015 still needs before acceptance

This ADR does not accept RFC-0015. In order:
1. the mechanized gate of ADR-0028 decision 5 against the unmerged implementation, with zero property violations, including rows T10b and the test-host rows of decision 5;
2. adversarial pass 4 on the text at `3eda42f` or later;
3. a security re-review of the same text. It checks decisions 1–6 for a reproducer; a hole it shows is blocked, whatever this ADR says;
4. the domain reviews RFC-0015 §15 asks for (embedded, server, Android, AI/GPU; Web advisory), which have not run;
5. then the accepting ADR, by the decision agent.

## Consequences

- PR #157 carries the amended RFC and ADR-0028 (`3eda42f`). It stays a draft until step 5.
- Criteria 5c (`f32` L1 and L2) and 5e stay blocked on RFC-0015. Nothing in this ADR shortens that; safety was put before progress here, as answer 1 says.
- Measurements owed: decision 1's GFLOPS pair; decision 6's leftover probe on both devices.

Dissent: none recorded. The security reviewer's wording was followed where ADR-0028 departed from it (decision 1).

## To revert

Mark this ADR superseded and restore RFC-0015 and ADR-0028 to `461d809`. The five objections are then open again and acceptance waits on a new decision.
