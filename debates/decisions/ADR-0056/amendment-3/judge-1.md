```
verdict: refuted
ground: 3
model: claude-opus-5-5
prompt: onuri-lang/harness agents/judge/AGENT.md@fa7333a
ADR: ADR-0056 amendment 3@fcee851
security: hidden-set confidentiality (ADR-0008 decision 2): one sentence of item 2 says more about the hidden candidate than the verdict does; see "Leak check"
re-check of: none
```

# Judge: ADR-0056 amendment 3 (the mini guard stands; six more tasks; a two-solve gate; the 4b outlook; the cost)

Sources, read as data:
- the amendment, its LOG row and the PR body: `docs/adr/0056-shape-b-contract-graded-tasks.md@fcee851`, `docs/decisions/LOG.md@fcee851`, onuri #273;
- ADR-0010 decision 5 ("Statistics, fixed before any data"), ADR-0053, ADR-0054, ADR-0055, ADR-0056 with amendments 1 and 2, and their judge files, all at `origin/main@f158b4f`;
- `bench/stage2/README.md@f158b4f`, `bench/stage2/shape-b/gate-2.md@f158b4f`, `bench/stage2/shape-b/nandkv/RECORD.md@f158b4f`;
- in the harness (read, not quoted): `bench-hidden/stage2/shape-b/gate-1/RECORD.md@f1979d6`, `gate-2/RECORD.md@f1979d6`, and the shape-B mini-guard result of harness #28.

## The refutation: ground 3, item 3's conclusion is contradicted by its own model

The amendment's p-values are right. Its conclusion is not: it treats "all 8 shape-B tasks favour the primary model" as the condition for 4b. Under ADR-0010's test, it is not.

**The p-values, recomputed** (exact two-sided sign flip over the nonzero task differences, ADR-0010 decision 5; zero differences do not change the ratio):

| Case | Amendment | Exact |
|---|---|---|
| 8 favour, 4 tied | 0.008 | 2/256 = 0.0078 |
| 7 favour, 5 tied | 0.016 | 2/128 = 0.0156 |
| 6 favour, 6 tied | 0.031 | 2/64 = 0.0313 |
| 7 favour, 1 against, equal sizes | 0.070 | 18/256 = 0.0703 |

All four are correct. Two more cases matter:
- **8 favour, 1 maintenance task against, equal sizes:** 20/512 = 0.039, which **passes**. So "one task going the wrong way, maintenance included, can fail 4b" holds only when the task against is large. "Can" is literally true, but the next line drops that condition.
- **7 favour (difference 6 of 12 each), 1 against (difference 1):** 4/256 = 0.016, which **passes**. The statistic is the sum of the success-rate differences, so sizes count. One small reversal does not sink the test.

**The binomial table, recomputed.** The setup is 12 attempts per model per task, the smaller model at 0.5, and P(X > Y) for X ~ Bin(12, p) and Y ~ Bin(12, 0.5), raised to the 8th power:

| p | P(one task favours) | All 8 favour | Amendment |
|---|---|---|---|
| 0.70 | 0.792 | 0.155 | about 16% |
| 0.80 | 0.918 | 0.502 | 50% |
| 0.85 | 0.957 | 0.704 | 70% |
| 0.90 | 0.982 | 0.866 | 87% |

The table is right for what its row says. **But it is not the probability that 4b passes.** That probability also counts the ties that pass, the small reversals that pass, and so on. I estimated it under the same model, with the 4 maintenance tasks tied, by 20,000 simulated sets per rate (seed 1, standard error under 0.4 points). Each set got the exact sign-flip test:

| p | 0.60 | 0.65 | 0.70 | 0.75 | 0.80 | 0.85 | 0.90 |
|---|---|---|---|---|---|---|---|
| P(4b: p < 0.05) | 15% | 34% | 59% | 81% | 94% | 99% | >99.9% |

So, under the amendment's own illustrative model, 4b is **better than even at about 0.70, and likely (above 80%) from about 0.75**. That is not "likely only if 85–90%". The PR body's claim, "the exact sign-flip test needs every shape-B task to favour the primary model", is false. The amendment's own third case (6 favour, 2 tied) already passes.

**Why this is a refutation and not a nit.** Item 3 is a recorded part of the decision ("the 4b outlook, honestly"). It is also the headline of the LOG row ("4b is likely only if the primary model passes about 85–90%"). That record will be read when the stop rule (decision 4) or a revisit of 4b comes up. It overstates the needed rate by 10–15 points, and it calls one wrong-way task close to fatal. Both point toward revisiting 4b early, which is the error ADR-0056's Dissent warns against.

**The maintenance assumption.** It is stated ("With the 4 maintenance tasks at no difference"), but as a premise of the p-values, not as an assumption of the forecast. The other assumptions are not stated: every shape-B task has the same rate, and attempts are independent. Real per-task rates vary, and variation lowers P(all favour) further below P(4b). This does not change the ground.

## The other grounds tried

**(a) The two-solve gate (item 2): not refuted.**
- **Direction.** With a per-solve Haiku pass rate r, the old gate accepts with 1 − r and the new one with 1 − r².
  - For a truly easy draft (r = 0.9), acceptance rises from 0.10 to 0.19.
  - For a moderate draft (r = 0.7), it rises from 0.30 to 0.51; for r = 0.5, from 0.50 to 0.75.
  - So the gate is looser in exactly the direction that later shows up as a ceiling. The loss is about 1 in 10 extra truly easy drafts getting through, against many fewer moderate drafts thrown away.
