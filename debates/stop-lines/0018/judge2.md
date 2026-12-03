verdict: refuted
ground: 3
model: claude-fable-5-1
prompt: onuri-lang/harness agents/judge/AGENT.md@1fdd88a29d936817b70b1babc44c247b2e05d038
ADR: 0018@123dc0eccb3852b43a56ea3cb126579a20cd9a2b
security: decision 2's amendment to RFC-0013 §5.5 ("a loan never conflicts with itself") lets the M3 model accept a use after free (`H { a: r, c: r }` with a unique `r`, counterexample below); nothing ships with it in M1 or M2 and R3 still gates M3, but it is a memory-safety hole in the rule text the ADR would write into the RFC.
re-check of: debates/stop-lines/0018/judge.md@123dc0eccb3852b43a56ea3cb126579a20cd9a2b

## Does the revision answer the first refutation?

Yes. The first judge (`debates/stop-lines/0018/judge.md@123dc0e`) refuted the first version on ground 2, ADR-0007 principle 3: making "old checker and new checker" the permanent end state kept safe programs rejected for imprecision and deferred the relaxation to a later RFC. The revision (`docs/adr/0018-rfc-0013-pass-7.md@123dc0e`, decision 1) keeps M1 -> M2 -> M3 and ADR-0013 decision 3 unchanged, so the old checker is still deleted at M3 and the three programs the first judge ran (`let d = sc.data; consume(sc); output(d[0]);`, disjoint fields of one holder, `a[1] = r[0] + 1`) become accepted at M3 as RFC-0013 §10 ("Old rejects, new accepts", `rfcs/0013-borrow-check.md@abe2f5d`) promised. The ADR says so under "Precision kept". That refutation no longer applies.

The revision fails on a different ground.

## Ground 3: a claim the recommendation depends on is contradicted by the evidence it cites

**The claim.** Decision 2, "Minor": "A loan never conflicts with itself under §5.5's 'Loans stored under one value'. `f(r, r)` for a unique `r` stays rejected by the existing argument-overlap rule, as in Rust." The Context lists the finding it answers as "One loan stored twice counts as an overlap with itself (`f(r, r)`, `H { a: r, c: r }`)". So the amended §5.5 accepts `H { a: r, c: r }` for a unique `r`: the self-overlap is exempted, and nothing else in the amended text rejects it (below). The ADR presents this as a text fix with Rust parity, "applied with decision 1", and decision 1's whole case ("M3 can still replace the old checker", "Nothing merges with a known hole", §11.10's new tests "rejected by the IR check alone") depends on the amended IR model having no known accepted use after free.

**The evidence shows the opposite.**

1. RFC-0013 §5.1 (`rfcs/0013-borrow-check.md@abe2f5d`, "Between the fields of one holder"): the opaque roots `ext(p, π₁)` and `ext(p, π₂)` of two fields of one holder parameter are disjoint only because "the loans stored under one value pass the same overlap test among themselves (5.5, 'Loans stored under one value'). So `ext(p, π₁)` and `ext(p, π₂)` ... never overlap where either is unique. They are disjoint by construction, or both shared." §5.5 at `abe2f5d` states that test as "two that overlap conflict when either is unique": a unique loan `U` overlaps its own paths, so `H { a: r, c: r }` with unique `r` is rejected there, and the invariant holds. The ADR's exemption breaks the invariant: after `H { a: r, c: r }`, `ext(p, .a)` and `ext(p, .c)` are two "disjoint" roots for one buffer. This is exactly the hole class pass 6 called B1 ("a callee could write through one field's view while reading an overlapping one", §17 pass 6, `rfcs/0013-borrow-check.md@abe2f5d`), which ADR-0013 decision 11 (`docs/adr/0013-borrow-check.md@abe2f5d`) closed with this very test. Decision 2 of ADR-0018 also says "Part 3 of §5.1's disjointness argument then rests on argument overlap and deep access at the call" but says nothing about part 2, which it has just weakened.

2. Rust, which the fix cites ("as in Rust"): `struct H<'a> { a: &'a mut [Vec<u32>], c: &'a mut [Vec<u32>] }` with `let h = H { a: r, c: r };` for `r: &mut [Vec<u32>]` is rejected (E0382 use of moved value, or E0499 with reborrow coercion). Rust rejects `H { a: r, c: r }` for the same reason it rejects `f(r, r)`: inside the callee the two are separate roots. The ADR keeps the argument case and drops the holder case.

