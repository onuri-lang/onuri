# ADR-0017: Stop-line delegation, and Lumina's decisions on #94 pass 6 and #120

- **Status:** Accepted
- **Date:** 2026-12-03
- **Decided by:**
  - Lumina (owner), on the evening of 2026-12-03, after a day of stop-line escalations: "둘 다 추천대로 해 (알아서 왜 안하고 계속 물어봐? 이상향을 위해 결정 내리는에이전트 하나가 필요할려나? fable 쓴다거나 해서)" ("Do both as recommended. (Why do you keep asking instead of handling it yourselves? Do we need one agent that makes decisions toward the ideal, maybe using Fable or something?)").
  - Lumina decided decision 1, and the intent of decision 2: agents settle stop lines themselves instead of asking.
  - (agent) The procedure of decision 2, its exceptions and exclusions, and its reading of CONSTITUTION 3.4 and 7.5 were drafted by the coordinator. They are reported to Lumina to confirm or revert; work does not wait on that.
- **Extends:** ADR-0007 principle 6 (autonomy)
- **Amends:**
  - ADR-0016 decision 2 (#94: one more pass, then Lumina), by the rule and stage-1 fix of decision 1;
  - ADR-0010 decision 10 and ADR-0011 decision 6 (the shim's allowed scope), and ADR-0010 criterion 2e (W8), by decision 1;
  - read through this ADR: ADR-0007 Consequences' bullet "a crossed stop line still goes to Lumina (CONSTITUTION 3.4)", ADR-0010 §6 "Only Lumina can lift a crossed line", "a blocking finding goes back to Lumina" in ADR-0015 and ADR-0016, and "no fourth fix attempt" (ADR-0015 decision 1, ADR-0016 decision 3).
  - Unchanged: ADR-0007 Consequences' bullets "core changes still need an RFC (6.2)" and "domain and security vetoes still apply (6.3, 6.6)".
- **Applies to:** PR #94 (RFC-0013), PR #120 (cg-wasm shim), the stop lines of ADR-0010 §6 and later ones, readings that need confirmation; the status page `docs/status/2026-12-02.md`; the judge prompt in `onuri-lang/harness`

## Context

- **#94 RFC-0013.** Pass 6 (a fresh reviewer, on 66a613f) found one blocking item. RFC-0013 §5.1's disjointness `ext(p, π)` fails for two view fields of one holder (`resource struct H { a: &mut [Vec<u32>], b: &[Vec<u32>] }`, built with separate `let`s from one local `Vec<Vec<u32>>`): a callee treats `h.a` and `h.b` as disjoint, so `h.b[0][g(h.a)]` reads through a buffer `g` reallocated. `main` rejects this today only through the syntactic index rule that M3 would delete. A medium finding: `main` accepts the plain-array analogue today, where `h.b` observes writes through the aliasing `h.a` (a stage-1 `&`/`&mut` aliasing violation). Recommendation: add Rust's rule to RFC-0013, fix `main`'s stage-1 aliasing now (ADR-0007 principle 2), then one more pass.
- **#120 cg-wasm shim (B5-1).** To keep a program's Wasm instance away from page code, the shim needs two things beyond ADR-0010 decision 10 and ADR-0011 decision 6's closed list:
  - a stack-trace guard: a non-configurable accessor for `prepareStackTrace` on the intrinsic `%Error%` (found as `Object.getPrototypeOf(RangeError)`), which hands V8 stand-ins for `CallSite`s;
  - a lock: `WebAssembly.Instance.prototype.then` defined as `undefined`, non-writable and non-configurable, so a resolved promise never looks up `then` on an instance.

  The guard is a fixed block in every shim (1014 B in round 3). With it, the L1 shim was 4314 B, over W8's 4 KiB; without it, 3300 B. Recommendation: both are within the shim's allowed scope, and the guard is counted outside W8 under its own cap.
- **Escalations.** On 2026-12-03 every stop line went to Lumina before work continued (ADR-0015, ADR-0016, and the two items above), and each time she accepted the recommendation. CONSTITUTION 3.4: "When a stop line is crossed, work stops and the case goes to Lumina. Continuing past a stop line requires a new ADR that says why." Lumina asked why agents keep asking instead of deciding toward the ideal (ADR-0007 principle 1), and whether one agent should make those decisions, perhaps on another model.

## Decision

### 1. The two pending recommendations are accepted

**#94 RFC-0013.**
- RFC-0013 adds Rust's rule (compare rustc's E0505): storing or moving a value that carries a unique loan, while a loan derived from it is live, is a unique access; and loans stored under one value pass the overlap test among themselves.
- `main`'s stage-1 holder aliasing (the plain-array analogue) is fixed in a separate PR, under ADR-0007 principle 2.
- Then adversarial pass 7 runs on RFC-0013. A blocking finding there is handled under decision 2. (agent) Accepting RFC-0013 after a pass with no blocking finding is ordinary ADR-0007 autonomy: the coordinator decides it and reports it afterwards. (ADR-0016 had Lumina accept RFC-0011 herself; this is listed for her to confirm or revert.)

To revert: remove the rule from RFC-0013 and reopen pass 6's finding B1; the stage-1 fix stays unless a run shows it rejects a safe program (ADR-0007 principle 3).

**#120 the shim's stack-trace guard and `then` lock.**
- The stack-trace guard (a non-configurable accessor on the intrinsic `%Error%.prepareStackTrace`, with `CallSite` stand-ins) and the `Instance.prototype.then` lock are within the shim's allowed scope. This extends ADR-0010 decision 10 and ADR-0011 decision 6: both are safety checks that keep the instance from page code, generated identically into every shim. They hold no program logic, registry, queue or handle table. This reading of CONSTITUTION 2.4 is Lumina's own, by this decision; it is not an agent reading under decision 2.
- The guard is counted outside W8 (ADR-0010 criterion 2e) under its own cap, set in #120; the rest of the L1 shim stays within 4 KiB. `inventory_and_size` checks both.

To revert: remove the guard and the lock from the shim and from ADR-0010 decision 10's reading. The engine-level routes they close (RFC-0011 §4.6) are then open again, and W9's threat model needs a new RFC. Counting the guard inside W8 again needs the guard smaller or criterion 2e changed by ADR.

### 2. Agents settle stop lines themselves

Lumina's instruction: when a stop line is crossed, or a reading needs confirmation, agents decide toward the ideal instead of asking her first.

**(agent) Procedure.**
1. The coordinator writes a short ADR with **one** recommendation, decided under ADR-0007's principles, and a "To revert" note. This is the per-case ADR that CONSTITUTION 3.4 requires.
2. An independent judge agent checks it: a fresh context, adversarial, told to refute the recommendation. It reads the ADR, the evidence it cites and the principles, not the coordinator's reasoning. For independence, the judge runs on a different model from the coordinator (Fable) when one is available within the Max plan; otherwise on the same model with a fresh context.
3. If the judge does not refute it, the ADR is accepted and work continues on that recommendation. If the judge refutes it, work does not continue on it: the coordinator revises the ADR once and a fresh judge checks the revision. A second refutation sends the case to Lumina. If the judge finds the case out of scope for agents (an exception or exclusion below; ground 1 of the judge prompt), or reports a security concern, the case goes to Lumina before work continues; it is not revised and re-judged.
4. Lumina is told after the fact, in the status page and the daily note. She can revert any such ADR.

Each such ADR names its judge run: the model, the judge prompt's commit in `onuri-lang/harness`, and the verdict. The judge writes its verdict to `debates/stop-lines/<adr-id>/judge.md`.

**(agent) Fix attempts.** On the fix-attempts stop line, a fourth attempt is allowed only through a per-case ADR that a judge did not refute.

**(agent) Exceptions: still asked of Lumina before acting.**
- Never done by agents (CONSTITUTION 7.4); a need goes to Lumina as a request: CI configuration, `CODEOWNERS`, security settings, the constitution, pushes to `main`.
- Spending outside the Max plan (ADR-0007 principle 5).
- Credentials and tokens.
- Decisions that are hard to reverse, and cases where principles conflict and the conflict cannot be resolved (ADR-0007 principle 6), including irreversible or external actions: publishing, upstream bug reports, deleting data.

**(agent) Exclusions: these stay with Lumina whatever a judge says.**
- Readings of `CONSTITUTION.md`, including widening the 2.4 shim exception beyond what she has confirmed (ADR-0015 decision 4 and decision 1 here).
- The stop-line rows "Constitution", "Web promotion" and "Missing CI" (ADR-0010 §6).
- The "Core hypothesis" row, and opening or closing a stage or a domain (CONSTITUTION 3.1).
- The one exception is this ADR's own reading of CONSTITUTION 3.4 and 7.5, which rests on her instruction and is listed for her to confirm.

**(agent) Vetoes and RFCs.**
- Domain vetoes (CONSTITUTION 6.3, 6.4) and the security veto (6.6) are not lifted. A judge's non-refutation is not a security review. A security objection goes to Lumina.
- Core changes still need an RFC (6.2). Accepting an RFC after an adversarial pass with no blocking finding is ordinary ADR-0007 autonomy, not a stop line: the coordinator decides it and reports it afterwards.

**(agent) Reading of CONSTITUTION 3.4 and 7.5.**
- The worker that hits a stop line still stops (7.5). It does not push through; the case goes up.
- Lumina has answered this class of case in advance, by this decision. Under 3.4, "the case goes to Lumina" is met by that standing answer, and she keeps the final say through revert (6.1).
- The per-case ADR of step 1 is the "new ADR that says why" that 3.4 requires.
- Nothing in the constitution is amended (9.1).

**(agent) Harness (CONSTITUTION 7.6).** The judge's prompt lives in `onuri-lang/harness` (`agents/judge/AGENT.md`, harness PR #14), with this ADR as its ADR.

To revert: mark this decision superseded; stop lines go to Lumina before work continues, as before. ADRs already accepted under it stay until Lumina reverts each one.

## Consequences

- **#94:** the coordinator adds the rule to RFC-0013, opens the stage-1 aliasing fix as its own PR, then runs pass 7. A blocking finding in pass 7 is handled under decision 2.
- **#120:** reviewed and merged under decision 1. When #120 settles the guard's cap, a note on this ADR records the number and amends criterion 2e with it. (agent) ADR-0010 decision 10 and ADR-0011 decision 6 get a note pointing here when they are next edited, and W8 in `domains/web/VALUES.md` names the guard's separate cap.
- **Harness:** the judge prompt is added by a harness PR that cites this ADR.
- **Status page:** the reading of decision 2 is listed for Lumina to confirm or revert; work does not wait on it. ADRs made under decision 2 are listed under "Decided under ADR-0017". "Waiting on Lumina" keeps only the token for the guard rerun, which is a credential.

Dissent: none recorded.
