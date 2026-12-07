verdict: refuted
ground: 3
model: claude-opus-5-5
prompt: onuri-lang/harness agents/judge/AGENT.md@a535a51
ADR: docs/adr/0054-grader-limits-per-language.md (Amendment 6, revised)@d80071a
security: none
re-check of: debates/decisions/ADR-0054/amendment-6/judge.md@f57e91c

Sources:
- `docs/adr/0054-grader-limits-per-language.md@d80071a` (decisions 2 and 3; amendments 3, 5 and 6);
- `debates/decisions/ADR-0054/amendment-6/judge.md@f57e91c`, `debates/decisions/ADR-0054/amendment-5/judge2.md@f57e91c`, `debates/decisions/ADR-0054/amendment-3/judge2.md@f57e91c`;
- `pilot/variants/README.md@65a9679` (PR #231: "How stable `L` is"; the *idle* run is `c8ee4a1`, committed 2026-12-07 21:22 +0900, measured 21:03–21:15 +0900);
- PR #231's reviews: round 1 (`https://github.com/onuri-lang/onuri/pull/231#issuecomment-7480144389`, posted 11:10 UTC = 20:10 +0900) and round 2 (`https://github.com/onuri-lang/onuri/pull/231#issuecomment-7484795452`, Q1).

## Does the revision answer the first refutation?

Mostly, yes. It takes option (a) of the first verdict's cure:
- it counts the first pass;
- it states the held-out result;
- it raises the multiplier;
- it recomputes all 21 cells;
- it adds the five-case bound;
- it cites round 2 for 102.8 and 25.6.

**The table is correct as arithmetic.** I recomputed all 21 cells at 3.2 from every recorded value:
- *first*, *review* and *idle* from the README;
- the reviewer's first pass: TypeScript regex 145, TypeScript linker 102.8, TypeScript router 87, Python router 25.6 and Python linker 5.16 (round 2);
- the unrounded *review* value of router Python, 7.159 (round 2).

Every cell equals the ADR's table: Rust 2/5/2/2/5/5/5, Python 50/50/50/50/100/50/50, TypeScript 200/500/500/200/500/200/200.

But the revision replaces the refuted claim with a new numerical claim. It says 3.2 is "the largest measured ratio of a new draw over its cell's previous maximum", and makes that statistic the trigger of a self-updating rule. The evidence the amendment cites contradicts that claim under every ordering. Applied to the record, the rule it defines does not give 3.2.

## Ground 3 (holds): 3.2 is not the statistic the amendment names, and the self-updating rule fires on the existing record

**1. Order.** The measurements of each cell were taken in this order:
1. *first* (the PR's first commit);
2. the reviewer's first pass (round 1: "A first pass at load 2.3–5.6", taken before the paired table);
3. *review* (the paired table, in the round-1 comment at 20:10 +0900);
4. *idle* (21:03–21:15 +0900, after round 1).

The amendment's "previous maximum (8 s)" for router Python is the *review* value. That value was taken **after** the first pass. When the first pass was taken, the cell's maximum was *first*'s 5.996. So, as the amendment defines it, the ratio is 25.6 / 5.996 = **4.27**, not 3.2. The 3.2 divides the draw by a value recorded later. It is also not the order-free leave-one-out ratio: the largest of the others is *idle*'s 7.935 (the *review* figure 8 is rounded; unrounded it is 7.159), so that ratio is 25.6 / 7.935 = **3.23**.

**2. Every cell, both readings.** I computed the ratio over every cell (cells with one recorded value excluded):

| Reading | Largest ratios |
|---|---|
| Chronological, new draw over the cell's maximum before it (the amendment's definition) | minidb Rust 0.575 / 0.031 = **18.55** (*idle* over *first*); regex Rust 0.535 / 0.102 = 5.25; router Python 25.6 / 5.996 = 4.27; regex TypeScript 145 / 39.270 = 3.69 |
| Any ordering, a value over the maximum of the others in its cell | minidb Rust **18.55**; regex Rust 5.25; router Python 3.23; regex TypeScript 2.74 |

Under either reading, 3.2 is not the largest ratio. It is not the largest even with Rust left out (4.27 chronologically, 3.23 order-free).

**3. The self-updating rule, applied to the record, does not give this table.** The rule reads: "Whenever a new recorded measurement exceeds its cell's previous maximum by more than the current multiplier, the multiplier rises to that ratio." *Idle* was a new recorded measurement of minidb Rust, at 18.55 times the cell's previous maximum. Read literally, the multiplier is already 18.55. At 18.55:
- all seven TypeScript cells exceed 500 s (they reach the cap at any multiplier above 500 / 31.808 = 15.72) and so come back to the decision agent under amendment 3;
- Python goes to 200–500 s;
- Rust goes to 10–50 s.

The table in force and the rule that is supposed to maintain it disagree on the existing data.

**4. The ratio statistic is the wrong model for the small cells, so it cannot be the trigger.**
- Rust's `C − S` is 0.03–1.4 ms. Its drift is additive, about 0.5 ms (amendment 3's own cause list: `S` and `C` drift of a millisecond or less, times 1,000).
- A ratio over a near-zero base is unbounded: 0.031 → 0.575 is 18.55×, an absolute change of 0.544 s.
- The grid floor of 1 s is what actually covers those cells. That is why amendment 3's judge left "the millisecond Rust cells" out of the spread (`amendment-3/judge2.md@f57e91c`).
- A self-updating rule driven by that ratio ratchets on Rust noise. The multiplier is a running maximum of ratios, so it never falls and has no upper bound. Every cell is capped at 500 s, so the limits stop rising at the cap:
  - every TypeScript cell is at the cap at a multiplier ≥ 15.72;
  - every Python cell at ≥ 69.2 (500 / 7.228);
  - every Rust cell at ≥ 934.6 (500 / 0.535).

  The rule does not converge to anything the data support. On this record it is already past the TypeScript cap.

