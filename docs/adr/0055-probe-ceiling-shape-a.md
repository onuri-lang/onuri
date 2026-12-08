# ADR-0055: The 4b probe gave a ceiling: shape A, as ADR-0053 decided, with the 12-task set kept for later

- **Status:** Accepted on merge
- **Date:** 2026-12-08
- **Decided by:** the decision agent (for Lumina), CONSTITUTION 6.7, under ADR-0044 decision 2 rules 2, 4 and 5. Prompt: `onuri-lang/harness` `agents/decision/AGENT.md@1b7ef8a`. Lumina's word on this case: none since ADR-0044. The coordinator's brief relays that Fable-model usage is to be reduced and progress is reported in percent.
- **Applies:** ADR-0053 decision 3 (the path after a probe ceiling). It amends nothing in ADR-0053's text. It adds decisions 2–4 below.
- **Sources:**
  - the probe's guard record (`guard.json`, run 2026-12-08 08:54–11:40, smaller model, `onuri@ee1cf64`, `harness@ff2cbd0`), held outside the repository because it names hidden tasks;
  - ADR-0010 (decision 5, criteria 4a–4c), ADR-0053, ADR-0054 (with amendments 1–7).

  No hidden name, text or per-task result is stated here (ADR-0008 decision 2).

## Context

The probe ran as ADR-0053 decision 1 and ADR-0054 define it: one attempt per task × language, 12 active tasks, 48 new attempts, none reused.

**Public record** (verdict, counts and per-language totals):

| | Onuri | Rust | Python | TypeScript |
|---|---|---|---|---|
| Final success | 12/12 | 11/12 | 10/12 | 12/12 |
| First-try success | 12/12 | 11/12 | 10/12 | 11/12 |
| Failure kind | — | 1 wrong output | 2 wrong output | — |

- **Verdict: ceiling.** 3 of the 12 tasks can separate (at least one failed attempt), against the 6 that are needed.
  - The ordinary verdict and the flagged-fail verdict agree; 0 attempts were flagged.
  - 0 harness failures, 0 runner errors, 0 untallied attempts.
  - Cost: USD 2.96 for the 48 attempts.
- **4c, computed three ways on these smaller-model attempts:** all agree that Onuri is not below the worst native language (Python 83.3%).
  - With amendment 3's steps rule, one Onuri pass counts as a failure: one of its cases used more than 1,000 times the reference's steps. Onuri is then 91.7%.
  - 4c is gated on the primary model only (ADR-0010). These figures are a smaller-model observation, not a 4c result.

## Decision

Decided by: the decision agent (for Lumina).

### 1. ADR-0053's fallback applies as written

This is the third ceiling: 8/8 on 2026-12-03, 2/2 on 2026-12-07, and now 3 of 12 tasks separating. The smaller model solves almost every task, in every language, Onuri included, mostly on its first grade.

**4b is unreachable on this set.** It needs at least 6 tasks on which the models differ, all in one direction. The primary model can do better than the smaller one only where the smaller one fails, so at most 3 tasks can separate here. That is below the 6 needed, whatever the primary model does.

**Is 4b reachable at all with this pair of models?** Yes, if the tasks contain difficulty the smaller model does not overcome and the primary model does. That is exactly what ADR-0053's shape A was written for: an unnamed algorithm under a stated scale, where transcribing the text gives a naive program that fails the limit.
- Three rounds of rule-dense, transcribable tasks have shown that more rules do not do it.
- Shape A has not been tried. Evidence, not reasoning, should decide whether it separates. So the fallback stands, unchanged: shape A first, then shape B (ADR-0053 decision 3).

**Not chosen:**
- **Reinterpreting 4b** (another measure such as first-try success, or a weaker model pair). First-try success is at ceiling too (44/48), and the smaller model is already the smallest one Claude Code offers. A change of criterion now would change the test because the data came in, which ADR-0010 ruled out by fixing its statistics before any data.
- **Dropping 4b.** It is the only check that the instrument registers a difference in capability (ADR-0010).

### 2. The plan, the order and the cost of shape A

As ADR-0053 decision 3 adopted the design agent's points 1, 3, 4 and 5, with these specifics:

