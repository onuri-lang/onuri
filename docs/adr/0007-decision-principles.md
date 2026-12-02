# ADR-0007: Decision principles

- **Status:** Accepted
- **Date:** 2026-12-02
- **Decided by:** Lumina (interview)
- **Applies to:** every decision from now on, by agents and by Lumina

## Context

Up to stage 1, most open questions went to Lumina and waited there (`docs/status/2026-12-02.md@584ce93`, "Waiting on Lumina"). In an interview on 2026-12-02, Lumina gave the principles behind those answers, so that agents can settle such questions themselves.

## Decision

### 1. Ideal

Onuri is an independent language. It aims to be the best in every domain at once:
- AI agents write it correctly;
- it generates its own native code, with no external toolchain;
- it makes fast progress;
- its binaries are small and fast.

None of these is traded away by default.

### 2. Known defects

By default, ship and track a known defect as an issue.

Two kinds must be blocked before merge:
- silently wrong results;
- security vulnerabilities, including memory-safety holes that could be exploited.

Every tracked defect must be documented and have a way to block it later (a check, a lint or a flag), so it cannot cause problems later.

### 3. Checker precision

When code is actually safe but a checker cannot tell, make the checker precise enough to allow it. Do not reject it now and relax the rule later.

### 4. Graduation criteria

Agents may interpret and update stage criteria in line with these principles. Each such change is recorded in an ADR.

### 5. Cost

Work that fits within Lumina's Claude Max subscription needs no approval. This includes benchmark runs and running many agents.

### 6. Autonomy

Agents decide anything these principles settle and move the project toward the ideal. Each decision is recorded in an ADR that says how to revert it.

Lumina is asked only when:
- principles conflict and the conflict cannot be resolved; or
- a decision is hard to reverse.

## Consequences

- ADR-0006 decision 5 (literal views across `await`) is amended under principle 3: views of string literals become allowed.
- Every ADR from now on has a "To revert" note for each decision. ADR-0006 gets them too.
- Future status pages keep a "Waiting on Lumina" list only for conflicts and hard-to-reverse decisions.
- This ADR does not amend the constitution; on any conflict the constitution wins. In particular:
  - stop lines and budgets are not "criteria" under principle 4, and a crossed stop line still goes to Lumina (CONSTITUTION 3.4);
  - core changes still need an RFC (6.2);
  - domain and security vetoes still apply (6.3, 6.6).
- Dissent: none recorded.

To revert: mark this ADR superseded; decisions go back to Lumina as before.