**5. 3.2 does not pass its own held-out test.** Apply the rule chronologically, with the grid: for each measurement, compute the limit the rule gives from that cell's earlier measurements, and check that the measurement lies at or below it.
- At **3.2** it fails on router Python. The *first* value gives 3.2 × 5.996 = 19.19, so a limit of 20 s, and the first pass then recorded 25.6. This is the same failure the first verdict found at 2.5.
- At 2.5 it also fails on regex TypeScript (2.5 × 39.270 → 100 s, then 145).
- The smallest multiplier that passes every cell is **above 20 / 5.996 = 3.336**.
- With the grid, the order-free version (leave-one-out) is weaker. It needs only a multiplier above 20 / 7.935 = 2.52, because router Python's other values lie just under the 20 s edge. So which reading is "right" changes the answer from 2.52 to 3.34. The amendment must name one. The chronological one is the honest test of "does the next session fall above `L`", which is the claim the amendment makes.

**6. Consequence for the false-pass direction.** I checked whether any cell is too low.
- **Against recorded history, none is.** The table at 3.2 is identical to the table at any multiplier in (3.336, 3.448]. Above 3.448, regex TypeScript passes 500 s. So the gridded chronological test passes on these exact limits. No recorded value lies above its limit, and no cell is in the false-pass direction relative to the record.
- **The direction comes back if the rule is followed as written.**
  - A future draw that exceeds a cell's maximum by between 3.2× and 3.34× raises the multiplier only to that ratio. That can leave limits below the 3.34 that history already requires.
  - If 4.27 is read as the stated statistic, cells already lie below it: billing and sched TypeScript (200 s against 223 and 212 s), regex and sched Python (50 s against 55.5 and 50.2 s), router Python (100 s against 109 s), five Rust cells (minidb, regex and billing at 2 s; transport and sched at 5 s), and regex TypeScript (619 s, above the cap).

  The cure below removes this ambiguity without changing a single limit.

The decision depends on this claim: it is the stated reason for 3.2 and the definition of the trigger. The cited evidence contradicts it. So ground 3 holds. The limits themselves stand.

## The other grounds

1. **Scope (ground 1): not refuted.** There is no human step and no constitutional article, no reproducer is waived, and the author neither builds nor merges.
2. **Principle (ground 2): not refuted.**
   - Raising native limits only adds native passes, the direction the ADR accepts.
   - The variant verdicts do not change. The largest native per-case CPU time in any changed cell is 0.698 s (regex TypeScript `worse2`, `README.md@65a9679`), and every limit is at least 2 s. The bias list stays 1 / 0 / 0.
3. **The grade net (decision 3): the arithmetic holds, with one qualifier missing.**
   - One case's net is 2 × 500 + 30 = 1,030 s.
   - Six cases at 500 s of CPU need at least 3,000 s of wall time if single-threaded, which is more than 2,700 s. Five need 2,500 s, which leaves 200 s for every other case.
   - So "more than 5 cases ... ends on the grade net, before it could reach a sixth case's limit" is right, but only for a single-threaded program, where wall time ≥ CPU time.
   - Threads are allowed (decision 1), and `RLIMIT_CPU` counts CPU across threads. A program on *k* busy threads reaches 500 s of CPU in about 500 / *k* s of wall time, so up to about 5*k* cases can each reach `L` inside the net.
   - That only weakens the "grade net binds first" remark. It does not create a false pass: each such case still ends on its own `RLIMIT_CPU` as a tallied failure.
   - Text cure: say "single-threaded" (or "wall time at least its CPU time").
