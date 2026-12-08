# ADR-0055: The 4b probe gave a ceiling: shape A, as ADR-0053 decided, with the 12-task set kept for later

- **Status:** Accepted on merge.
  - Revised once after the judge's refutation (`debates/decisions/ADR-0055/judge.md@4ec9ea9`).
  - Refuted again (`judge2.md@560b4de`). After that, an idea round settles it (decision 5), taking the most revertible option the two refutations leave standing, with `judge2.md`'s cure.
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

**On this set, ADR-0053's rule gives a ceiling on one draw per cell.** One draw per cell cannot show which tasks are hard. With 3 failures in 48 attempts, a task under a uniform 3/48 failure rate shows a failure in its 4 attempts about 23% of the time.

**4b's margin is thin.** ADR-0010's test passes with 6 separating tasks only if all 6 favour the primary model and no task goes the other way (p = 2/64 = 0.031). With equal differences of 1/12, 6 in favour and 1 against give p = 0.125. So 4b has to rest on tasks with large differences, which is what shape A is for, not on single failures.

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
   - Each candidate also gets a naive variant and a half-measure variant in four languages.
     - **The naive variant** must meet both bars:
       - **Onuri:** its whole grade needs at least 5 × `G` = 8·10^9 steps, counted by an uncapped step-count run, not by a timed grade;
       - **native:** it exceeds 5 × `L` on at least 2 heavy cases in every native language. That is about 1.7·10^4 times the reference's per-case work or more.

       The design agent chooses each candidate's scale so the naive variant meets both, within the I/O rule.
     - **What the bars imply** (`judge2.md`, measured on a Fenwick-tree example). Under ADR-0054's 1000× rule and the 500 s cap, no naive form one polynomial degree worse can fail in every language: that would need at least about 3,440 times the reference, and 5 × `L` about 1.7·10^4. So shape A's candidates must have a naive form that is super-polynomial, at least two degrees worse, or linear in a `u32` value range. A naive form one degree worse passes every native limit and fails only in Onuri. That is a bias against Onuri, published on ADR-0054's bias list.
     - **Native method.** Each heavy case runs outside the grade, under `RLIMIT_CPU` = 5 × `L`, in each native language. Being killed meets the bar.
     - **A stop.** If the design agent finds no candidate meeting both bars for either slot, the case comes back to the decision agent. Candidates do not go back without end.
     - **The half-measure** is graded in all four languages, and its per-language result is recorded. One that fails only in Onuri goes on the published bias list. The only gate is the false-pass direction: a half-measure that passes in Onuri and fails in some native language sends the candidate back.
   - **Prerequisite:** #212's fix (an O(1) expected `Map::remove`), as ADR-0054 decision 1 requires before any shape-A task.
   - The ADR-0054 machinery applies unchanged: native limits by amendment 6's rule from `measure.py` measurements, the zero-flag test, the bias list.
   - Differential fuzzing of at least 10,000 cases with 0 divergences (ADR-0020 decision 1).
   - One full Onuri grade must fit the grade net.
   - Reviewed independently.
3. **A mini guard:** the smaller model, Python, 3 attempts per candidate, with fix rounds, in one session with one token paste.
   - **Its reason has changed.** ADR-0053 chose Python as the smaller model's strongest language. The probe shows Python is its weakest column here (10/12). The gate still works: a task can separate on a failure in any one language. If Python passes 5–6 of 6, the other languages are likely at ceiling too. The new set's four-language probe still comes before the full run.
   - **"Too easy"** at 5 or 6 passes of 6. Then shape B, a relation-graded design, starts with its own grader change and review (ADR-0053 decision 3).
   - **Otherwise** the shape stands, and the remaining shape-A tasks are written (decision 3).
4. **Models.** Builders and reference authors run on Opus or on ADR-0052's smaller tier, not on Fable. The design agent is one Opus run. No Fable is used.
5. **Cost.**
   - Authoring: two candidates × (four references, two variants in four languages, a fuzz generator), plus reviews. That is several builder sessions, within the Max plan (ADR-0007 principle 5).
   - **Machine time for the bars, per candidate:** up to about 4 h natively (5 × `L` runs) and 0.5–3.3 h in Onuri (the uncapped step count).
   - The mini guard: 6 smaller-model attempts at about USD 0.06 each (about USD 0.4) and one token paste by Lumina.

