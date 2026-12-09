```
verdict: refuted
ground: 3
model: claude-opus-5-5
prompt: onuri-lang/harness agents/judge/AGENT.md@85e6d60
ADR: ADR-0056 amendment 7@ea5901b
security: none
re-check of: debates/decisions/ADR-0056/amendment-7/judge.md@cacc890
```

# Judge (re-check): ADR-0056 amendment 7, revised

Sources, all read as data:
- `docs/adr/0056-shape-b-contract-graded-tasks.md@ea5901b` (amendment 7 as revised; amendments 1–6 as on `main@36a793e`);
- `docs/decisions/LOG.md@ea5901b`;
- `debates/decisions/ADR-0056/amendment-7/judge.md@cacc890`;
- `docs/adr/0054-grader-limits-per-language.md@36a793e`, decision 2 and amendments 3, 6 and 7;
- `bench/stage2/guard.py@36a793e` (`GATE_LIMITS_SECS`, `gate_settings`, `gate_limits_problem`);
- `interp/src/pilot.rs@36a793e` (`register_draft`, `run_draft`);
- `pilot/variants/measure.py@36a793e`.

The brief named head `03f9ee5`. No such object exists in `onuri-lang/onuri`. The PR's head is `ea5901b`, and that is the commit judged here.

## Does the revision answer the first refutation?

| First judge's cure | Answered? |
|---|---|
| 1. Fresh guard before authoring, 3/3 to retire, no reuse | **Yes.** Three new gate-mode attempts, and the screen's attempts are not counted. |
| 2. Name the instrument's differences (checker, limits, text) | **In substance, yes**, with a gap in how it would run (concern B below). The checker is named. The limit is the computed one, with 100 s as a recorded fallback that biases toward retiring. The text differences beyond the limits paragraph are not named. |
| 3. Cite the public screen record, with each variant's Opus result | **No.** See ground 3 below. |
| 4. Bound item 2 | **Yes.** At most one automatic replacement per original slot. A retired replacement goes to the decision agent. The replacement counts under the cap of three at once. The cost is stated. |
| 5. Revert with an in-flight clause | **Yes** for item 1. Item 2's revert is only implied ("Wave 2 otherwise keeps its planned size"). It should say that a retired slot goes back to amendment 3's decision-agent path. |

## Ground 3, which holds: the facts that trigger the amendment are still not cited, and the text says a record is committed that is not

The amendment acts only because `singleline` has "used up its last redesign under amendment 5's screen." That rests on the table: every variant's smaller-model side passed 2 of 2, every naive bar was met, and v1's Opus side stood at 1 of 1. The revision says:

> "It is committed as the public screen record amendment 5 item 3 requires, and cited there as `document-id@commit` once committed."

- **The first half is false at `ea5901b`.** `onuri-lang/onuri` has no screen record for `singleline` on `main@36a793e` or on any branch. The PR adds none.
- **The second half is a promise, not a citation.** CONSTITUTION 5.4 says a claim without `document-id@commit` "counts as opinion only." This was the first judge's 3c, and the revision repeats it.
- **Amendment 5 item 3 needs more than a results table.** It needs the registration (the K = 3 variants, their order and their hashes) in the public record for a public slot, **before any gate run**. Amendment 7 picks "the first in registered order". With no public registration, that order cannot be checked against the screen's timing.
  - The only screen material I found is on an unmerged branch of the private harness. Its own registry text says it was not yet committed or pushed when it was prepared. So the public pre-registration is in doubt as well as uncited.
  - That is a defect of the screen's conduct, not of this amendment. But this amendment rests on that screen.
- **The table is already out of date.** It says v1's Opus side is "passed 1 of 1; a second solve is running." The same unmerged harness branch records the second solve as passed (2 of 2). This shows the table is a snapshot, not a cited record.

**Is citing a record that has not merged acceptable?**
- **As the text's citation, yes.** A citation as `document-id@commit` to a pushed commit of the open public records PR makes the claim checkable, and that is what 5.4 asks.
- **For merging, no.** #290 must not merge before that record is on `main`. Otherwise `main` would carry a decision whose trigger cites a commit that may never reach `main`, because a branch can be rewritten or closed.
- The record must be in `onuri-lang/onuri` (the slot is public). A harness commit does not meet amendment 5 item 3.

Nothing else on this ground holds. The rest of the "Why" follows from amendments 3 and 5 as merged.

## Concerns a revision must also answer (not separate refutations)

**A. Is the ADR-0054 limit computable from a Python reference alone? Yes, but it is an estimate, and the method has to be named.**
- **It is per cell.** ADR-0054 decision 2 and amendments 3 and 6 compute each language's `L` from that language's own reference (`C`) and that runtime's do-nothing submission (`S`). The result is multiplied by 3.44 and rounded up to the grid. No Rust baseline and no other language enters the Python cell. So the computation the amendment names is well defined.
- **It is not "the Python limit the authored task would have".**
  - The authored limit comes from the authored Python reference, written by a fresh agent from the text (decision 2 item 3), not from the design agent's intended solution.
  - It also rises with every later recorded draw (ADR-0054 amendments 3, 6 and 7).
  - So the guard's limit is a one-draw estimate whose error can go either way. The text should call it that.
