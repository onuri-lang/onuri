# ADR-0056: Shape A was too easy: shape B, contract-graded tasks, with a gate before authoring

- **Status:** Accepted on merge. Revised once after the judge's refutation (`debates/decisions/ADR-0056/judge.md@ca9ecaf`), whose cure is adopted.
- **Date:** 2026-12-09
- **Decided by:** the decision agent (for Lumina), CONSTITUTION 6.7, under ADR-0044 decision 2 rules 2, 4 and 5. Prompt: `onuri-lang/harness` `agents/decision/AGENT.md@1b7ef8a`. Lumina's word on this case: none since ADR-0044. The coordinator's brief relays that Fable-model usage is to be reduced and progress is reported in percent.
- **Applies:** ADR-0053 decision 3 and ADR-0055 decision 2, item 3 ("too easy" → shape B).
- **Amends:** ADR-0055 decision 3: the full run's set becomes the 4 maintenance tasks and 8 shape-B build tasks.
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
- **The checker never panics.** It returns `Err` for every malformed output, and a panic on any authoring input fails a test. In a run, a checker panic or a check over 1 s is a harness failure. The checker is then fixed under review, and the attempt is graded again from its saved output. It is never dropped, and it is never tallied as a pass.
- **Hidden checkers and prototypes live only in `onuri-lang/harness`** (`bench-hidden`). The public grader-mode PR carries the mode and public checkers only (ADR-0008 decision 2).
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
   - **(b) A fresh smaller-model agent** (Haiku, through Claude Code, not the benchmark harness) solves each draft from the text alone, in Python, with up to 5 rounds against the visible cases.
     - It runs in a fresh directory that holds only the text and a `grade` wrapper. The wrapper counts the rounds and runs the prototype checker. The design notes and the checker's source are not readable from there, and the record says how this was ensured.
     - The record states its scaffold: the subagent type, the tools, the turn cap, and how rounds were counted.
     - **It is a pre-filter only.** It is not the benchmark's agent, so it never ends a shape by itself (decision 4).
   - **A candidate passes the gate** only if (a) passes and (b) fails final success on the prototype checker. A candidate that (b) passes is too easy and goes back to the design agent. One that (a) fails is too hard and goes back as well.
   - **At most two redesigns per slot.** After that, the slot comes to the decision agent with the direction of each rejection:
     - **Rejected by (a):** the draft was too hard. That is a floor and says nothing about 4b.
     - **Rejected only by (b):** the last draft is authored anyway and goes through the mini guard before anything else is decided.
   - A cold Opus solve that finds the method in about a minute is recorded as a warning sign. It does not fail a candidate alone, because the primary model has to be able to solve the task.
3. **Authoring** of each candidate that passes the gate, in parallel with the grader mode:
   - the checker in Rust, tested to accept two references of **different designs** in each language and to reject at least 3 wrong outputs of distinct kinds, among them "valid format, wrong property";
   - references in four languages, written by fresh agents from the text alone;
   - differential fuzzing of the checker against a brute-force checker on small inputs (at least 10,000, 0 divergences):
     - **What the fuzz feeds,** for each input: the references' outputs, and corrupted ones. The corruptions include random words, single-word edits, swapped parts, invalid certificates, and certificates whose bound misses the cost by 1.
     - **The brute force** decides the relation and the optimum by enumeration, never from the certificate.
   - each reference's 3 plausible mistakes (ADR-0008 decision 1) fail under the checker in every language;
   - **middle forms:**
     - the design agent lists the plausible ones, and the independent review must try to add one;
     - every program written in the gate or in authoring that passes the checker is also graded under the limits, and the result is recorded;
   - ADR-0054's limits and bias list;
   - the zero-flag test;
   - independent review.
