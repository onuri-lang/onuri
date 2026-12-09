```
verdict: refuted
ground: 3
model: claude-opus-5-5
prompt: onuri-lang/harness agents/judge/AGENT.md@85e6d60
ADR: ADR-0056 amendment 6@351a9a4
security: hidden-set confidentiality (ADR-0008 decision 2): the amendment's provenance sentence, read with the public record, lets a reader attribute its four questions to a hidden slot; state the readings prospectively, without provenance (see "Leak check")
re-check of: none
```

# Judge: ADR-0056 amendment 6

Sources, read as data:
- the amendment, its LOG row, the PR body and its one commit: `docs/adr/0056-shape-b-contract-graded-tasks.md@351a9a4`, `docs/decisions/LOG.md@351a9a4`, onuri #286;
- ADR-0007, ADR-0008 decision 2, ADR-0010 (decision 3 criteria 4a–4c, decision 5 "Tasks"), ADR-0020 (Context, decision 1 load e), ADR-0053 ("Size was not load"), ADR-0054, ADR-0055 and its amendment 1, ADR-0056 decisions 1–6 and amendments 1–5, with their judge files, `interp/tests/stage2.rs` (`MIN_LINES`, `MIN_LINES_SHAPE_A`), all at `origin/main@f5296b5`;
- in the harness, read and not quoted: the hidden slots' records, only to know what must not appear here.

CI on #286 at `351a9a4`: `native-x64`, `qemu-thumb`, `a64-native`, `wasm-node`, `gpu-lavapipe` green; `test` and `selfhost-thumb2` still running when read. Docs only.

## Where the line minimum comes from

The brief asks whether the minimum was a proxy for task substance or for the size of the Onuri programs that 4c measures. The record says: mainly substance, with a stated 4c side.
- **ADR-0010 decision 5** (accepted by Lumina) sets the build-task shape: "a package of at least 4 files", references "at least 600 non-blank lines", with examples of real systems (an assembler with a linker pass, a small database with an index). It gives no purpose.
- **ADR-0020 decision 1, load e:** "size is load, not padding". Its Context gives the purpose of the whole load list: "so that a failure reflects how well a language lets an AI write a large correct program". That sentence is about the language comparison, which is 4c's question, not 4b's.
- **ADR-0053:** "Size was not load". The evidence is the smaller model writing 721 correct lines in one pass. It is about separating the **models** (4b), and says nothing about 4c.
- **ADR-0055 amendment 1** restates the purpose as "comparable load across the set". It lowered the floor to 500 for shape A only because 500 is within about 20% of the smallest active reference, and it rejected "an open-ended exception", which "would not keep the set comparable".
- **Its judge** (`debates/decisions/ADR-0055/amendment-1/judge.md`) named the 4c risk: a lighter task pushes every language toward the ceiling, which favours Onuri. It let the lower floor pass as a concern, not a refutation, on two conditions: the floor "binds rarely" (at most 4 of 12 tasks, between 500 and 599 lines), and ADR-0010 already admits 500-line programs in the set.
- **ADR-0056 decision 6 and amendment 2 item 5** carried the 500 floor to shape B; a shortfall comes to the decision agent.

## The refutation: ground 3. Item 1 rests on a reading of the minimum's purpose that its own sources do not support, and it removes the conditions under which a lower floor was accepted

**The claim the item depends on.** "The rule's purpose was comparable load", together with "ADR-0053 already found that size was not load", so the minimum now only invites padding.