- **The method has to be ADR-0054's, or the figure is noise.**
  - With a Python `C − S` of about 10 ms (`singleline`'s intended reference measures about 20 ms at most per case in its uncommitted mechanical check), the factor of 1,000 makes `L` swing on a few milliseconds.
    - `S` = 10 ms gives 9.7 s, × 3.44, which is 33 s on the grid: **50 s**.
    - `S` = 5 ms gives 14.7 s, × 3.44, which is 51 s: **100 s**.
  - ADR-0054 amendment 7 forbids pairing an `S` from one method with a `C` from another for this reason.
  - The text must say that `C` and `S` are the medians of 5 load-gated runs by `measure.py`'s method on the probe host.
  - `measure.py limits` at `36a793e` takes registered tasks only, not a draft's cases file. So this either needs a small tool change or a stated equivalent procedure.
- **The bias is small here.** On these figures the computed limit is 50 or 100 s. The fallback is therefore at most one grid step (2×) looser for this slot.

**B. The guard cannot run under a computed limit through the gate mode as merged.**
- `guard.py@36a793e` fixes `GATE_LIMITS_SECS = {"python": 100, …}`.
- `gate_limits_problem` refuses any draft text whose limits paragraph does not state exactly Rust 5 s, Python 100 s and TypeScript 200 s.
- The limits are part of `gate_settings`, which are amendment 4 item 2's "fixed settings". Under that item, "any later change to them runs every slot again."
- The amendment says both "with amendment 4's fixed settings" and "the gate's own 100 s is not used." As written, those two cannot both hold.
- The fallback triggers only "if the limit cannot be computed", not if the merged mode cannot apply it.
- **What the text must say,** one or the other:
  - a guard-only limit parameter, made in a builder PR with its 6.6 review (amendment 4 item 1), stated not to change the screen's fixed settings, so that amendment 4 item 2's re-run is not triggered; its time belongs in the cost line;
  - or the fallback also applies when the merged gate mode cannot apply the computed limit.
- `pilot::register_draft` reads the limits from the text, so only `guard.py`'s check stands in the way.

**C. "Meets the Opus side" is defined, but its order and cost are not stated in full.**
- Amendment 5 item 3 defines it: at least 2 of 3 Opus solves pass. So it is defined for v2 and v3, which have none yet.
- "Opus solves run in that order until one variant does" implies:
  - v1's third solve if its second fails;
  - up to 3 solves each for v2 and v3;
  - stopping within a variant once 2 pass or 2 fail.
- **Worst case:** 8 more Opus solves, within the Max plan. Neither that nor the "no variant meets it" exit (amendment 5: too hard, to the decision agent) is in the text or the cost line.
- On the uncited harness record, v1 has met the Opus side, so this is likely moot. Once the record is cited, the text can say so.

**D. The text the guard sees.**
- The authored task's text also fills the examples (amendment 2 item 6), not only the limits.
- The first judge's cure 2 asked for this difference to be named. One sentence answers it.

## The other grounds, tried

- **Ground 1:** fails. There is no human step and no protected article. The amendment waives no security objection, and the decision agent does not approve its own change.
- **Ground 2:** fails. Gate and guard results are never tallied (`guard.py` marks `gate: true, tallied: false`). The checker and limit biases are named, and they cost a slot, not a wrong tally.
- **Ground 4:** fails. No open veto, no core change. A change to `guard.py` would go through its own 6.6 review (concern B).
- **Ground 5:** fails. Item 1's revert restores amendment 3's path, and the in-flight clause is there. Item 2's revert is implied (cure 5 above).
- **Ground 6:** fails. One rule per item. The 100 s fallback is a stated contingency, not an open choice.

## Leak check (ADR-0008 decision 2)

I checked the ADR text, the LOG row and the commit `ea5901b`:
- they name only the public slot `singleline`, its public variants' screen outcome, and public rules;
- the 64–78% naive-bar figure is the public slot's;
- I found no hidden slot name, method, per-task result, or inference about a hidden slot.

This judgment quotes no hidden material. It names no variant's design. Its one figure, the intended reference's per-case CPU time, is the public slot's.

## Cure

1. **Commit the public screen record** for `singleline` in `onuri-lang/onuri`: the registration with order and hashes, the blind naive results, every smaller-model attempt, and every Opus solve.
   - Cite it in the amendment as `document-id@commit`, and replace "It is committed" with that citation.
   - Update the table to the record: v1's Opus side, and whether v2 and v3 need solves.
   - State when the registration became public, relative to the first screen run. If it became public after the run, say so; amendment 5 item 3 needs it before.
   - **Merge order:** the records PR first, then #290.
2. **The limit:**
   - name the measurement method (ADR-0054's 5-run, load-gated medians, with a paired same-method `S`);
   - call the result an estimate of the authored limit;
   - say how the gate mode will apply it, or extend the fallback to "cannot be computed or applied" (concern B).
3. **State the Opus order and cost** in full (concern C), and the text difference (concern D).
4. **Revert of item 2:** a retired slot goes back to amendment 3's decision-agent path.

## May #290 merge?

No. This is a second refutation, on ground 3 (the first judge's 3c, not cured). Under the routing, the decision agent runs an idea round and takes the most revertible option standing. The substance of the revision answers the first judge's 3a and 3b.

Whatever option is taken, #290 should not merge until:
- the public screen record is on `main` and cited at a commit;
- the guard's limit is either applicable through the merged gate mode or covered by the fallback.

CI at the time of judging: the checks were listed with no conclusion yet. That does not bear on the verdict, because the change is documents only.
