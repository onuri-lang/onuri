# ADR-0013: Borrow check over the lowered IR

- **Status:** Accepted
- **Date:** 2026-12-03 (proposed 2026-12-02, blocked at the ADR-0010 stop line after adversarial pass 4; amended the evening of 2026-12-03 after passes 5, 6 and 7)
- **Decided by:** Lumina (2026-12-03), recommendation accepted. Lumina chose option (b) of the blocked draft: narrow the scope (decision 8, ADR-0015 decision 3). On the evening of 2026-12-03, after pass 5, Lumina decided that `main`'s global rules stay and that RFC-0013 adds only V1–V4 (decision 10, ADR-0016, #123). After pass 6, Lumina decided to add Rust's rule for moving a unique loan and the overlap test among loans stored under one value (decision 11, ADR-0017). After pass 7, Lumina accepted ADR-0018 after two judge refutations (decision 12). Decisions 1–7 were proposed by agents under ADR-0007 principle 6 after core-domain review with no unresolved veto. Decisions 4 and 5 were decided by the coordinator in review. Decision 6 is an interpretation of criterion 3c under ADR-0007 principle 4.
- **Decides:** RFC-0013
- **Amends:** ADR-0006 decision 3 (by reference, decision 8 below); RFC-0007 §11 (from RFC-0013 stage 4)
- **Required by:** ADR-0010 criterion 3c

## Context

Candidate A's borrow rules are checked in v0 by a syntactic pass before lowering (`check_borrows`). PR #71 showed its limit: after three fix rounds, each review still found use-after-free programs, the last 13 inside one expression. Lumina removed views into growable storage for stage 1 (ADR-0006 decision 3, RFC-0007 §11). ADR-0010 criterion 3c asks for a borrow check over IR or typed HIR, specified by an RFC and decided by ADR after core-domain review.

RFC-0013 proposes the check over the frontend's lowered IR, with erased marker instructions.

