# ADR-0017: Stop-line delegation, and Lumina's decisions on #94 pass 6 and #120

- **Status:** Accepted
- **Date:** 2026-12-03
- **Decided by:** Lumina (owner), on the evening of 2026-12-03, after a day of stop-line escalations: "둘 다 추천대로 해 (알아서 왜 안하고 계속 물어봐? 이상향을 위해 결정 내리는 에이전트 하나가 필요할려나?)" ("Do both as recommended. (Why do you keep asking instead of handling it yourselves? Do we need one agent that makes decisions toward the ideal?)"). Decision 1 is her acceptance of the two pending recommendations. Decision 2 is her standing instruction; its procedure is hers as relayed by the coordinator, and details agents added are marked "(agent)".
- **Amends:** ADR-0016 decision 2 (#94: one more pass, then Lumina), by adding the rule and the stage-1 fix of decision 1; ADR-0010 decision 10 and ADR-0011 decision 6 (the shim's allowed scope), by decision 1; ADR-0007 principle 6 and ADR-0015/ADR-0016's "a blocking finding goes back to Lumina", by decision 2
- **Applies to:** PR #94 (RFC-0013), PR #120 (cg-wasm shim), every stop line of ADR-0010 §6 and every reading that needs confirmation; the status page `docs/status/2026-12-02.md`

## Context

- **#94 RFC-0013.** Pass 6 (a fresh reviewer, on 66a613f) found one blocking item. RFC-0013 §5.1's disjointness `ext(p, π)` fails for two view fields of one holder (`resource struct H { a: &mut [Vec<u32>], b: &[Vec<u32>] }`, built with separate `let`s from one local `Vec<Vec<u32>>`): a callee treats `h.a` and `h.b` as disjoint, so `h.b[0][g(h.a)]` reads through a buffer `g` reallocated. `main` rejects this today only through the syntactic index rule that M3 would delete. A medium finding: `main` accepts the plain-array analogue today, where `h.b` observes writes through the aliasing `h.a` (a stage-1 `&`/`&mut` aliasing violation). Recommendation: add Rust's rule to RFC-0013, fix `main`'s stage-1 aliasing now (ADR-0007 principle 2), then one more pass.
- **#120 cg-wasm shim (B5-1).** To keep a program's Wasm instance away from page code, the shim needs two things beyond ADR-0010 decision 10 and ADR-0011 decision 6's closed list:
  - a stack-trace guard: a non-configurable accessor for `prepareStackTrace` on the intrinsic `%Error%` (found as `Object.getPrototypeOf(RangeError)`), which hands V8 stand-ins for `CallSite`s;
  - a lock: `WebAssembly.Instance.prototype.then` defined as `undefined`, non-writable and non-configurable, so a resolved promise never looks up `then` on an instance.

  The guard is a fixed block of 1014 B in every shim. With it, the L1 shim is 4314 B, over W8's 4 KiB; without it, 3300 B. Recommendation: both are within the shim's allowed scope, and the guard is counted outside W8 under its own cap, set in #120 (1 KiB in round 3, being re-sized after browser fixes).
- **Escalations.** On 2026-12-03 every stop line went to Lumina before work continued (ADR-0015, ADR-0016, and the two items above), and each time she accepted the recommendation. CONSTITUTION 3.4 says: "When a stop line is crossed, work stops and the case goes to Lumina. Continuing past a stop line requires a new ADR that says why." Lumina asked why agents keep asking instead of deciding toward the ideal (ADR-0007 principle 1).

## Decision

### 1. The two pending recommendations are accepted

**#94 RFC-0013.**
- RFC-0013 adds Rust's rule: storing or moving a value that carries a unique loan, while a loan derived from it is live, is a unique access; and loans stored under one value pass the overlap test among themselves.
- `main`'s stage-1 holder aliasing (the plain-array analogue) is fixed in a separate PR, under ADR-0007 principle 2.
- Then adversarial pass 7 runs on RFC-0013. What happens on a blocking finding there follows decision 2.

To revert: remove the rule from RFC-0013 and reopen pass 6's finding B1; the stage-1 fix stays unless a run shows it rejects a safe program (ADR-0007 principle 3).

**#120 the shim's stack-trace guard and `then` lock.**
- The stack-trace guard (a non-configurable accessor on the intrinsic `%Error%.prepareStackTrace`, with `CallSite` stand-ins) and the `Instance.prototype.then` lock are within the shim's allowed scope. This extends ADR-0010 decision 10 and ADR-0011 decision 6: both are safety checks that keep the instance from page code, generated identically into every shim. They hold no program logic, registry, queue or handle table.
- The guard is counted outside W8 (criterion 2e) under its own cap, set in #120; the rest of the shim stays within 4 KiB for L1. `inventory_and_size` checks both.

To revert: remove the guard and the lock from the shim and from ADR-0010 decision 10's reading. The engine-level routes they close (RFC-0011 §4.6) are then open again, and W9's threat model needs a new RFC. Counting the guard inside W8 again needs the guard smaller or W8 changed by ADR.

### 2. Standing delegation for stop lines and readings

This is Lumina's standing instruction for how the ADR that CONSTITUTION 3.4 requires is made. It does not amend the constitution.

When a stop line (ADR-0010 §6 or any later one) is crossed, or a reading of a rule needs confirmation:
1. The coordinator writes a short ADR with **one** recommendation, decided under ADR-0007's principles, and a "To revert" note.
2. An independent judge agent checks it: a fresh context, adversarial, told to refute the recommendation. It reads the ADR, the evidence it cites and the principles, not the coordinator's reasoning.
3. If the judge does not refute it, the ADR is accepted and work continues on that recommendation. (agent) If the judge refutes it, work does not continue on it: the coordinator revises the ADR once and a fresh judge checks it. A second refutation sends the case to Lumina.
4. Lumina is told after the fact, in the status page and the daily note. She can revert any such ADR.

Exceptions that still go to Lumina **before** acting:
- spending outside the Max plan (ADR-0007 principle 5);
- edits to `.github/`, `CODEOWNERS` or `CONSTITUTION.md` (CONSTITUTION 7.4);
- credentials and tokens;
- irreversible or external actions: publishing, upstream bug reports, deleting data.

(agent) From now on, "a blocking finding goes back to Lumina" in ADR-0015 and ADR-0016 means a stop line handled by this procedure.

To revert: mark this decision superseded; stop lines go to Lumina before work continues, as before.

## Consequences

- **#94:** the coordinator adds the rule to RFC-0013, opens the stage-1 aliasing fix as its own PR, then runs pass 7. A blocking finding in pass 7 is handled under decision 2.
- **#120:** reviewed and merged under decision 1. (agent) ADR-0010 decision 10 and ADR-0011 decision 6 get a note pointing here when they are next edited; W8 in `domains/web/VALUES.md` names the guard's separate cap.
- **Stop lines:** (agent) every later stop-line ADR names its judge run (agent, commit or log) and the judge's verdict. The status page lists such ADRs under "Decided under ADR-0017".
- **Status page:** "Waiting on Lumina" keeps only the token for the guard rerun, which is a credential (decision 2's exceptions).

Dissent: none recorded.