- **Is that the safe direction?** For the shape-B bet, yes. A false accept is caught later (the probe, or the run's per-task data) and never ends a shape by itself. A false reject is silent. And 4b needs tasks where the primary model beats the smaller one, not tasks the smaller model always fails: a task at r ≈ 0.5–0.7 is useful (see the table above).
- **The cost is asymmetric, and the amendment does not say so.** A false accept costs a full authoring (about one day, 3–5 builder sessions) and is found only at the set's probe, after all six are authored. A false reject costs one redesign (a draft and a gate, hours). This is a cost, not a principle breach.
- **The evidence.** The public example (`nandkv`) shows that one solve is a noisy forecast. The amendment also points to a harness example. I read the harness records it refers to, and I state nothing about them here (see "Leak check"). Two examples are thin. But the change is cheap and revertible, and it follows from noise alone. Supported enough.
- **Efficiency.** "At least one of two fails" needs the second solve only when the first passes. Running them in sequence halves the added cost and leaves the rule unchanged.

**(b) No mini guard per task: not refuted, with one gap.**
- A probe ceiling's path is defined: ADR-0056 decision 6 sends it to the decision agent before anything else follows. ADR-0056 decision 6's cost line already listed no per-task mini guards for the six.
- **The gap.** Amendment 1 decision 2 and decision 2 item 2 send a slot that runs out of redesigns because Haiku passed to "authored anyway and the mini guard". Item 1's "no mini guard per task" does not say whether that path survives for the six new slots.
  - If it does not, a draft that two Haikus passed on every round is authored (a day) and enters the set unguarded.
  - Then decision 4's fifth ceiling (which is only a mini guard's "too easy") can no longer arise for these slots.
  - And whether a probe ceiling counts as the fifth ceiling is not said.
- This is part of the cure below, not a separate ground.

**(c) Arithmetic:** see the refutation. The cost arithmetic holds roughly:
- 6 attempts at USD 2.09 is about USD 0.35 per shape-B Python attempt;
- 32 shape-B attempts plus 16 cheap maintenance attempts give about USD 12, so about USD 15 for 48 is fair;
- it updates decision 6's "about USD 3", and should say that it supersedes it;
- 288 = 12 × 4 × 2 × 3 and 16 = 2 × 4 × 2 × 1 match ADR-0010.

**(d) Leak check: no name, text or figure is stated, but there is an inference channel** (the `security` line).
- No hidden name, text or method is in the ADR text, the LOG row, the PR body or the commit `fcee851`. No hidden or pooled count is stated.
- The mini-guard verdict with the public 2/3 bounds the hidden count only as far as any published "stands" does.
- **But one sentence says more.** "The harness record holds a second example", read with the line after it, tells a public reader something about the hidden candidate that the verdict alone does not. Amendment 1 withheld that kind of per-task result. I checked it against the harness records, and I do not say what it tells.
- **A precaution.** Item 3's illustrative smaller-model rate should be visibly unanchored to any run, as a grid of rates.
- Per ADR-0008 decision 2, and the precedent of #263's closure, that sentence must go.

**(e) Revert lines: weak, but not refuted on their own.**
- Item 2's revert restores decision 2.
- Item 1's revert ("at most two tasks at once") is not the earlier state, which had no cap. It also says nothing about "no mini guard per task" or the exhausted-slot path.

**Ground 1:** no human-only step, no constitution change, no self-approval. **Ground 4:** no open veto touched. **Ground 6:** one recommendation per item.

## The cure

1. **Item 3.**
   - Replace "So 4b is likely only if … 85–90%" with the probability that the exact test gives p < 0.05 under the illustrative model, or with a table of it like the one above.
   - Keep the "all 8 favour" row only if it is labelled as a lower bound.
   - State the assumptions as assumptions: equal rates across tasks, independent attempts, maintenance tied.
   - Fix the PR body, and the LOG row's "85–90%" clause.
2. **Leak.**
   - Drop "The harness record holds a second example" and its rationale line, and justify item 2 on noise and the cost asymmetry. The harness record may cite the hidden example privately.
   - Give the illustration as a grid of smaller-model rates (for example 0.3, 0.5 and 0.7), stated as not derived from any run.
   - Because the branch is public, put the revision on a fresh branch and PR, and close #273, as with #263. Otherwise use at least a squash merge, so the sentence does not reach `main`'s history.
3. **Item 1.**
   - Say what happens to a new slot that runs out of redesigns because Haiku passed (I suggest that its mini guard is kept: it is cheap, about USD 1).
   - Say whether a probe ceiling on the new set counts as decision 4's fifth ceiling.
   - Fix the revert to restore the earlier state: no parallelism cap, and the per-task mini guard if one was meant.
4. **Item 2 (optional).** Run the second Haiku solve only if the first passes.

**May #273 merge?** No. It merges after the decision agent revises it under the cure and a fresh judge re-checks it. The 6.6 reviewer is not needed: the `security` line concerns hidden-set confidentiality, not the grader.