**What the cited sources show.**
1. **Comparability is the purpose the amendment names, and it drops it without a word.** ADR-0055 amendment 1, the rule's own source, says an open-ended exception does not keep the set comparable. Item 1 is an exception with no floor at all. The amendment does not say comparability is kept, or why it no longer matters.
2. **The class is not small.** By amendment 5 item 4, wave 2 uses amendment 5's direction from its first draft. So the class is the three wave-1 last redesigns plus the three wave-2 slots: up to 6 of the 8 build tasks, half of the 12-task set. The first judge's "binds rarely" condition is gone. So is the 500-line bound that kept such tasks next to the maintenance programs.
3. **ADR-0053's finding does not reach 4c.** It shows that size does not make the smaller model fail. It does not show that program size is irrelevant to how well an agent writes Onuri, which is what ADR-0020 tied size to. The plausible direction is the unsafe one. A compact insight task is equally hard in every language, while Onuri's own handicap (an unfamiliar language, with no training data for the agent) grows with the amount of code written. Shrinking the code therefore narrows the gap that 4c tests, toward a pass. This is not measured; the 2026-12-08 probe on 610-line references showed no Onuri loss. But the amendment neither states the direction nor answers it, and ADR-0007 principle 1 ("AI agents write it correctly", not traded away by default) makes it a question the decision has to answer, not one it can skip.
4. **The kept 6-file rule contradicts the item's own reasoning.** The item argues that a minimum on a compact design invites padding. A minimum of 6 files on a compact design invites padding by splitting, for the same reason. "Reviewers check that the references are written naturally" is offered for lines; nothing says what a natural split into at least 6 files of a compact program is.

