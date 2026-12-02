# ADR-0009: Stage 1 graduation

- **Status:** Accepted
- **Date:** 2026-12-02
- **Decided by:** Lumina (Claude Code session on 2026-12-02: "1단계 졸업", and approval to upgrade the benchmark in stage 2)
- **Applies to:** ADR-0004 (stage 1 plan); the README graduation table

## Context

ADR-0004 lists four graduation criteria for stage 1. In the README table as of `main` 17fd4b7 (#83), all four are met (README, "Stage 1 graduation criteria status"):

1. Embedded: met as read by ADR-0006.
2. Server: met.
3. Core: met (RFCs (1)–(5) of ADR-0004 decided; collections #71; compiler litmus #74).
4. Benchmark: met on its measurable rule (`bench/results/2026-12-02/`, scored as ADR-0008 says). Onuri 45/45, Python 45/45, TypeScript 45/45, Rust 44/45. No separation of the languages is shown.

## Decision

1. **Stage 1 has graduated** (2026-12-02).
   - To revert: mark this ADR superseded; set the README status line (README:5), the criteria paragraph (README:38) and the status page back to "graduation declaration pending Lumina".
2. **Criterion 4 is read as met on its measurable rule; the separation goal moves to stage 2.** Lumina accepts criterion 4 as met because Onuri's first-try success is not more than 20 points below the worst baseline (ADR-0004). Criterion 4 also asked for tasks that separate the languages, and neither the stage-0 nor the stage-1 run did. Stage 2 redesigns the benchmark so that it can separate them, for example with:
   - multi-file tasks much longer than 150 lines;
   - a smaller model as well as the current one;
   - measures beyond first-try success, such as the number of fix rounds or the bugs an independent reviewer finds.

   The stage 2 plan ADR records the chosen design.
   - To revert: keep the stage-1 benchmark design in stage 2, and record criterion 4 as not met until a run separates the languages.
3. **Stage 2 scope is set before stage 2 starts** by a separate RFC and plan ADR (CONSTITUTION 3.3): domains, which stage-1 domains stay open (CONSTITUTION 3.1), budget, agents per lane, graduation criteria and stop lines.
   - To revert: none needed; this restates CONSTITUTION 3.3.

## Consequences

- The README status line and table say stage 1 graduated.
- ADR-0004's condition for stage 2 ("opens only after one of the two domains graduates") is met. Stage 2 (Android or web, plus cross-target boundary types) opens once its plan ADR is accepted.
- From stage 2, compiler components start moving to Onuri: first the Thumb-2 instruction encoder, then the IR parser (ADR-0004, RFC-0002).
- Known limitations carried into stage 2: no views into growable collections until a borrow check over IR or typed HIR (ADR-0006, RFC-0007 §11); interrupt handler timing; Cortex-M0+ and RV32.

Dissent: none recorded.
