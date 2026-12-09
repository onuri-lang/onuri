```
verdict: not refuted
ground: none
model: claude-opus-5-5
prompt: onuri-lang/harness agents/judge/AGENT.md@bbc83aa
ADR: ADR-0056 amendment 4@8e6573e
security: the revision dropped "outside the agent's view" from item 1 and never carried "the visible reply carries no hidden-case detail"; both must be in the ADR and the builder's brief before the gate mode's 6.6 review; see "Security"
re-check of: debates/decisions/ADR-0056/amendment-4/judge.md@d3c9240
```

# Judge (re-check): ADR-0056 amendment 4

Sources, read as data:
- the revised amendment, its LOG row, the PR body and its three commits: `docs/adr/0056-shape-b-contract-graded-tasks.md@8e6573e`, `docs/decisions/LOG.md@8e6573e`, onuri #277, `d238892`, `d3c9240`, `8e6573e`;
- the first judge: `debates/decisions/ADR-0056/amendment-4/judge.md@d3c9240`;
- ADR-0056 (decisions 1–6), amendments 1–3 and their judge files, ADR-0007, ADR-0008 decision 2, ADR-0010, ADR-0044 decision 3, ADR-0053, ADR-0054, ADR-0055, `bench/stage2/README.md`, `bench/stage2/guard.py`, all at `origin/main@05bb6f1`;
- in the harness, read and not quoted, to check the amendment's claims and what must not leak: `onuri-lang/harness@bbc83aa` and the wave-1 gate record, now merged at `onuri-lang/harness@56a7887`.

CI on #277 at `8e6573e`: `native-x64`, `qemu-thumb`, `a64-native`, `wasm-node`, `selfhost-thumb2`, `gpu-lavapipe` green; `test` still running when read. Docs only.

## Does the revision answer the first refutation?

