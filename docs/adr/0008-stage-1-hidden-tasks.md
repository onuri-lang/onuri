# ADR-0008: Stage-1 hidden benchmark tasks

- **Status:** Accepted
- **Amended by:** ADR-0010 (decision 5): the stage-2 protocol for hidden tasks
- **Date:** 2026-12-02
- **Decided by:** agents under ADR-0007 principle 6, carrying out ADR-0006 decision 7 ("add hidden stage-1 tasks, then run")
- **Applies to:** ADR-0004 graduation criterion 4; the private harness repository (`onuri-lang/harness`, `bench-hidden/`), whose README requires an ADR here for changes

## Context

ADR-0004 criterion 4 re-runs the benchmark with at least 10 tasks of 150 lines or more that separate the languages. The 10 public stage-1 tasks exist (#69) but have not been run. Before the run, an independent model solved all 10 in Python on the first try from the texts alone (`pilot/README.md`, "Ceiling risk"). The stage-0 run already sat at a ceiling: every language at about 100% (`bench/results/2026-12-01/`).

ADR-0006 decision 7 adds hidden stage-1 tasks before the run. Hidden tasks do two things public ones cannot:
- they cannot have been seen, trained on or tuned against, by agents or by the people writing the language;
- they let the run check whether the public tasks are easier for some reason (for example, leaked solutions).

The stage-0 hidden tasks (ADR-0001 criterion 4) are kept the same way in `onuri-lang/harness` and are graded through `bench::register`.

## Decision

### 1. How many, and what kind

**5 hidden stage-1 tasks**, in addition to the 10 public ones.

- **Format.** Each uses the same format and host as the public stage-1 tasks: a `bench::Task` with a text, cases, an expected-output function and, where needed, a trace check. They use the same graders and the same Python, TypeScript and Rust baselines.
- **Size.** The 150-line rule applies, as for the public tasks: the Onuri (A) and Rust references are 150 lines or more.
- **Harder than the public ones.** Each text is long and complete, and a careful reading settles every case. The difficulty comes from rules that first-try solutions typically get wrong. The kinds of rule are described only in the harness, so that this public record does not hint at the tasks.
- **Language subset.** Each task fits what Onuri A supports on `main`: no feature of the language is needed beyond the public stage-1 tasks. Text and async are allowed but not required, and no task depends on `Vec`/`Map` or views into collections (RFC-0007 is being reworked, #71).
- **Library shortcuts.** No standard-library routine of any baseline solves a task (for example, no task is a date calculation or a big-integer one), so there is no "write it yourself" rule to check by hand.

Each task has the same checks as the public stage-1 tasks (`interp/tests/stage1.rs`), run in the harness repository:
- every reference passes every case in all four languages;
- the text's examples match the grader;
- every case is within the limits the text states;
- the hidden cases give at least 10 distinct outputs;
- at least 3 plausible mistakes in the Onuri reference fail.

### 2. How they stay hidden

- **Where they live.** Texts, graders and references live only in the private `onuri-lang/harness` repository. Nothing about their content goes into this repository: no names, texts, cases or solutions, and no per-task results.
- **What an agent sees.** An agent gets only its own prompt, from `bench-hidden prompt <task> <lang>`. Agents for hidden tasks:
  - run without file or shell tools, so they cannot read either checkout;
  - get no retry rounds (the run is first-try only), so they never see grader output.
- **Grader output.** `bench-hidden grade` prints on stdout only `compiled`, `ok` and an error text without hidden-case data; per-case detail goes to stderr for researchers, as in stage 0.
- **Where results go.** Hidden-task attempts and grades are stored in the harness repository (`bench-hidden/results/<date>/`). Public results give per-language totals for the hidden set only.
- **Retiring a task.** A hidden task that leaks (its text or a solution appears in a public place or in an agent's context) is retired: it is replaced, not reused.

### 3. How they are scored

- **Runs.** Each run covers the 15 stage-1 tasks × 4 languages (Onuri A, Python, TypeScript, Rust) × 3 runs. The protocol is the stage-0 one: one fresh agent per attempt, first try only.
- **Criterion 4** is evaluated on all 15 tasks together: each language's first-try success rate is its passing attempts out of 45. Onuri must not be more than 20 points below the worst of Python, TS and Rust.
- **Reported separately.** The public set (30 attempts per language) and the hidden set (15 per language) are also reported on their own. They are not separate gates: with 15 attempts, one failure moves a rate by about 7 points.
- **Contamination check.** If, for any language, the hidden rate is more than 20 points below the public rate, the result is flagged as a possible sign that the public tasks are easier than they look. Such a flag is reported with the result and does not change the criterion.
- **Ceiling.** If every language is still at or near 100% on the hidden set, the ceiling persists. The result is recorded as "no separation shown", not as evidence that the languages are equal (`pilot/README.md`).

### 4. Onuri grading: a time limit and a child process per case

While the hidden tasks were being written, two gaps in the Onuri grader showed up. Both also affect the public tasks:
- **No step limit.** The interpreter has no step limit, so an Onuri program that never ends made `pilot grade` hang forever. The Python, TypeScript and Rust graders stop a run after 30 s.
- **No depth limit.** The interpreter has no call-depth limit, so unbounded recursion overflowed the grader's own stack and aborted the whole grading process.

Under ADR-0007 principle 2 (no silently wrong results), a benchmark run must not depend on a submission behaving well. Decision:
- **Child processes.** `pilot grade` and `bench-hidden grade` run each Onuri case in a child process of the grading binary (`pilot::isolate_onuri_runs`, `pilot::run_case_if_child`).
- **Time limit.** The 30 s wall-clock limit per case applies to Onuri too, as for the other languages.
- **Failures.** A timeout fails its case. A crash (a stack overflow, an abort) fails its case. Neither stops the grader.
- **After a timeout.** The remaining cases are not run and count as failed. This keeps a hanging program from taking 30 s per case. It changes only the researchers' `passed` count, never `ok`.
- **Library use.** Library calls of `pilot::grade` without `isolate_onuri_runs` still run in-process, as before. This covers unit tests and tools that are not graders.
- **Tests.** `interp/tests/pilot_isolation.rs` checks that an endless loop and unbounded recursion each fail within the limit, and that references still pass with outputs, traces and the heap check. The harness tests grade the stage-1 mutations through `bench-hidden` child processes, two of which loop forever or recurse without end.
- **Follow-up.** Step and call-depth budgets in the interpreter itself (an exact, deterministic limit instead of a wall clock) are a separate follow-up, not part of this decision.

To revert: grade Onuri cases in-process again (drop the `isolate_onuri_runs` calls in the `pilot` and `bench-hidden` binaries), and wrap every grade call of a benchmark run in an external timeout instead.

## Consequences

- The harness repository gains the 5 tasks, a `HIDDEN_STAGE1` list and tests. `bench-hidden prompt|grade` accepts them by name.
- The stage-1 benchmark can be run once the run itself is scheduled. That needs no further decision on the task set.
- If a hidden task turns out to be ambiguous during the run (two readings of the text, both reasonable), its results are reported but left out of criterion 4, and the task is fixed for the next run.

To revert decisions 1–3: run criterion 4 on the 10 public stage-1 tasks only (ADR-0006 decision 7, "To revert"). Decision 4 has its own "To revert" line.

**Extended by ADR-0020 (2026-12-03).** Two rules here now also have a stage-2 counterpart:
- **Candidates**, the opposite of retiring (decision 2): a new stage-2 task can be registered as a candidate (`stage2::CANDIDATES` in this repository; `stage2::CANDIDATES` in the harness for hidden ones). Like a retired task it stays registered, tested and gradable, but a run leaves it out (`stage2::active()`) until its guard accepts it.
- **Decision 4's follow-up is done:** every Onuri run, in-process too, has a deterministic step budget and a wall-clock deadline. A spent budget counts as a timeout, so the remaining cases are not run, as after a killed child process. What a step is: ADR-0020 decision 6.
