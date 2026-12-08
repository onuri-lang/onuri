# ADR-0056: Shape A was too easy: shape B, contract-graded tasks, with a gate before authoring

- **Status:** Accepted on merge
- **Date:** 2026-12-09
- **Decided by:** the decision agent (for Lumina), CONSTITUTION 6.7, under ADR-0044 decision 2 rules 2, 4 and 5. Prompt: `onuri-lang/harness` `agents/decision/AGENT.md@1b7ef8a`. Lumina's word on this case: none since ADR-0044. The coordinator's brief relays that Fable-model usage is to be reduced and progress is reported in percent.
- **Applies:** ADR-0053 decision 3 and ADR-0055 decision 2, item 3 ("too easy" → shape B).
- **Amends:** ADR-0055 decision 3: the full run's set takes shape-B tasks where it took shape-A ones.
- **Sources:**
  - the mini-guard record (2026-12-08, about 23:35–00:05; `onuri@c3eaa0d`, `harness@b6dcd93`), held outside the repository because it names the hidden candidate;
  - onuri #246 and #249 (the public candidate `fairshare`);
  - ADR-0010, ADR-0053, ADR-0054, ADR-0055.

  No hidden name, text or per-task result is stated here (ADR-0008 decision 2).

## Context

- **The mini guard:** the smaller model, Python, 3 attempts on each of the two shape-A candidates. **Verdict: too easy, 6/6 pass.** The ordinary and flagged-fail verdicts agree. 0 reruns, 0 runner errors, 0 harness failures, 0 flags.
- **Both candidates met every bar of ADR-0055 decision 2:** each naive form fails in every language. So the smaller model wrote the efficient algorithm each time.
- **A cold Opus solve** had found each method within about a minute, and noted that the texts' scale paragraph cued the method. A stated scale tells a capable reader which complexity is needed, and from there the structure is standard knowledge.
- **The fourth ceiling.** The earlier three were 8/8, 2/2 and 45/48 (ADR-0055). Rules spelled out in the text, and complexity under a stated scale, have both failed to separate the models.

## Decision

Decided by: the decision agent (for Lumina).

### 1. Shape B, defined

**A contract-graded task** states a contract: the properties every valid output must have. It does not fix one output.
- The program chooses its own construction: a schedule, an assignment, an encoding, a plan, a layout.
- The grader checks the contract as a relation `R(input, output)`. It does not compare bytes against a reference.
- Where the contract asks for the best output, the text asks the program to print a **certificate** that the grader can check cheaply, for example a lower bound or a dual solution that matches the cost. Then optimality is checked too, without the grader solving the problem.
- **Consistency relations between commands** are part of the contract where the task has commands. For example, what a later query reports must agree with what earlier commands produced, under the stated rules.

**What makes it hard.** It is not scale and not a list of rules to transcribe. The author must design a construction and keep all of its own choices consistent with a long, precise contract. Each obligation is stated, but the procedure that meets them all at once is not.

