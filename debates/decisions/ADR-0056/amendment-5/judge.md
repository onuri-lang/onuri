```
verdict: refuted
ground: 3
model: claude-opus-5-5
prompt: onuri-lang/harness agents/judge/AGENT.md@56a7887
ADR: ADR-0056 amendment 5@f55edbf
security: hidden-set confidentiality (ADR-0008 decision 2): three sentences of the amendment state per-task results of hidden tasks; they must go, and the precedent of #263 (closed for the same reason) applies; see "Leak check"
re-check of: none
```

# Judge: ADR-0056 amendment 5

Sources, read as data:
- the amendment, its LOG row, the PR body and its one commit: `docs/adr/0056-shape-b-contract-graded-tasks.md@f55edbf`, `docs/decisions/LOG.md@f55edbf`, onuri #284;
- ADR-0007, ADR-0008 decision 2, ADR-0010 (criteria 4b and 4c, the primary test), ADR-0044, ADR-0053, ADR-0054, ADR-0055, ADR-0056 decisions 1–6 and amendments 1–4 with their judge files, `bench/stage2/README.md` ("The gate mode"), all at `origin/main@bbbab93`;
- in the harness, read and not quoted: the wave-1 gate record (`harness@56a7887`), the runner re-gate record (`harness` branch `records/shapeB-regate-wave1@c1fbd56`), the shape-B mini-guard results (`harness@bbc83aa`).

CI on #284 at `f55edbf`: `native-x64`, `qemu-thumb`, `a64-native`, `wasm-node`, `gpu-lavapipe` green; `test` and `selfhost-thumb2` still running when read. Docs only.

## The refutation: ground 3. The screen does not count the failure that item 1 is built to cause, and the size measure of items 1–2 does not bind the search the smaller model actually writes

### (b) Timeouts are excluded, yet a timeout is item 1's mechanism

Item 1: "Each hidden case's state space is at least 2^40, so exhaustive search cannot finish in any language", and "the naive form fails in every language". Item 2 checks exactly that: the naive search fails natively, under a timeout, on at least 30% of hidden cases. So the failure item 1 designs for is a **limit failure**: the program runs out of time.

Item 3: "the smaller model's failures count only if the checker rejected a wrong answer, not a spec ambiguity, a checker fault or a spent step pool." The gate is Python only (`bench/stage2/README.md@bbbab93`, "The gate mode": model `haiku`, Python, Python 100 s), so it has no step pool; its analogue is the wall-clock limit. Read as written, a Haiku attempt that writes exhaustive search and times out on the hidden cases produces no output for the checker to reject, so it is not a counted failure.

The evidence cited says this is the likely case. The runner re-gate record (harness, read not quoted) shows all six runner attempts on the three wave-1 drafts were exhaustive depth-first search with memoised failures or backtracking, as in every wave-1 subagent solve. On an item-1 draft, that same program is the one that times out. A variant on which Haiku writes it three times **fails the screen** (zero counted failures), although it is precisely the separation item 1 bets on. Only failures that a budgeted search or a greedy fallback converts into wrong output would count. So item 3 measures a different property from the one item 1 designs, and the amendment's "Why it should separate" does not hold for the screen it orders.

It also diverges from the outcome 4b uses: in a benchmark grade a timeout is a failure (ADR-0008, follow-up of decision 4: "A spent budget counts as a timeout"), and 4b is final success. The screen would then reject variants that fail Haiku in exactly the way the benchmark counts.

The amendment cannot be read both ways: it does not say whether an uncounted attempt is rerun, counted as a pass, or simply dropped from "up to 3". That is also a gap under ground 6.

### (c) "State space at least 2^40" does not bind memoised search

Item 1 sizes by "the search space", and item 2's script reports "the state space of every hidden case". But the smaller model's searches memoise failed states. A memoised search costs the number of **distinct reachable memo keys**, not the nominal configurations. If the intended solution is a low-degree polynomial algorithm over the problem's own structure, the most likely form of it is a dynamic program, and a memoised search keyed on the right state *is* that dynamic program. A case can then have 2^40 nominal states and a polynomial number of reachable keys, and Haiku's habitual program passes.

Item 2's naive check has the same hole. "A reference naive search, run natively under a timeout" does not say which search or which timeout:
- **Which naive.** Plain enumeration of 2^40 configurations fails trivially on every case, so the 30% bar is vacuous for it. The search that matters is the one observed: DFS with a failed-state memo and the obvious prunes. The amendment does not require it.
- **Which limits.** ADR-0054's native limits come from the authored references (amendment 6's rule), and no reference exists before the gate. The gate has its own limits (Rust 5 s, Python 100 s, TypeScript 200 s). The amendment names neither.

So items 1–2 can certify a variant as "exhaustive search cannot finish" when the only search the smaller model has been seen to write would finish. That makes the claim unsupported by the cited evidence (ground 3).

### The cure (one revision)

