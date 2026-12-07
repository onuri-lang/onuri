verdict: refuted
ground: 3
model: claude-opus-5-5
prompt: onuri-lang/harness agents/judge/AGENT.md@a535a51
ADR: docs/adr/0054-grader-limits-per-language.md (Amendment 6)@def6184
security: none
re-check of: none

Sources:
- `docs/adr/0054-grader-limits-per-language.md@def6184` (decisions 2 and 3; amendments 1, 3 and 6);
- `debates/decisions/ADR-0054/amendment-3/judge2.md@def6184`;
- `pilot/variants/README.md@65a9679` (PR #231: "How stable `L` is", the variant table);
- PR #231's reviews: round 1 (`https://github.com/onuri-lang/onuri/pull/231#issuecomment-7480144389`, B1) and round 2 (`https://github.com/onuri-lang/onuri/pull/231#issuecomment-7484795452`, Q1).

## Ground 3 (holds): counting the pass falsifies amendment 3's margin, and amendment 6 leaves that standing

Amendment 6 counts the reviewer's first pass because amendment 3 treats ungated runs as "samples of the method noise". That part is consistent with amendment 3's rule. Every ungated measurement counts, and amendment 3 already counted router TypeScript's 116, taken at load 5.5.

But amendment 3 sets its margin from the same samples. Its claims are:
- 2.5 is "the largest measured spread";
- "every limit is at least 2.5 times the highest value ever recorded. That covers the largest spread measured between sessions, even if the next session's value is that much above the highest so far";
- "Accepted risk. A spread larger than 2.5× between sessions has not been seen".

Counted as samples, the first pass shows the opposite.

**Counterexample: router, Python.**
- Without the first pass, the recorded values are 5.996 (*first*), 8 (*review*, rounded) and 7.935 (*idle*).
- Amendment 3's rule gives 2.5 × 8 = 20, so a limit of 20 s.
- The first pass measured 25.6 (round 2's unrounded figure; round 1 gives 26).
- That is **above the limit the rule gave from the other sessions**, at 3.2 times the highest value recorded before it. The rule's own test case, "the next session's value is that much above the highest so far", happened, and the rule did not cover it.
- Measured as amendment 3 measures spread (larger over smaller, `amendment-3/judge2.md`), router Python is now 25.6 / 5.996 = 4.27×, and regex TypeScript is 145 / 39.270 = 3.69×. Both are above 2.5.

**Why it decides the case.**
- Amendment 6 fixes the three cells the pass touches, but leaves the other 18 cells at 2.5 × their maximum.
- It also leaves amendment 3's statements that 2.5 covers the spread and that a larger spread "has not been seen". Amendment 6's own input now contradicts those statements.
- A native limit set too low is the direction amendment 3 ("Why it matters") and amendment 1 name as the one that moves 4c toward a false pass for Onuri.
- So the record cannot both count these values as method noise and keep a margin justified by a method-noise spread the values exceed.
- The alternative reading does not rescue the record. On it, the values were driven by load: the reviewer's own words were "these numbers move with load", the load was 2.3–5.6 with other builders running, and the runs of each case were consecutive. Then amendment 6's stated reason, "samples of the method noise", is wrong. So is amendment 3's "the cause is not load", at least for these extremes.
- Either way, a claim the decision rests on is contradicted by the evidence it cites.

**What drove 145, 103, 87 and 26.** It was not the wrapper.
- Round 2 notes that the fork-then-exec wrapper's pre-exec cost is constant, and so is in both `S` and `C` and cancels in `C − S`.
- It enters `L` once, through `S`: about 0.4 ms. The 0.4 ms figure is round 1's Rust `S`, 1.08 against 0.69 ms.
- Amendment 6's "about 0.4 ms of `C − S`, about 0.4 s of `L`" is therefore an upper bound in the safe direction, but not what its source says.
- The size came from load bursts at 2.3–5.6, consecutive runs per case (a burst lifts all 5 runs of one case), and the maximum over 39–107 per-case medians, times 1,000.

## The other grounds and the attack points

1. **Scope (ground 1): not refuted.** There is no human step, no constitutional article, no waived reproducer, and the author does not build or merge.
2. **Principle (ground 2): not refuted.** A looser native limit only adds native passes. That is a bias against Onuri, which the ADR accepts.
3. **Variant verdicts: none change, and none moves toward a false Onuri pass.** The largest native per-case CPU times in the three cells (`README.md@65a9679`) are:

   | Cell | Largest per-case CPU (variant) | Old limit | New limit |
   |---|---|---|---|
   | regex TypeScript | 0.698 s (`worse2`) | 200 s | 500 s |
   | linker TypeScript | 0.160 s (`rebuild`) | 200 s | 500 s |
   | router Python | 0.045 s (`worse2`) | 20 s | 100 s |

   - Every native variant passes under both the old and the new limits. The Onuri column is untouched, and the bias list stays 1 / 0 / 0.
   - Raising a native limit cannot create a "passes in Onuri, fails in a native language" entry. It can only remove one.
4. **The grade net: not refuted.**
   - 500 s is within decision 2's 600 s cap, and `RLIMIT_CPU` stays under the probe's 2,705 s.
   - One case's net is 2 × 500 + 30 = 1,030 s. The cases of a grade share the 2,700 s net, so it holds at most two full case nets, or about five cases that each use their full 500 s of single-threaded CPU.
   - A sixth such case is cut, and the cut is a tallied `wall_net` failure. The texts state that, and an attempt whose final grade ended in `wall_net` is regraded at a load below 2.
   - This is the structure amendment 3 already accepted for router TypeScript at 500 s.
   - For a uniform slowdown, the grade net binds first in any case: regex TypeScript has 107 cases, so about 25 s per case. The step from 200 to 500 s matters only for a program whose excess falls on five or fewer cases.
   - Amendment 6's sentence "A 500 s case's net is 1,030 s, inside the grade's 2,700 s" is true for one case. It should add the five-case bound.
5. **Revert (ground 5): not refuted.** Dropping the pass restores 200, 200 and 20 s. The texts, `NATIVE_LIMITS` and the README follow, and the variant verdicts are the same either way.
6. **One recommendation (ground 6): not refuted.**
7. **Citation precision (a text cure, not decisive).**
   - "Why" attributes all four values to the round-1 comment. Round 1 states 145, 87 and 26.
   - Linker TypeScript's 103 appears only in round 2 (Q1: "Its TypeScript linker value was 103", computed as 102.8). Round 2 also gives router Python as 25.6.
   - The table's "103 → 257.5" and "26 → 65" should read 102.8 → 257 and 25.6 → 64, citing round 2. The grid values are unchanged.

## Cure (for the revision)

Keep the decision to count the pass, and make the record consistent with it. Amendment 6 must:
1. **State the held-out result.** Router Python's first-pass value, 25.6, lies above the 20 s that amendment 3's rule gave from the other sessions, at 3.2 times the highest value before it. Counted with the other sessions, the spread is up to 4.27× (router Python) and 3.69× (regex TypeScript).
2. **Then take one of these two positions on the other 18 cells, as one recommendation:**
   - **(a) Raise the multiplier to cover the observed jump** (at least 3.2), and recompute all 21 cells. At 3.2 none exceeds 500 s, and four cells change beyond amendment 6's three: TypeScript minidb and transport go from 100 to 200 s, and Python linker and transport from 20 to 50 s. No Rust cell changes. At the larger-over-smaller measure of 4.27, regex TypeScript becomes 619 s and comes back under amendment 3's 500 s rule.
   - **(b) Keep 2.5,** and rewrite amendment 3's "Why" and "Accepted risk". They would say that a draw above 2.5 times the then-highest has been seen once in 21 cells (router Python, at load 2.3–5.6, consecutive runs). They would say why that is still accepted (for example, that it is load-driven and grading records the load), and that the record keeps the CPU time of every native case ending on its limit. If load is named as the cause, amend amendment 3's "the cause is not load" to match.
3. **Correct the wrapper sentence.** The wrapper's constant cost cancels in `C − S` and adds about 0.4 ms to `L` through `S`. The large values came from load bursts and consecutive runs.
4. **Cite round 2** for linker TypeScript (102.8) and router Python (25.6).
5. **Add the five-case bound** to the grade-net sentence.

## Security

None. The change only loosens native CPU limits that `RLIMIT_CPU`, the case net, the 2,700 s grade net and the cgroup still bound.