**Yes.** The first judge refuted item 3 on ground 3: its direction (move the burden into the validity predicate) and its pre-gate proof were already met by a draft Haiku passed. The revision withdraws the direction, names the three things against it (the rule-dense ceilings, decision 1's "not a list of rules to transcribe", the `clearing` mutants), states that no evidence shows the smaller model misimplements such predicates, keeps the proof only as a necessary condition (a committed script, rules and misreadings listed, a fixed order), and sends the direction to an idea round after item 2's result. That is cure 1 as written. The refuted claim no longer appears in any form the decision rests on.

**The other cures, item by item:**

| First judge's cure | Applied? |
|---|---|
| (a) settings fixed in code with the prompt's SHA-256 before any re-gate; same for all slots; a change re-runs every slot | yes (item 2, "Fixed settings") |
| (a) subagent results kept and reported beside the runner's | yes |
| (a) outcome indicative, not "confirmed" | in item 2, yes; item 4 still says "the confirmed instrument" (fix the word) |
| (a) "evidence points both ways" overstates H1; item 1 stands on construct validity alone | **no**: the sentence stays, and item 1 lost its "Why" line instead of gaining that one. Not load-bearing now that item 2 calls the outcome indicative, so not a refutation; say it |
| (a) checker fault → regrade saved outputs; rerun only if a visible round the agent saw was affected | yes |
| (b) grading-side differences named | yes (prototype Python checker and runner, not Rust under `pilot`; prompt from the draft by the benchmark's template) |
| (c) proof: rule list, listed misreadings, enumeration order, runnable script | yes, except that an independent review tries to add a misreading (as decision 2 does for middle forms) and that a hidden slot's script lives in the harness; add both |
| (d) rule stated once for every slot, the Opus floor included | stated; see "The Opus floor" below |
| (d) harness record committed or marked as the coordinator's | marked; it is now committed (`harness@56a7887`), so cite it |
| (e) revert gaps, total cost, date | yes (date 2026-12-09; USD 2–4; every item has a revert line) |
| Security points into the builder's brief and 6.6 review | three of four; and one property the first version had was dropped. See "Security" |

## Grounds tried

1. **Out of scope: not refuted.** No human-only step: the runner spends API money under the token Lumina decided to keep for the benchmark phase (ADR-0056 decision 6), as the mini guards did; leak checks per run continue. Nothing in 6.6, 6.7, 7.3, 7.4 or Article 9 is amended; item 1 orders the 6.6 review. The decision agent builds nothing. One wording point: "an idea round decides the last redesign's direction" contradicts ADR-0044 decision 3 ("Idea agents advise. They do not decide"). Write "the decision agent decides, after an idea round under ADR-0044 decision 3, in an amendment a judge checks".
2. **Against a principle: not refuted.** Gate results are never tallied and never count toward a ceiling; the set's probe stays the arbiter (amendment 3 item 1). No benchmark number can come out silently wrong from items 1–4.
3. **Unsupported: not refuted.** The amendment's factual claims about the public drafts (both Haiku solves and the Opus solve passed every case; 1–2 minutes and 1–2 grade rounds each; exhaustive search with memoised failures) match the wave-1 record at `harness@56a7887`. The `clearing` summary ("9 of them fail 4–33 hidden cases") matches the first judge's table. Two overreaches, neither load-bearing: "evidence points both ways" (above), and "Haiku still read every rule right, twice" (the mutants were built on the first solve; the cases show the second solve read right every rule the cases test).
4. **Veto or RFC: not refuted.** No open veto; no core change. The gate mode's own 6.6 review is ordered, not bypassed.
5. **Revert: not refuted.** Every item has a revert, and each restores the earlier state: item 1 to subagent solves, item 2 to the subagent rejections (authoring already started finishes and meets the probe), item 3 to amendment 1's direction, item 4 to no pause, item 5 records only.
6. **Not one recommendation: not refuted.** Item 3 defers a choice, but by a named procedure with a named trigger (ADR-0044 decision 3, after item 2's result), which is a decision about how to decide, not an open choice. Item 2's branches are each fixed by a stated result.

## The attacks the first judge did not settle

**(A) Gate shopping: bounded for wave 1, not bounded afterwards. Not a refutation; bind it.**
- *The wave-1 re-gate is bounded.* It runs "once", under settings fixed in code before any result, the same for all slots, with the old results reported beside. If the runner's Haiku also passes (twice, under amendment 3 item 2), the slot stays rejected; it then gets its last redesign under the idea round's direction, gated by the runner; if Haiku passes that too, amendment 3's exhausted-slot path applies (full authoring, a 3-attempt guard, retirement at 3/3). No step in that chain grants a further gate or redesign. Good.
- *But "Any later change to them runs every slot again" opens a second instrument change with no bound.* It names no trigger, no authority and no limit, and does not say whether such a re-run uses a redesign. Read plainly, after any result a builder PR could change the turn cap or the reply format and re-run every rejected slot for free, as many times as it likes. Re-running every slot makes it symmetric, not blind: it is still chosen after the results are seen. The damage is bounded (a false accept costs authoring and is caught at the probe), and a false accept also raises the chance of a probe ceiling, which is the fifth ceiling, so this is not a silently wrong result. But the discipline the first judge asked for was "fixed before results are seen"; this sentence undoes half of it.
- *The cure:* the mode's settings are the benchmark's own (its `pilot` prompt template, its rounds, its tool set, its model), so they change only when the benchmark itself changes, or by an amendment of the decision agent that a judge checks, naming the discrepancy from the benchmark that it fixes, never a gate outcome. A re-run after such a change uses no redesign, and it does not reopen a slot already past its exhausted-slot guard. Add one sentence to item 2.

**(B) Withdrawing item 3: the path is defined, with three gaps. Not a refutation.**
- *Trigger:* "after item 2's results are in", for "any slot still rejected". Defined.
- *Who decides:* the decision agent, under ADR-0044 decision 3 (fix the wording above). Its choice is an amendment and gets a judge under ADR-0044 decision 4. Defined by the procedure, not by the text; say it.
- *Budget:* the cost line omits the idea round (three fresh agents, within the Max plan). Add it.
- *Gap 1, liveness.* Items 2–4 all wait on the gate mode. "Until the mode is merged, the gate keeps the current subagent solves" covers new drafts, but item 4 stops new drafts, so if the mode stalls (the builder fails, or the 6.6 review blocks it) nothing moves and no rule says what then. Add: if the mode is not merged after its 6.6 review's second round, the case returns to the decision agent.
- *Gap 2, wave 2's direction if no idea round runs.* Item 4 starts wave 2 under "the idea round's direction", but if every wave-1 slot passes under the runner no idea round runs. Say: amendment 1's direction, unless an idea round has run.
- *Gap 3, the Opus floor.* Item 2 makes a slot pass "if its Opus solve passes (the floor)". It must also say that a slot without a passing Opus solve on record gets a fresh one under decision 2 (a) before its gate verdict is read. The floor is a run; its absence is neither a pass nor a rejection. As written, a slot with no Opus solve on record and a failing runner Haiku is neither passed nor sent to authoring.

**(C) Leak check (ADR-0008 decision 2): clean.**
- The ADR text, the LOG row, the PR body and the three commit messages name only the public drafts (`singleline`, `clearing`, and the earlier `nandkv`) and no hidden name, theme, method, case or per-task figure.
- "The wave-1 drafts go through this once" implies the hidden wave-1 draft was also rejected at the gate. That is a gate outcome of an unregistered draft that is to be redesigned, and amendment 1 (merged, judged) stated the same kind of fact ("the hidden slot's redesign must not reuse the rejected draft"). Within established practice.
- The first judge's `clearing` table names a public draft's rules generically. This file names no hidden slot, domain or result.
- The PR body still describes the first version (item 3's predicate direction as decided). It leaks nothing, but it is now wrong: update it before merging so the squash message matches the ADR.

## Security

The first judge's concern was that a Python prototype checker and its case set cannot be bound exec-only, so the #230 oracle returns unless they stay out of every view a program or the agent can read. `bench/stage2/README.md` ("Two views"; the `CASE_SHIM` and `exec_only` rows) shows why each of those properties exists.

Item 1 carries three of the four points the first judge listed (not in any case's view; the checker runs in a step where no program runs; `test_the_oracle_never_passes` extended). Two properties are missing from the revised text:
- **Outside the agent's view.** The first version said "the checker sits only in the grading view, outside the agent's view". The revision dropped it and kept only "every case's view". The agent's view is a different view (the README's "Two views"), with Bash and `bypassPermissions`. A checker or case file there would put a hidden slot's cases into an agent's context, which retires the slot (ADR-0008 decision 2, "Retiring a task"), and would make the gate's "too easy" an oracle pass.
- **The visible reply carries no hidden-case detail.** The benchmark's `grade` writes only the `--visible-only` stdout line to the agent. A Python checker's error text on a hidden case is the same leak through the reply. Fix rounds grade visible cases only; hidden cases are graded only in the final, no-program step, and their detail goes only to runner-only directories.

No reproducer exists (the mode is not built), so this is a concern, not a refutation. Routing (AGENT.md): the decision agent adds both bullets to item 1's security list, they go into the builder's brief, and the 6.6 reviewer checks them on the gate-mode PR before it merges; the extended oracle test should include a program that reads the checker or cases from the agent's view and one that reads them from a case's view, both grading false.

## Result

Not refuted. The first refutation is answered. #277 may merge once the decision agent has added to the ADR the two security bullets above. The other points (bound on later settings changes, the Opus floor as a run, the liveness fallback, wave 2's default direction, "the decision agent decides" after the idea round, the idea round's cost, "confirmed" → "fixed", the harness citation, the PR body) are clarifications that should go into the same edit. None of them refutes the decision.
