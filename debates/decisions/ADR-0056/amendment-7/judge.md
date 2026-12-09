```
verdict: refuted
ground: 3
model: claude-opus-5-5
prompt: onuri-lang/harness agents/judge/AGENT.md@85e6d60
ADR: ADR-0056 amendment 7@10c56fc
security: none
re-check of: none
```

# Judge: ADR-0056 amendment 7

Sources, all read as data: `docs/adr/0056-shape-b-contract-graded-tasks.md@10c56fc`, including amendments 1 to 6 as merged at `main@36a793e`; `docs/decisions/LOG.md@10c56fc`; `bench/stage2/README.md@36a793e`, "The gate mode"; `docs/adr/0054-grader-limits-per-language.md@36a793e`, decision 2 and amendment 6; the PR #290 body and commit `10c56fc`.

## Ground 3, which holds: the premise that the screen's attempts are the guard's measurement is not shown, and the record shows otherwise

The amendment rests on two claims:
- "With two passes already recorded under the same runner and model, that guard will very likely retire it after the authoring is spent."
- "The guard still decides on 3 attempts."

Neither one holds.

### 3a. On this path, 2 of the 3 attempts are always passes, so one fresh attempt decides

- **The reused passes are the reason the slot is on this path.** Under amendment 5 item 3, a variant fails the screen's smaller-model side only if the smaller model fails fewer than 2 of 3. The variant chosen for authoring met the Opus side, so it was rejected on the smaller side. It therefore carries at least 2 passes, and the screen stops after 2 passes because the third can no longer change the result.
  - If the screen ran all 3 attempts (2 pass, 1 fail), the guard reads 2/3 and the variant is kept.
  - Otherwise, the guard reads 2/2, and **the single new attempt decides**: a pass retires the slot.
- **So the 3-of-3 threshold becomes "retire if one fresh attempt passes."** Amendment 3 item 1 set 3 of 3 deliberately and leaned on amendment 3 item 2's noise argument: one solve is a noisy forecast, and a false reject is the silent, costly error that "can throw away a task in the useful range."
- **The counterexample.** Take a variant whose authored-task pass rate for the smaller model is `p`, and that reached this path (which needs 2/2 screen passes). The chance it is retired:

  | `p` | amendment 3's path (3 fresh guard attempts) | amendment 7 (1 fresh attempt) |
  |---|---|---|
  | 0.3 | 2.7% | 30% |
  | 0.5 | 12.5% | 50% |
  | 0.7 | 34% | 70% |
  | 0.9 | 73% | 90% |

  At `p` = 0.5, amendment 3's own outlook table gives 4b a 95% chance with the primary model at 0.8. That is a task in the useful range, and amendment 7 retires it four times as often.
- **Selection (attack b).** The variant is not chosen by its smaller-model outcome; the first Opus-passing variant in order is. That part is unbiased. But the attempts being reused are the ones whose outcome put the slot on this path. Data that triggered a test are being counted as the test. This is a change of threshold described as a saving of cost.

### 3b. The screen does not use the authored task's instrument, and the difference that is not named points the same way

The ADR names one difference, the prototype checker. Two others are not named:

- **Limits.** The gate mode fixes Rust 5 s, Python 100 s and TypeScript 200 s, and states them in the text (`bench/stage2/README.md@36a793e`, "The gate mode", the `TASK.md` row). An authored task's native limits are derived from its references: `L = S + 1000 × (C − S)` (ADR-0054 decision 2), with amendment 6's multiplier. The registered tasks' Python limits are 50 s (ADR-0054 amendment 6 table). Amendment 5's references are polynomial and short by design (amendment 6, "The conflict"), so their Python `L` can be well under 100 s.
  - Under amendment 5's direction, **the time limit is the separating mechanism**: hidden cases that a memoised search "cannot finish" (amendment 5 items 1–2). A search that finishes within the gate's 100 s can time out under the authored limit.
  - So the screen's passes can overstate the authored task's pass rate, and that pushes toward a false retire.
- **The text and prompt.** Authoring fills the limits section and the examples (amendment 2 item 6; decision 2), and the gate's prompt is bound to the draft's text by its SHA-256 (amendment 4 item 2). The guard on an authored task reads a different text.

The amendment's bound ("costs one replacement slot") answers how costly a false retire is. It does not support the claim that the screen predicts the authored guard. The direction of the unnamed difference makes false retires more likely, and that is the error amendment 3 item 2 called the costlier one.

### 3c. The facts that trigger the amendment are not cited

