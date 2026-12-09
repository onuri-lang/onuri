```
verdict: refuted
ground: 3
model: claude-opus-5-5
prompt: onuri-lang/harness agents/judge/AGENT.md@bbc83aa
ADR: ADR-0056 amendment 3 (revised)@466770b
security: hidden-set confidentiality (ADR-0008 decision 2): judge-1.md, carried unchanged into this PR, re-publishes the sentence its own cure ordered kept out of main's history; see "Leak check"
re-check of: debates/decisions/ADR-0056/amendment-3/judge-1.md@466770b
```

# Judge 2: ADR-0056 amendment 3, revised (a re-check)

Sources, read as data:
- the revision, its LOG row, the PR body and its one commit: `docs/adr/0056-shape-b-contract-graded-tasks.md@466770b`, `docs/decisions/LOG.md@466770b`, onuri #275, `466770b`;
- `debates/decisions/ADR-0056/amendment-3/judge-1.md@466770b` and `sim-4b.py@466770b`;
- ADR-0010 decision 5, ADR-0053, ADR-0054, ADR-0055 (decision 2 item 3), ADR-0056 with amendments 1 and 2 and their judge files, `bench/stage2/README.md` and `bench/stage2/guard.py` (`sign_flip_p`, `criterion_4b`), all at `origin/main@f158b4f`;
- onuri #273 (closed) and #274 (open), for the leak check only;
- in the harness (read, not quoted): `bench-hidden/results/2026-12-09/mini-guard-shapeB/README.md@bbc83aa`, `bench-hidden/stage2/shape-b/gate-1/RECORD.md@bbc83aa`, `gate-2/RECORD.md@bbc83aa`.

## Does the revision answer judge-1?

| Judge-1's cure | Applied? |
|---|---|
| 1. Item 3 as P(exact test p < 0.05), "all 8 favour" only as a lower bound, assumptions stated, PR body and LOG fixed | **Yes.** Checked in (a) below. |
| 2. Drop the "second example" sentence and its rationale; a rate grid not tied to any run; a fresh branch and PR | **Partly.** The ADR text is clean and #273 is closed. But judge-1.md, carried into this PR, quotes the dropped sentence (see "Leak check"). |
| 3. Say what happens to an exhausted new slot and to a probe ceiling; fix the revert | **Answered, but the answer to the first question is the refutation below.** The revert is fixed. |
| 4. (optional) Sequential second solve | **Yes.** |

## The refutation: ground 3, a single slot's 3-attempt mini guard is made a shape-ending verdict, with no threshold and against the amendment's own evidence

Item 1 says: "A slot whose redesigns run out because Haiku passed keeps the earlier path (amendment 1): it is authored in full, and its own mini guard runs (3 attempts, about USD 1). **Decision 4's fifth ceiling can still arise from it.**"

**1. The threshold is undefined.** "Too easy" exists only as "5 or 6 of 6", for two candidates together (ADR-0056 decision 2 item 4, ADR-0055 decision 2 item 3). A one-candidate, 3-attempt mini guard has no stated threshold. The one rule that can end shape B, stop all further shapes and open a 4b revisit (decision 4) is left to be read at the moment it fires.

**2. One slot cannot show what the fifth ceiling asserts.** Decision 4's fifth ceiling records that "this model pair does not separate on final success ... on the shapes tried". The shape's own mini guard has run and **stands**, and decision 5 step 5 puts the next shape-level test at the new set's probe. A later single slot that is too easy shows that this slot's drafts were easy, not that the shape fails. Under the amendment's own illustrative model (item 3, maintenance tied, 12 attempts per model per task), 7 shape-B tasks at 0.5 vs 0.8 plus one fully easy slot (both models at 1.0, so tied) still pass 4b about **86%** of the time (my simulation, 20,000 sets, exact sign-flip test as `guard.py` computes it). One easy slot leaves 4b likely, and the amendment would still end the shape on it.

