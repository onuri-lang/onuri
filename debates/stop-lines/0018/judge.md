verdict: refuted
ground: 2
model: claude-fable-5-1
prompt: onuri-lang/harness agents/judge/AGENT.md@1fdd88a29d936817b70b1babc44c247b2e05d038
ADR: 0018@b2f4335e7a9f04832bad6dd082d4dad4d2212d2d
security: none
re-check of: none

## Ground 2: the recommendation rejects safe code only because a checker is imprecise (ADR-0007 principle 3)

**The principle.** `docs/adr/0007-decision-principles.md@d826644`, principle 3: "When code is actually safe but a checker cannot tell, make the checker precise enough to allow it. Do not reject it now and relax the rule later." ADR-0007 applied this to a rejection that already existed (Consequences: ADR-0006 decision 5, literal views across `await`, "become allowed" under principle 3). So "stage 1 already rejects it" is not an exemption from the principle.

**What the recommendation decides.** `docs/adr/0018-rfc-0013-pass-7.md@b2f4335`, decision 1:
- "Every other existing rule stays permanently, unchanged: `check_borrows`, including its whole-holder model ...; the move check; ..."
- "A program is accepted only if the old checker accepts it, with §11 skipped in place at V1-accepted view loans, **and** the IR check accepts it."
- "Cost. Only precision that the stage-1 checker already lacks: per-statement liveness, a resource treated as one place, the whole-holder model. Those stage-1 programs stay rejected, as they are today."
- "Principle 3 (precision): the lost precision is what stage 1 already lacks, and recovering it is listed as future work, not dropped."
- Consequences: "Recovering the stage-1 precision losses (per-instruction liveness, field-disjoint borrows) is future work. It needs an RFC."

That is, in the ADR's own words, "reject it now and relax the rule later": the end state is the conjunction of both checkers, so every safe program the old checker rejects for imprecision stays rejected, and the relaxation is deferred to a future RFC.

**The evidence the ADR cites shows these programs are safe and were to be accepted.** `rfcs/0013-borrow-check.md@abe2f5d` §10, "Disagreements in M1 and M2": "*Old rejects, new accepts* (outside §11). The program stays rejected until M3. ... Most are expected to be precision gains: field-disjoint borrows, liveness per instruction (syntax-v0 §6 notes `x = *r + 1` on the last use of `r`), arrays indexed by a call that changes them (6.3)." R4's source column names ADR-0007 principle 3 (§3). M3 was the point at which these safe programs became accepted. ADR-0018 removes M3 ("M3 is dropped") and gives no replacement date other than "a later RFC".

**Counterexamples** (run on the coordinator's build of `main`, `p7/oir-main`, from the cited evidence directory; the files are in `/tmp/claude-1000/-home-lumi/277d62f6-124e-43ef-9383-120f5412aff1/scratchpad/judge0018/run/`). Each is safe, each is accepted by RFC-0013's IR check by the RFC's own text, each is rejected by `main`'s old checker today, and under ADR-0018 decision 1 each stays rejected permanently because the old checker runs unchanged in the end state and §11 is not what rejects it (the owners are local arrays, not collections, so the per-loan §11 skip does not reach them).

1. RFC-0013's own worked example, `rfcs/0013-borrow-check.md@abe2f5d` §5.2: "for a **borrowed** field ... it gives the paths of the loans stored at `P` (5.3), not `P^`, so `let d = sc.data; consume(sc); output(d[0]);` is accepted as in Rust."
   ```
   resource struct Scan { data: &[u32], at: u32 }
   fn consume(s: Scan) -> u32 { return s.at; }
   #[entry] fn main() -> u32 {
       let b = [7u32, 8];
       let sc = Scan { data: &b, at: 1 };
       let d = sc.data;
       let k = consume(sc);
       return d[0] + k;
   }
   ```
   `main`: `{"error": "type", "msg": "`sc` is changed while `d` borrows it", "line": 9}`. `d` views `b`, a local array that outlives the statement; moving `sc` does not touch `b`. Safe (Rust accepts it; the RFC says so).

2. The whole-holder model, which the ADR names as the thing it keeps ("This is what keeps B7-1 rejected"):
   ```
   resource struct H { a: &[u32], b: &[u32] }
   #[entry] fn main() -> u32 {
       var x: [u32; 2] = [1, 2];
       var y: [u32; 2] = [3, 4];
       var h = H { a: &x[0..2], b: &y[0..2] };
       let s = h.a;
       y[0] = 9;
       return s[0];
   }
   ```
   `main`: `{"error": "type", "msg": "`y` is changed while `s` borrows it", "line": 8}`. `s` views `x`; only `y` changes. Under §5.2 the load of `h.a` carries only the loan on `x`, so the IR check accepts it. Safe.

3. Per-instruction liveness, the case RFC-0013 §10 cites from syntax-v0 §6:
   ```
   #[entry] fn main() -> u32 {
       var a: [u32; 2] = [1, 2];
       let r = &a[0..1];
       a[1] = r[0] + 1;
       return a[1];
   }
   ```
   `main`: `{"error": "type", "msg": "`a` is changed while `r` borrows it", "line": 5}`. The right side is evaluated first (RFC-0013 §6.1 O4), `r` is dead before the write (§5.3). Safe.

**Why this is a refutation and not a preference.** AGENT.md ground 2 names principle 3 as a refutation ground, and the ADR's text itself states that the end state rejects safe stage-1 programs for imprecision and relaxes later. The ADR does not claim a principle conflict that forces this. None exists: the alternative the ADR names in its own "To revert" (keep M3, fix B7-1 in the IR model, run another pass) does not ship a hole either, because under RFC-0013 §10 and §12 nothing merges with a known hole in any plan (M2 is "accept only if both accept", and M3 comes only after R3's two clean adversarial reviews). ADR-0007 principle 2 is satisfied on both paths, so principle 3 is not being traded against principle 2; it is being traded against reviewer effort ("a full replacement that keeps failing review"), which no principle names. If the coordinator holds that the conflict cannot be resolved, ADR-0007 principle 6 and ADR-0017 decision 2's exceptions send that to Lumina, not to a per-case ADR that declares principle 3 met.