**What gives.** Progress, by the authoring time: one to two sessions before the mini guard. Nothing gives in safety, in agents writing correctly, or in the size and speed of binaries.

### 3. The 12-task set is kept, and the full run's set is built from it by a rule that uses no outcome

- **The set is kept registered and gradable**, unchanged. Its texts, limits and records stay; nothing is retired. Its probe record stays as data.
- **If shape A stands** (decision 2, item 3), the full run's 12 tasks are:
  - **the 4 maintenance tasks**, kept (ADR-0010 fixes 8 build + 4 maintenance);
  - **exactly 4 shape-A build tasks.** More may be authored, but they do not enter the full run;
  - **exactly 4 of the current 8 build tasks**, the first 4 in ascending order of SHA-256(name ‖ the merge commit id of #243). Nobody knows that commit id while writing this ADR. The order is computed in the harness, where the hidden names are.
- **No selection on outcome.** Keeping the three tasks that separated in the 2026-12-08 probe is not done. Those were exactly the tasks on which a native language failed (Onuri and TypeScript were 12/12). Choosing them would select on native failures and tilt 4c toward Onuri, the false-pass direction of ADR-0054.
- **No reuse.** The new set's probe and the full run use fresh attempts for every task, kept tasks included. No 2026-12-08 attempt is reused.
  - Extra cost: at most 4 kept tasks × 4 languages in the probe, about USD 0.06 each (about USD 1).
- **For 4c alone the current set has no separate use.** 4c is gated on the full run (ADR-0053, "Criterion 4 after this decision"), and the full run waits for a set that is not a ceiling. The smaller-model 4c figures above are kept as an observation only.

### 5. The idea round after the second refutation, and the option taken

Three fresh `opus` idea agents, each given the same brief without the others' answers. The candidates: (A1) shape A under the current limits, restricted to naive forms that fail in every language (`judge2.md`'s cure); (A2) shape A with tight per-task limits of about 10×; (B) contract-graded tasks now.

| Option | Agents | Kept or dropped |
|---|---|---|
| A1 | 1 of 3 | **Kept: the most revertible option standing.** It adds tasks and changes no grader, limit or harness. Removing the tasks reverts it. |
| B | 2 of 3 | Not now. It needs a new grader mode before any task, which is more to build and to undo. It is the next step if A1's stop fires (decision 2), or if A1's mini guard is "too easy", as ADR-0053 decision 3 already orders. |
| A2 | 0 | Dropped. With inputs of at most 256 words, native references cannot reach the 0.5 s needed for low-noise tight limits without changing the input format. And 10× limits would fail honest native programs, the false-pass direction for 4c. |