**3. It contradicts item 2's own reasoning.** Item 2 loosens the gate because one Haiku solve "is a noisy forecast" and "can as easily reject a task that would separate". Item 1 then lets 3 Haiku attempts on one task trigger the most consequential and least revertible step in ADR-0056. A counterexample, with the gate's two-solve rule, 3 drafts per slot (the first and two redesigns) and the proportional reading "too easy = 3/3":

| Smaller-model Python rate on the slot's drafts | P(slot exhausts) = (r²)³ | P(3/3) = r³ | Per slot | At least one of 6 slots |
|---|---|---|---|---|
| 0.7 | 0.12 | 0.34 | 0.04 | 0.22 |
| 0.8 | 0.26 | 0.51 | 0.13 | 0.58 |

Item 3's table and judge-1 both treat a task with the smaller model at 0.7–0.8 as still useful to 4b when the primary model is higher. At r = 0.8, the six new slots give better-than-even odds of a "fifth ceiling" from tasks of exactly that kind. That is the false "too easy" which ends a shape. Amendment 2 item 4 names it as the error to avoid ("A false 'too easy' that ends shape B is the error to avoid").

**4. The earlier text does not settle it.** Amendment 1 decision 4 ("only a mini guard's 'too easy' ... counts") was written when the only mini guard was the two-candidate shape test. For the six new slots, item 1 is a new statement. Judge-1 asked whether the exhausted-slot path survives. It did not ask for a shape-level stop from a per-slot guard, and the revision gives no reason for one.

## The other grounds tried

**(a) The 4b table: not refuted.**
- **I reran `sim-4b.py`** (Python 3, seed 1). It printed exactly the table in the ADR: 0.3 → 91/99/100/100/100; 0.5 → 16/58/95/100/100; 0.7 → —/—/20/79/97.
- **Its test is ADR-0010's.** `exact_p` is the two-sided sign flip on the summed per-task difference, with ties counted (`>=`), exactly as `guard.py`'s `sign_flip_p`. It uses success counts rather than rates; the factor 1/12 is common to all tasks, so p is unchanged. It drops zero differences, and `guard.py` keeps them. Each zero doubles both the hit count and 2^n, so p is unchanged. An all-zero set gives 1.0 in both. The 4 maintenance tasks enter as zeros, which the ADR states as an assumption.
- **An independent check** (my own code, a different RNG and seed 777, 20,000 sets per cell, the null distribution by convolution over all 12 tasks with the 4 zeros included): 0.5/0.6 15.7%, 0.5/0.7 59.3%, 0.5/0.8 94.2%, 0.3/0.6 92.0%, 0.7/0.8 19.6%, 0.7/0.9 77.7%. All agree within about 2 combined standard errors. The stated error ("under 1 point" at 4,000 sets, at most 0.79) holds.
- **Exact cases** match ADR-0010 and judge-1: 6 favour, rest tied 2/64; 8 favour 2/256; 7 favour, 1 against, equal sizes 18/256; 7 at 6 and 1 against at 1, 4/256; 8 favour, 1 against, 20/512.
- **The lower bound is correct.** With maintenance tied and all 8 shape-B differences positive, only the identity and the all-flip reach |sum|, so p = 2/256. "All 8 favour" (0.155 at 0.7, 0.502 at 0.8, with the smaller model at 0.5) is a true lower bound.
- The assumptions are stated, the grid is not tied to any run, and the PR body and the LOG row follow the table. Judge-1's ground is cured.

**(b) The sequential two-solve gate: not refuted.**
- "Reject only if both pass, the second solve only if the first passes" accepts with probability 1 − r². That is the same rule as two solves in parallel, at most one extra cold run per draft. The rationale now rests on noise and the cost asymmetry, as judge-1 asked.
- It keeps amendment 1's benchmark prompt and approach reports, and amendment 2 item 4's special case, by not touching them.
- **One caution, not a ground.** Read with item 1, "a false accept ... never ends a shape by itself" is literally true: one task cannot make a probe ceiling. But false accepts now feed a probe ceiling that counts as the fifth ceiling. The extra ceiling risk from a looser gate is small (a moderate draft rarely passes all 4 languages in the probe), so this stays a caution.