1. **Count limit failures.** A counted Haiku failure is any final-grade failure of a hidden case under the gate's fixed limits: a wrong output the checker rejects, **or a timeout or memory limit**, provided item 2 has shown that the intended solution and the plain correct design fit those limits on every case with at least 10× margin, so that the limit is not what binds a correct design. Exclude only harness faults and checker faults (rechecked or rerun by the gate mode's own rules). Say what happens to an excluded attempt: it is rerun once and does not use a slot among the 3.
2. **"Spec ambiguity" by a rule, not by judgement after the fact.** Either drop the exclusion, or decide it before the result is read, by a fresh agent that is told neither the model nor the outcome. A text fixed for an ambiguity is an edit, so it makes a new variant within K (item 3's own rule).
3. **Size by the search the smaller model writes.** Replace "state space" with a bound on the distinct states a memoised search must visit, or measure it directly. Item 2's naive reference is: an exhaustive DFS with a failed-state memo keyed on the full search state, plus the cheap prunes the text makes obvious, written by a fresh agent from the text alone and blind to the intended solution, run under the gate's native limits in Python, TypeScript and Rust. It must fail at least 30% of hidden cases in each.
4. **Fill the open branches of item 3:**
   - If the confirmation fails, say whether the screen continues with the next variant in order or the redesign is spent. (Both are defensible; see (a). It must be one.)
   - On exhaustion, say which variant is authored for amendment 3's exhausted path, fixed by order (for example the last in order), never by results.
   - If every variant failed on the **Opus** side, the slot is too hard, not exhausted. Say whether it takes decision 2's "rejected by (a)" path (the decision agent), as amendment 1 item 2 does for an Opus failure. Amendment 3's exhausted path (authoring, then a 3-of-3 Haiku guard) would author a task Opus cannot solve and never test that.
5. **Name the Opus instrument.** The gate mode fixes `haiku` in code (amendment 4 item 2). Say whether the 3 + 3 Opus solves are cold subagent solves (as amendment 4's floor) or runner attempts. If runner attempts, the settings change needs its own line, and the cost line must use a measured Opus per-attempt cost (amendment 3 item 4 calls it unmeasured).
6. **Remove the three leaking sentences** (see "Leak check").

## Attacks (a)–(f)

**(a) Selection and multiplicity. Not a refutation, but the amendment misstates what the confirmation buys, and reverses amendment 3 item 2 without saying so.**

Let `p` be the smaller model's true pass rate on a variant and `q` Opus's, attempts independent. One screen passes with `s = P(Haiku ≤ 1 pass of 3) · P(Opus ≥ 2 of 3)`; the confirmation is an independent second draw, so a given variant is accepted with `s²`. Over K = 3 variants at the same rates:

| `p` | `q` | one screen | screen + confirmation | slot accepts some variant: next variant after a failed confirmation | slot accepts: failed confirmation spends the redesign |
|---|---|---|---|---|---|
| 0.3 | 0.7 | 0.62 | 0.38 | 0.76 | 0.58 |
| 0.3 | 0.9 | 0.76 | 0.58 | 0.93 | 0.75 |
| 0.5 | 0.9 | 0.49 | 0.24 | 0.55 | 0.42 |
| 0.6 | 0.9 | 0.34 | 0.12 | 0.31 | 0.25 |
| 0.7 | 0.9 | 0.21 | 0.04 | 0.13 | 0.11 |
| 0.8 | 0.9 | 0.10 | 0.01 | 0.03 | 0.03 |

- **False separation is controlled.** A variant on which Haiku passes 0.7 of the time is accepted about 4% of the time per variant, at most about 13% per slot. The confirmation does correct for picking the first passing variant: it is a fresh draw, so conditional on selection its result is unbiased. The fixed order also prevents picking by size of the gap. That much of "Why it stays honest" is right.
- **But it is bought with false rejections, and that is the error amendment 3 item 2 called the costlier one** ("a false reject is silent ... can throw away a task in the useful range"). By amendment 3's own table, `p` = 0.5 with `q` = 0.9 passes 4b 100% of the time, and `p` = 0.3 with `q` = 0.7 passes 99%. This screen accepts such a variant with 24% and 38%. Amendment 3 moved the gate to a lenient sequential rule for exactly this reason; amendment 5 makes it about six times stricter (two independent draws on both models) without naming that reversal or weighing it. The revision should state the trade, with this table or its own.
- **4b and selection on its outcome variable.** 4b compares Opus 5.5 against the smaller model on final success (ADR-0010 decision 3, criterion 4b). Screening on "Haiku fails, Opus passes" *is* screening on 4b's contrast. It does not inflate 4b's p-value: gate attempts are never tallied, and the set's probe and the run use fresh attempts, so the permutation test is valid conditional on the chosen tasks (regression to the mean works against separation, not for it). What it changes is what 4b means. ADR-0010 says 4b "tests the instrument"; a set screened on the same contrast shows that *these* tasks separate the pair, which is weaker. Amendments 1–4 already gated on Haiku failure, so this is not new in kind, only stronger. The 4b record should say that the build tasks were screened on the 4b contrast and give the screen's counts beside the run's. 4c is not biased toward Onuri by this: the screen sees Python only, and tasks near Opus's floor make 4c harder for Onuri, not easier.

**(b), (c):** the refutation above.

**(c), the rest: feasibility of the numbers.**
- **The checker's certificate check costs no Onuri steps.** The checker is trusted Rust in the grader, after the program, bounded at 1 s per case, outside the 2,700 s net (decision 6 rule 3). Only the program's *production* of a certificate counts against 1.6·10^8, and that is part of the intended solution's port, which item 2 measures. Fine.
- **"At most about O(n³)" does not fit at full input size.** Inputs reach 256 words. n³ at n = 256 is about 1.7·10^7 per case; over about 30–40 hidden cases that is 5–7·10^8 basic operations before Onuri's per-operation step cost, several times the pool. O(n³) fits only for n up to about 60–80, which still allows 2^40 nominal states. Item 2's port measurement will catch this, so it is not a ground; the guide should say "O(n³) only for n ≲ 64" or "O(n²)".
- **Certificates against "no wording points at a known dual".** A contract that asks for an optimality or infeasibility certificate must define its format, and a certificate format usually names the dual or the structure the insight is about. Item 1 asks for both. The screen will measure the result, but the design agent should be told the tension, and the Opus approach reports of amendment 1 item 1 should be kept as the check.
- **Shape A had "naive fails in every language" too.** ADR-0055's candidates met that bar and ceilinged 6/6 (ADR-0056 Context). Item 1's only distinguishing feature from shape A is "non-textbook". "Why it should separate" should cite that contrary evidence; it is a bet, as the amendment says, and on thinner evidence than it implies.

**(d) Opus ≥ 2 of 3. Consistent in direction, but not stated as a change.** Amendment 4 item 2's floor is one Opus solve that passes. "At least 2 of 3, twice" is a stricter floor. It is defensible: the primary model must solve the task, and one solve is a noisy forecast (amendment 3 item 2's own argument). But the amendment should say it supersedes amendment 4 item 2's "a slot passes the gate if ..." for screened variants, and what an Opus-side exhaustion leads to (cure 4). It is not a change to amendment 4's *fixed settings* (prompt, turns, reply format, limits), so the no-gate-shopping rule is not breached.

**(e) Leak check.** See below; it is the `security` line.

**(f) Revert and cost.**
- **Revert: not refuted, with a gap.** Each item has a line. Missing: what happens to a variant already accepted and in authoring under item 3 when items 2–3 are reverted. Say it finishes authoring and enters the set's probe like any gated draft (as amendment 4's revert does for its item 2).
- **Cost: partly unsupported.** The smaller model's side is right, and cheaper than stated: the runner re-gate's attempts cost under USD 0.06 each (harness record). Opus's side depends on the unnamed instrument (cure 5). If it is the cold-subagent solve, it is within the Max plan and the slot's USD cost is well under 1. If it is the runner, the USD 1–3 has no measured basis.