Review (RFC-0013 §16, §17):
- **Domain round 1.** Five fresh reviewers (Android, embedded, server and AI/GPU with veto; Web advisory) read only their `AGENT.md`, `VALUES.md` and the RFC. There was no veto. Every blocking condition has an answer in the text. Web supports with conditions and records no "cannot use this".
- **Adversarial pass 1** (on the first draft, `73d0e4a`): 5 holes, 5 ambiguities, 2 precision problems. All were fixed in the text.
- **Pass 2** (`8c8182d`): 4 blocking. Fixed in soundness fix attempt 2.
- **Pass 3** (`8eb1d4d`): 3 blocking. Fixed in soundness fix attempt 3. One finding is a hole in stage 1 on `main` (a view stored through a by-value parameter outlives its frame).
- **Pass 4** (`18197fa`): 3 blocking, 2 precision. Not fixed: the stop line was reached. One finding is a second stage-1 hole on `main` (a slice parameter's length goes stale when a callee clears the global it views).

Every blocking finding after pass 1 was in the interprocedural rules for globals and parameters. The IR as the checked form, the action table, loans as pointer values, the evaluation order and the #71 hole class were not broken in any pass. The case went to Lumina with three options and a recommendation for (b).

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
- **M2, both:** a program is accepted only if both checkers accept it. The exception is the RFC-0007 §11 errors for views whose owner is a local or parameter collection (decision 8): the new check decides those alone.
- **M3:** the new check alone, after criterion 3c is met.

A stage-1 program may be newly rejected only if a run shows it unsafe.

To revert: stay in M1 or M2. RFC-0007 §11 stays in force until M2, and after it for every owner that decision 8 does not admit.

### 4. `get` stays a copy

`v.get(i)` and `m.get(&k)` keep returning copies. `get_ref` and `get_mut` return views. A diagnostic names `get_ref` when `get`'s result is used as a reference (RFC-0013 §14.1 item 1).

To revert: a later RFC changes `get`'s return type, with a migration for stage-1 programs.

### 5. Cross-RFC notes

Once this check is implemented, RFC-0012 rule B's entry-guard set comes from RFC-0013's loans, including the `held` bits (RFC-0013 §8.3.3). Generated collection methods do run user code through drop glue (RFC-0013 §14.1 item 3). The coordinator relays both points to RFC-0012's author.

To revert: none needed; these are notes.

### 6. Reading of criterion 3c (ADR-0007 principle 4)

"Every use-after-free program found in PR #71's reviews is rejected" is read as: rejected if it is a use after free **under the evaluation order that stage 1 ships**. The four round-1 assignment programs (`v[0] = g(&mut v)` and its kin) were unsafe only under the order before 27524a7. Stage 1 accepts them and runs them safely, so they stay accepted. They are kept as run tests whose interpreter and native outputs must agree (RFC-0013 §11.1, §14.1 item 2).

"Views into `Vec` and `Map` buffers compile again" is read as met by the narrowed scope of decision 8. Since #109, a `Vec` or `Map` can be a `global` on `main`. V1 rejects views into it, as into any global collection. The views listed in the criterion compile for every `Vec` and `Map` that is a local, a temporary, a task local or a parameter, or a field of a local or of a by-value parameter. The #71 reproducers that use a global (`g1`) stay rejected.

To revert: a later ADR reads the criterion literally. The four round-1 programs are then rejected, which conflicts with the criterion's no-new-rejection clause and needs that clause amended. For the second reading: criterion 3c then waits for a widening (RFC-0013 §14.2 item 8).

### 7. `&v[i]` arguments keep stage 1's copy

Where stage 1 passes `&v[i]` of a copyable plain-data element to a `&P` parameter as a copy, it stays a copy, but only when the result is not tied to that parameter. When it is tied, lowering passes the element pointer with `borrow.shared` and the result is a view (RFC-0013 §5.5, §14.1 item 4; pass 4 finding 2, applied).

To revert: `&v[i]` is always a view, and the stage-1 programs that pass `&ps[0]` beside `&mut ps` are recorded as newly rejected.

### 8. Scope: views return for local and parameter collections only

Lumina accepted the recommendation (option (b) of the blocked draft) on 2026-12-03:
- RFC-0007 §11 is lifted only for views whose owner is a **local or parameter collection**. In IR terms (RFC-0013 §7.3), the owner is one of these:
  - **L:** a `stack.alloc` slot of the current function (a binding, a #118 hidden temporary, a lowering slot), then field projections only;
  - **T:** a task-state local, then field projections only;
  - **O:** a by-value parameter's root, then field projections only;
  - **R:** exactly `p^`, for a parameter `p: &C` or `&mut C` whose referent `C` is the collection type.
- Views into **global** collections, into collections **inside structs reached through references**, into collections nested in another collection's storage, into a `Box`, and every other shape stay rejected (`view_owner_not_local`).
- A function that forms a view of its reference parameter gets the bit `views(p)`. A call that passes anything but an admissible owner to such a parameter is rejected (`view_param_alias`). The induction starts at frames that own the collection, because no entry point receives `&C` from outside.
- RFC-0013 §7.4 lists every route by which an owner could change while its view is live (the same function, callees through arguments, callees and destructors through globals, `&mut` parameters, receivers, temporaries, early exits, `await` and cancel, handlers and threads, nested entries, slot reuse). It shows that each route is an action in the owning frame's IR, or does not exist for these owners.
- The per-parameter records of the old RFC-0013 §8.3.2 are removed. The narrowed draft (2bbd159) put three coarse rules G1–G3 in their place. Decision 10 replaced those with `main`'s rules.
- Pass 4's fixes 2–5 are applied (RFC-0013 §5.1, §5.5, §5.7). RFC-0013 §17 gives each finding of passes 1–5 its status.

**ADR-0006 decision 3 is amended by this decision.** "No views into growable storage in stage 1" stays in force for every owner that RFC-0013 §7.3 does not admit. For local and parameter collections it ends when RFC-0013 stage 4 (M2) merges. ADR-0006 carries a note saying so. RFC-0007 §11 is amended the same way, from stage 4.

To revert:
- **Back to (a) or (c).** A new ADR reopens the blocked choice. Under (a), the old §8.3.2 records come back from this PR's history (commit `18c5102`, the blocked text after the rebase onto `fa0a81c`, with the pass-4 proposals in its §17), and adversarial passes 5 and 6 run on them. Under (c), borrowing a `global var` across a call that may touch it becomes `unsafe`.
- **Undo the lift.** Before stage 4 merges, revert the RFC text; nothing else changes. After it merges, switch the §11 errors back on for every owner in the frontend (one condition in M2's gate). V1 then rejects every view loan. The programs that use views are listed by the stage-4 corpus and need the stage-1 forms again (RFC-0007 §11 table).
- **Widen the lift** (nested collections, collection fields of reference parameters, globals): an RFC amendment with its own adversarial passes and an ADR (RFC-0013 §14.2 item 8).

### 9. Stage-1 holes found by review (fixed by #100)

Review found two programs that stage 1 accepted on `main` and that were memory-safety or stale-read defects:
- **Pass 3, finding 1:** a view of a local, stored through a by-value parameter (`fn put2(o: &mut Scan, s: Scan) { o.data = s.data; }`), was read after its frame was gone.
- **Pass 4, finding 1:** a slice parameter's length went stale when a callee cleared the global `FixedVec` it views (`fn f(s: &[u32]) -> u32 { bump(); return s[3]; }`).

Both were fixed on `main` by #100 (ADR-0007 principle 2): the first by `view_store_escape`, the second by `global_loan_across_call` (reproducers `put_s1`, `put_mv`, `slen1`, `slen2` in `interp/tests/collections.rs`). Under decision 10 those rules stay in force. RFC-0013 also rejects the first by its own rules (§5.1, §5.7).

To revert: none; the fixes are on `main` and are reverted only with #100.

### 10. `main`'s global rules stay; RFC-0013 adds only V1–V4 (Lumina, evening of 2026-12-03; ADR-0016)

Pass 5 (on 2bbd159) found blocking holes in G1–G3, the coarse global rules that the narrowed draft had added in place of the old records. G2 missed a holder loaded after the write (#100's `slen2`), a slice parameter forwarded after the write, and by-value holder parameters. G3 did not follow parameters (`f(&mut G)` with `x[0].clear()` inside `f`). The case went to Lumina (ADR-0015 decision 3), who decided (ADR-0016):
- `main`'s rules stay **unchanged**. They are `global_loan_across_call` (#100, which does G2's job), `view_store_escape` (#100), `value_scope_drop` (#113), `global_reentrant_drop` and `global_whole_value` (#121), `for_body_drop` and `view_holder_drop` (#122), and the rule that a global collection is passed only as a view or element by element, never as `&G` or `&mut G`.
- They are part of RFC-0013's soundness argument (§8.3.2). They run in every migration phase, and M3 deletes none of them (RFC-0013 §10, "What stays in M3"). V1–V4 must not weaken them.
- RFC-0013 adds only V1–V4 on top: the views of local and parameter collections (§7.3, §7.4). G1–G3 are removed from the text.
- The other pass-5 findings are applied in the text:
  - the path set of a parameter loan (§5.1);
  - a no-self-reference store rule (§5.7), for the holder `p.s = p.v.as_slice(); f(&mut p)` that was blocked only by `view_store_escape`;
  - `views` bits forwarded through host intrinsics such as `with_local_frame` (§7.3);
  - slot reuse stated as a requirement on backends (§7.4);
  - `let w = G;` among the form-O tests (§11.10; rejected on `main` by #121's `global_whole_value`);
  - the stale "two stage-1 holes are open" claims, corrected (decision 9).
- One more adversarial pass (pass 6) runs on this text. A blocking finding there stops #94 again, and the case goes to Lumina (ADR-0015 decision 3). It is not a new fix-attempt count.

To revert:
- **Back to an IR rule for globals.** A later RFC amendment replaces some of `main`'s rules with IR rules (G1–G3 as in 2bbd159, or finer). It needs its own adversarial passes, and an ADR that names each rule it removes from the "What stays in M3" list.
- **Back to the narrowed draft.** Restore §8.3.2 from 2bbd159 (`c649792` after the rebase onto `fa0a81c`). Pass 5's findings are then open again, so this is not allowed without the step above.
- If #94 has not merged, reverting this decision puts #94 back at pass 5's stop.

### 11. Rust's rule for moving a unique loan; loans stored under one value (Lumina, 2026-12-03; ADR-0017)

Pass 6 (on 66a613f) found one blocking hole (B1). RFC-0013 §5.1 argued that a callee's opaque roots `ext(p, π)` are disjoint. The argument covered other arguments and the holder's own root, but not two fields of one holder. It also did not cover a unique loan moved into a holder while a loan derived from it stayed live in the caller. Lumina decided to add Rust's rule (RFC-0013 §5.5):
- **(a)** Storing or moving a value that carries a unique loan `U`, while a loan derived from `U` (or overlapping `U`'s paths) is live, is a unique access to `U`'s paths (Rust's E0505).
- **(b)** The loans stored under one value (a struct literal, or one call argument) must pass the argument-overlap test among themselves, and a store into a field is tested against the loans already stored under that value. So the `ext(p, π)` roots of the fields of one holder are disjoint by construction.

§5.1's disjointness argument and §7.4's row 3 are updated to rest on (a) and (b). Pass 6's medium findings are applied in the text:
- M1: a test for the stage-1 aliasing program `h1`, fixed on `main` by #125;
- M2: M2's "decides alone" is per loan, not per program;
- M3: O2 against `main`'s evaluation order, and stage 4 as the one allowed IR change in §11.5;
- M4: §5.7 allows narrowing a stored view in place (`h.s = &h.s[1..]`) through the same `&mut`.

Pass 7 runs on this text. A blocking finding there stops #94 again and goes to Lumina (ADR-0015 decision 3).

To revert:
- Drop (a) and (b) from §5.5. B1 is then open again, so this needs another way to make the `ext(p, π)` roots of one holder disjoint, for example one opaque root per holder parameter instead of one per field path. That gives up precision and needs its own adversarial pass.
- Both rules only reject more. Programs they reject that stage 1 accepts are listed in M1's disagreement file (§10), and each is shown unsafe or treated as a precision bug before M3.

### 12. After pass 7: M3 kept; B7-1 closed by a weak update (ADR-0018)

Pass 7 (on `abe2f5d`) found B7-1. `fn sw(o: &mut Pair) { o.a = o.b; }` leaves the caller's per-field stored origins stale, and only the old checker's whole-holder model, which M3 deletes, caught it. ADR-0018 records the case. Lumina accepted its recommendation after two judge refutations (ADR-0017 decision 2, step 3), without decision 2's exemption "a loan never conflicts with itself", which judge run 2 showed unsound:
- the migration plan of decision 3 stays (M1 → M2 → M3);
- RFC-0013 §5.6 adds the summary bit `stores_borrowed(p)`, and §5.3 adds the caller's weak update after a call that binds a `&mut` argument to such a parameter;
- M7-1: the move rule excludes `U` itself;
- M7-2: the M2 gate works in place;
- the dead §5.7 narrowing permission is dropped;
- a unique loan stored twice under one value still conflicts with itself.

Pass 8 runs on the full rule set.

To revert: as ADR-0018 says. Dropping the bit and the weak update reopens B7-1 for M3, and M3 then needs another IR fix with its own adversarial pass.

### 13. RFC-0013 accepted after a clean pass 8 (coordinator, 2026-12-03)

Adversarial pass 8 ran on `7703dce` with two independent reviewers. Reviewer A found 0 blocking and 5 medium. Reviewer B (Fable) found 0 blocking, 6 medium and 6 minor. It is the first pass with no blocking finding. All findings are applied (RFC-0013 §17). Most are text fixes. Three are **rule changes that accept more programs**: M8-1 with F5 (a parameter holder's field loans may move between its fields, exempt from the self-reference and stored-twice tests), F4 (the stored loans a deep access uses count as that access's origin), and M8-3 (the move rule excludes every loan the moved value carries). They rest on `main`'s rules that RFC-0013 §8.3.2 lists as staying, in particular `not_assignable` and `view_store_escape` for the cases derived from field loans. B's F2 makes the weak update coarser: it now takes the union over all borrowed fields, not only fields of the same view type.

Under ADR-0017 and ADR-0007 principle 6, the coordinator accepts RFC-0013 as the design: implementation may start with stage 1 of RFC-0013 §12. This decides only the design. M3 still requires R3, which needs two clean adversarial reviews of the implementation (RFC-0013 §11.9), and criterion 3c's other items stay. RFC-0013 §17 records a capture–recapture estimate: 5 to 15 non-blocking issues not yet found, and no estimate for blocking issues.

Rule ids now follow `main` after #109, #121 and #125. #100's `global_loan_across_call` is now rule B, `global_borrow_call`. #121's `global_whole_value` is now `move_out_of_global`. #109 removed the rule that passed a global collection only as a view, and rule B covers `&G` and `&mut G`. Decision 10's list is read with these names.

To revert: set RFC-0013 back to "Accepted, narrowed — pass 8 open" and stop implementation work before its first PR merges. No code depends on this decision yet. After a stage PR merges, reverting needs that PR reverted too.

## Consequences

- RFC-0013 status: Accepted, narrowed. Criterion 3c stays open until stage 4 (M2) and the adversarial reviews of RFC-0013 §11.9 pass.
- Pass 5 ran on 2bbd159 and stopped #94; decision 10 resolves it. Pass 6 ran on 66a613f; decision 11 resolves its blocking finding. Pass 7 ran on abe2f5d; decision 12 (ADR-0018) resolves it. Pass 8 ran on 7703dce with two reviewers and no blocking finding; decision 13 accepts the design. The design passes count toward neither R3 nor criterion 3c, which need reviews of the implementation.
- `main`'s global rules (decision 10) are not deleted in M3. Work that touches `global_touches`, `acc_expr`/`acc_stmt` or the drop rules must keep them.
- Views into growable storage stay out of the benchmark tasks until 3c is met (ADR-0010 decision 5). Then they are allowed for local and parameter collections only.
- The Thumb-2 encoder and the IR parser in Onuri (criterion 3b, stage-2 goal) can use views of `Vec<u8>` locals and `&Vec<u8>`/`&[u8]` parameters. A method that views a `Vec` field of `self` must take the slice from its caller, or move the field into a local, until a widening (RFC-0013 §14.2 item 8).

Dissent: none recorded. The server reviewer asked for `BufView` to be prioritised (RFC-0013 §14.2 item 3). That is a preference.
