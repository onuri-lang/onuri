verdict: not refuted
ground: none
model: claude-opus-5-5
prompt: onuri-lang/harness agents/judge/AGENT.md@af7eb6c
ADR: docs/adr/0055-probe-ceiling-shape-a.md (Amendment 1)@39de7e9
security: none
re-check of: none

Sources:
- `docs/adr/0055-probe-ceiling-shape-a.md@39de7e9` (decisions 1–3, Amendment 1) and `docs/decisions/LOG.md@39de7e9`;
- `docs/adr/0010-stage-2-plan.md@cc46d66` (decision 3, criteria 4a–4c and their "To revert"; decision 5, "Tasks" and "Statistics, fixed before any data");
- `docs/adr/0020-stage-2-harder-build-tasks.md@cc46d66` (header "Amends", decision 1 load e); `docs/adr/0053-stage-2-build-tasks-after-the-second-ceiling.md@cc46d66` ("Size was not load"); `docs/adr/0007-decision-principles.md@cc46d66` (principle 4); `docs/adr/0044-decision-agent.md@cc46d66` (decisions 4 and 5); `docs/adr/0008-*.md@cc46d66` (decision 2); `CONSTITUTION.md@cc46d66` (3.3, 6.2, 6.6, 6.7, 7.3, 7.4, Article 9);
- `bench/stage2/README.md@cc46d66` ("Task design", "Authoring a task" step 3) and `interp/tests/stage2.rs@cc46d66` (`code_lines`, `MIN_LINES`, `MAINTENANCE_MIN_CODE`);
- the references under `pilot/reference/*/{a,rust}/@cc46d66`, and in the harness `bench-hidden/reference/*/{a,rust}/@af7eb6c`, counted with `code_lines`'s rule (trimmed, non-blank, not starting with `//`);
- onuri PR #246 at `f307831` (`bench/stage2/shape-a/DESIGN.md`, "Risks and open points" 1 and 4); harness PR #22 at `3ef1845` (the hidden design's text-draft note and "Risks" 1–2).

No hidden name, text, case or per-task figure is quoted here.

## Ground 1 (fails): in scope

- **No protected article.** The amendment changes one size constant in a task-design rule. It does not touch CONSTITUTION 6.6, 6.7, 7.3, 7.4 or Article 9.
- **No human step** is treated as done. No credential, login, money or hardware is involved.
- **Not self-built or self-merged.** The PR is open, unreviewed and unmerged. The test change (`interp/tests/stage2.rs`, a shape-A list with its own minimum) is left to "the builder of the first shape-A task". So the decision agent does not write the code that implements it.
- **CONSTITUTION 3.3** (criteria by ADR before a stage starts) is not breached. ADR-0010 decision 3's own "To revert" says "a later ADR changes a criterion (ADR-0007 principle 4)". ADR-0007 principle 4 lets agents update stage criteria by ADR. The 600-line rule is not a stop line (ADR-0010 section 6 lists those), so ADR-0044 decision 5's carve-out for stop lines does not apply either.

## Ground 2 (fails): no principle broken

The change ships no result, wrong or right. It opens no security or memory-safety hole, rejects no safe code, and gives up nothing of the ideal. The `stage2.rs` check stays mechanical, so a reference below the new floor still fails a test and cannot pass silently.

## Ground 3 (fails): the claims it rests on hold

**Is this a post-hoc change to a pre-registered test?** No.
- **What was pre-registered.** ADR-0010 decision 5 fixes only one block "before any data": the heading "Statistics, fixed before any data" covers the primary test, the secondary family, power and reporting. The size floor sits in the "Tasks" table above it. That table is task design, and it has been amended twice already:
  - ADR-0020, after the first guard's ceiling: 4 → 6 files and a new load table. Its header says "ADR-0010's guard, protocol, statistics and budget are unchanged".
  - ADR-0053, after the second ceiling: the guard is replaced.
- **What the amendment leaves alone.** Amendment 1 changes the same table in the same way. Criteria 4a–4c keep their text, and so do the primary and secondary tests and the task count (8 + 4).
- **No outcome is used.** No shape-A task has been graded on either model of the comparison. The amendment is driven by a design estimate of the hidden reference's length, not by results. The cold Opus solves are mentioned "for the record" only, and they do not bear on the size floor. This is not what ADR-0055 decision 1 ruled out ("a change of criterion now would change the test because the data came in").

**Could the lower floor bias 4b or 4c?** No bias is shown in either direction.
- **The floor binds rarely.** It only matters for a shape-A reference that would land between 500 and 599 code lines. At most 4 of the 12 full-run tasks are shape A (ADR-0055 decision 3).
- **4b.** A lighter task can only move toward a ceiling, so toward 4b *not* passing. That is the conservative direction, and the mini guard (ADR-0055 decision 2, item 3) is there to catch it.
- **4c.**
  - *The possible direction.* In principle, a lighter task pushes every language toward the ceiling, which makes 4c easier to meet. That is the direction that favours Onuri.
  - *Why it is not shown.* The load removed is size and transcribable commands, and the evidence says that load does not separate languages:
    - ADR-0053: 721 lines of Python written in one pass;
    - the 2026-12-08 probe, on references of 610 lines or more: Onuri 12/12, and the native languages are no higher (ADR-0055 table).
  - *What the alternative would add.* Commands that carry no scale add more of the same transcribable rules, on which Onuri has not lost.
  - *Both languages.* The floor applies to the Onuri and Rust references alike. Python and TypeScript never had a size rule.
- **Conclusion.** A direction that holds only in principle, with no measurement behind it, is a concern, not a refutation.

