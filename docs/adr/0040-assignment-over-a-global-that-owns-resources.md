# ADR-0040: Assigning over a global that owns resources is a rule-B borrow of it across their destructors

- **Status:** Accepted
- **Date:** 2026-12-06
- **Decided by:** the author of the fix for #187 under ADR-0007 principles 2 and 6 (agent); reported after the fact (ADR-0017)
- **Applies to:** syntax-v0 §5 (the scope-end drop rules), RFC-0012 §4.7.1 and §4.7.3, RFC-0013 §8.3.2 (`global_reentrant_drop`)
- **Required by:** #187: a memory-safety hole on `main` (ADR-0007 principle 2: fixed first)

## Context

`G = v;` on a `global var` builds `v`, drops the old value of `G` in place with its drop glue, then stores `v` (RFC-0012 §4.7.1: "the old value is dropped in place"). The glue of a `FixedVec` or `FixedMap` reads the length once and walks the elements where they lie. A global `FixedVec<R, N>` or `FixedMap<K, R, N>` may hold resources `R` with a destructor (the only globals that own resources in v0: a heap `Vec`/`Map` of resources is `global_holds_resource`, and a struct, enum, `Option` or resource global has no initializer). A destructor that names `G` then runs while the glue walks `G`:

- it changes `G` (`G.clear()`, `G.pop()`, `G.truncate`, another `G = …`): elements are dropped twice. The issue's program ran 8 destructors for 4 values, with the same output on the interpreter, x64, a64, Thumb and Wasm; no backend trapped;
- it pushes onto `G`: the pushed values are overwritten by the store and their destructors never run;
- it only reads `G`: it sees the old length and elements already dropped.

The old checker accepted all three. #121's `global_reentrant_drop` covered `clear`/`truncate` on storage inside a global only; assigning over a local, a field, an element or `*r` whose type owns a resource is a type error ("v0 never assigns over such a value"), and the whole-global path was the one left. The IR check (shadow) already rejected the two changing forms as rule B (`borrow_conflict` on the glue call) and accepted the read (ADR-0029).

## Decision

1. **Reject, under the existing rule.** Assigning over a `global var` whose type has drop glue is a borrow of that global across the glue call. When a destructor reachable from the type may use the global, the assignment is the error `global_reentrant_drop`; when only foreign code that a destructor reaches could (re-entering through an export or another enterable root), it is `foreign_call_under_global_borrow`; when only an entry the compiler cannot see could, the assignment compiles and the entry guard brackets the glue call (`rule_b_as`, exactly as for #121's `clear`/`truncate` rule and #122's scope-end rules).
2. **A read counts.** Unlike #121's rule (a destructor that *changes* the global), this one rejects a destructor that reads it. `truncate` moves each element out and lowers the length before its destructor runs, so a reader sees a consistent collection there; the in-place glue does not, so a reader sees dropped elements as live. That is a wrong value, not a memory fault (a resource in a global holds no heap data in v0), but principle 2 blocks silently wrong results too, and rule B's text is "touches", not "changes".
3. **The drop is a call for every borrow rule, not only for the global assigned over.** The statement borrow check (`acc_stmt`) took a bare `G2 = v;` as a write of `G2` and nothing else, so a view, a `for` or a holder of another global `G` could be live across it while a destructor of `G2`'s old value changed `G` (`for e in G.as_slice() { G2 = FixedVec::new(); }` with a destructor that clears `G`: a stale read, found by the borrow fuzzer on its first campaign with the assignment in its grammar, seed 187105254). The assignment now counts as what the destructors reachable from the assigned global's type may do, as a call does, under the rules that already exist (`global_borrow_call`, the `for` loop's rule, `view_holder_drop`, the argument-order rule; their foreign forms through rule B). The nested forms (the assignment inside an `if`, a block, `critical` or a callee) were already covered by the scope and call summaries.
4. **The lowering does not change.** No backend emits different code for any accepted program.

## Why reject and not "move the old value out, then drop it"

Moving the old value to a temporary, storing the new one and dropping the temporary would make every such program safe, and is how `G.clear()` is safe (#121 left it accepted for that reason). It was not chosen here because:

- RFC-0012 §4.7.1 defines the assignment as an in-place drop, and §4.7.3 names "an assignment over a place whose old value needs a drop" among the call edges rule B checks. Rejecting is that rule applied; moving out is a change of the language's drop order (the destructors would run after the store and see the new value), which an urgent fix should not make on its own.
- The IR check, which replaces the old checker at M3, already rejects these programs on the IR as lowered. Rejecting in the frontend makes the two agree with no entry in `interp/tests/borrowck/disagree.txt`; moving out would have changed the IR under the IR check as well.
- It costs a second temporary the size of the global on the stack (Thumb targets hold these `FixedVec`s) for every such assignment, or a second lowering chosen by an analysis, which is one more thing to get wrong in a memory-safety path.
- Nothing is lost that has no other spelling: `G.clear()` empties a `FixedVec` and moves each element out first; a `FixedMap` is emptied with `remove`. No program in the repository (interp tests, the adversarial corpus, the fuzz corpus, pilots, litmus) is newly rejected.

Principle 3 (make the checker precise rather than reject safe code) does not apply: the rejected programs are not safe as lowered.

## Tests

`tests/adversarial/global_drops/att187_*.onu`: `a01`–`a17` (rejected by this rule: the issue's program, `pop`, read-only, push, re-assignment, through a helper, nested, `Option` elements, `FixedMap`, `G = w`, block and `if` values, the foreign and C-library forms, an interrupt handler, a package), `b01`–`b12` (the neighbouring forms other rules already reject: element overwrite, `*r = …`, `&mut` parameters that alias the global, globals v0 does not have), `c01`–`c12` (controls that must compile and run each destructor once), `d01`–`d09` (decision 3: a view, `&mut`, `for` or holder of another global live across the assignment) and `e01`–`e02` (their controls). `interp/tests/data/global_drops/w1`–`w4`, `ok06`. `fuzz-borrow/tests/data/fuzz_borrow/fixed187_*.onu` are the two minimized programs the fuzzer found (the first with the check switched off, to show the fuzzer reaches the class). The borrow fuzzer generates global collections of resources, whole-global assignment and element overwrite (`GenCfg::res_globals`).

## To revert

Remove the `rule_b_as` call in the `Stmt::Assign` global arm of `interp/src/front/lower.rs` (and `global_assign_drop`, `drop_of_level`); the `a01`–`a17` programs are then accepted again and unsafe. To replace the rule with the move-out lowering instead: in that arm, copy the old value to a second temporary, store the new value, then call the glue on the temporary; drop the check; re-bless `a01`–`a17` as accepted with each destructor run once; and amend RFC-0012 §4.7.1 ("dropped in place") and syntax-v0 §5. Decision 2 alone: change `> 0` to `== 2` in the check (`a03` is then accepted and reads dropped elements). Decision 3 alone: remove the `Stmt::Assign` case added to `acc_stmt` (`d01`–`d03`, `d07`, `d09` are then accepted and unsafe); it is needed with the move-out lowering as well, since the destructors still run at the assignment.

Dissent: none recorded.