## Grounds tried that did not hold

- **Ground 1 (out of scope).** ADR-0017 decision 1 (`docs/adr/0017-stop-line-delegation.md@18ec814`) says a blocking finding in pass 7 "is handled under decision 2"; this is that case. No code depends on M3 (ADR-0013 Context: "no code depends on them yet"), so it is reversible. It reads no constitution text, opens or closes no stage or domain, touches none of the excluded stop-line rows, spends nothing outside the plan, and needs no credential. It amends ADR-0013 decision 3, which was agent-proposed under ADR-0007 principle 6 (`docs/adr/0013-borrow-check.md@b2f4335`, "Decided by").
- **Ground 3 (unsupported).** The B7-1 claims about `main` hold: `p7/b7_1_uaf_local.onu` and `p7/b7_1_uaf_callee.onu` are rejected on `main` by `check_borrows` ("`y` is changed while `s` borrows it"; "`y` is changed while `p` borrows it"), before any §11 error, so `borrows()` already models `Vec::as_slice()` loans into holder fields as the ADR requires; `p7/b7_1_main_fixedvec.onu` is rejected as stated ("`z` is changed while `x` borrows it"). The cited test `a_stored_view_is_assigned_only_from_the_same_holder` (`interp/tests/collections.rs@4b78476`, line 1611) does require `sw(o: &mut Pair) { o.a = o.b; }` to stay accepted. M7-1 holds: `p7/u5.onu` (`let q = r; q[0] = 4; r[0] = 5;`) compiles on `main` (it fails only at run time for a missing host extern). Two claims are overstated but not load-bearing for the choice: "views come back now, not after a full replacement" (views return at M2 under both plans: RFC-0013 §10 M2 row "Views return here", §12 stage 4; dropping M3 changes nothing about when they return), and "No accepted program changes (R4 holds trivially)" (the IR check "only add[s] strictness", so it can newly reject a stage-1 program, which is exactly what M7-1 was; R4 is guarded by §10's disagreement file, not trivially). Neither alone would refute the recommendation, so ground 3 is not named.
- **Ground 4 (veto or RFC bypass).** No domain or security veto is open (RFC-0013 §16, "No veto is open"). The core change is made by editing RFC-0013 on its own PR, not by direct commit.
- **Ground 5 (revert).** Both decisions carry "To revert" notes; decision 1's names the exact restoration (M3 row of §10, ADR-0013 decision 3) and a fix for the hole that the restored state would otherwise reopen; decision 2's names the commit (`abe2f5d`) to restore from. Usable.
- **Ground 6 (one recommendation).** Decision 1 is one recommendation; decision 2 is its text fixes. The two equivalent fixes in the revert note are inside the revert, not the recommendation.

## Security

None shown. The decision only adds strictness relative to the plan it replaces; the soundness of the per-loan relaxation for `Vec`/`Map` views remains for pass 8 and is not changed by this ADR. A judge's non-refutation would not have been a security review (ADR-0017 decision 2).