**The deeper point (the coordinator's, and two agents').**
- **The finding.** ADR-0054's native limits stop only runaways, so native languages cannot fail for being slow, while Onuri's pool can.
- **The ceiling is not that.** Onuri, the one language that can fail for slowness, passed 12/12. The ceiling comes from transcribable texts.
- **The bias.** On complexity, it is against Onuri. A1 confines shape A to naive forms that fail everywhere. The one-degree-worse case stays on the published bias list.
- **ADR-0054's multiplier is not revisited here.** If the new set's probe or the full run shows one-degree-worse submissions failing only in Onuri, an ADR-0054 amendment gives Onuri a per-case allowance (for example 1,000 times its reference's steps), judged separately.

**The next build step:**
1. #212's fix;
2. in parallel, the shape-A design agent (one Opus run), which searches for two candidates whose naive form is super-polynomial, at least two degrees worse, or linear in a value range, and reports if it finds none.

### 4. What is recorded publicly

- **In public:** the verdict, the count of tasks that can separate (3/12), the per-language totals (this ADR's table), the failure kinds, the 4c observation, and the cost.
- **Only in the harness:** which tasks separated, per-task results of hidden tasks, and the guard record with its names (ADR-0008 decision 2).
- **Status page:** the next one carries the verdict and points here. The README criteria table's group 4 reads: "4a–4c not met; the 4b probe gave a ceiling (3/12); next: shape A (ADR-0055)."

**Progress for Lumina, in percent:** criterion 4 is 0% met. Of the ADR-0053 / ADR-0054 path to the full run, the probe step is done. The steps left are the shape-A candidates, their mini guard, the remaining tasks, the new set's probe, the pilot and the full run.

## Dissent

- **Write all shape-A tasks at once, without the mini guard.** Not taken. ADR-0053 kept the 6-attempt mini guard so that authoring stops early if the shape is still too easy. That has been the case for every untested shape so far.
- **Keep the three tasks that separated.** Not taken (revised after the judge). One draw per cell cannot show they are hard, and they were chosen by native failures, which tilts 4c toward Onuri. The remaining slots are filled by a hash order that uses no outcome.
- **Fill all 8 build slots with shape A.** Not required. At least 4 are, and the rest come from the current set by the rule above. Writing more shape-A tasks stays allowed.

## To revert

- **Decision 5:** take B instead (a contract-graded grader mode first), as two of the three idea agents advised.

- **Decision 1:** reopen the choice of path after a ceiling by a new ADR. Nothing has been built under this decision yet.
- **Decision 2:** the plan's specifics go, and so do the implied candidate restriction, the stop, #212 as a prerequisite and the machine-time lines: the variant bars, the no-Fable rule for this authoring, and the mini guard's terms. ADR-0053 decision 3 and the design agent's proposal then apply as they were written.
- **Decision 3:** the full run's set becomes 8 new build tasks plus the 4 maintenance tasks, as ADR-0053's proposal wrote it; the hash rule and the fixed counts of 4 and 4 go.
- **Decision 4:** nothing to revert. It records.

## Consequences

- The coordinator starts the shape-A design agent (decision 2, item 1).
- The next status page and the README table follow decision 4.
- No code changes in this pull request.

## Amendment 1 (2026-12-08): the reference size rule for shape-A tasks

Decided by: the decision agent (for Lumina), on the coordinator's brief, from the shape-A design (onuri #246 for the public candidate; the hidden one in the harness). No hidden name, text, case or per-task result is stated here; the two length figures below describe the hidden reference's size, not its content.

### Why

**The rule.** Build-task references in Onuri and Rust must have at least 600 code lines.
- Where it comes from: ADR-0010 decision 5 ("at least 600 non-blank lines") and ADR-0020 decision 1 (load e: "size is load, not padding").
- Where it is checked: `bench/stage2/README.md`, "Task design" and "Authoring a task", and `interp/tests/stage2.rs` (`MIN_LINES`).
- **Its purpose:** comparable load across the set, reached by richer tasks, never by padding.

**The problem.** The hidden shape-A candidate's core is about 100 lines. With the commands the design names (ones that carry no scale and leak nothing), its Rust reference is estimated at 550–650 lines. So the rule may bind.

**What the rule's premise is worth now.** ADR-0053 found that size was not load: the smaller model wrote 700 correct lines in one pass. Shape A carries its load in the unnamed algorithm, not in length. More commands added to reach 600 would add transcribable rules: the kind of load that has failed three times.

**What the current set shows.** The active build tasks' Rust references have 610–927 code lines.

### Decision

- **For shape-A tasks**, the Onuri and Rust references need at least **500** code lines, not 600.
- **No padding.** Only the commands the design names may carry the size, and no command may be added just to reach a line count. The commands are those of the text drafts at onuri #246 (`bench/stage2/shape-a/DESIGN.md`, the draft's command list, at the commit that merges) and harness #22 (the text-draft note, likewise). The fallback commands that `DESIGN.md` "Risks" 1 lists for reaching 600 are not among them. A reference still below 500 code lines goes to the decision agent. The existing 500-code-line floor for maintenance starting programs (`MAINTENANCE_MIN_CODE`) is the same size.
- **Comparability.** 500 is within about 20% of the smallest active build reference (610 lines), so the set stays comparable in size. The design's estimate of 550–650 lies inside that.
- **Everything else is unchanged:** at least 6 files, the four languages, the variants and the other rules.
- **The test.** `interp/tests/stage2.rs` gets a shape-A list with its own minimum of 500 (the builder of the first shape-A task adds it). Other tasks keep 600.

**Why this option.** It is one constant for one class of tasks, and the easiest to revert. Requiring more commands would add exactly the transcribable load ADR-0053 showed does not separate the models. An open-ended exception would not keep the set comparable.

**For the record.** A cold Opus run solved both candidates from the text drafts in a few minutes (the method seen in about a minute). The risk of a floor is low. The risk of a ceiling is real, and the mini guard (decision 2, item 3) decides it.

### To revert

Set the shape-A minimum back to 600, and require the design to name further commands that carry no scale until the references reach it.

