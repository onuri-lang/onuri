# Idea round for ADR-0054 (after the second refutation, `judge2.md@0ce068e`)

Run under ADR-0044 decision 3. Three idea agents (model `opus`), each in a fresh context. Each was given the same brief: the problem, the constraints, the evidence of both refutations, and the judge's cure among the refuted designs. None saw another's answer. Their answers are summarised here; the decision is ADR-0054 revision 3.

Candidates compared:
- the three agents' proposals (I1–I3);
- the three options the coordinator named (a, b, d), where an agent did not already cover them.

| # | Candidate | Survives both refutations? | Revertibility | Kept / dropped |
|---|---|---|---|---|
| a | The judge's cure: per-task `B` capped at 1.6·10^9; tasks whose `2 × V` is over the cap go back for decision; symmetry claimed only under the cap | Mostly. Two cases near the cap still pass 3,000 s and end `over_time` (untallied), so the band of revision 2 remains. Sending tasks back leaves the case open | Constants and text | Dropped: dominated by I2, which closes the `over_time` band with the same constants |
| b | Steps only, no wall net below the deadline, fewer cases per grade | Yes, if the case count is cut far enough | Low: it changes every task's case set, and attempts graded on it | Dropped: least revertible of the standing options |
| d | Per task, check that the naive variants' Onuri grades fit the deadline; drop a task from the active set if not | Yes | Low: it changes 4b's 12-task pool (ADR-0053) | Dropped: changes the measured set |
| I1 | Per-task cap (`min(1.6·10^9, max(1.5·10^8, 1000 R, 2 V))`) and a grade pool of 1.6·10^9 steps; a 2,400 s case net and a 2,800 s grade net, each a tallied failure (`net_fail`) | Yes: no budget beyond what finishes, and no Onuri `over_time` | High (constants), but it keeps the per-task R and V derivation | Dropped in favour of I2: the same effect with fewer parts |
| I2 | One grade pool `G` = 1.6·10^9 steps across all cases; a cumulative 2,700 s wall net per grade that ends as a tallied failure (`wall_net`); no per-task R/V formula; one shared sentence in every text; the variants measured only to list the residual bias | Yes. `G` × 1.5 µs = 2,400 s < 2,700 s < 3,000 s, so nothing the budget allows is out of reach, and a failing program cannot become `over_time` | Highest: two constants and one shared sentence; per-case budgets come back by resetting two counters | **Kept**, extended to the native languages (both I1 and I2 noted the same hole there) |
| I3 | Trim the oversized cases so naive variants fit; per-grade budget 10^9; cost-model surcharges so that steps bound seconds | Yes | Lowest: trimmed cases invalidate every attempt graded on them, and the surcharges change every published count | Dropped: least revertible. Its cost-model point is the record's finding 4, left open |