1. **A design agent** writes two shape-A candidates, one public and one hidden. Each states a scale and the ADR-0054 limits, and never names the structure that solves it. The hidden one is recorded only in the harness.
2. **Fresh reference authors** write each candidate from its text alone, in four languages.
   - Each candidate also gets a naive variant and a half-measure variant in four languages. Both must fail at least 2 heavy cases by at least 5 times the limit **in every language**: by steps against Onuri's pool, and by CPU time against `L`.
   - The ADR-0054 machinery applies unchanged: native limits by amendment 6's rule from `measure.py` measurements, the zero-flag test, the bias list.
   - Differential fuzzing of at least 10,000 cases with 0 divergences (ADR-0020 decision 1).
   - One full Onuri grade must fit the grade net.
   - Reviewed independently.
3. **A mini guard:** the smaller model, Python, 3 attempts per candidate, with fix rounds, in one session with one token paste.
   - **"Too easy"** at 5 or 6 passes of 6. Then shape B, a relation-graded design, starts with its own grader change and review (ADR-0053 decision 3).
   - **Otherwise** the shape stands, and the remaining shape-A tasks are written (decision 3).
4. **Models.** Builders and reference authors run on Opus or on ADR-0052's smaller tier, not on Fable. The design agent is one Opus run. No Fable is used.
5. **Cost.**
   - Authoring: two candidates × (four references, two variants in four languages, a fuzz generator), plus reviews. That is several builder sessions, within the Max plan (ADR-0007 principle 5).
   - The mini guard: 6 smaller-model attempts at about USD 0.06 each (about USD 0.4) and one token paste by Lumina.

**What gives.** Progress, by the authoring time: one to two sessions before the mini guard. Nothing gives in safety, in agents writing correctly, or in the size and speed of binaries.

### 3. The 12-task set is kept, and the full run's set is built from it

- **The set is kept registered and gradable**, unchanged. Its texts, limits and records stay; nothing is retired. Its probe record stays as data.
- **If shape A stands** (decision 2, item 3), the full run's 12 tasks are:
  - **the 4 maintenance tasks**, kept: the probe ran them in all four languages, and ADR-0010 fixes 8 build + 4 maintenance;
  - **the build tasks that separated in the probe** (at most 3), kept: they already carry the difference 4b needs;
  - **shape-A tasks for the rest of the 8 build slots**: at least 4, as ADR-0053's point 1 requires, and enough that at least 6 of the 12 tasks can separate.
  - The full run waits for a probe of that set on the smaller model, with ADR-0053 decision 1's verdict. Kept tasks reuse their 2026-12-08 attempts only if PR #224's reuse check passes them.
- **For 4c alone the current set has no separate use.** 4c is gated on the full run (ADR-0053, "Criterion 4 after this decision"), and the full run waits for a set that is not a ceiling. The smaller-model 4c figures above are kept as an observation only.

### 4. What is recorded publicly

- **In public:** the verdict, the count of tasks that can separate (3/12), the per-language totals (this ADR's table), the failure kinds, the 4c observation, and the cost.
- **Only in the harness:** which tasks separated, per-task results of hidden tasks, and the guard record with its names (ADR-0008 decision 2).
- **Status page:** the next one carries the verdict and points here. The README criteria table's group 4 reads: "4a–4c not met; the 4b probe gave a ceiling (3/12); next: shape A (ADR-0055)."

**Progress for Lumina, in percent:** criterion 4 is 0% met. Of the ADR-0053 / ADR-0054 path to the full run, the probe step is done. The steps left are the shape-A candidates, their mini guard, the remaining tasks, the new set's probe, the pilot and the full run.

## Dissent

- **Write all shape-A tasks at once, without the mini guard.** Not taken. ADR-0053 kept the 6-attempt mini guard so that authoring stops early if the shape is still too easy. That has been the case for every untested shape so far.
- **Keep only shape-A tasks for build** (retire the three that separated). Not taken. They already separate, and replacing them costs authoring with no gain.

## To revert

- **Decision 1:** reopen the choice of path after a ceiling by a new ADR. Nothing has been built under this decision yet.
- **Decision 3:** the full run's set becomes 8 new build tasks plus the 4 maintenance tasks, as ADR-0053's proposal wrote it.
- **Decision 4:** nothing to revert. It records.

## Consequences

- The coordinator starts the shape-A design agent (decision 2, item 1).
- The next status page and the README table follow decision 4.
- No code changes in this pull request.
