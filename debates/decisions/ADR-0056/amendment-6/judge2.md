```
verdict: not refuted
ground: none
model: claude-opus-5-5
prompt: onuri-lang/harness agents/judge/AGENT.md@85e6d60
ADR: ADR-0056 amendment 6@dc3aa55
security: hidden-set confidentiality (ADR-0008 decision 2): item 1's secondary 4c figure, reported beside 4c, splits the hidden set and can expose one hidden task's per-language result; its "median and range" of 2–3 hidden sizes states each size; one phrase of item 1 and one bullet of judge.md must be withheld or rewritten before merge (see "Leak check")
re-check of: debates/decisions/ADR-0056/amendment-6/judge.md@9ffebef
```

# Judge (re-check): ADR-0056 amendment 6

Sources, read as data:
- the revised amendment, its LOG row, the PR body and the commits of #286: `docs/adr/0056-shape-b-contract-graded-tasks.md@dc3aa55`, `docs/decisions/LOG.md@dc3aa55`, onuri #286 (commits `351a9a4`, `9ffebef`, `dc3aa55`);
- the first judge: `debates/decisions/ADR-0056/amendment-6/judge.md@9ffebef`;
- ADR-0007, ADR-0008 decision 2, ADR-0010 (criteria 4b, 4c; decision 5 "Tasks"), ADR-0020 (decision 1, load e), ADR-0053, ADR-0054 (bias list; amendment 2, the stack limit), ADR-0055 and its amendment 1 with its judge, ADR-0056 decisions 1–6 and amendments 1–5 with their judge files, `interp/tests/stage2.rs` (`references_are_packages_and_long_enough`, `MIN_FILES_HARDER`, `MIN_LINES_SHAPE_A`), `interp/src/stage2/mod.rs` (`HARDER`, `SHAPE_B`), `bench/stage2/guard.py` (the gate's stated limits), all at `origin/main@f5296b5`;
- in the harness, read and not quoted: the hidden records, only to know what must not appear here.

CI on #286 at `dc3aa55`: `native-x64`, `qemu-thumb`, `a64-native`, `wasm-node`, `selfhost-thumb2`, `gpu-lavapipe` green; `test` still running when read. Docs only.

## Does the revision answer the first refutation?

**Yes, on every cure.**

1. **Item 1, the minimum's purposes.** Option (a) is taken in full. Both purposes are named (comparable load; a fair 4c), the class's size (up to 6 of the 8 shape-B build tasks: the three wave-1 last redesigns and the three wave-2 slots, by amendment 5 items 1 and 4), and the direction of the risk (toward Onuri). The costs are recorded: an ADR-0054 bias-list entry, reference sizes in the run record, and a secondary 4c figure fixed before any data. "Why (a) and not (b)" answers the independent-anchor point: the anchors ADR-0055 amendment 1 used lead back to 500, which is the rule in conflict.
2. **The 6 files.** Dropped for the class, with ADR-0010's 4-file package rule kept. This removes the padding-by-splitting contradiction the first judge named.
3. **Item 2.** The 10% measure is gone. A stated perturbation procedure, alternatives confirmed by the independent checker or the brute force, and acceptance by the authored checker: this is the first judge's preferred cure, with no threshold.
4. **Item 3's wording point.** Wave-2 first redesigns are now named.
5. **Item 4 (advice).** Only timeouts and stated memory, heap or stack limits count; the reference must be correct where it finishes; Python's default recursion limit is excluded. The stated stack matches ADR-0054 amendment 2 (8 MiB for every case child; V8's own limit for TypeScript) and the gate's stated limits (`guard.py`: "2 GiB (RLIMIT_DATA), 8 MiB stack").
6. **The provenance sentence** is gone from the ADR, the LOG row, the PR body and the revising commit. The leak cures are not complete; see "Leak check".

## Grounds tried

**1. Scope: not refuted.** No human step; nothing in CONSTITUTION 6.6, 6.7, 7.3, 7.4 or Article 9. Changing ADR-0010's size rule for a class is task design, settled by the judge of ADR-0055 amendment 1 and by the first judge here. The test's exemption list is left to a builder.

**2. Principles: not refuted.** No silently wrong result ships. Principle 1 is answered by item 1's costs: the risk toward Onuri is named, bounded to a class, and measured by a secondary figure fixed now.

