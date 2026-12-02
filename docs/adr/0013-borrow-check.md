# ADR-0013: Borrow check over the lowered IR

- **Status:** Proposed — blocked. Adversarial pass 4 found 3 blocking findings after soundness fix attempt 3 of 3 (RFC-0013 §17, pass 4). The stop line is crossed (ADR-0010 §6, "Fix attempts"); the case is with Lumina (CONSTITUTION 3.4). This ADR must not be merged until a new decision.
- **Date:** 2026-12-02
- **Decided by:** agents under ADR-0007 principle 6, after core-domain review with no unresolved veto. Decisions 4 and 5 were decided by the coordinator in review. Decision 6 is an interpretation of criterion 3c under ADR-0007 principle 4.
- **Decides:** RFC-0013
- **Required by:** ADR-0010 criterion 3c

## Context

Candidate A's borrow rules are checked in v0 by a syntactic pass before lowering (`check_borrows`). PR #71 showed its limit: after three fix rounds, each review still found use-after-free programs, the last 13 inside one expression. Lumina removed views into growable storage for stage 1 (RFC-0007 §11). ADR-0010 criterion 3c asks for a borrow check over IR or typed HIR, specified by an RFC and decided by ADR after core-domain review.

RFC-0013 proposes the check over the frontend's lowered IR, with erased marker instructions.