4. **Veto or RFC (ground 4): not refuted.** No open veto. Core semantics are untouched.
5. **Revert (ground 5): not refuted.** Restoring 2.5 and dropping the pass restores amendment 3's table, with router Python at 20 s, and the note says so.
6. **One recommendation (ground 6): not refuted.** One multiplier is chosen, and 2.5 is rejected with a reason.

## Text items checked (not decisive)

- **The wrapper sentence is still wrong.** The first verdict's cure 3 said the wrapper's constant cost cancels in `C − S` and adds about 0.4 ms to `L` through `S`. The revision says "the wrapper adds only about 0.4 ms of `C − S`". That is the opposite: 0.4 ms of `C − S` would be 0.4 s of `L`. It should read: "the wrapper's constant cost cancels in `C − S`; it adds about 0.4 ms to `L` through `S`."
- **Causes.** "13 of 21 cells of the loaded *first* run lie below idle" is correct: I counted 13. "A burst can raise a single draw" is consistent with round 1's account of consecutive runs.
- **Amendment 3's pointer.** Amendment 6 now says the amendment 3 table is not current, and amendment 3's rule line and "Accepted risk" point to amendment 6. But amendment 3's own text still presents the old table as current:
  - the table carries no note of its own, and its legend still says "× 2.5";
  - it shows three cells with amendment 6's first-version ×2.5 figures (257.5, 362.5, 65), which match neither amendment;
  - its "Why" still says "at least 2.5 times";
  - its intro still says the sessions "differ by up to about 2.5× in a cell". That was already false for minidb and regex Rust, and is now false for router Python.

  A reader of amendment 3 alone gets a hybrid table. Put one line above that table: "Superseded: the limits in force are amendment 6's table." Either restore the three cells to amendment 3's own values, or leave them and say so in that line.
- **Amendment 5's text cures.**
  - Cure 1 is applied: item 3 names the `stage2.rs` test and the `bench/stage2/README.md` list.
  - Cure 2 is only half applied. "The variants inherit the fixed `nodes.ts`" was added, but the ambiguous sentence "The three TypeScript `regex` variants that inherit it get the same fix" was kept next to it. Delete that sentence.
  - Also, "The judge's re-check found..." is not part of the decision. It belongs in the "Why" or a citation (`amendment-5/judge2.md@f57e91c`).
- **Leak check.** This verdict adds no identifier from the hidden registry that is not already in the same public files. It names only task, language and variant names and figures already public in `pilot/variants/README.md` and this ADR.

## Cure (for the revision)

Keep the table exactly as it is. Change the statistic and the trigger so that they produce this table:

1. **Name the statistic as a held-out test with the grid, in time order.** For each cell, each measurement is checked against the limit the rule gives from that cell's earlier measurements. The multiplier is the smallest one under which no measurement lies above that limit.
   - On the record this is above 20 / 5.996 = 3.336 (router Python: *first* 5.996, then the first pass 25.6). Every other cell passes at a lower multiplier.
   - **Set the multiplier to 3.4.** It gives the same 21 limits, because any multiplier in (3.336, 3.448] does.
   - State the order of the measurements: *first*, the reviewer's first pass, *review*, *idle*.
2. **State the raw ratios instead of claiming 3.2 is the largest.**
   - Chronologically: router Python 4.27, regex TypeScript 3.69, regex Rust 5.25 and minidb Rust 18.55.
   - The Rust ratios are over millisecond bases, where drift is additive. The grid floor of 1 s, not the multiplier, covers them.
3. **Raise it on a breach, not on a ratio.** The multiplier changes only when a new recorded measurement lies **above its cell's limit in force**. It then rises to the smallest value that passes item 1's test over the whole record, and all 21 cells are recomputed in the same PR.
   - A breach in a cell already at 500 s cannot be cured by a multiplier. It goes to the decision agent (amendment 3's rule) and does not raise the multiplier.
   - **The bound.** The multiplier rises only when a native limit was actually exceeded, and each rise is to the smallest multiplier that covers the breach. It is never driven by Rust millisecond noise below the 1 s floor. The limits are capped at 500 s per cell. With the old ratio trigger, the existing minidb Rust ratio of 18.55 would already put every TypeScript cell above that cap.
4. **Text items:**
   - fix the wrapper sentence;
   - add "single-threaded" to the grade-net bound;
   - put a "superseded" line above amendment 3's table, and fix its "up to about 2.5×" intro or point it at amendment 6;
   - delete amendment 5's leftover "get the same fix" sentence.

## Security

None. The amendment only loosens native CPU limits, which `RLIMIT_CPU`, the case net, the 2,700 s grade net and the cgroup still bound. The cure changes no limit.