**3. Unsupported: not refuted.** The questions the brief raised:

- **Is the secondary 4c figure well defined?** Yes, on the literal reading. It is criterion 4c (ADR-0010: Onuri's final success with the primary model, against the worst of the other three) over the tasks whose Onuri and Rust references have at least 500 code lines. The filter applies to every task alike, so a maintenance task is in if its references meet 500 code lines. **It cannot be empty** while the set holds the two shape-B tasks outside the class (the public `nandkv` and the first hidden candidate): decision 6 already requires 500 lines of them. Wording points, not grounds:
  - say whether maintenance tasks are in by their references' size or always in (the first judge's cure had them always in);
  - say that lines are counted as `interp/tests/stage2.rs` counts them (`code_lines`);
  - with only the two non-class shape-B tasks in it, the figure rests on 6 primary-model attempts per language. Say that it is reported with its task count.
  
  Its publication is the security concern below, not a ground.
- **Does item 3 let a slot skip amendment 1's "no textbook" aim at no cost? Yes, and it is consistent with the screen.**
  - For last redesigns, nothing changes: amendment 5 item 3 already made the first passing variant in the registered order the slot's last redesign, with no further check. Item 3 states it.
  - For wave-2 first redesigns, item 3 drops a veto that amendment 1 had. The screen is pre-registered (amendment 5 item 3: settings, order and hashes frozen before any gate run). A second, post-hoc criterion that throws away a variant the screen accepted would undo that pre-registration. The aim's purpose (the smaller model will not recall a known solution) is what the screen measures directly: 3 attempts of the smaller model under the benchmark's own runner.
  - The aim itself stays as a design rule (amendment 5 item 1: no scale or wording points at a textbook method) and as a recorded note.
  - **The residual risk, named and not a ground:** a 3-attempt screen with up to 3 variants selects on noise, and a named textbook method was an independent prior signal against an easy task. Since amendment 3 item 1, a ceiling in the set's probe is the fifth ceiling, so easy tasks that pass the screen by chance do cost something. **Advice:** the 4b run's screening disclosure (amendment 5 item 3, "Records") gives the number of accepted tasks whose record notes a named textbook method, so that a probe ceiling can be read against it. Say also that the note comes from the Opus solves' approach reports; the smaller model's gate mode writes none.
- **Is the perturbation procedure checkable and committed?** It is stated in the task's record before authoring is accepted, and each alternative is confirmed by an independent instrument, so a reviewer can check it. Three gaps, as advice:
  - **It can be vacuous.** Nothing requires the procedure to cover the freedoms the contract grants, and "a case where it yields none needs no alternative". A procedure that yields nothing passes. **Advice:** the procedure lists every choice the text leaves open (each tie, order, "either" or symmetry), the independent review checks that list against the text, and a text that grants none says so.
  - **Who writes it** is not said. If the checker's author writes it, it can follow what the checker accepts. **Advice:** the independent checker's author writes it, or the independent review does.
  - **It is not in the suite that runs again.** Decision 6 rule 1 reruns "the references, the mistakes and the fuzz" after any checker fix. A fix that starts rejecting a valid alternative is exactly the tilt that rule guards against. **Advice:** commit the procedure as a script, keep its confirmed alternatives as fixtures, and rerun them under rule 1.
  - **Scope wording.** "This replaces the reading of 'materially different designs'" points at a reading that is not on `main`. The revert line ("the earlier rule of two materially different designs") shows the intent: for the class, the check replaces decision 6's two-design rule. Say that, so decision 2 item 3 ("two references of different designs") is not read as still binding the class.
- **Does "4-file" conflict with a test or a prior rule? No.** `references_are_packages_and_long_enough` requires `MIN_FILES_HARDER` (6) only for `stage2::HARDER`, and `MIN_FILES` (4) otherwise. A class task goes into `SHAPE_B` and not into `HARDER`, and gets the line exemption from the new list. A shape-B task outside the class must be in `HARDER` to get decision 6's 6 files, as `nandkv` is. ADR-0020's 6 files bind its harder set, and decision 6 applied them to shape B; this amendment changes decision 6 for the class only. The doc comment on `SHAPE_B` ("500 code lines and 6 files") needs the builder's update.
- **Item 4.** Consistent with ADR-0054 amendment 2 and the gate. Two points, as advice:
  - "Must be fixed before it counts": say that the naive reference's author fixes it blind, as amendment 5 item 2 requires of its writing.
  - The stated limits allow a thread with a larger stack (ADR-0054 decision 2, "Threads are allowed and not flagged": "the honest idiom for deep recursion in Python and Rust"). A main-thread stack overflow therefore measures depth that a plain program could avoid, not the distinct states amendment 5 item 1 sizes by. At input sizes of at most 256 words this should rarely bind. The task's record should say when a counted failure was a stack failure.

