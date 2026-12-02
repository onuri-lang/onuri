# ADR-0006: Stage 1 decisions (data types, embedded reading, open items)

- **Status:** Accepted
- **Date:** 2026-12-02
- **Decided by:** Lumina
- **Decides:** RFC-0004; how to read embedded criterion 1 (ADR-0004); the open items listed under "Waiting on Lumina" in docs/status/2026-12-02.md

## Context

On 2026-12-02 the stage 1 status (docs/status/2026-12-02.md) listed seven items waiting on Lumina:
- RFC-0004 (data types) was implemented (#42) but still Draft, so core criterion 3a was not met.
- The measurable parts of embedded criterion 1 passed, but how to read the criterion was open.
- #71 (collections) hit a stop line on borrow-check soundness.
- Three smaller policy questions came out of #67, #64 and #75.
- The stage-1 benchmark was authored (#69) but not run, and a fairness review showed a ceiling risk.

## Decision

### 1. RFC-0004 (data types): Accepted

RFC-0004 is accepted as currently implemented (`interp/src/front`, `interp/tests/data_types.rs`, #42). Its open questions (section 9) stay open. RFC-0004 has no recorded domain review; no veto is recorded either.

With this, RFC-0004 through RFC-0008, the five core RFCs of ADR-0004 (data types, errors, text, collections, modules), are all decided. Core criterion 3a (RFCs decided) is met. Criterion 3a' (RFCs implemented) still waits on collections (#71).

### 2. Embedded criterion 1: how to read it

| Question | Reading |
|---|---|
| Target | Cortex-M3 (ARMv7-M) only. Cortex-M0+ and RV32 are deferred to a later stage. |
| L2 "same trace as the interpreter" | Met by comparing the echoed bytes and the `dropped` count, as `l2_on_qemu_matches_the_interpreter` does now. |
| Interrupt handler timing | Deferred to stage 2. |

With this reading, criterion 1 (Embedded) is **met**: 1a, 1b and 1c all pass (README, "Stage 1 graduation criteria status").

### 3. #71 collections: no views into growable storage in stage 1

Stage 1 ships `Vec` and `Map` without views (borrows) into their growable storage. A borrow check over IR or typed HIR is a stage 2 item. #71 is reworked separately to match.

### 4. #67 stack limit: no change

Native programs keep raising their own soft stack limit (RLIMIT_STACK) to the hard limit at startup, as `_start` does now (spec/ir-v0.md).

### 5. Async and text: literal views stay unusable across `await`

A view of a string literal stays unusable after an `await`. This is stricter than RFC-0003 requires (literals are static). It may be relaxed later.

### 6. `#[entry]` only in `main.onu`

`#[entry]` is allowed only in `main.onu`. A `lib.onu` package has none. This is option (a) of the open item in RFC-0008 section 15.

### 7. Benchmark: hidden tasks, then run

Add hidden stage-1 tasks, then run the stage-1 benchmark (criterion 4). The hidden tasks are prepared in the harness repo under a separate harness ADR.

## Consequences

- RFC-0004's status becomes "Accepted (ADR-0006)".
- README: criterion 1 (Embedded) is met; 3a is met; 3a' waits on the #71 rework.
- Stage 1 criteria met: 1 (Embedded), 2 (Server), 3a and 3b. What remains: 3a' (collections, #71) and 4 (benchmark).
- Follow-up code change: the frontend now accepts `#[entry]` in any module (RFC-0008 section 15). It must reject `#[entry]` outside `main.onu`.
- Stage 2 backlog gains: a borrow check over IR or typed HIR (then views into collections), interrupt handler timing, Cortex-M0+ and RV32, and maybe relaxing literal views across `await`.