**(c) "A probe ceiling = the fifth ceiling": not refuted.** It is a set-level measurement across four languages, graded by authored Rust checkers. So it meets amendment 1 decision 4's condition, and it is stronger evidence than the two-candidate mini guard that decision 4 already accepts. It does change decision 4's "Only the shape-B mini guard's 'too easy' is the fifth ceiling" and amendment 1 decision 4's sentence. Item 1 should say "this changes decision 4" as item 2 does for decision 2; that is wording. The exhausted-slot half of (c) is the refutation above.

**(d) Revert lines: not refuted.**
- Item 2's revert restores decision 2.
- Item 1's revert restores: no parallelism cap (none existed), and a probe ceiling to the decision agent (decision 6's bullet). No per-task mini guard for gated slots is the earlier state (decision 5 step 5, decision 6's cost line), so nothing to revert there.
- Items 3 and 4 restore decision 6's USD 3.
- After the cure below, item 1's revert must also cover the new per-slot rule.

**(e) Leak check: the ADR, the LOG row, the PR body, the commit message and `sim-4b.py` state no hidden name, text, method or per-task figure, with two exceptions.**
- **judge-1.md re-publishes the dropped sentence.** Its "Leak check" quotes the sentence its cure ordered dropped and kept out of `main`'s history, and its ground (a) says "The amendment also points to a harness example".
  - The revised ADR keeps the rationale line that, read with that sentence, formed the inference channel ("A forecast that noisy can as easily reject a task that would separate").
  - So this PR, once merged, carries into `main` exactly the pair judge-1 flagged.
  - I checked it against the harness gate and mini-guard records. It still tells a public reader something about the hidden candidate beyond the verdict. I do not say what.
- **"Attempts ran about an hour each, with many rounds"** is a statement about all six attempts, the hidden ones included. The harness record does not support it as a description of each attempt.
  - It is a pooled per-attempt claim that the public cannot check and that touches the hidden attempts. Drop it, or give only `nandkv`'s own figures.
  - The end time "14:10" also differs from #274's public record ("about 10:30 to 13:45").
- The rest holds: "stands" with the public 2/3 bounds the hidden count only as any published "stands" does (judge-1's reading). The USD 2.09 total cannot be split, because no public record gives `nandkv`'s own cost (checked on `main`, this branch and #274's diff).

**Ground 1:** no human-only step, no constitution change, and the author did not approve its own change. **Ground 2:** no principle breach beyond the ground-3 point. **Ground 4:** no open veto touched. **Ground 6:** one recommendation per item, except the missing threshold, which I put under ground 3.

## The cure

1. **The exhausted new slot (item 1).**
   - Its mini guard runs as stated, with a stated threshold (I suggest 3 of 3).
   - A "too easy" there **retires that slot** to `stage2::CANDIDATES` and sends the slot to the decision agent (a replacement slot, or a set of 7). It is **not** the fifth ceiling.
   - For the six new slots, only a ceiling in the new set's probe counts as the fifth ceiling. Say that this changes decision 4 and amendment 1 decision 4.
   - The revert line for item 1 covers this rule.
2. **The leak.**
   - Carry judge-1.md with its quotation of the dropped sentence and its "points to a harness example" clause replaced by a marker, for example "[withheld under ADR-0008 decision 2]". Note in the PR that this is the only change to it.
   - Drop or restate the "about an hour each, with many rounds" line, and align the end time with #274.
   - The branch's history now holds both texts, so squash-merge, or use a fresh branch as with #263 and #273.
3. **Wording (optional):** item 1's probe-ceiling bullet says "this changes decision 4".

**May #275 merge?** No. It merges after the decision agent applies this cure and the routing of the judge AGENT.md for a second refutation is followed: an idea round, with the most revertible option among those the two refutations leave standing. The leak point is hidden-set confidentiality, not the grader, so the 6.6 reviewer is not needed for it. CI at the time of judging: six jobs succeeded and `test` was still running.