**The grader mode** (`interp`, one pull request, with its own review):
- **A checker per task.** A task in `bench::STAGE2` may give `check: fn(&[u32], &[u32]) -> Result<(), String>` instead of `expected`. The grader runs the program on each case exactly as now, then calls `check(input, output)`.
- **The checker is trusted code in the grader,** written in Rust. It is deterministic: no clock, no randomness, no state between cases. It never sees which language or attempt it checks, so its verdict depends only on the input and the output.
- **It is bounded.** Every checker runs in time polynomial in the input (at most 256 words) and is tested to finish each case within 1 s.
- **Checker quality is part of authoring** (decision 2): the references are accepted, wrong outputs are rejected, and the checker is fuzzed differentially.
- **ADR-0054 is unchanged.** Onuri's step pool and the native CPU, memory and stack limits apply to the program's run; the checker runs after it, in the grader. Native limits come from the references by amendment 6's rule.
- **The scale stays small enough that no limit binds on a correct design.** Every reference design and every plausible middle form must pass Onuri's pool with at least 10× margin, and pass the native limits. Shape B separates by correctness, not by speed.
- **`pilot`'s output.** A case's output is still `u32` words, and the failure report names the first violated property (`check`'s `Err`). Visible cases show that reason to the agent in fix rounds, as `wrong output` does now.

**Why it should separate the models, honestly: it is a bet.**
- **Evidence against the alternatives:** four ceilings show that the smaller model transcribes stated procedures and recalls standard algorithms reliably.
- **The argument:** a contract task has no procedure to transcribe and no single known algorithm to recall. The author must design, and then keep its own design consistent with every obligation. Self-consistency over a long design is where smaller models are known to slip.
- **What is not known:** no measurement shows it for these models. The gate below tests it before most of the cost is spent.

### 2. The gate before authoring, then the mini guard

1. **A design agent** (one Opus run) drafts two shape-B candidates, one public and one hidden. Each comes with its text and a prototype checker in Python.
   - The text states no method and no complexity hint. Any scale given is only the input format's.
2. **The cold-solve gate,** on the drafts, before any reference is authored:
   - **(a) A fresh Opus agent** solves each draft from the text alone. It must pass the prototype checker on every case; that is the floor check. Its time to a passing program, and any cue it names in the text, are recorded.
   - **(b) A fresh smaller-model agent** (Haiku, through Claude Code, not the benchmark harness, so no token paste) solves each draft from the text alone, in Python, with up to 5 rounds against the visible cases.
   - **A candidate passes the gate** only if (a) passes and (b) fails final success on the prototype checker. A candidate that (b) passes is too easy and goes back to the design agent. One that (a) fails is too hard and goes back as well.
   - **At most two redesigns per slot.** After that, the case comes to the decision agent.
   - A cold Opus solve that finds the method in about a minute is recorded as a warning sign. It does not fail a candidate alone, because the primary model has to be able to solve the task.
3. **Authoring** of each candidate that passes the gate, in parallel with the grader mode:
   - the checker in Rust, tested to accept two references of **different designs** in each language and to reject at least 3 wrong outputs of distinct kinds, among them "valid format, wrong property";
   - references in four languages, written by fresh agents from the text alone;
   - differential fuzzing of the checker against a brute-force checker on small cases (at least 10,000, 0 divergences);
   - ADR-0054's limits and bias list;
   - the zero-flag test;
   - independent review.
4. **The mini guard,** as ADR-0055 decision 2 item 3: the smaller model, Python, 3 attempts per candidate. **Too easy at 5 or 6 of 6.**

### 3. The shape-A tasks

`fairshare` and the hidden shape-A task stay registered and gradable, as candidates outside runs (`stage2::CANDIDATES`). Their records stay as data.
- They do not enter the full run: they separated 0 of 6.
- They remain available as easier tasks if a later ADR wants a range of difficulty.
- **The full run's set** (ADR-0055 decision 3, amended): the 4 maintenance tasks, exactly 4 current build tasks by the SHA-256 rule, and exactly 4 shape-B build tasks. Fresh attempts throughout.

### 4. The stop rule

If the shape-B mini guard is also too easy, or the gate rejects both slots after two redesigns each, that is the fifth ceiling. Then:
- **No more task shapes are tried under the current 4b.** The evidence would then be that this model pair does not separate on final success with fix rounds, on any task the primary model reliably solves.
- **A new ADR revisits criterion 4b itself,** with an idea round. Its options include:
  - another measure, fixed before data: first-try success, rounds to pass, or bugs per program, all already recorded (ADR-0010);
  - another way to show that the instrument registers capability;
  - recording that 4b cannot be met as designed, and what that means for criterion 4 and the stop line "2 designs fail criterion 4b" (ADR-0010).

  It changes no criterion now.

### 5. Cost, order, and a design rule learned

**Order:**
1. The design agent writes the two drafts and prototype checkers.
2. The gate: two Opus and two Haiku cold solves, within the Max plan, no token.
3. For each candidate that passes, the references and the Rust checker are authored, and in parallel the grader mode.
4. The mini guard: 6 attempts, about USD 0.4, and one token paste by Lumina.
5. If it stands, two more shape-B tasks, through the same gate. Then the full set's probe, the pilot and the full run.

**Cost:**
- One Opus design run, four cold solves, one grader-mode PR, and two candidates' authoring (several builder sessions).
- Builders on Opus or ADR-0052's smaller tier; no Fable.
- **What gives:** progress, by about two sessions before the mini guard.

**A design rule learned from shape A.** Middle forms such as per-command table rebuilds and binary-search queries failed only in Onuri: Onuri's step pool sees complexity, and the native limits do not (ADR-0054). So for shape B:
- every plausible middle form is written and graded in all four languages;
- the scale is chosen so that each passes everywhere, at least 10× under Onuri's pool.

A task whose middle forms fail only in Onuri would measure the limits, not the language.

### What is recorded publicly

- **In public:** the mini guard's verdict and counts (too easy, 6/6) and this decision.
- **In the harness only:** the hidden candidate and its per-attempt record.
- **Progress:** criterion 4 is 0% met. The next step is the shape-B design agent.

## Dissent

- **B-pilot first, with Python-only checkers and both models** (an idea agent in ADR-0055's round). Partly adopted: the gate's cold solves are that pilot, with the smaller model as the deciding signal and Opus as the floor.
- **Revisiting 4b now.** Not taken. Shape B is the decided next step (ADR-0053, ADR-0055) and untested. Changing the criterion before testing it would change the test because the data came in.

## To revert

- **Decision 1 and 2:** go to decision 4's 4b revision now, without shape B. The grader mode, if built, can stay unused.
- **Decision 3:** ADR-0055 decision 3's set returns, with shape-A tasks.
- **Decision 4:** drop the stop rule. Shape C or later is then open, by a new ADR.