**4. Veto or RFC: not refuted.** No open veto; nothing in the core.

**5. Revert: not refuted.**
- **Item 1:** the 500 lines and 6 files return. A reference already under 500 then goes to the decision agent by amendment 2 item 5, which is the earlier state.
- **Item 3:** only wave-2 first redesigns had amendment 1's veto before; last redesigns were already settled by the screen (amendment 5 item 3). So restoring the veto for wave-2 first redesigns restores the earlier state.
- **Items 2 and 4:** each line restores decision 6, or the counting before this amendment.
- "May stay, as records" for the bias entry and the secondary figure is a choice left open in a revert note. It has no effect on any gate.

**6. One recommendation: not refuted.** Each item chooses one rule.

## Leak check (ADR-0008 decision 2)

Checked: the ADR text, the LOG row, the PR body, the three commit messages, the PR title, and `judge.md` as it would land on `main`.

**Explicit content: none.** No hidden name, text, case, method, size, limit or per-task result appears in the amendment, the LOG row or the PR body.

**Must change before #286 merges:**
1. **Item 1, "Why (a) and not (b)":** "any floor chosen now would be tuned to sizes already seen". [withheld under ADR-0008 decision 2] Write it prospectively, for example "a floor set after the class's references are written would be tuned to their sizes".
2. **`judge.md@9ffebef`, "Leak check", its "Inference" bullet and the cure under it:** they quote the sentence the revision removed and spell out what it allowed. Merged, they put that back on `main`. Replace that text with "[withheld under ADR-0008 decision 2]", as `amendment-5/judge-1.md` did. The cure line itself ("drop the provenance…") may stay.
3. **The secondary 4c figure splits the hidden set.** ADR-0008 decision 2 allows, in public, per-language totals for the hidden set only. The secondary figure covers some hidden tasks and not others, and public per-task results are published. Subtracting the public tasks' results from the figure gives the hidden tasks in the subset.
   - **A counterexample:** if no class task and no maintenance task meets 500 code lines, the subset is `nandkv` and the first hidden candidate. The figure, less `nandkv`'s public result, is that hidden task's per-language result.
   - **The cure:** the full figure is kept in the harness, and the public record gives it over the public tasks in the subset only. Or the public figure pools the hidden tasks only when the subset holds all of them or none.
4. **"The median and the range" of hidden reference sizes.** The class holds at most 2 hidden tasks (amendment 3 item 1), and the hidden build tasks are 3. A range over 2 values is the 2 values; a median and range over 3 are all 3. **The cure:** hidden sizes stay in the harness, and the public record says only how many hidden tasks are under 500 code lines.

**Residual, accepted:** the PR's first commit (`351a9a4`) stays visible in #286's history. It states no hidden content, so, as the first judge held, a fresh PR is not required. The squash commit's message must not carry `351a9a4`'s body; its subject line is clean.

**Timing.** #286 followed amendment 5 within hours. The revised text is prospective and cites only public sources, and every reading in it can be traced to the first judge's public cures. With items 1–2 above done, I find no remaining inference from the public record.

**This file** names no hidden task and quotes nothing from the harness.

## Whether #286 may merge

**Not refuted on any ground.** The `security` line is not `none`, so:
- **Before merge:** the decision agent makes leak changes 1–4 (one phrase of the ADR, one bullet of `judge.md` withheld, and the publication rules for the secondary figure and the hidden sizes). These are wording and publication rules. They do not change the decision, and no new judge is needed for them.
- **Before dependent work merges:** the 6.6 security reviewer sees the concern, as the routing says.
- **Also before merge:** `test` must finish green.

The rest is advice: item 1's wording points, item 2's three gaps and its scope sentence, item 3's disclosure count, and item 4's blind fix.