- "In every variant, the runner's smaller model passed both of its attempts. Each variant had first met its blind naive bar." No record is cited (CONSTITUTION 5.4: `document-id@commit`).
- Amendment 5 item 3 requires the registration and every screened variant's result to be in **the public record** for a public slot. No such record is on `main@36a793e`, and the PR adds none.
- The record must also show the **Opus side of each variant.** The screen could stop each variant after the smaller model's 2 passes. If Opus solves were not run, then no variant "met the Opus side" on record, and the exhausted-slot path the amendment changes has no variant to author or guard. Amendment 5 then reads the slot as "too hard", which is a different path.

## The other attacks: concerns that a revision must answer

These are not separate refutations.

**(a) The size of the bound.** "It never ends the shape, because only a probe ceiling is the fifth ceiling" holds as written. Two qualifications apply:
- Amendment 4 item 5 still ends the shape if fewer than eight tasks survive.
- With item 2's automatic replacement, a false retire costs a fresh slot: two redesigns, each a screen of K = 3 drafts with blind naive references. Amendment 5 calls drafting "the main cost." That is more than "one slot."

**(c) Wave 2's size, and no stop rule.**
- **No stop rule.** Item 2 makes replacement automatic, where amendment 3 item 1 sent a retired slot to the decision agent, "which may order a replacement design." Nothing says what happens when a wave-2 public slot, original or replacement, also exhausts and retires. Read literally, it moves to wave 2 again. That is an unbounded loop with no checkpoint, and it can keep amendment 4 item 5's "fewer than eight" from ever being reached.
- **The parallelism cap.** Wave 2 grows from three slots to four, against amendment 3 item 1's cap of "at most three tasks at once, in two waves." The amendment does not say whether the cap is lifted or a third wave is added.
- **The 4b outlook.** Amendment 3's table assumes 8 tasks and is unaffected. The cost line (more drafts, about USD 0.1–0.3 of smaller-model screening per variant) is not stated.

**(d) Consistency.**
- **Amendment 3's path** is changed openly ("This changes amendment 3 item 1's exhausted-slot path").
- **Amendment 5's screen:** see 3c. Amendment 5's selection rule needs an Opus result per variant.
- **Amendment 6** is unaffected.
- **The revert lines** do not say what happens to a slot already retired under item 1 without authoring, or to a replacement already in drafting. Amendment 5's revert handled its in-flight state ("A variant already in authoring finishes…"). This one should do the same.
- **Cost:** see (c).

## The other grounds, tried

- **Ground 1:** fails. No human step, no protected article, no waived security objection. The decision agent does not approve its own change; this judge checks it.
- **Ground 2:** fails. Nothing ships a wrong result into a tally. Gate results are never tallied (README, "Never tallied").
- **Ground 4:** fails. No open veto, no change to the core.
- **Ground 5:** a revert exists and restores the rules. The missing in-flight clause is cure item 5.
- **Ground 6:** fails. One rule per item; no options are left open.

## Leak check (ADR-0008 decision 2)

I checked the ADR text, the LOG row, the PR body and the commit message. They name only the public slot `singleline` and public rules. The 5/3 split is ADR-0010's and is already public. I found no hidden name, method, per-task result or inference about a hidden slot. This judgment quotes no hidden material.

## Cure

1. **Run the guard fresh, before authoring.** Run 3 new gate-mode attempts on the chosen variant, and retire at 3 of 3. That keeps amendment 3's threshold on fresh data and still saves the day of authoring and the review. It costs about USD 0.1–0.3 (amendment 5's cost line). Do not count the screen's attempts.
   - If the decision agent keeps the reuse instead, it must say plainly that one fresh attempt decides, and justify that threshold change against amendment 3 item 2, with the table in 3a.
2. **Name the instrument's differences:** the checker, the limits and the text.
   - Either run the guard's attempts under the Python limit computed from the variant's intended-solution reference by ADR-0054 decision 2 (amendment 5 item 2 already requires that reference), stated in the text,
   - or record that the gate's limits are looser and that this pushes toward a false retire.
3. **Cite the public screen record** for `singleline` (amendment 5 item 3) as `document-id@commit`, including each variant's Opus result. If Opus was not run, run the Opus solves in registered order before any guard, and state that.
4. **Bound item 2.**
   - At most one automatic replacement per original public slot.
   - A retired replacement slot goes to the decision agent (amendment 3's path).
   - State how the parallelism cap applies to a fourth wave-2 slot.
   - State the added cost.
5. **The revert:** say what happens to a slot already retired under item 1, and to a replacement slot already in drafting.

## May #290 merge?

No. It is refuted on ground 3. The decision agent revises once, answering 3a–3c and the concerns in (c) and (d), and a fresh judge re-checks it.

CI at the time of judging: `native-x64`, `wasm-node` and `gpu-lavapipe` succeeded; the rest were in progress. That does not bear on the verdict: the change is documents only.