4. **The mini guard,** as ADR-0055 decision 2 item 3: the smaller model, Python, 3 attempts per candidate. **Too easy at 5 or 6 of 6.** The benchmark token is now kept between runs (the maintainer's decision), so no paste is needed.

### 3. The shape-A tasks

`fairshare` and the hidden shape-A task stay registered and gradable, as candidates outside runs (`stage2::CANDIDATES`). Their records stay as data.
- They do not enter the full run: they separated 0 of 6.
- They remain available as easier tasks if a later ADR wants a range of difficulty.
- **The full run's set** (ADR-0055 decision 3, amended): the 4 maintenance tasks and **8 shape-B build tasks**, each through the same gate and authoring. Fresh attempts throughout. The SHA-256 rule is no longer needed.
- **Why not keep 4 current build tasks.** With 4 shape-B tasks alone, the best case gives p ≥ 0.125. 4b would need a net of at least 2 same-direction differences from the 8 kept tasks. At ADR-0055's single-draw rate (about 23% per task), the probe would be a ceiling about 43% of the time even with perfect shape-B tasks. Eight shape-B tasks remove that dependence.
- **The cost:** six more shape-B tasks through the gate and authoring, after the first two pass their mini guard.

### 4. The stop rule

**Only the shape-B mini guard's "too easy" is the fifth ceiling.** Gate rejections are not. A slot that runs out of redesigns goes to the decision agent, as decision 2 says.

On a fifth ceiling:
- **No more task shapes are tried under the current 4b.** The evidence would then be that this model pair does not separate on final success with fix rounds on the shapes tried: rule-dense, complexity under a stated scale, and contract-graded.
- **A new ADR revisits criterion 4b itself,** with an idea round. Its options include:
  - another measure: first-try success, rounds to pass, or bugs per program. These are not fixed before data: the smaller model's data on them has been seen. The later ADR names, for each candidate measure, what was already seen, and fixes any new measure before the shape-B set's probe;
  - another way to show that the instrument registers capability;
  - recording that 4b cannot be met as designed, and what that means for criterion 4 and the stop line "2 designs fail criterion 4b" (ADR-0010).

  It changes no criterion now.

### 5. Cost, order, and a design rule learned

**Order:**
1. The design agent writes the two drafts and prototype checkers.
2. The gate: two Opus and two Haiku cold solves, within the Max plan, no token.
3. For each candidate that passes, the references and the Rust checker are authored, and in parallel the grader mode.
4. The mini guard: 6 attempts, about USD 0.1–0.4 (the last cost USD 0.13). No token paste.
5. If it stands, six more shape-B tasks, through the same gate. Then the full set's probe, the pilot and the full run.

**Cost:**
- One Opus design run, four cold solves, one grader-mode PR, and two candidates' authoring (several builder sessions). Then six more candidates the same way.
- Builders on Opus or ADR-0052's smaller tier; no Fable.
- **What gives:** progress, by about two sessions before the mini guard.

**A design rule learned from shape A.** Middle forms such as per-command table rebuilds and binary-search queries failed only in Onuri: Onuri's step pool sees complexity, and the native limits do not (ADR-0054). So for shape B:
- every plausible middle form is written and graded in all four languages;
- the scale is chosen so that each passes everywhere, at least 10× under Onuri's pool.

A task whose middle forms fail only in Onuri would measure the limits, not the language. In the probe or the run, a shape-B Onuri attempt whose output passes the checker but whose pool ran out goes on the bias list and to the decision agent.

### What is recorded publicly

- **In public:** the mini guard's verdict and counts (too easy, 6/6) and this decision.
- **In the harness only:** the hidden candidate and its per-attempt record.
- **Progress:** criterion 4 is 0% met. The next step is the shape-B design agent.

### 6. Checker integrity, and the rest of the plan's specifics

This answers the security concern of the fresh judge (`debates/decisions/ADR-0056/judge2.md@77e3ec2`), which did not refute the decision. The 6.6 security reviewer sees the grader-mode PR, and these rules, before it merges.

**The concern.** A checker fixed mid-run could leave a run graded by two versions. A fix that also changes verdicts on outputs that did not fault would tilt 4c, for example toward Onuri. And unbounded output could push a checker past its time.

**The rules:**
1. **One checker version per task in a tally.**
   - After any checker fix, every attempt of that task is graded again under the fixed version: every language, both models, from the saved outputs. Only that version is tallied.
   - The authoring suite runs again: the references, the mistakes and the fuzz.
   - The fix is reviewed by an agent that is not told which language raised the fault.
2. **Bounded output first.** Each checker first rejects any output longer than the contract's maximum. The maximum is stated in the text as a function of the input length. Only then does it check properties.
3. **Saved output, and a fault fails only its case.**
   - The grader saves every case's output; hidden tasks' outputs are kept only in the harness.
   - A checker fault (a panic, or a check over 1 s) fails only its case as a harness fault. The grade goes on, and the attempt is held untallied until rule 1's regrade.
   - **Checker time** does not count toward the 2,700 s grade net, which bounds the program's cases. It does count toward the 3,000 s grade deadline, which is the harness's.
4. **No wrapped arithmetic.** Checkers use checked or 64-bit arithmetic, with overflow checks kept in release builds. An overflow is a harness fault, never a pass.

**The rest of the plan:**
- **Size.** Shape-B references follow ADR-0055 amendment 1's shape-A rule: Onuri and Rust references of at least 500 code lines, at least 6 files, and no padding. Size is not the load here either.
- **"Two designs."** Each task has one reference per language, four in all. At least two of them use materially different designs, and the design agent names which. The checker must accept all four.
- **The split of the 8:** 5 public and 3 hidden, as ADR-0010 has it for build tasks.
- **The cost of the six further tasks:** per task, a draft, the gate's two cold solves, four references, a checker with its fuzz and mutations, and a review, about 3–5 builder sessions. That makes about 20–30 sessions for six, then the set's probe (48 attempts, about USD 3). It is within the Max plan, with no Fable.
- **A ceiling in the new set's probe** (ADR-0053 decision 1's rule) goes to the decision agent before anything else follows.
- **The benchmark token.** It is now kept between runs by **Lumina's decision** of 2026-12-08 (about 23:25, in conversation with the coordinator). `~/.onuri-bench-token` stays until the benchmark phase (the full run) ends, and the leak checks continue per run. This departs from ADR-0016 decision 5. It is recorded in `docs/decisions/LOG.md` as her decision.

## Dissent