"A lower floor would be tuned to whatever sizes were seen" is also not the only alternative. ADR-0055 amendment 1 chose its floor by an anchor fixed independently of the candidate (the smallest active reference, and ADR-0010's maintenance size), not by the candidate's size.

**A second unsupported point: item 2 is not measurable as written.**
- The measure is "outputs differ on at least 10% of the hidden cases that have more than one valid output". To compute it, one must know which cases have more than one valid output.
- At hidden-case size, the brute force cannot enumerate. It decides the relation only on the fuzz's small inputs.
- If the multiplicity of a case is known only from the outputs at hand, and the only outputs at hand are the two references, then every case in the denominator is one where they differ. The ratio is then 100% whenever it is defined, and the test passes vacuously.
- **As a proxy, the measure is also indirect.** What decision 6 guards against is a checker that rejects valid outputs unlike the references'. Ten per cent of disagreement between two references tests that only on the cases where they happen to disagree. The tie-break-variant fallback has no threshold at all: one differing case satisfies "chooses differently".

## The cure (one revision)

1. **Item 1: answer the minimum's two purposes, or keep a floor.** Either:
   - **(a) keep the exemption, and add:**
     - a paragraph that names the comparability purpose (ADR-0055 amendment 1) and ADR-0020's 4c purpose, states the direction (toward Onuri) and the size of the class (up to 6 of 12 tasks), and says why it is accepted;
     - an entry on ADR-0054's bias list for compact build tasks;
     - in the run record, the Onuri and Rust reference sizes for each public task and only the class's aggregate for hidden ones;
     - 4c also reported, as a secondary figure that gates nothing, on the tasks that meet the size rule (the maintenance tasks and the shape-B tasks outside the class). The figure is fixed now, before any data;
   - **(b) or keep a floor** for the class, from an anchor fixed independently of any candidate's size, as amendment 1 did.
   - **Either way, the 6 files:** either drop the 6-file rule for the class along with the line count, or state what a natural split is (for example one module per concern the text names: input, validation, construction, certificate, output) and have reviewers apply it to files as to lines.
2. **Item 2: make it measurable, or test the thing itself.**
   - **Better, and checkable:** for every hidden case, a set of alternative outputs that the **independent** checker or the brute force accepts, made by stated perturbations of the references' outputs (another tie-break, another order, a local move that keeps validity). The authored checker must accept every one of them. This tests checker tuning directly, with no threshold.
   - **Otherwise,** define the denominator by a stated procedure that does not depend on the references disagreeing, and give the tie-break variant a threshold.
3. **Item 4: count the naive reference's failures by limit only** (judge-2 of amendment 5, advice). As written, a crash from a bug does not count, but a wrong output from the same bug does. Item 4's own "To revert" line ("only wrong outputs and timeouts ... count") shows that wrong outputs count now. Count only timeouts and the stated memory, heap and stack limits. Require the naive reference to be correct on every case it finishes and on the visible cases; a wrong output means its blind author fixes it, and it is run again.
   - Say that Python's default recursion limit is not a stated limit. ADR-0054's stack text states the depth after `sys.setrecursionlimit`.
   - A stack crash measures search **depth**, not the distinct states that amendment 5 item 1 sizes by, and an explicit stack removes it. So it should count only where the naive reference already uses the stated depth and still overflows.
4. **Leaks:** see below.

## Grounds tried

**1. Scope: not refuted.**
- No human step is treated as done. Nothing in CONSTITUTION 6.6, 6.7, 7.3, 7.4 or Article 9 is amended.
- The size rule is task design in ADR-0010 decision 5's "Tasks" table. Agents have amended it before (ADR-0020, ADR-0055 amendment 1) under ADR-0007 principle 4, and it is not a stop line. The judge of ADR-0055 amendment 1 settled this point.
- The test's exemption list is left to a builder, and the decision agent approves nothing of its own.

**2. Principles: not refuted on its own.** No silently wrong result is shipped. Principle 1 bears on item 1, and it is folded into the ground-3 refutation above.

**3. Unsupported: refuted** (item 1; item 2 above). Items 3 and 4 tried:
- **Item 3 against amendment 1's "no textbook" aim. Consistent, with one wording point.**
  - Amendment 1's report check was a proxy for "the smaller model will not recall the solution". The screen measures that directly: 3 attempts of the smaller model, under the benchmark's runner.
  - Amendment 1's sanction (use the second redesign) cannot operate on a last redesign.
  - Amendment 5 item 1 keeps "no textbook method" as an aim of the direction, and item 3 keeps it as a recorded note. The amendment-1 and amendment-5 judges had advised keeping the Opus approach reports as the check, and that advice is met.
  - **The wording point.** Wave-2 slots get two screened redesigns (amendment 5 item 4). Item 3's text "after the screen has passed" also covers a wave-2 **first** redesign, but its Why speaks only of the last. Say whether a named textbook method still spends a wave-2 first redesign under amendment 1.
- **Item 4 against amendment 5's counted failures, and judge-2's advice on #285. Consistent in direction, but half-adopted (cure 3).**
  - Amendment 5 item 3 counts memory limits for the screen's attempts. Counting a memo exhausting the stated limit as a failure of the naive bar is in line with it.
  - "The same rule amendment 5 sets" is loose. Amendment 5 counts every final-grade failure except harness and checker faults, bug crashes included. Item 4 excludes bug crashes. That is the right choice for a measuring instrument, but it is a different rule, and it should be described as one.

**4. Veto or RFC: not refuted.** No open veto, and nothing in the core changes.

**5. Revert: not refuted.** Each item has a line, and following it restores the earlier state. Item 1's revert should also say what happens to a reference already authored below 500: it goes to the decision agent, as amendment 2 item 5 says.

**6. One recommendation: not refuted.** Each item chooses one rule.

**Minor.** The section is dated 2026-12-10; the commit is of 2026-12-09.

## Leak check (ADR-0008 decision 2)

Checked: the ADR text, the LOG row, the PR body and the commit message.
- **Explicit content: none.** No hidden name, domain, text, case, method, size, limit or per-task result appears. The hidden slots appear only as "in the harness".
- **Inference: a concern.** The amendment says it comes "from questions raised while authoring under amendment 5", and the PR body says the same. The public record shows no registration, screen or authoring of a public amendment-5 slot. Together, these let a reader attribute the four questions to a hidden slot, and read each item as a fact about it. I do not say here which of them hold.
  - **The cure:** in the revision, drop the provenance from the ADR, the LOG row, the PR body and the commit message. State the four readings as prospective rules for the class, justified from public sources only, as above.
  - Since nothing explicit leaked, a fresh branch is not required, unlike #263 and #284. A squash merge keeps only the revised text on `main`.
- **The test's exemption list.** It must name public tasks only in `interp/tests/stage2.rs`. A hidden task's exemption belongs only in the harness's own test.
- **This file** names no hidden task, and quotes nothing from the harness.

## Whether #286 may merge

No. It is refuted on ground 3, and it has a security concern. The decision agent revises it once, answering cures 1–4 and the leak concern, and a fresh judge re-checks it. Until then, the rules in force apply (decision 6 and amendment 2 item 5). CI `test` and `selfhost-thumb2` were still running when read.