## The other grounds

1. **Scope: not refuted.** No human step is treated as done; nothing in 6.6, 6.7, 7.3, 7.4 or Article 9 is amended; the decision agent builds nothing and approves nothing of its own.
2. **Principles: not refuted.** Gate results are never tallied; no result is made silently wrong by the screen. (The 4b disclosure in (a) is advice, not a ground.)
4. **Veto or RFC: not refuted.** No open veto; no core change.
5. **Revert: not refuted**, with the gap in (f).
6. **One recommendation: not refuted as the main ground,** but the confirmation-failure branch, the exhausted variant, and the uncounted-attempt rule are open (cures 1 and 4).

## Leak check (ADR-0008 decision 2)

ADR-0008 decision 2: nothing about hidden tasks' content goes into this repository, "and no per-task results". Amendment 1's first PR (#263) was closed for stating hidden per-task results. Three sentences of amendment 5 do so. I do not restate what they disclose.
- "Reading", its last sentence ("Under the same runner, the two authored tasks of the mini guard ..."): it states a result of the hidden mini-guard candidate beyond the public verdict and `nandkv`'s count.
- "Why it should separate", its first sentence ("The only failures the smaller model has shown ..."): it characterises the failures of the hidden mini-guard candidate and a property of its cases.
- "Why it should separate", its second sentence ("Every draft without those features fell to search."): it states the runner re-gate result of the hidden wave-1 draft, which the amendment's own "The hidden slot" bullet keeps in the harness.

No hidden name, text, case or solution appears; the LOG row and the PR body are clean. By decision 2's own test ("its text or a solution appears in a public place"), no hidden task needs retiring, but the hidden mini-guard candidate's record should note the disclosure.

**Cure:** reword with public evidence only (`nandkv`'s failure and the public drafts' re-gate), and keep the hidden slots' contribution as "the hidden slots' records are in the harness". Because the sentences are in this PR's history, follow #263's precedent: close #284 and open the revision from a fresh branch, and do not merge a commit that contains them.

## Whether #284 may merge

No. Refuted on ground 3 (items 1–3 are inconsistent: the screen does not count the timeout failure item 1 designs for, and the 2^40 measure does not bind the memoised search the smaller model writes). The decision agent revises once under cures 1–6, from a fresh PR without the leaking sentences, and a fresh judge re-checks it.
