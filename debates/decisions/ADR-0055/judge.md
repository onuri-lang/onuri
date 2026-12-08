verdict: refuted
ground: 3
model: claude-opus-5-5
prompt: onuri-lang/harness agents/judge/AGENT.md@ff2cbd0
ADR: ADR-0055@d8ea4c2
security: none
re-check of: none

# Judge: ADR-0055 (the 4b probe gave a ceiling; shape A as ADR-0053 decided)

Sources: `docs/adr/0055-probe-ceiling-shape-a.md@d8ea4c2`, `docs/decisions/LOG.md@d8ea4c2`;
`docs/adr/0010-stage-2-plan.md`, `0053-stage-2-build-tasks-after-the-second-ceiling.md`,
`0054-grader-limits-per-language.md` (amendments 1–7), `0044`, `0007`,
`bench/stage2/README.md` at `19d1a5a`; PR #224 (the `guard.py` reuse check). I did not open the
guard record: the ADR's public table is enough for every argument below, and nothing here names
or locates a hidden task.

## The refutation (ground 3, two counts)

### Count 1: the kept tasks are chosen on one noisy draw, and that same draw is then reused

Decision 3 keeps "the build tasks that separated in the probe" because "they already carry the
difference 4b needs", and lets them "reuse their 2026-12-08 attempts" in the new set's probe if
PR #224's check passes them. The Dissent rejects replacing them: "costs authoring with no gain".

1. **The probe does not show which tasks carry a difference.** It is one attempt per cell:
   3 failed attempts out of 48. From the public table, each separating task has exactly one
   failed attempt (3 failures, 3 separating tasks). Three events cannot tell "3 tasks are hard"
   from "all 12 are slightly hard". Under the plain homogeneous reading (failure rate 3/48 per
   attempt on every task), a task shows a failure in 4 attempts with probability
   1 − (15/16)^4 ≈ 23%, and in the full run's 12 attempts (4 languages × 3 runs) with
   1 − (15/16)^12 ≈ 54%. Under that reading the kept tasks are no likelier to fail again than
   any other task. The ADR's sentence "at most 3 tasks can separate here … whatever the primary
   model does" treats the same draw as exact in the other direction. ADR-0053's ceiling rule
   applies as written (decision 1 stands on the rule), but neither statement is shown.
2. **Reuse makes the selection decide the gate.** PR #224 reuses an attempt when its inputs are
   unchanged and a regrade gives the recorded result. A failed attempt regrades as a failure, so
   each kept task enters the new probe already counted as "can separate". Three of the 6 that
   ADR-0053 decision 1 requires are then fixed by the selection, not measured. The bar the new
   probe applies to the shape-A tasks drops from 6 to 3, and its verdict overstates what the full
   run will see (regression to the mean). A full run that then fails 4b counts against the stop
   line "2 designs fail criterion 4b" (ADR-0010 section 6).