**The figures check out.**
- **"The active build tasks' Rust references have 610–927 code lines."** Recounted with `code_lines`'s rule:
  - the 5 active public build tasks: 610–927;
  - the 3 active hidden build tasks (the harness candidate and the maintenance tasks excluded): inside that range.
  - True.
- **"500 is within about 20% of the smallest active build reference (610 lines)."** 500 / 610 = 0.82, so 18% below. True as worded.
  - It is looser per language: the smallest active *Onuri* build reference is 664 code lines (public set; the hidden ones are larger), and 500 is 25% below that.
  - The comparability claim still holds on firmer ground the amendment does not cite: ADR-0010 decision 5 already admits 500-code-line Onuri and Rust programs in the same 12-task set. Maintenance starting programs need "at least 500 lines of code" (`stage2.rs` `MAINTENANCE_MIN_CODE = 500`; `README.md`, "Task design").
- **"The design's estimate of 550–650"** matches harness PR #22's text-draft note, and "core about 100 lines" matches it too.
- **ADR-0053's finding** is quoted correctly ("Size was not load", 721 against 752 lines).

**Why 500 and not 550?** 550 is the low end of a single author's estimate, not a measurement. A floor exactly at that point binds whenever the estimate is slightly optimistic, and then the case comes back for another amendment.
- 500 leaves one estimate-width of margin below the estimate.
- It coincides with the set's existing lower size bound (the maintenance floor).
- It stays inside the band the amendment states.

Choosing 550 instead is a preference, not a refutation.

**Is "no padding" checkable?** Partly. This is not a ground, but it is recorded for the builder and the reviewer:
- *"Only the commands the design names"* is checkable by set comparison: the task text's commands against the design's text draft.
- *"No command may be added just to reach a line count"* is a statement of intent, as the existing README rule ("without padding") always was.
- **One ambiguity.** The public design (`DESIGN.md@f307831`, "Risks" 1) *names* fallback commands whose stated purpose is to reach the floor: per-class counts of units sent, and a report of the order of finishes. They are "named by the design" and, at the same time, "added just to reach a line count". The amendment's intent clause excludes them, and its revert note ("require the design to name further commands") confirms that reading. So the rule is not open, but it is not pinned to a commit either. Recommended, not required: the cure text below.

**One unsupported precision, not load-bearing.** "A cold Opus run solved both candidates … in about 7 minutes": both design PRs say "in a few minutes" (the method seen in about one minute, or under one). Nothing in the decision rests on the 7.

**A self-contradiction, not load-bearing.** The amendment says "No hidden name or figure is stated here". It then states two figures about the hidden candidate (a core of about 100 lines, and a Rust reference of 550–650). Neither is a name, a text, a case, a solution or a per-task result (ADR-0008 decision 2). Both describe the reference's length, not its method. Attempts never see this repository (ADR-0010 decision 5, isolation). So I do not count it as a leak. The sentence should still be corrected (cure text below).

## Ground 4 (fails): no veto or RFC bypassed

- PR #247 has no review and no comment. No domain veto or security veto is open against it.
- A benchmark task-size rule is not core (grammar, types, memory model, IR, constitution), so CONSTITUTION 6.2 does not apply.

## Ground 5 (fails): the revert works

"Set the shape-A minimum back to 600, and require the design to name further commands that carry no scale until the references reach it."
- This restores the earlier state: one floor of 600 for every build task, and the designs' own fallback (onuri #246 "Risks" 1; harness #22 "Risks" 1) of named no-scale commands.
- The LOG row is historical and stays, as for every reverted decision.
- One limit should be known. If the revert comes after a shape-A task with a reference between 500 and 599 lines has been probed or run, enlarging that task changes its text. By ADR-0020 decision 5's precedent, that is retire-and-replace, not an edit in place. Before any such run the revert is a constant change plus authoring. This is how every task-design revert in this series behaves, and it does not make the note unusable.

## Ground 6 (fails): one recommendation

- **The decision.** One constant (500), for one class (shape-A tasks), in both languages, with the other rules unchanged.
- **The options not taken** (raising the command count, an open-ended exception) are named and declined.
- **What is left implicit.** The case of a reference still under 500 is not addressed. With the intent clause, authors cannot pad, so it can only come back to the decision agent, as the designs already say. The `stage2.rs` floor blocks it mechanically in the meantime. Nothing is left as a choice.

## Hidden-leak check

I compared every added line of the diff word by word against the names of all hidden tasks and the hidden candidate, and against the distinctive command words of the hidden draft. There were 0 matches. The diff contains no hidden text, case, solution or per-task result. The only hidden-related content is the two length figures above, which are not a leak under ADR-0008 decision 2.

## Recommended cure text (not required; for the merge or the builder's PR)

1. In "Why", replace "No hidden name or figure is stated here." with: "No hidden name, text, case or per-task result is stated here; the two length figures below describe the hidden reference's size, not its content."
2. In "Decision", after "No padding.", add: "The commands are those of the text drafts at onuri #246 (`bench/stage2/shape-a/DESIGN.md`, the draft's command list, at the commit that merges) and harness #22 (the text-draft note, likewise). The fallback commands that `DESIGN.md` 'Risks' 1 lists for reaching 600 are not among them. A reference still below 500 code lines goes to the decision agent."
3. In "For the record", replace "in about 7 minutes" with "in a few minutes (the method seen in about a minute)".
4. Optional: after the comparability sentence, add "ADR-0010 decision 5's maintenance starting programs already have a floor of 500 code lines in Onuri and Rust." This is the stronger support for comparability.
