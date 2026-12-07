# ADR-0053: Stage-2 build tasks after the second ceiling

- **Status:** Accepted on merge (section "Decision"). The design agent's proposal is kept below as the record it was; it is not adopted as written.
- **Date:** 2026-12-07
- **Proposed by:** a benchmark-design agent for the coordinator, after the mini guard of ADR-0020 decision 4. The hidden side (per-task analysis, hidden themes) is harness ADR-0002 in `onuri-lang/harness` (PR #17); this record carries no hidden name or content (ADR-0008 decision 2).
- **Decided by:** the decision agent (for Lumina), CONSTITUTION 6.7, under ADR-0044 decision 2 rules 2, 3 and 5. Prompt: `onuri-lang/harness` `agents/decision/AGENT.md@fa7333a`. Lumina's word on this case: none since ADR-0044. The coordinator's brief relays one instruction of hers from earlier on 2026-12-07, in its own English and not verbatim: Fable-model usage should be reduced, and agents should decide token-saving measures themselves.
- **Amends:** ADR-0010 decision 5 ("Ceiling and floor guard"), which is replaced by decision 1; ADR-0020 decision 5 (the replacement set), which is not written now (decision 3). Also overrides ADR-0016 decision 4 ("redesign the build tasks after the ceiling") and the 2/2 branch of ADR-0020 decision 4 ("raise the load before writing more"). Criteria 4a–4c keep their text; decision 2 records one reading of 4b.
- **Sources read:** PR #210 at `049d375` (this file as proposed, ADR-0020, `bench/stage2/README.md`); harness PR #17 at `496ea0d` (harness ADR-0002, `bench-hidden/results/2026-12-07/mini-guard/`); ADR-0010, ADR-0016, ADR-0020, ADR-0044, ADR-0048 at `8af2ec4`; issue #209; `bench/stage2/guard.py@8af2ec4`, `interp/src/stage2/mod.rs@8af2ec4`.

## Context

- **First guard (2026-12-03):** ceiling, 8/8. ADR-0020 set a harder shape (interacting rules, interleavings, binary formats, resource limits, size, performance) and a mini guard on two candidates.
- **Mini guard (2026-12-07):** ceiling, 2/2, both on the first grade. ADR-0020 decision 4: the shape is still too easy; raise the load before writing more.

What the public candidate (`kvlog`) shows (the hidden candidate is discussed in harness ADR-0002 only):
- **Size was not load.** The smaller model's program was about as long as the Python reference (721 against 752 non-blank lines), written in one pass, in about six minutes. Making references longer (ADR-0020 load e) does not make the task harder for a model that writes 700 correct lines at once.
- **The texts are transcribable, by design.** ADR-0020 requires references written from the text alone that pass every case. So every rule is written out exactly, and in practice as a procedure ("candidates are ordered by …, fewest first, then …; the victim is the first that …"). Each "why first tries fail" rule is one explicit sentence; a careful reader does not make the mistake. None of its 10 designed mistakes was made, and 1,500 random scripts found no divergence from the Python reference.
- **The examples explain the hard rules** in the paragraph under them.
- **The fix rounds were never used.** No guard attempt so far (2026-12-03 and 2026-12-07) sent a second program to `grade`; this follows from the verdicts above, every attempt passing on its first grade.
- **Cost is not the constraint.** About USD 0.06 per smaller-model attempt. Authoring (four references per task) and the human step of pasting the token are.
- **No maintenance task has been run by any model**, so there is no evidence on them either way.

So more rules of the same kind will not do. The difficulty has to sit where a text cannot be transcribed, and stay fair: stated, checkable, solvable by the primary model, and the same for every language.

## Options considered

Each must keep the task rules (`bench/stage2/README.md` "Task design"):
- references pass in all four languages;
- every hidden case is within the text's limits;
- no baseline std routine solves the task;
- `u32` words, at most 256 in and out;
- Onuri references within v0 and the interpreter's bounds (ADR-0042);
- one Onuri grade within 3,600 s. A grade recompiles per case (#209), so this means about 60 cases at most, few of them heavy, until #209 compiles once.

| | Option | Effect on the smaller model | Primary model | Authoring cost | Unfairness risk | Check without tokens |
|---|---|---|---|---|---|---|
| A | **Unnamed algorithm under stated scale.** The text defines each query by what its answer is, and states the scale and the limits. It never names a data structure and gives no hint about one. Transcribing the definition gives the naive algorithm, which fails the limit. A known but non-obvious structure passes it (lazy segment or Fenwick tree, union-find with rollback, incremental topological order, indexed heap, piece table), and no std provides it. | Likely to bite: a transcription passes the small visible cases and fails the heavy hidden ones. A guess: 30–60% final success per task. | Must find the algorithm. The reference authors (its class) measure this by their first-pass rate. | About one candidate's work per task, plus naive and half-measure variants in 4 languages. | Low–medium: a limit could test a runtime instead of an algorithm. Guarded by "naive fails by ≥5× in every language". | The grader's plainly-correct model is the naive variant: ported, it must fail ≥2 heavy cases by ≥5× in every language. A half-measure variant fails too. Authors' first full grade is recorded. Performance mutations (a scan for the structure) fail. |
| B | **Contract-graded design.** The text states properties (a durability contract under crashes at every write, an allocation guarantee) and leaves layout and policy to the author. The grader checks a relation (the set of allowed outputs), not one expected output. | Likely the strongest: it has to design, and its own decisions must stay consistent. | Solvable. | High: a relation-grading mode in `bench`/`pilot` first (its own PR), then the tasks. | Medium: a checker bug rejects a valid design. Guarded by two references with different designs per task. | Two-design rule, mutation survival, differential fuzz of the checker. |
| C | **More of the same, larger:** 2–3 times the rules, the spec across several files, 2,000-line references. | Weak: no spelled-out hard rule has been missed in any guard attempt so far. | Solvable. | Highest. | Low, but ambiguity grows with length. | Mutation survival. |
| D | **Maintenance-heavy:** cross-cutting change requests on a 2,000–3,000-line given program. | Unmeasured. | Solvable. | Very high (4 starting programs per task). It changes ADR-0010's 8 + 4 mix. | Low. | Run the 4 existing maintenance tasks in the next mini guard first: no authoring needed. |

Rejected:
- **Revealing the spec in phases** after visible cases pass. This is a protocol change to `sandbox.py` and a different measure.
- **Difficulty by debugging alone.** Rounds show visible cases only (ADR-0010), and a first try that passes them never enters the loop. Option A brings debugging load with it: a self-made stress test times out.

## The design agent's proposal (recorded; see "Decision" for what was decided)

1. **Adopt A** as the main load of the replacement build tasks: at least half of the 8, and both candidates of the next mini guard. ADR-0020's shape (a–e) stays as secondary load. A text states the scale and the per-language limits (ADR-0020 decision 2) and never names the structure. A new authoring step, recorded in the PR: the naive variant and one half-measure variant must fail at least 2 heavy cases by at least 5 times the limit **in every language**.
2. **Fallback: B**, if the next mini guard is "too easy" again.
3. **Retire both candidates** (kept registered and gradable, out of runs), as ADR-0008 retires tasks. New candidates take new names, so that no result mixes two versions of a task.
4. **Next mini guard:** two new candidates (one public, one hidden), **3 attempts each**, Python, the smaller model. "Too easy" if 5 or 6 of the 6 pass; otherwise the shape stands, and the other 6 are written. Optional diagnostics in the same run, outside the verdict:
   - the 4 maintenance tasks, 1 attempt each;
   - one primary-model attempt per candidate, to check the floor side before 8 tasks are written.

   It needs the benchmark token, which Lumina pastes into the token file again: it was emptied after the 2026-12-07 run (ADR-0016 decision 5).
5. **Grade time:** each candidate's authoring PR measures one full Onuri grade under 3,600 s, or the candidate waits for #209.

The proposal's own revert note: reject this ADR. ADR-0020 decision 5's set is then written as it stands, both candidates included, and the full 8-task guard runs. The mini guard predicts that guard will be a ceiling again.

## Decision

Decided by: the decision agent (for Lumina).

### 1. The guard measures what criterion 4b needs: a four-language probe of the 12 active tasks

**Why.** The guard (ADR-0010 decision 5) exists so that a full run is not spent on a result fixed in advance. Of the three benchmark criteria, a ceiling can defeat only 4b:
- **4b** needs at least 6 of the 12 tasks on which the two models differ, all in one direction (ADR-0010 decision 5, "Power": 2/64 ≈ 0.031).
- **4c** is not defeated by a ceiling. With the baselines at the ceiling, 4c asks Onuri for at least 80% final success with the primary model: its strictest form, not a vacuous one.
- **Separation between languages** is not a criterion (ADR-0010 decision 3: "reported as found").

4b pools all four languages over all 12 tasks (8 build, 4 maintenance), paired by task. The guard so far measured one language, Python (the smaller model's strongest), on build tasks only. Two Python ceilings (8/8 on 2026-12-03, 2/2 on 2026-12-07) show that the Python column will not separate the models. They do not show that the pooled test cannot. Nothing is known about the rest of the pool: the smaller model has never written Rust, TypeScript or Onuri for a stage-2 task, and no model has run a maintenance task (harness ADR-0002, "The maintenance tasks", at `496ea0d`).

Hardening first would be the expensive way to find out. Each hardening round costs candidates with four references each, plus variants and fuzzing, before any measurement. The last two difficulty estimates were guesses, and the one that was tested failed: harness ADR-0001 decision 3 put 2/2 at "perhaps 20–40%", and the result was 2/2. Option A's "30–60%" is also a guess. A measurement of the actual pool costs no authoring. So rule 2 (fast progress, toward the ideal) favours measuring first.

**Decision.** ADR-0010 decision 5's "Ceiling and floor guard", together with the mini-guard step of ADR-0020 decision 4, is replaced by a **4b feasibility probe**:
- **Model and protocol.** The smaller model. One attempt per task × language, with fix rounds. ADR-0010 decision 5's protocol applies: isolated sandbox, visible-only rounds, final grade on every case.
- **Set.** The 12 active tasks (`stage2::active()` and the harness's active hidden set): 8 build, 4 maintenance, in all four languages. The 8 Python build attempts of 2026-12-03 (harness PR #13, `claude-haiku-5-5`) are reused if the builder confirms that the Python grading path of those tasks is unchanged since then. Otherwise they are rerun. With reuse, the probe is **40 new attempts**: 24 build attempts (TypeScript, Rust, Onuri) and 16 maintenance attempts (all four languages).
- **A task "can separate"** if at least one of its four smaller-model attempts fails final success.
- **Ceiling:** fewer than 6 of the 12 tasks can separate. 4b is unlikely to pass on this set, and decision 3's path (shape A) starts.
- **Floor:** none of the 40 new attempts passes. The pilot's primary-model attempts (decision 5) then show whether the tasks are within reach. If the primary model also fails all of its pilot attempts, the tasks are made easier by a new ADR.
- **Otherwise** the set stands. The full run (ADR-0010) runs on the 12 active tasks after the pilot's budget check.
- **What is public.** The verdict, the count of tasks that can separate, and per-language totals. Per-task results of hidden tasks go only to the harness (ADR-0008 decision 2).

6 is a necessary bar, not a sufficient one. The primary model must also pass where the smaller one fails, and only the full run measures that. If the full run then fails 4b, ADR-0010's stop line "2 designs fail criterion 4b" counts it, and the case comes to the decision agent.

### 2. A reading of criterion 4b

A 4b pass may be carried by a single language, for example the smaller model failing in Onuri or Rust while passing in Python. Such a pass counts: ADR-0010 fixed the pooled test before any data. The record breaks the 4b result down by language. A 4b pass shows that the instrument registers a difference in capability. It says nothing about separation between languages, which is reported as found. The text of 4a–4c is unchanged.

### 3. Replacement build tasks: none before the probe; shape A if the probe gives a ceiling, B after A

- **No replacement build task is written before the probe.** ADR-0020 decision 5's replacement set is not written.
- **If the probe gives a ceiling**, the design agent's proposal is adopted as written: points 1, 3, 4 and 5 (shape A as the main load; the naive and half-measure variants fail at least 2 heavy cases by at least 5× in every language; new names; two candidates, 3 attempts each, Python, smaller model, "too easy" at 5 or 6 of 6; a measured Onuri grade time) and point 2 (fallback B if that mini guard is too easy). The candidate guard stays Python-only. A Python failure is the hardest kind of failure for the smaller model, so it shows that the task can separate.
- **Why A, then B, and not C or D.**
  - C: ten tasks with about a hundred spelled-out rules have not caught a single miss, so more of the same is weak.
  - D: its cheap evidence comes from this probe's 16 maintenance attempts. If maintenance tasks separate where build tasks do not, a later ADR may shift ADR-0010's 8 + 4 mix toward D.
  - B before A: no. B needs a new grading mode (a grader change with its own review) before any task can be written. A needs none.
- **`kvlog` and the hidden candidate** stay registered candidates outside runs (`stage2::CANDIDATES`), as they are now. They are neither activated nor moved to a retired list, so no code changes. If shape A is written, its candidates take new names, as the proposal says.

### 4. Issue #209 blocks every graded Onuri attempt

**Why (rule 3, safety first).** When a grade exceeds the sandbox's 3,600 s, `final_attempt` crashes with `TimeoutExpired` and writes no `final.json` (#209 item 2). The Onuri grade is the one that compiles the submission again for every case. A guard or run that counts the missing result as a failure would record a harness timeout as an Onuri failure. That is a silently wrong result, and it falls on the language that 4c judges. The fallback to in-process grading when `current_exe()` fails (#209 item 3) silently drops the child-process layer of the grader's isolation. It must fail closed.

**Decision.** Before any Onuri attempt is graded, whether in the probe, the pilot or the full run:
1. **#209 item 2.** A grade compiles the submission once and reuses the checked module for every case. `final_attempt` catches the timeout and records it as a harness failure (`grader_timeout`). Guards and runs report harness failures apart from the results and never count them as a language failure. An attempt with one is graded again after a fix; it is never tallied.
2. **#209 item 3.** Grading fails closed when the child process cannot be started (no silent in-process fallback), in `pilot` and in the harness's `bench-hidden`.
3. **Evidence.** The fix's pull request records one full Onuri reference grade of every active task under the fix. Each must take well under 3,600 s.

Not blocking (they stay open in #209): item 1 (in the benchmark, bwrap's `--die-with-parent` covers it), item 4 (unreachable inside bwrap's private `/tmp`), and items 5 and 6.

Cost: one builder pull request and its review. The probe waits for it.

### 5. Order, and what blocks the 16-attempt pilot

**One token, one session.** The pilot (ADR-0010: 1 build + 1 maintenance task × 4 languages × 2 models) runs in the same session as the probe. Its 8 smaller-model attempts are the probe's attempts on those two tasks, which are public tasks. The session therefore makes 40 smaller-model attempts and 8 primary-model attempts, after a single paste of the token. The token file is emptied after the session (ADR-0016 decision 5). If every condition for the full run is met before that session starts, the full run may follow in the same session. Otherwise the token is pasted again for it.

**The pilot (and the probe) are blocked by:**
1. decision 4's items 1 and 2, merged on `main`, with `pilot` and `bench-hidden` rebuilt from a checkout that contains them;
2. `bench/stage2/guard.py` taking a language and the maintenance tasks, applying decision 1's verdict, and reusing the 2026-12-03 Python records (it writes Python only today);
3. the token, pasted by Lumina.

**The full run is also blocked by**, though the probe and the pilot are not:
- ADR-0048's condition on ADR-0020: an agent that did not write the step-cost table checks it against measured compiled cost and records the comparison;
- the pilot's extrapolation fitting 25% of a week's Max usage (ADR-0010 decision 5; 2 runs per cell if it does not).

**Who builds what (builders, not the decision agent):**
1. A builder writes #209 items 2 and 3 in `onuri`, and the matching `bench-hidden` change in the harness. This is a safety fix, so it does not take ADR-0052's small-fix path. It is reviewed independently.
2. A builder writes the `guard.py` change and updates `bench/stage2/README.md` ("The ceiling and floor guard", and the lines of #210 that say ADR-0053 "proposes" the raise). The change is mechanical, so it may run on the smaller tier under ADR-0052's limits. It is reviewed independently. It runs in parallel with item 1.
3. An independent agent runs the step-table check of ADR-0048, in parallel with items 1 and 2.
4. After 1 and 2 merge and the token is pasted, the coordinator runs the probe and the pilot as one session.
5. Then, by verdict: the full run; or two shape-A candidates (a design agent, then reference authors who are fresh agents).

Token saving, as Lumina asked: no task is authored before the measurement; the Python data is reused; probe and pilot share one session and one token paste; builders run on Opus or on the smaller tier (ADR-0052), not on Fable.

## Criterion 4 after this decision

The text of 4a–4c is unchanged. Criterion 4 counts as **met** when all of these hold:
1. the probe gives a set that is not a ceiling (decision 1), either the 12 active tasks or, after decision 3's path, a set that contains shape-A tasks;
2. #209 items 2 and 3 are fixed (decision 4), and ADR-0048's step-table check is recorded;
3. **4a:** the full run (12 tasks × 4 languages × 2 models × 3 runs, or 2 runs per cell under the budget rule) is recorded in `bench/results/<date>/` with every measure, harness failures reported apart;
4. **4b:** final success, primary model against the smaller one, pooled and paired by task, gives p < 0.05 under the two-sided permutation test, and the record breaks the result down by language (decision 2);
5. **4c:** Onuri's final success with the primary model is no more than 20 points below the worst of Python, TypeScript and Rust.

A full run that fails 4b counts against the stop line "2 designs fail criterion 4b" (ADR-0010 section 6).

## Measurements and cost

- **Evidence used.** Mini guard of 2026-12-07: 2/2, both on the first grade; the public candidate in 357 s, about USD 0.06, none of its 10 designed mistakes made (the hidden candidate's record is in the harness, harness ADR-0002 at `496ea0d`). First guard: 8/8 (ADR-0020). Neither guard has produced a single attempt in a language other than Python, or on a maintenance task.
- **Cost of this decision.** 40 smaller-model attempts and 8 primary-model attempts. Smaller-model cost in languages other than Python is unmeasured; more turns are expected. Primary-model cost is unmeasured; the pilot exists to measure it. All of it is within the Max plan (ADR-0007 principle 5). Builder work: two pull requests and one check. No task is authored.
- **Cost against the proposal.** The proposal would author two shape-A candidates first (four references each, naive and half-measure variants in four languages, a fuzz of at least 10,000 cases), then six more tasks, before any evidence on the pooled set.
- **What gives.** Progress: the probe waits for the #209 fix (safety first). If the probe gives a ceiling, shape-A authoring starts one session later than it would have under the proposal.

## Dissent

- **The design agent** (proposal above; harness ADR-0002) recommended A now, with both next candidates in shape A, a Python mini guard of 3 attempts each, and B as the fallback. That plan is not adopted as the first step. It measures a proxy for 4b (Python, the smaller model, build tasks only) instead of 4b's pooled set, and it spends authoring before cheap evidence. It is adopted unchanged as the path after a probe ceiling (decision 3). Its point that the maintenance tasks have never run is adopted, and the probe counts them. Its proposal to retire both candidates now is not adopted: retiring them would change nothing that a run uses.
- **A risk this decision accepts.** If the smaller model fails only in Onuri, 4b can pass while the primary model sits at the ceiling in every language. The benchmark would then compare the languages only weakly. Decision 2 makes that case visible in the record and does not hide it. ADR-0010 decision 3 already does not require separation between languages.

## To revert

- **Decision 1:** restore ADR-0010 decision 5's "Ceiling and floor guard" text (Python, the 8 build tasks, 8/8 ceiling, 0/8 floor). `guard.py`'s language and maintenance options can stay unused. The two ceilings then stand, and decision 3's path (the proposal as written) becomes the next step. Probe results already recorded stay as data.
- **Decision 2:** delete the reading. 4b stays as ADR-0010 wrote it.
- **Decision 3:** adopt the design agent's proposal as written, and start shape-A authoring at once.
- **Decision 4:** drop the condition, and grade Onuri attempts with #209 open. Not advised, because a harness timeout would then count as an Onuri failure. Any `grader_timeout` handling that has merged can stay, since it only adds a status.
- **Decision 5:** run the pilot in its own session, after the guard verdict, as ADR-0010 ordered it.

## Consequences

- ADR-0010 decision 5 and ADR-0020 decisions 4 and 5 carry notes pointing here (this pull request).
- `bench/stage2/README.md` and `guard.py` follow decision 1 (builder, decision 5 item 2).
- The README criteria table (group 4) follows at the next status page: "4a–4c not met; next: the 4b probe and the pilot after #209 (ADR-0053)".
- Issue #209 gets a comment with decision 4. Harness ADR-0002 records the hidden side of this decision.
- No code changes in this pull request.