Review (RFC-0013 §16, §17):
- **Domain round 1.** Five fresh reviewers (Android, embedded, server and AI/GPU with veto; Web advisory) read only their `AGENT.md`, `VALUES.md` and the RFC. There was no veto. Every blocking condition has an answer in the text. Web supports with conditions and records no "cannot use this".
- **Adversarial pass 1** (on the first draft, `73d0e4a`): 5 holes, 5 ambiguities, 2 precision problems. All were fixed in the text.
- **Pass 2** (`8c8182d`): 4 blocking. Fixed in soundness fix attempt 2.
- **Pass 3** (`8eb1d4d`): 3 blocking. Fixed in soundness fix attempt 3. One finding is a hole in stage 1 on `main` (a view stored through a by-value parameter outlives its frame).
- **Pass 4** (`18197fa`): 3 blocking, 2 precision. Not fixed: the stop line was reached. One finding is a second stage-1 hole on `main` (a slice parameter's length goes stale when a callee clears the global it views).

Every blocking finding after pass 1 is in the interprocedural rules for globals and parameters (RFC-0013 §8.3.2, §5.1, §5.6, §5.7, §5.9). The IR as the checked form, the action table, loans as pointer values, the evaluation order and the #71 hole class were not broken in any pass.

None of the decisions below is hard to reverse: no code depends on them yet.

## Decision

### 1. Where the check runs

The borrow check runs on each function's lowered IR, after task lowering, with six marker instructions (`borrow.shared`, `borrow.unique`, `borrow.two_phase`, `move`, `storage.dead`, `suspend`) and a side table. The check erases the markers before `check::verify`, so IR v0 does not change for backends (RFC-0013 §4).

To revert: a new RFC moves the check to a typed HIR or a MIR. Nothing outside the frontend depends on this decision.

### 2. The model and the evaluation order

The model is RFC-0013 §5: access paths, every pointer value a loan, Polonius-style liveness, a closed action table, and the escape rule. The language fixes the evaluation order of RFC-0013 §6 (O1–O6) in the spec.

To revert: a later RFC changes a rule. The order rules are tested by the `order_*` oracle family (RFC-0013 §11.6), so a change shows up as a test change.

### 3. Migration

Both checkers run (RFC-0013 §10):
- **M1, shadow:** the old checker decides.
- **M2, both:** a program is accepted only if both checkers accept it, except for the RFC-0007 §11 errors, which the new check decides alone.
- **M3:** the new check alone, after criterion 3c is met.

A stage-1 program may be newly rejected only if a run shows it unsafe.

To revert: stay in M1 or M2. RFC-0007 §11 stays in force until M2.

### 4. `get` stays a copy

`v.get(i)` and `m.get(&k)` keep returning copies. `get_ref` and `get_mut` return views. A diagnostic names `get_ref` when `get`'s result is used as a reference (RFC-0013 §14.1 item 1).

To revert: a later RFC changes `get`'s return type, with a migration for stage-1 programs.

### 5. Cross-RFC notes

Once this check is implemented, RFC-0012 rule B's entry-guard set comes from RFC-0013's loans. Generated collection methods do run user code through drop glue (RFC-0013 §14.1 item 3). The coordinator relays both points to RFC-0012's author.

To revert: none needed; these are notes.

### 6. Reading of criterion 3c (ADR-0007 principle 4)

"Every use-after-free program found in PR #71's reviews is rejected" is read as: rejected if it is a use after free **under the evaluation order that stage 1 ships**. The four round-1 assignment programs (`v[0] = g(&mut v)` and its kin) were unsafe only under the order before 27524a7. Stage 1 accepts them and runs them safely, so they stay accepted. They are kept as run tests whose interpreter and native outputs must agree (RFC-0013 §11.1, §14.1 item 2).

To revert: a later ADR reads the criterion literally. These four programs are then rejected, which conflicts with the criterion's no-new-rejection clause and needs that clause amended.

### 7. `&v[i]` arguments keep stage 1's copy

Where stage 1 passes `&v[i]` of a copyable plain-data element to a `&P` parameter as a copy, it stays a copy, but only when the result is not tied to that parameter (RFC-0013 §5.5, §14.1 item 4). Pass 4 finding 2 shows that the lowering side of this rule is still open.

To revert: `&v[i]` is always a view, and the stage-1 programs that pass `&ps[0]` beside `&mut ps` are recorded as newly rejected.

### 8. The blocked state (the stop line)

Decisions 1–7 do not take effect. RFC-0013 stays a draft, and criterion 3c is not met. RFC-0007 §11 stays in force.

Lumina is asked to choose one of these:
- **(a)** Apply pass 4's proposed fixes (RFC-0013 §17, pass 4) and run adversarial passes 5 and 6 under a new stop line.
- **(b)** Narrow the scope. Lift RFC-0007 §11 for local and parameter collections only. Keep views into global collections rejected. This removes the area where every late finding sits.
- **(c)** Make it `unsafe` to hold a borrow of a `global var` across a call to code that may touch that global, as Rust does with `static mut`, and drop RFC-0013 §8.3.2.

To revert: not applicable; this decision records the stop.

### 9. Stage-1 holes found by review

Two programs that stage 1 accepts on `main` are memory-safety or stale-read defects:
- **Pass 3, finding 1:** a view of a local, stored through a by-value parameter (`fn put2(o: &mut Scan, s: Scan) { o.data = s.data; }`), is read after its frame is gone.
- **Pass 4, finding 1:** a slice parameter's length goes stale when a callee clears the global `FixedVec` it views (`fn f(s: &[u32]) -> u32 { bump(); return s[3]; }`).

Under ADR-0007 principle 2, each needs an issue and a stage-1 fix (a check that blocks it) whatever is decided for RFC-0013. Their reproducers are in the reviewers' scratch directories and go into `interp/tests/borrowck/` with the first implementation PR.

To revert: none; known defects are tracked until fixed.

## Consequences

- RFC-0013 status: Draft — blocked.
- PR #94 is labelled `needs-human` and is not merged.
- Criterion 3c stays open. Views into growable storage stay out of the benchmark tasks (ADR-0010 decision 5).
- The core lane's borrow-check work waits for Lumina's choice in decision 8. The stage-1 fixes of decision 9 do not wait.

Dissent: none recorded. The server reviewer asked for `BufView` to be prioritised (RFC-0013 §14.2 item 3). That is a preference.