3. **The selection tilts 4c toward Onuri, and the ADR does not say so.** All three failed
   attempts were in Rust and Python (public table: Onuri and TypeScript 12/12). So the kept tasks
   are exactly those where a native language failed and Onuri did not. If difficulty correlates
   across models, keeping them lowers the worst native language under the primary model. ADR-0054
   treats this direction as the unsafe one for 4c ("the direction that can make 4c pass
   falsely", amendment 3). The Dissent's "no gain" is therefore contradicted by the ADR's own
   table: replacing the tasks, or not choosing them by outcome, gives a 4c set not selected on
   native failures.

### Count 2: the variant bar in decision 2 item 2 is not commensurate, and part of it cannot be measured

Decision 2 item 2 requires the naive and half-measure variants to fail at least 2 heavy cases by
at least 5× the limit in every language, "by steps against Onuri's pool, and by CPU time against
`L`", with ADR-0054 unchanged.

1. **Natively, 5× `L` means roughly 17,000× the reference or more.** Under amendment 6,
   `L` ≥ 3.44 × (`S` + 1000 × (`C` − `S`)), rounded up on the grid. A heavy case's variant must
   use at least about 5 × 3.44 × 1000 ≈ 1.7·10^4 times the reference's work on that case, and up
   to about 2.5 times more where the grid rounds up. A half-measure (by its nature within a
   modest factor of the reference) will not reach that at any scale the I/O rule allows
   (`u32` words, at most 256 in and out, `bench/stage2/README.md@19d1a5a` line 457).
2. **In Onuri the bar is a fixed per-grade pool.** `G` = 1.6·10^9 steps across all cases
   (ADR-0054 decision 1), not a per-case limit, so "a heavy case fails by 5× the pool" has no
   defined meaning. Read as 8·10^9 steps, it cannot be shown by a grade: at the recorded
   0.21–1.5 µs per step that is about 1,700–12,000 s, past the 2,700 s grade net and the 3,000 s
   deadline, and the pool stops the run at `G` anyway.
3. **Consequence.** A variant 10²–10³ times the reference at the heavy scale fails Onuri's pool
   and passes every native limit. That is the bias against Onuri that ADR-0054 decision 1 lists
   and publishes, but the ADR makes it a rejection rule instead. As written, the rule rejects
   most honest shape-A candidates on the half-measure, or pushes the scale to where Onuri's
   reference grade nears `G` and the grade net. The ADR states the requirement but shows no
   check that it can be met.

## The other grounds and attacks tried

- **4b power (attack 1): not a refutation.** ADR-0010's primary test is an exact two-sided
  sign-flip test over the 12 per-task differences. Best case (k tasks all favouring the primary
  model, the rest exactly 0): k = 5 gives 0.0625; **k = 6 gives 2/64 = 0.031**; k = 8 gives
  2/256 = 0.0078; k = 12 gives 2/4096 ≈ 0.00049. So 6 can pass, and the ADR claims 6 only as
  necessary (as ADR-0053 does). The margin is thin. With equal differences of 1/12, 6 in favour
  and 1 against give p = 0.125, and 6 in favour with 2 against give 0.29. One extra primary-model
  failure on a ceiling task undoes 6 small separations. Six large differences (for example 6/12
  each) with one small one against still give 0.031. So 4b rests on shape-A tasks with large
  differences, not on the kept tasks' single failures, which is one more reason for count 1.
  The revision should say this in a line. It is not a ground.
- **Python-only mini guard (attack 2): not a refutation.** ADR-0053 decision 3's stated reason
  ("a Python failure is the hardest kind of failure for the smaller model") is contradicted by
  the probe: Python is the smaller model's weakest column (10/12). The gate still does its job.
  A task can separate on a failure in any one language (ADR-0053 decision 2), so a Python
  failure is enough. A Python 5–6/6 makes the other languages likely at ceiling too, so "too
  easy" stays sound. A ceiling in Onuri or TypeScript does not stop 4b. The new set's
  four-language probe still comes before the full run. The revision should note that the reason
  changed.
- **Ground 1:** no human step is treated as done (the token paste is listed as Lumina's), no
  protected article is amended, and the author did not approve its own change. **Ground 2:** no
  silently wrong result. Count 1's 4c tilt is a selection bias, argued above under ground 3.
  **Ground 4:** no veto is open, and no core change is made.
- **Ground 5 (partly).** "To revert" has no line for decision 2: the plan, the variant bar, the
  no-Fable rule and the mini guard's terms. Decision 1's line ("reopen … by a new ADR") does not
  restore decision 2's added specifics. This must be fixed in the revision. On its own it would
  be a ground-5 refutation. It is reported here under the same revision.
- **Ground 6:** one recommendation.
- **Text (attack 5).** No hidden task name, text or per-task figure is in the ADR or the LOG
  line. The one Onuri pass reclassified under the steps rule is not located. The totals agree:
  final 45/48, first try 44/48, Python 10/12 = 83.3%, Onuri 11/12 = 91.7%. Cost: USD 2.96 is
  stated, the mini guard about USD 0.4, and authoring is given in sessions. That is adequate.

## What the revision must do (cure)

1. **Decision 3, count 1.**
   - The new set's probe runs fresh attempts on every task it contains, kept tasks included.
     No 2026-12-08 attempt is reused in that probe or in the full run. Extra cost: the kept
     tasks' cells, about USD 0.06 each.
   - Either choose the kept build tasks by a rule fixed before looking at outcomes, or replace
     them. If they are kept by outcome, the ADR states that they were selected on native-only
     failures, and that this biases 4c toward Onuri. The full run's record then also reports 4c
     on the set without the outcome-selected tasks, and 4c is met only if it holds on both.
   - Replace "at most 3 tasks can separate here … whatever the primary model does" with:
     ADR-0053's rule gives a ceiling on one draw per cell.
2. **Decision 2 item 2, count 2.**
   - Define the Onuri bar per grade: the variant's whole grade needs at least 5 × `G` steps,
     counted by an uncapped step-count run, not by a timed grade.
   - State the native bar's size: 5 × `L`, about 1.7·10^4 times the reference's per-case work
     or more. Choose each candidate's scale so the naive variant meets both bars.
   - Either drop the half-measure from the 5× rule, or give it a bar it can meet (it fails at
     least 2 heavy cases in every language). A half-measure that fails only in Onuri goes on
     ADR-0054's published bias list.
3. **Add a "To revert" line for decision 2.**
4. **Add one line each:** on 4b's thin margin at 6 (attack 1), and on the Python mini guard's
   changed reason (attack 2).

## Security

None.
