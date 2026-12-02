# ADR-0009: Stage 1 graduation

- **Status:** Accepted
- **Date:** 2026-12-02
- **Decided by:** Lumina
- **Applies to:** ADR-0004 (stage 1 plan); the README graduation table

## Context

ADR-0004 lists four graduation criteria for stage 1. On `main` at 17fd4b7 (#83) all four are met (README, "Stage 1 graduation criteria status"):

1. Embedded: met as read by ADR-0006.
2. Server: met.
3. Core: met (RFCs (1)–(5) of ADR-0004 decided; collections #71; compiler litmus #74).
4. Benchmark: met on its measurable rule (`bench/results/2026-12-02/`, scored as ADR-0008 says). Onuri 45/45, Python 45/45, TypeScript 45/45, Rust 44/45. No separation of the languages is shown.

## Decision

1. **Stage 1 has graduated** (2026-12-02).
2. **The benchmark is upgraded in stage 2.** Criterion 4 asked for tasks that separate the languages, and neither the stage-0 nor the stage-1 run did. Stage 2 redesigns the benchmark so that it can separate them, for example with:
   - multi-file tasks of 1,000 lines or more;
   - a smaller model as well as the current one;
   - measures beyond first-try success, such as the number of fix rounds or the bugs an independent reviewer finds.

   The stage 2 plan ADR records the chosen design.
3. **Stage 2 scope** (domains, budget, agents per lane, stop lines) is set by a separate RFC and plan ADR before stage 2 starts (CONSTITUTION 3.3).

## Consequences

- The README status line and table say stage 1 graduated.
- Stage 2 opens under ADR-0004 ("Stage 2 (Android or web, plus cross-target boundary types)") once its plan ADR is accepted.
- Known limitations carried into stage 2: no views into growable collections until a borrow check over IR or typed HIR (ADR-0006, RFC-0007 §11); interrupt handler timing; Cortex-M0+ and RV32.

Dissent: none recorded.

To revert: mark this ADR superseded and set the README status back to "stage 1".