- **B-pilot first, with Python-only checkers and both models** (an idea agent in ADR-0055's round). Partly adopted: the gate's cold solves are that pilot, with the smaller model as the deciding signal and Opus as the floor.
- **Revisiting 4b now.** Not taken. Shape B is the decided next step (ADR-0053, ADR-0055) and untested. Changing the criterion before testing it would change the test because the data came in.

## To revert

- **Decisions 1 and 2:** restore ADR-0053 decision 3's fallback B as its option B describes it: its own grader PR, two designs per task, mutation survival, a differential checker fuzz, and no gate. The 4b revision is not the revert.
- **Decision 3:** ADR-0055 decision 3's set returns: 4 maintenance tasks, 4 current build tasks by the SHA-256 rule, and 4 shape-A tasks.
- **Decision 4:** drop the stop rule. Shape C or later is then open, by a new ADR.

## Amendment 1 (2026-12-09): the first gate results, and the direction of the redesigns

Decided by: the decision agent (for Lumina), on the coordinator's brief.
- Revised once after the judge's refutation (`debates/decisions/ADR-0056/amendment-1/judge.md`). Refuted again (`judge2.md@7af9a15`), and settled by an idea round.
- The first version's pull request (#263) was closed: its text named a hidden draft's method and per-task results, against ADR-0008 decision 2.
- The public candidate is `lower` (#262). Everything about the hidden slot (its draft, its gate results, the gate record) is in the harness (harness #25, where the coordinator commits the gate record). No hidden name, method or per-task result is stated here.

### The gate's record (public slot)

- **The scaffold:**
  - Claude Code subagents, with Bash and file tools;
  - a fresh copied directory holding only the task text and a `grade` wrapper (visible cases, at most 5 runs, counted outside the directory);
  - the transcripts were searched for outside reads, and none was found.
- **`lower`:** Opus passed every case in 2 grade runs. Haiku passed every case on its first grade. The slot is rejected in the "Haiku passed" direction.
- **The hidden slot's result** is recorded in the harness.

### What it says

- **About the drafts.** The public draft's difficulty was one insight into a known method, and the smaller model has that knowledge. Shape B's bet is self-consistency over a long contract (decision 1), and such drafts do not test it.
- **About shape B.** A warning sign, not the fifth ceiling. Only a mini guard's "too easy" counts as that (decision 4).
- **About the scaffold, as far as is known.** Both use the same model, on Claude Code, with tools and up to 5 visible-case grades. The gate's prompt was not the benchmark's, and their relative strength is not measured. **From now on, the gate's Haiku gets the benchmark's prompt.**

### Decision

1. **A redesign per slot, in a changed direction.**
   - **The direction:** a long contract with many interacting obligations and no single known method or reduction. The hard part is meeting all of them consistently: state, invariants that span commands, and properties that constrain one another.
   - **The hidden slot's redesign** must not reuse the rejected draft or its method.
   - **It counts as new only if it can be checked.** After the gate, each solver (Opus and Haiku) writes a short approach report, and the decision agent reads them. The redesign counts as the new direction only if neither report names a single textbook method or reduction as the solution. If a report does, the slot uses its second redesign.
2. **When the second redesign is skipped or spent.** If a new-direction redesign is also rejected because Haiku passed, the slot's last draft goes to the mini guard (decision 2), and the remaining redesign is not used. A rejection because the draft is too hard (Opus failed) keeps the second redesign.
3. **No cheap mini guard** (settled by an idea round; see below). A draft that goes to the mini guard is authored in full first, as decision 2 says: four references, the Rust checker, mutations, the fuzz, and review. Until its mini guard runs, the slot is marked "suspected easy (pre-filter)", which is not a verdict.
4. **The stop rule is unchanged.** Only a mini guard's "too easy", graded by an authored Rust checker, counts as the fifth ceiling.

**The idea round** (after the second refutation, `debates/decisions/ADR-0056/amendment-1/judge2.md@7af9a15`): three fresh `opus` agents, each given the same brief without the others' answers.
- **All three chose (A):** drop the cheap mini guard, and author in full before any mini guard.
- **The reason they gave:** the unsafe error is a false "too easy", and a lenient checker causes it. Under (A), only the trusted Rust checker, with its mutations, its fuzz of at least 10,000 cases and its review, can confirm one. And no new instrument enters the grader's isolation.
- **(B), the cheap instrument with a pre-tested second checker and a security review,** would build new surface inside the grading boundary only to save authoring time. It stays available by a later ADR if mini guards become frequent.
- **(A) is also the most revertible option standing.** It builds nothing.

**Why.** The redesign tests the bet that the first drafts did not test, and its direction is checked through the solvers' reports. A "too easy" that ends a shape rests only on a fully authored checker.

**The gate record** is committed in the harness by the design agent (harness #25). This amendment cites it as `document-id@commit` once that commit exists. Until then, the record is the coordinator's.

### To revert

- Restore decision 2 as written: up to two redesigns per slot, whatever the direction. Full authoring before any mini guard is already decision 2's rule.
- Drop the direction rule.

## Amendment 2 (2026-12-09): `nandkv`'s scale and case set before authoring, and a fresh gate

Decided by: the decision agent (for Lumina), on the coordinator's brief, from the independent design review of `nandkv` (#262, `https://github.com/onuri-lang/onuri/pull/262#issuecomment-7524906384`). `nandkv` is the public slot's redesign. Revised once after the judge's refutation (`debates/decisions/ADR-0056/amendment-2/judge.md@b029a65`).

### Why

**F1, speed.** The Opus gate program (a beam search, a plausible primary-model solution) takes 4.1 s of Python CPU over the 40 cases. That is about 160 times the reference. By one calibration point of ADR-0054 (about 9·10^8 Onuri steps for 2.69 s of Python CPU), it would be about 1.4·10^9 steps against the 1.6·10^9 pool. That conversion can be wrong by more than 10× either way: Python's list copies run at C speed, while Onuri pays per element. So only an Onuri measurement can settle decision 5's 10× rule.

**F2, output length.** The 256-word output cap ties the cases to the reference design's economy. Graded cases reach 240 words, and the second reference design (O) has not been run against the cap.

**The gate's separating cases.** Haiku failed case 25 (`P S W M` = 3 3 3 4, 4 SNAPs) and case 33 (4 4 2 2, 1 SNAP). Neither has `W` = 1. Haiku passed the `W` = 1 case with 6 SNAPs. A rescale that is blind to this could ease exactly the cases that separated.

### Decision

1. **The scale is fixed before the re-gate, by an Onuri measurement.**
   - **Before the re-gate,** a builder ports the Opus gate program's search (or an equivalent search-style middle form) to Onuri and measures its steps on the candidate case set.
   - **The scale is fixed when:**
     - that port takes at most 1.6·10^8 steps for the whole grade;
     - design G and design O pass the output-length rule (item 2).
   - **The Python bar** (at most 0.48 s of CPU over the graded cases) is a screen only. Where it and the Onuri count disagree, the Onuri count wins.
   - **A later breach in authoring:** a measured plausible design over 1.6·10^8 steps. The scale then shrinks, and the slot is re-gated once more, outside the redesign count. A second such breach comes to the decision agent.
   - The two gate programs are kept under `pilot/variants/nandkv/gate/`, and their real times on the graded cases are recorded.
2. **Output length, and the separating family kept by parameters.**
   - **General rule:** a case is admitted only if both designs fit in at most 192 words.
   - **The family** is defined by parameters taken from cases 25 and 33, never by re-running the old Haiku program as a filter:
     - `P` ≤ 4;
     - `M` ≤ `S` + 1;
     - at least one SNAP whose snapshot is live while cleaning runs.

     The designer may replace it with a sharper predicate, if shown to separate the 2 failures from the 20 passes.
   - **How many.** The admitted set holds at least 4 such cases, and at least 10% of the set. Each case's membership is recorded.
   - **If the family cannot meet the 192-word rule,** its cases use a smaller headroom of their own: both designs fit in at most 224 words. That leaves 32 words, above the review's 6 extra MOVEs. If even that fails, the slot comes to the decision agent before the re-gate.
   - `gate-2.md` corrects its "`W` = 1" description (item 6).
3. **The slot goes through the gate again,** because the scale is stated in the text.
   - **The re-gate:** fresh Opus and Haiku cold solves, with the benchmark prompt.
   - **Outcomes:**
     - Haiku fails and Opus passes: authoring goes ahead;
     - Opus fails: the second redesign is kept (amendment 1).
4. **A Haiku pass after this scale cut gives the slot its second redesign back.** It does not count as amendment 1's "Haiku passes", so there is no mini guard and no possible fifth ceiling from it.
   - **Why.** The draft did separate at the scale it was gated at, so a pass after the cut may be an artifact of the cut. A false "too easy" that ends shape B is the error to avoid.
   - The slot is then redesigned once more in amendment 1's direction, and that redesign is its last.
5. **F3, size.** The Rust and Onuri references use whichever of designs G and O is the natural larger one. If neither reaches 500 code lines without padding, the case comes back to the decision agent before review.
6. **F4 and F5, wording and record.**
   - Rule 1 reads "before this command".
   - The text says that for a DEL of an absent key, either NONE or a delete record is accepted.
   - Authoring fills the limits section and the examples.
   - `gate-2.md` fills in Haiku's grade runs and time, or says why they are unknown, and notes the thin margin: 38/40, with both failures in the family above.

**Cost:**
- The Onuri port and its measurement: about one builder session.
- The re-gate: two cold solves, within the Max plan.
- A possible extra re-gate after a breach: the same again.

### To revert

- **Items 1 and 2:** drop the Onuri measurement, the length rule and the family rule. The scale stays as drafted, and the cap stays at 256 words.
- **Items 3 and 4:** authoring follows the first gate's result, with no re-gate, and a later Haiku pass counts under amendment 1 as written.
- **Item 5:** the references' design is left to the authors, and the 500-line rule is checked at review.
- **Item 6:** the wording points stay as the review left them.

## Amendment 3 (2026-12-09): the mini guard stands; the six further tasks, a sequential two-solve gate, the 4b outlook and the cost

Decided by: the decision agent (for Lumina), on the coordinator's brief.
- Refuted twice (`debates/decisions/ADR-0056/amendment-3/judge-1.md`, `judge-2.md`; the first version's PR #273 and the second's PR #275 were closed). After the second refutation, an idea round settled the open point (below).
- The public candidate is `nandkv`. Everything about the hidden candidate is in the harness (ADR-0008 decision 2).

### The mini guard

- **The run:** 2026-12-09, about 10:30–13:45 (the public record, #274), the smaller model, Python, 3 attempts on each of the two candidates (`onuri@f158b4f`, `harness@f1979d6`). Cost: USD 2.09.
- **Verdict: the shape stands.**
- **The public candidate:** `nandkv` passed 2 of 3.

### Decision

1. **The six further shape-B tasks**, so that the set is 4 maintenance + 8 shape-B, 5 public and 3 hidden. Four more public tasks and two more hidden ones are needed.
   - **The pipeline, as proven on the first two, unchanged except for item 2:**
     - a design draft;
     - the gate: a cold Opus solve must pass; the Haiku solves follow item 2;
     - authoring under decisions 2 and 6: two designs, the checker rules, an independent checker written from the text alone, the fuzz, mutations, a 6.6 security review of each checker, and the middle forms measured by faithful Onuri ports of the gate programs at least 10× under the pool;
     - independent review.
   - **No mini guard for a slot that passes the gate.** The new set's probe decides (decision 5).
   - **A slot whose redesigns run out because Haiku passed** is authored in full, and its own mini guard runs: 3 attempts, about USD 1.
     - **Too easy means 3 of 3 pass.** The slot is then retired to the candidates (`stage2::CANDIDATES`) and goes to the decision agent, which may order a replacement design.
     - **2 or fewer pass:** the slot stays in the set.
     - **This guard decides about one slot only, never about the shape.** One easy slot cannot show that the shape fails: under item 3's illustrative model, 7 good tasks plus one easy one still pass 4b about 86% of the time. A shape-level verdict from 3 noisy attempts would contradict item 2's own noise argument.
   - **The fifth ceiling is now a ceiling in the new set's probe, and only that** (this changes decision 4 and amendment 1 decision 4). Decision 4's path follows: a new ADR on 4b, with an idea round. The shape-level mini guard has already run, and its verdict stands.
   - **The idea round** (three fresh `opus` agents, each given the same brief without the others' answers; the judge's cure entered unmarked):
     - **(a), chosen by all three:** 3 of 3 retires the slot only, and only the probe ceiling is the fifth ceiling. It is also the most revertible option standing: one threshold and one trigger.
     - **(b):** retire exhausted slots without a guard. It throws away a day of authoring without evidence, when the check costs about USD 1.
   - **Parallelism:** at most three tasks at once, in two waves, so that reviews and the 6.6 reviewer keep up. Each of the first two took about one day of agent work with several review rounds, so the six take about two to four days.
   - Builders on Opus or the smaller tier; no Fable.
2. **The gate's Haiku side, sequential** (this changes decision 2).
   - **A draft passes the Haiku side** if one Haiku solve fails. If the first passes, a second independent solve runs, and the draft passes if that one fails. It is rejected as too easy only if both pass.
   - **Why.**
     - One solve is a noisy forecast. The public example: `nandkv`'s gate Haiku failed, and then 2 of its 3 mini-guard attempts passed. A forecast that noisy can as easily reject a task that would separate.
     - The two errors cost very different amounts:
       - A false accept costs a full authoring (about one day, 3–5 builder sessions). It is found only at the set's probe, and it never ends a shape by itself.
       - A false reject is silent. It costs a redesign, and it can throw away a task in the useful range: one the primary model beats the smaller one on, even if the smaller one sometimes passes (item 3).
     - The second solve runs only when the first passes, so the added cost is at most one cold run per draft.
3. **The 4b outlook, as an illustration.**
   - **Its assumptions:**
     - the 4 maintenance tasks show no difference;
     - every shape-B task has the same rate for each model;
     - attempts are independent;
     - 12 attempts per model per task (4 languages × 3 runs).
   - **The rates** are a grid. They are not taken from any run.
   - **The table:** the probability that ADR-0010's exact two-sided sign-flip test gives p < 0.05. Each cell is 4,000 simulated sets, so the standard error is under 1 point (`debates/decisions/ADR-0056/amendment-3/sim-4b.py`, seed 1).

     | The smaller model's rate \ the primary model's rate | 0.6 | 0.7 | 0.8 | 0.9 | 0.95 |
     |---|---|---|---|---|---|
     | 0.3 | 91% | 99% | 100% | 100% | 100% |
     | 0.5 | 16% | 58% | 95% | 100% | 100% |
     | 0.7 | — | — | 20% | 79% | 97% |

   - **What it shows.** 4b does not need every shape-B task to favour the primary model. The statistic sums the rate differences, so ties and small reversals can pass. The probability depends on the gap between the models' rates. With the smaller model at 0.5, 4b is better than even near a primary rate of 0.7, and likely above 0.8.
   - **The lower bound.** "All 8 shape-B tasks favour the primary model" is only a lower bound on these probabilities.
   - **Real tasks differ** in their rates, and a large reversal on any task (maintenance included) can fail the test.
   - Nothing changes in the criterion. This is a forecast under stated assumptions.
4. **The cost line.**
   - **Mini guards:** about USD 1 for one candidate, about USD 2 for two.
   - **The new set's probe:** 48 smaller-model attempts, about USD 15. This replaces decision 6's estimate of about USD 3.
   - **The pilot:** 16 attempts, 8 of them with the primary model, whose cost per attempt is unmeasured and much higher.
   - **The full run:** 288 attempts. Its cost in Max usage is extrapolated from the pilot under ADR-0010's 25%-of-a-week rule, with 2 runs per cell if it does not fit.
   - The USD figures are the API-equivalent cost the harness reports. The plan's real budget is Max usage (ADR-0007 principle 5).

### To revert

- **Item 2:** one Haiku solve at the gate, rejected on a single pass (decision 2 as written).
- **Item 1:**
  - no parallelism cap;
  - a probe ceiling goes to the decision agent without counting as the fifth ceiling (decision 6 as written);
  - the fifth ceiling is again the shape-level mini guard's "too easy" (decision 4 and amendment 1 decision 4 as written);
  - the exhausted slot's 3-of-3 rule is dropped, and its mini guard goes back to amendment 1's path.
- **Items 3 and 4:** they record only, and need no revert. Decision 6's USD 3 estimate returns.

## Amendment 4 (2026-12-09): the gate's Haiku side moves to the benchmark's runner; the wave-1 drafts are gated again; the last redesign waits

Decided by: the decision agent (for Lumina), on the coordinator's brief.
- Revised once after the judge's refutation (`debates/decisions/ADR-0056/amendment-4/judge.md@d3c9240`).
- The public drafts are `singleline` and `clearing`. Everything about the hidden slot is in the harness (ADR-0008 decision 2).
- **The wave-1 gate record** is in the harness (`harness@56a7887`).

### What happened

**The wave-1 gate rejected both public drafts as too easy.**
- **`singleline` and `clearing`:** both Haiku solves and the Opus solve passed every case.
- **How the public Haiku solves went:** each took 1–2 minutes and 1–2 grade rounds. Each wrote an exhaustive search with memoised failures, which is literally correct on cases small enough to fit Onuri's step pool.

**The contrast.** In the shape-B mini guard, the benchmark's own Haiku agent (`guard.py --mini-guard`, `bench/stage2/guard.py@f158b4f`, in the sandbox) failed one of three attempts on the public `nandkv`, with many rounds.

**Two hypotheses, not yet separable:**
- **H1, the instrument:** the gate's Haiku, a Claude Code subagent with its own tool surface and free iteration, is stronger than the benchmark's agent. Then the gate rejects drafts that would separate in the benchmark.
- **H2, the drafts:** small cases make exhaustive search correct, and the rules themselves are within the smaller model's reach.

On `nandkv`, the gate's Haiku failed where the benchmark's passed 2 of 3, which goes against H1.

**One finding already weighs for H2.** The judge built 10 mutants of Haiku's passing `clearing` program, each misreading one rule. 9 of them fail 4–33 hidden cases. So `clearing`'s cases already punish one misread rule, and Haiku still read every rule right, twice.

### Decision

1. **The gate's Haiku side runs through the benchmark's own runner.**
   - **The gate mode:** `guard.py` runs single attempts in the benchmark sandbox, Python only.
   - **How it differs from a benchmark grade:**
     - grading uses the draft's prototype Python checker and a Python runner, not an authored Rust checker under `pilot`;
     - the prompt is built from the draft's text by the benchmark's template.
   - **Results** are never tallied and never count toward any ceiling.
   - **Security,** carried into the builder's brief and the 6.6 review:
     - the checker and the cases are unreadable from the agent's view (its sandbox runs Bash under `bypassPermissions`) and from every case's view;
     - the visible reply carries no detail of hidden cases: fix rounds grade the visible cases only, and hidden-case detail goes only to directories that only the runner reads;
     - the checker runs in a step where no program runs, as `guard.py recheck` does;
     - `test_the_oracle_never_passes` is extended to the gate mode, with a program that tries to read the checker or the cases from the agent's view and from a case's view.
   - **Until the mode is merged,** the gate keeps the current subagent solves. If the mode has not merged after its 6.6 review's second round, the case comes back to the decision agent.
2. **The rule of the re-gate, the same for every slot.**
   - **Fixed settings.** Before any re-gate, the merged mode fixes its settings in code: the prompt template and its SHA-256, the maximum turns, the reply format, and the limits. They are the same for every slot. Any later change to them runs every slot again.
   - **No gate-shopping.** These settings are the benchmark's own. They change only when the benchmark itself changes, or by a judged amendment that names a discrepancy, and never because of a gate outcome. A re-run uses no redesign and does not reopen an exhausted slot.
   - **The Opus floor.** A slot with no Opus solve on record gets a fresh one before its verdict is read.
   - **A slot passes the gate** if its Opus solve passes (the floor) and the runner's first Haiku attempt fails. If that attempt passes, a second runs, and the slot passes if the second fails (amendment 3 item 2). A slot whose draft passes the gate goes to authoring under decisions 2 and 6.
   - **The wave-1 drafts go through this once, without using a redesign.** The old subagent results are kept and reported beside the new ones.
   - **On a checker fault,** the saved outputs are graded again. The attempt is run again only if a visible round that the agent saw was affected.
   - **The outcome is indicative, not proof.** A draft that fails under the runner, where the subagent passed, points to H1. Drafts that pass under both point to H2.
3. **The last redesign of each slot waits.** No direction is decided now.
   - **Why.** The direction first proposed was to move the burden into the validity predicate, with many interacting rules. Three things count against it:
     - the rule-dense ceilings of ADR-0053;
     - decision 1's own "not a list of rules to transcribe";
     - the `clearing` finding above.

     No evidence shows that the smaller model misimplements predicates of that kind.
   - **What happens instead.** After item 2's results are in, an idea round advises on the last redesign's direction for any slot still rejected, with item 2's results as evidence. If the runner shows H1, the question may not arise.
     - **Who decides.** Per ADR-0044 decision 3, the idea agents advise and the decision agent decides, in a judged amendment.
     - **Budget:** three fresh agents, one brief, within the Max plan.
     - **If no idea round runs,** wave 2 uses amendment 1's direction.
   - **A necessary condition only,** if the round keeps any rule-based direction:
     - before the gate, a committed script lists each rule and its plausible misreadings;
     - it enumerates them in a fixed order;
     - it shows that a brute force built on each misreading fails at least one hidden case.

     It is not by itself a reason to expect separation.
4. **The wave plan pauses at wave 1** until item 2's result is in. Wave 2 then starts under item 2's instrument and the direction item 3 decides.
5. **The 4b outlook is unchanged.** There are no new rate data, and amendment 3's table stands.
   - **The risk now named:** shape B may not yield eight tasks. If fewer than eight survive, the set's probe or a decision of the decision agent ends the shape under decision 4 as amended.

**Cost:**
- The gate mode: one builder PR and its 6.6 review.
- The re-gate: about USD 2–4 for the wave-1 drafts. Each attempt costs USD 0.3–0.6, and a second attempt runs only where the first passes.

### To revert

- **Item 1:** the gate mode is removed or left unused, and the gate keeps subagent solves.
- **Item 2:** the wave-1 subagent rejections stand. A draft already sent to authoring under item 2 finishes authoring and enters the set's probe like any gated draft.
- **Item 3:** amendment 1's redesign direction applies at once.
- **Item 4:** wave 2 proceeds without waiting.
- **Item 5:** it records only, and needs no revert.

## Amendment 5 (2026-12-10): the runner re-gate, the direction of the last redesigns, and a pre-registered screen

Decided by: the decision agent (for Lumina), on the coordinator's brief.
- The idea round of amendment 4 item 3 was held: three fresh `opus` agents, each given the same brief without the others' answers. The idea agents advised; the decision agent decides (ADR-0044 decision 3).
- **This is a revision.** The first version (PR #284) was refuted (`debates/decisions/ADR-0056/amendment-5/judge-1.md`, with hidden-inference passages withheld) and closed for stating hidden per-task results.
- **Public text** carries results of public tasks only: `nandkv`, `singleline`, `clearing`. Everything about the hidden slots is in the harness (ADR-0008 decision 2).

### The runner re-gate

- **The run:** `main@bbbab93`, `guard.py gate --sequential`, with the fixed settings (the smaller model, Python, 5 rounds).
- **`singleline` and `clearing`:** both runner attempts passed every hidden case, each in minutes, for a few cents.
- **The hidden slot's record** is in the harness.
- **Reading.** For the public drafts, H1 (the instrument) did not hold and H2 (the drafts) did. Under the benchmark's own runner, the smaller model solved them quickly by exhaustive search over cases small enough to make that correct.

### Decision

1. **The direction of each slot's last redesign: searches that cannot finish, a non-textbook polynomial insight, greedy traps.** All three idea agents converged on it.
   - **Size by the search the smaller model would write.** That is the distinct states a memoised search must visit, not the nominal state space (item 2).
   - **The intended solution** is polynomial: O(n²) at the full input size, or O(n³) only for n up to about 64. It, and every plausible correct design, stays at most 1.6·10^8 Onuri steps per grade (decision 5's 10× rule).
   - **Hidden cases where search and greedy fail:**
     - instances where an early greedy choice is a trap;
     - where the contract asks for an optimum, a certificate the checker verifies;
     - where an instance can be infeasible, a compact certificate of impossibility in the task's own terms.
   - **The insight comes from the problem's own structure.** No scale or wording points at a textbook method or a known dual.
   - **Why it should separate, from public evidence only.**
     - **For:** in the mini guard, a `nandkv` attempt failed with a greedy planner that is wrong on some cases, on cases too large for naive search. Both public wave-1 drafts, with small cases, fell to exhaustive search.
   - **Against, and stated:**
     - shape A's mini guard was a 6/6 ceiling although every naive form failed in every language (ADR-0056 Context). "Naive search fails everywhere" is not enough on its own: the smaller model must also miss the insight.
     - The evidence is thin. The gate measures the bet per draft.
2. **Mechanical checks before any gate run,** in a committed script per draft:
   - **A naive reference written blind.** A fresh agent, from the text alone and blind to the intended solution, writes an exhaustive DFS with a failed-state memo keyed on the full search state, plus the prunes the text makes obvious. Run under the gate's native limits in Python, TypeScript and Rust, it must fail at least 30% of the hidden cases in each.
   - **The intended solution and one plain, untuned correct design,** ported to Onuri, each fit 1.6·10^8 steps for the whole grade. Natively, each fits the gate's limits on every case with at least 10× margin.
3. **A pre-registered screen of variants per slot.**
   - **Registered before any gate run** (in the public record for public slots, in the harness for hidden ones): K = 3 variant drafts per slot, in a fixed order.
   - **Frozen settings:**
     - the gate settings are amendment 4's fixed ones;
     - each variant's text, checker and hidden cases are hashed before its first gate run;
     - any edit after a gate run makes a new variant within K.
   - **The instruments:**
     - the smaller model through `guard.py`'s gate mode, which fixes `haiku` in code;
     - Opus through fresh Claude Code subagent solves, as in the gates so far: a fresh directory with only the text and a `grade` wrapper, the scaffold recorded. A gate-mode change for Opus would need a builder and a 6.6 review, and is not made.
   - **The rule per variant**, replacing amendment 4 item 2's pass rule for these slots:
     - the smaller model, 3 attempts, must fail at least 2;
     - Opus, 3 solves, must pass at least 2.
   - **What counts as a failure:** any final-grade failure of a hidden case under the gate's fixed limits. That covers a wrong output the checker rejects, a timeout and a memory limit (item 2 shows the limit does not bind a correct design). Only harness faults and checker faults are excluded. An excluded attempt is run once more and does not use one of the 3. Spec ambiguity is not an exclusion.
   - **Selection by order:** the first variant in the registered order that passes is the slot's last redesign. It is not picked by gap, and there is no separate confirmation run. The probe of the full set is the measurement that counts.
   - **The trade, named.** Amendment 3 item 2 called a false reject the costlier error and loosened the gate. This screen is stricter, because each accepted variant now costs a full authoring. With the smaller model's rate `p` and Opus's rate `q`, the chance a variant is accepted is:

     | `p` / `q` | 0.3 / 0.7 | 0.5 / 0.7 | 0.5 / 0.9 | 0.7 / 0.9 | 0.9 / 0.95 |
     |---|---|---|---|---|---|
     | accepted | 61% | 39% | 49% | 21% | 3% |

     Three variants per slot raise these chances per slot.
   - **Exhaustion: none of the 3 passes.**
     - If no variant met the Opus side, the slot is too hard, and it comes to the decision agent (decision 2).
     - Otherwise, the slot's first registered variant that met the Opus side is authored and follows amendment 3's exhausted-slot path: its own guard, 3 of 3 retires it.
   - **Records.** Every variant screened, with its result, is logged, including the discarded ones. The screening is disclosed in the record of the 4b run.
4. **Wave 2 starts once the three slots have their accepted variants or have gone an exhausted way.** It uses the same direction and screen from its first draft, and each wave-2 slot keeps two redesigns, each a screen of K = 3.
5. **The 4b outlook is unchanged** (amendment 3's table). The risk that shape B yields fewer than eight tasks remains, under decision 4 as amended.

**Cost:**
- **The smaller model's gate:** a few cents per attempt, about USD 0.1–0.3 per variant.
- **Opus solves:** within the Max plan, through subagents.
- **The main cost is drafting:** three drafts per slot instead of one, plus the blind naive reference per draft.

### To revert

- **Item 1:** amendment 1's direction.
- **Items 2 and 3:** one draft per redesign, gated by amendment 4 item 2's rule, with no mechanical checks.
- **A variant already in authoring** finishes authoring and enters the set's probe like any gated draft.
- **Item 4:** wave 2 as amendment 3 planned it.
- **Item 5:** it records only.

## Amendment 6 (2026-12-10): reference size, designs, textbook methods and naive failures for tasks under amendment 5's direction

Decided by: the decision agent (for Lumina), on the coordinator's brief. Revised after the judges' findings (`debates/decisions/ADR-0056/amendment-6/judge-1.md`, `judge-2.md`), with passages withheld under ADR-0008 decision 2. These are rules for the class from now on.

### Why

**The rule.** Decision 6 extended ADR-0055 amendment 1's rule to shape B: references of at least 500 code lines, at least 6 files, and no padding (`interp/tests/stage2.rs`, `MIN_LINES_SHAPE_A`).

**Its purposes** (ADR-0020, ADR-0055 amendment 1):
- comparable load across the set;
- through that, a fair 4c. Tasks of very different volume weigh languages differently.

**The conflict.** Amendment 5 asks for a compact polynomial insight, so its references are short by design. A line minimum then invites the padding that decision 6 forbids. ADR-0053 found that size alone was not load.

### Decision

1. **The class has no line minimum, and the cost of that is recorded** (option (a) of the judge's cure).
   - **Its size:** up to 6 of the 8 shape-B build tasks.
   - **The direction of the risk:** shorter tasks carry less volume, the load on which a new language is most likely to lose. So the risk runs in Onuri's favour for 4c.
   - **The costs, recorded:**
     - an entry on ADR-0054's published bias list: "amendment-5 tasks are exempt from the reference size rule; the risk is in Onuri's favour";
     - the run's record gives each public task's reference sizes, counted with `code_lines`. For the hidden tasks, it gives only how many are under 500 code lines;
     - a secondary 4c figure, fixed now, that gates nothing:
       - in public, it is 4c computed over **public tasks only**: the public build tasks whose Onuri and Rust references both have at least 500 code lines (`code_lines`), plus the public maintenance tasks. The task count is reported;
       - the full figure, with hidden tasks, is kept only in the harness, so the hidden set is never split in public (ADR-0008 decision 2).
   - **Files:** the class follows ADR-0010's package rule (at least 4 files), not ADR-0020's 6. No further file count applies.
   - **What stays:** the ban on padding. Reviewers check that the references are written naturally.
   - **The tests:**
     - `interp/tests/stage2.rs` gets an exemption list that names **public** tasks only, and the doc comment on `SHAPE_B` is updated to match;
     - hidden tasks are exempted in the harness's own test.
   - **Why (a) and not (b), a floor from an independent benchmark.** No such benchmark exists for this class. A floor taken from the class's own references would be tuned to them; ADR-0055 amendment 1 avoided that with an independent anchor, and this class has none. (a) is the most revertible: one rule, plus records that cost nothing to keep.
2. **Designs: a direct check of the checker against valid alternatives.** This replaces decision 6's two-design rule for the class.
   - **Who writes it, and how it runs.** The independent checker's author or the reviewer writes the procedure, as a committed script with fixtures. It is part of decision 6 rule 1's rerun suite.
   - **Before authoring is accepted,** the task's record states a perturbation procedure: the changes to a valid output that the contract allows, such as another tie-break, another order among equal items, or a symmetry of the instance.
   - **For every hidden case where the procedure yields a different output,** it is applied to a reference output. Each alternative is confirmed valid by the independent checker or the brute force, and the authored checker must accept every confirmed one.
   - **A case where it yields none** needs no alternative.
   - The independent checker's cross-check and the corrupted-output fuzz stay required.
3. **A named textbook method no longer uses up a redesign.** For every slot gated by amendment 5's screen, wave-2 first redesigns included, the screen's result alone decides acceptance. Amendment 1's rule (a draft counts as new only if neither solver names a textbook method) does not apply to such slots. The task's record notes whether the direction's "no textbook method" aim was met. The set's probe measures the task as it is.
4. **The naive reference's counted failures.**
   - **What counts:** a timeout, or a failure on a stated memory, heap or stack limit, under the gate's native limits.
   - **What does not count:** any other crash.
   - **The reference must be correct** on every case it finishes. A wrong output means the reference is defective and must be fixed before it counts.
   - **Stack failures:**
     - the stated stack limit is the 8 MiB main-thread stack for Rust and Python, and Node.js's own limit for TypeScript (amendment 2 of ADR-0054);
     - a Python naive reference raises its recursion limit (for example `sys.setrecursionlimit(10**6)`) or is iterative, because Python's default recursion limit is not a stated limit, and a `RecursionError` at the default does not count.

### To revert

- **Item 1:** the class needs 500 code lines and 6 files again. The bias-list entry and the secondary 4c figure may stay, as records.
- **Item 2:** the earlier rule of two materially different designs.
- **Item 3:** amendment 1's approach-report rule applies to wave-2 first redesigns again.
- **Item 4:** only wrong outputs and timeouts of the naive reference count.

## Amendment 7 (2026-12-10): an exhausted slot is guarded before authoring; a retired public slot moves to wave 2

Decided by: the decision agent (for Lumina), on the coordinator's brief.
- Refuted twice (`debates/decisions/ADR-0056/amendment-7/judge.md@cacc890`, `judge2.md@0148b7f`).
- After the second refutation, an idea round settled the open point (the guard's time limit). Three fresh `opus` agents, each given the same brief without the others' answers, all advised option (C) below.

### Why

**The public slots `singleline` and `clearing` have used up their last redesigns under amendment 5's screen.** The public screen record is `bench/stage2/README.md` (PR #291), cited as `document-id@commit` once merged.
- **Every variant of both slots met its blind naive bar.**
- **In every variant, the runner's smaller model passed both of its attempts.**
- **Opus solves:** v1 of each slot was solved 2 of 2. v2 and v3 were not run.
- **Registration.** The registries and their hashes were fixed before the first gate run of each slot, and the drafts' hashes still match. The registries were not committed publicly before the runs. The record gives the file times against the first gate run. From now on, a public slot's registry is committed publicly before its first gate run, and a hidden slot's is committed to the harness the same way.

**The trouble with the rule as written.** Under amendment 3 item 1 (third version), the first variant in order that meets the Opus side is authored in full, about a day of work plus a 6.6 review. Only then does it get its own guard of 3 attempts, where 3 of 3 passes retires it. If the guard runs after authoring, the authoring is spent whatever the guard decides.

### Decision

1. **The exhausted slot's guard runs before authoring, with fresh attempts.**
   - **Which variant.** "Meets the Opus side" means at least 2 of 3 Opus solves pass. Opus solves run in registered order until one variant meets it, which takes at most 3 solves per variant and 9 per slot. A variant that is 2 of 2 needs no third solve. If no variant meets it, the slot exits as too hard and comes to the decision agent (amendment 5 item 3). Both public slots' v1 meet it, at 2 of 2.
   - **Three new attempts** on that variant run through `guard.py`'s gate mode, with amendment 4's fixed settings. The screen's earlier attempts are not counted.
     - **3 of 3 pass:** the slot is retired to the candidates without authoring.
     - **2 or fewer pass:** the variant is authored in full and stays in the set.
   - **The time limit, by a regrade of the saved attempts** (the idea round's option C). The gate mode runs at its fixed Python 100 s, which `guard.py` enforces and a builder change would be needed to alter. Afterwards, each saved attempt is graded again against an estimate of the authored task's Python limit:
     - the estimate uses ADR-0054's rule (3.44 × the largest `S + 1000 × (C − S)`, on the grid, with 5-run load-gated medians and a paired same-method `S`), computed from the variant's intended Python reference;
     - a pass whose recorded CPU time on any case exceeds that estimate counts as a failure;
     - the limit only tightens, so a failure at 100 s stays a failure;
     - each pass's margin to the estimate is recorded, so that borderline retirements show.

     If an attempt's per-case CPU time was not recorded, or the estimate cannot be computed, that attempt keeps its 100 s result, and the record says that this looser limit biases toward retiring. No builder change is made.
   - **Other differences from the authored task:**
     - the guard grades with the draft's prototype checker, not an authored Rust checker;
     - its text is the draft's, without the examples and the stated limits paragraph authoring adds.

     A lenient prototype or a thinner text could retire a slot that would separate. That error costs one replacement slot and never ends the shape: only a probe ceiling is the fifth ceiling (amendment 3 item 1).
   - **This changes** amendment 3 item 1's exhausted-slot path, which authored first and guarded after.
   - **Cost:** 3 runner attempts per slot, about USD 0.1–0.3, and up to 9 Opus solves within the Max plan.
2. **A retired public slot is replaced in wave 2, once.**
   - Each original public slot gets at most one automatic replacement: a fresh public slot in wave 2, with two redesigns under amendment 5's direction and screen.
   - If the replacement is retired too, it goes back to amendment 3's path: the case comes to the decision agent.
   - **The cap of three slots at once** (amendment 3 item 1) counts each replacement as one of wave 2's slots. A replacement waits for a free place.
   - The set's split stays 5 public and 3 hidden.
   - **Cost:** per replacement, one more slot's drafting, screen and authoring, about one to two days of agent work.

**Why this option.** It spends a day of authoring only on a variant that a fresh 3-attempt guard does not retire. The guard keeps its 3-attempt threshold and judges the authored task's own limit without a builder change. It is one rule plus a post-run regrade, and both are easy to revert.

### To revert

- An exhausted slot is authored first and guarded after, as amendment 3 item 1 says. Dropping the regrade alone leaves the 100 s results, with their bias recorded.
- **In flight:** a slot already retired under this amendment goes back to amendment 3's decision-agent path. A replacement already being drafted finishes as a wave-2 slot. Wave 2 otherwise keeps its planned size.
