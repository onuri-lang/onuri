# ADR-0006: Stage 1 decisions (data types, embedded reading, open items)

- **Status:** Accepted (decision 5 amended under ADR-0007, same day)
- **Amended by:** ADR-0015 (decision 3) and ADR-0013 (decision 8): decision 3 ends for local and parameter collections when RFC-0013 stage 4 merges
- **Date:** 2026-12-02
- **Decided by:** Lumina
- **Decides:** RFC-0004; how to read embedded criterion 1 (ADR-0004); the six items under "Waiting on Lumina" in `docs/status/2026-12-02.md@584ce93`; the open `#[entry]` item in RFC-0008 section 15 (#75)

## Context

On 2026-12-02 the stage 1 status (`docs/status/2026-12-02.md@584ce93`) listed six items waiting on Lumina:
- RFC-0004 (data types) was implemented (#42) but still Draft, so core criterion 3a was not met.
- The measurable parts of embedded criterion 1 passed, but how to read the criterion was open.
- #71 (collections) hit a stop line on borrow-check soundness.
- Two smaller policy questions came out of #67 and #64.
- The stage-1 benchmark was authored (#69) but not run, and a fairness review showed a ceiling risk.

A seventh item was open in RFC-0008 section 15, found in review of #75: where `#[entry]` may live.

## Decision

### 1. RFC-0004 (data types): Accepted

RFC-0004 is accepted as currently implemented (`interp/src/front`, `interp/tests/data_types.rs`, #42). Its open questions (section 9) stay open.

RFC-0004 has no recorded domain review. Lumina accepts it without one and counts it as satisfying criterion 3a. No veto is recorded.

With this, RFC-0004 through RFC-0008, the RFCs (1)–(5) of ADR-0004 (data types, errors, text, collections, modules), are all decided. Core criterion 3a (RFCs decided) is met. Criterion 3a' (RFCs implemented) still waits on collections (#71).

To revert: set RFC-0004 back to Draft and README row 3a back to "Partly met" until a domain review is recorded.

### 2. Embedded criterion 1: how to read it

| Question | Reading |
|---|---|
| Target | Cortex-M3 (ARMv7-M) only. Cortex-M0+ and RV32 are deferred to a later stage. |
| L2 "same trace as the interpreter" | Met by comparing the echoed bytes and the `dropped` count, as `l2_on_qemu_matches_the_interpreter` does now. |
| Interrupt handler timing | Deferred to stage 2. |

With this reading, criterion 1 (Embedded) is **met**: 1a, 1b and 1c all pass (README, "Stage 1 graduation criteria status").

To revert: mark README rows 1 and 1a "Partly met" again and add the missing targets, full-trace comparison or timing check.

### 3. #71 collections: no views into growable storage in stage 1 (amended)

Stage 1 ships `Vec` and `Map` without views (borrows) into their growable storage. A borrow check over IR or typed HIR is a stage 2 item. #71 is reworked separately to match.

To revert: add views into growable storage once a sound borrow check (IR or typed HIR) is merged.

Amended by ADR-0015 decision 3 (2026-12-03): views come back for local and parameter collections once RFC-0013's check is in place; views into global collections stay rejected. ADR-0013 decision 8 gives the exact scope (RFC-0013 §7.3).

### 4. #67 stack limit: no change

Native programs keep raising their own soft stack limit (RLIMIT_STACK) to the hard limit at startup, as `_start` does now (spec/ir-v0.md).

To revert: remove the `setrlimit` call from the cg-x64 `_start` and raise the limit in the test harness instead.

### 5. Async and text: literal views allowed across `await` (amended)

First decided: a view of a string literal stays unusable after an `await`, stricter than RFC-0003 requires.

Amended under ADR-0007 ("checker precision"): string literals are static, so a view of one is safe across `await`. The checker (`check_suspend_live`) will be refined to allow it, in a follow-up PR. Views of non-static text stay rejected.

To revert: keep `check_suspend_live` rejecting every view live across `await`, literal or not.

### 6. `#[entry]` only in `main.onu`

`#[entry]` is allowed only in `main.onu`. A `lib.onu` package has none. This is option (a) of the open item in RFC-0008 section 15.

To revert: take option (b) of RFC-0008 section 15 (`#[entry]` in any module, as the frontend does today).

### 7. Benchmark: hidden tasks, then run

Add hidden stage-1 tasks, then run the stage-1 benchmark (criterion 4). The hidden tasks are prepared in the harness repo under a separate harness ADR.

To revert: run the stage-1 benchmark on the public tasks (#69) only.

## Consequences

- RFC-0004's status becomes "Decided (ADR-0006)".
- README: criterion 1 (Embedded) is met; 3a is met; 3a' waits on the #71 rework.
- Stage 1 criteria met: 1 (Embedded), 2 (Server), 3a and 3b. What remains: 3a' (collections, #71) and 4 (benchmark).
- Follow-up code changes:
  - The frontend currently accepts `#[entry]` in any module (RFC-0008 section 15). It must reject `#[entry]` outside `main.onu`.
  - `check_suspend_live` must allow views of string literals across `await` (decision 5).
- Stage 2 backlog gains: a borrow check over IR or typed HIR (then views into collections), interrupt handler timing, Cortex-M0+ and RV32.

Dissent: none recorded.