3. `main` today: `interp/src/front/lower.rs@aae05eb` `borrows_together` (line 4949) rejects `H { a: r, c: r }` for a unique `r` with "`r` is borrowed by one part of `h` and used in a conflicting way by another" (run on the coordinator's `main` build `p7/oir-main`: `/tmp/claude-1000/-home-lumi/277d62f6-124e-43ef-9383-120f5412aff1/scratchpad/p7/u1.onu` and `.../scratchpad/judge0018b/run/u1_plain.onu`, both rejected with that message). `borrows_together` is in the `borrows` family (`borrows_exact` -> `borrows` -> `borrows_together`, lines 4758-4975), which RFC-0013 §10 "What goes away in M3" deletes (`check_borrows*`, `chk_let`, `borrows`). So in M3 only the IR model decides it, and the amended model accepts it. R4 does not require acceptance: `main` rejects the program.

**Counterexample** (M3 verdict by the amended text; stage-1 `main` rejects it by rules M3 deletes, so it is M3-only, the same standing as B7-1 and pass 6's B1, both of which the ADR and ADR-0017 treat as blocking):

```
extern fn output(v: u32);
resource struct H { a: &mut [Vec<u32>], c: &mut [Vec<u32>] }
fn g(a: &mut [Vec<u32>]) -> u32 { for i in 0u32..64 { a[0].push(i); } return 0; }
fn f(p: &mut H) -> u32 { return p.c[0][g(&mut p.a)]; }      // pass 6's `h.b[0][g(h.a)]` shape
#[entry] fn main() {
    var vv: Vec<Vec<u32>> = Vec::new(); vv.push(Vec::new()); vv[0].push(5);
    let r = vv.as_mut_slice();      // one unique view loan U; owner `vv` is form L, V1 accepts (7.3)
    var h = H { a: r, c: r };       // abe2f5d §5.5: rejected (U overlaps U, unique). ADR-0018: accepted
    output(f(&mut h));
}
```

Trace under the amended rules:
- `H { a: r, c: r }`: the first `r` is a copy of a value carrying `U`; by decision 2's M7-1 text this is a unique access "for every other live loan derived from `U` or overlapping its paths, not for `U`", and the only live loan is `U` itself (the second `r`), so no conflict. The second `r` likewise. "Loans stored under one value": the stored loans are `U` and `U`; by the minor fix a loan never conflicts with itself, so no conflict. The frontend's move check does not reject copying a `&mut` name (`p7/u5.onu` compiles on `main`, confirmed by the first judge), and the ADR relies on that for M7-1. Accepted.
- `f(&mut h)`: one argument; the deep paths of `h` contain `U`'s paths; nothing overlaps anything else. Accepted. `g` forms no view of its parameter, so no `views` bit and V3 does not apply.
- In `f`, under O2 (§6.1): the base `p.c[0]` is evaluated to its address first, which loads the buffer pointer of the `Vec` at `ext(p, .c)[*]`: an internal loan on `ext(p, .c)[*].buf^`, live until the element access. Then the index `g(&mut p.a)`: a deep write of every path under `ext(p, .a)`. `ext(p, .a)` and `ext(p, .c)` are distinct opaque roots that "overlap only themselves" (§5.1), so §5.5 finds no conflict. The length is read after the call (O2: bounds after the index), so no length loan (§5.9) is live across it. Accepted.
- At run time `a` and `c` are the same slice: `g` pushes 64 elements into `vv[0]`, which reallocates and frees the old buffer; `p.c[0][0]` is then read through the stale buffer pointer. Use after free.

Why `main` rejects it today: `borrows_together` (above), and the syntactic index rule ("the index changes `p`, which it indexes into", `lower.rs@aae05eb` line 5877; `.../judge0018b/run/u1_vec_arr.onu` on `p7/oir-main`), and RFC-0007 §11 for the view of `vv`. All three are in what §10 deletes or replaces at M3 (the §11 error is replaced by V1, which accepts the owner `vv`). So the program is accepted only by the IR model as amended by ADR-0018, and only in M3. That is a known hole in the model the ADR says is ready to replace the old checker.

The derived-loan variant (`let b = &a[0..1]; H { a: a, b: b }`, pass 6's `h1`) stays rejected by the M7-1 text, because `b` is a loan derived from `U` that is live at the move. Only the same-loan-twice form slips, and it slips because of this ADR's change: at `abe2f5d` the stored-loans test rejected it.

**Why this is a refutation and not a preference.** The ADR's own standard treats an accepted use after free that only M3 reaches as blocking (B7-1 in this ADR; B1 in ADR-0013 decision 11 and ADR-0017 decision 1). The recommendation's fitness for M3 depends on the amended text closing B7-1 without opening another hole of the same class; decision 2 opens one, in the paragraph of §5.5 whose purpose (§5.1 part 2, §7.4 row 3) is to keep a holder's opaque roots disjoint. The evidence the ADR cites (RFC-0013 §5.1 and §5.5 at `abe2f5d`, Rust's rule, `main`'s `borrows_together`) all reject the program. A fix is small (exempt a loan from conflicting with itself only when it is shared, or keep `abe2f5d`'s test), but the judge does not write it; a second refutation sends the case to Lumina (ADR-0017 decision 2, step 3, `docs/adr/0017-stop-line-delegation.md@aae05eb`).

## Grounds tried that did not hold

- **Ground 1 (out of scope).** Unchanged from the first verdict: ADR-0017 decision 1 (`@aae05eb`) routes a blocking pass-7 finding to decision 2; no code depends on M1-M3 (ADR-0013 Context, `@abe2f5d`); the ADR reads no constitution text, opens or closes no stage or domain, touches none of the excluded stop-line rows, spends nothing outside the plan, needs no credential. The RFC amendment is made by editing RFC-0013 on its own PR (#94), which is how CONSTITUTION 6.2 (`CONSTITUTION.md@aae05eb`) is met for an RFC.
- **Ground 2 (against a principle).** The first refutation is answered (above). I tried principle 3 against the weak update itself: after `sw(&mut p)` with `Pair { a: &x, b: &y }`, `let s = p.b; x.push(1);` is safe (only `p.a` was rewritten) but the union makes `p.b` carry `x`'s loan, so it is rejected. The ADR names this cost and its finer alternative (per-field summaries). I do not name it as a refutation: `main` rejects the same program today by the whole-holder model, the loss is confined to calls whose callee may store a loan into the argument, and RFC-0013 already carries accepted over-approximations of this kind (`[*]` indices, §14.2 item 4) that Lumina accepted with the RFC. The counterexample above is a memory-safety hole in the M3 model, but the ADR does not ship it (M1 and M2 keep the old checker; R3 precedes M3), so I name ground 3 for it rather than ground 2.
- **Ground 3, other claims.** The B7-1 claims hold as the first judge checked them. "Why it is enough" holds for v0 as far as the type partition goes: on `p7/oir-main` a `&mut [u32]` field cannot be assigned to a `&[u32]` field (`expected &[] ... found &mut[]`, `.../judge0018b/run/mixed_slice.onu`), `Option<&[u32]>` and `&mut Inner` fields are rejected as field types (`opt_field.onu`, `inner_ref.onu`), a `&mut` view field cannot be assigned over at all (`mutsw.onu`: "cannot assign over this &mut[]"), and §5.7 makes every other source of a stored loan an escape. So the "same view type" union does cover what a v0 callee can store into a borrowed field of `p`. The `stores_borrowed` propagation through reborrows, wrappers, `call_indirect`, host intrinsics and unknown callees matches V2's treatment of `views(p)`. The R4 test `a_stored_view_is_assigned_only_from_the_same_holder` (`interp/tests/collections.rs@aae05eb`, lines 1612-1670) does require `sw(o: &mut Pair) { o.a = o.b; }` to stay accepted and reads `p.a` afterwards without writing `x` or `y`, as the ADR says.
- **Ground 4 (veto or RFC bypass).** No domain or security veto is open (RFC-0013 §16, `@abe2f5d`); the core change goes through RFC-0013's own text on #94.
- **Ground 5 (revert).** Decision 1's note removes `stores_borrowed` and the weak update and states what is then open again (B7-1 in M3) and what must happen before M3; decision 2's note names the commit to restore from (`abe2f5d`). Both restore the earlier state. Usable.
- **Ground 6 (one recommendation).** Decision 1 is one recommendation; decision 2 is its text fixes; the two alternatives in decision 1's revert note are inside the revert, not the recommendation.

## Security

The counterexample above is a use after free that the amended RFC-0013 §5.5 accepts in M3. It does not ship with this ADR: in M1 and M2 the old checker (`borrows_together`, the index rule, RFC-0007 §11) rejects it, and M3 waits for R3's two clean adversarial reviews. It is reported here because the ADR would write the exemption into the RFC's rule text, where §5.1 part 2 and §7.4 row 3 rest on the test it weakens, and because a judge's non-refutation would not have been a security review (ADR-0017 decision 2). The weak update of decision 1 only adds loans and is not a security concern on its own. Probe files: `/tmp/claude-1000/-home-lumi/277d62f6-124e-43ef-9383-120f5412aff1/scratchpad/judge0018b/run/`.
