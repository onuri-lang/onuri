verdict: refuted
ground: 3 (also 5)
model: claude-opus-5-5
prompt: onuri-lang/harness agents/judge/AGENT.md@b6dcd93
ADR: ADR-0056@8f5bdff
security: a checker that panics or hangs on a program's output, and hidden checkers placed in the public crate, are not ruled out (see "Security")
re-check of: none

# Judge: ADR-0056 (shape B, contract-graded tasks, with a gate before authoring)

Sources: `docs/adr/0056-shape-b-contract-graded-tasks.md@8f5bdff`, `docs/decisions/LOG.md@8f5bdff`;
on `main` at `601b625`: ADR-0010 (decision 5, criteria 4a–4c, section 6), ADR-0044 (decision 5),
ADR-0053, ADR-0054 (decision 1, amendments 4–6), ADR-0055 (decisions 1–3, amendment 1),
`bench/stage2/README.md` (the probe record and the shape-A mini-guard section),
`bench/stage2/sandbox.py`, `bench/stage2/shape-a/DESIGN.md`, `interp/src/bench.rs`;
`onuri-lang/harness` at `b6dcd93`: the probe record of 2026-12-08 and the hidden shape-A
candidate's record (section 8, middle forms). I also read the shape-A mini-guard record the ADR
cites (`guard.json`, run with `onuri@c3eaa0d`, `harness@b6dcd93`, held outside both
repositories). It confirms the ADR's figures: `too_easy`, 6/6, both verdicts agree, 0 flags,
0 reruns, 0 runner errors, every attempt passing on its first grade, `max_turns` 200, 5 rounds,
USD 0.13. Nothing below names or locates a hidden task.

## Ground 3: unsupported (three counts)

### Count 1. The stop rule counts gate rejections as "the fifth ceiling", including rejections that show the opposite

Decision 4: "If the shape-B mini guard is also too easy, **or the gate rejects both slots after
two redesigns each**, that is the fifth ceiling. … The evidence would then be that this model
pair does not separate on final success with fix rounds, on any task the primary model reliably
solves."

- **A gate rejection is not always a ceiling.** Decision 2 item 2 rejects a draft in two
  directions: (b) passes ("too easy") or (a) fails ("too hard … goes back as well"). Three
  rejections of a slot by (a) are a **floor** signal: the design agent did not produce a contract
  the primary model solves. The stop rule counts them as a ceiling and concludes that the pair
  "does not separate". The evidence would show the opposite: a task the primary model failed.
- **The gate's smaller-model solve is not the benchmark's instrument.** The benchmark's smaller
  model is `claude -p --model haiku` inside the bubblewrap sandbox, from `work/TASK.md` alone,
  with the read-only `grade` tool counting rounds, up to 200 turns, and no readable checkout
  (`bench/stage2/sandbox.py@601b625`, lines 43–99 and 219–275; the mini-guard record:
  `max_turns` 200, `rounds` 5). The gate's (b) is a Haiku subagent of a Claude Code session
  (decision 2 item 2(b)): another system prompt, another tool set, rounds counted by
  instruction, a parent that relays results, and no isolation, so the working tree, where the
  design agent's notes and the prototype checker sit, is readable. Nothing shows the two
  agree in either direction, and one draw per draft cannot calibrate them.
- **Counterexample.** Slot 1 is rejected three times because the cold Opus solve fails (too
  hard). Slot 2 is rejected three times because the Haiku subagent passes, once after opening
  the design draft that names the construction. Decision 4 fires: "no more task shapes are tried
  under the current 4b", and a 4b revision starts. Neither slot was ever run through the
  instrument that ADR-0053 and ADR-0055 made the judge of "too easy" (the 6-attempt mini guard,
  USD 0.13 last time), and one slot showed a floor.
- As a pre-filter the gate is sound: a too-easy draft it misses is still caught by the mini guard
  (decision 2 item 4). The fault is only that its rejections feed the stop rule.

### Count 2. The full set (decision 3) cannot carry 4b on its shape-B tasks, and the ADR neither says so nor defines the path when it fails

ADR-0010 decision 5 fixes 4b as a two-sided paired sign-flip permutation test over the 12 tasks,
on the per-task difference in final success. Its smallest attainable p with `n` non-zero
differences is 2/2^n. So:

- **The 4 shape-B tasks alone:** even if each separates completely (smaller model 0/12, primary
  12/12), p ≥ 2/2^4 = **0.125**. 4b then needs non-zero differences from the 8 kept tasks
  (4 maintenance, 4 current build).
- **What the kept tasks must give**, with the 4 shape-B differences large (each larger than the
  sum of the small ones) and the kept tasks' differences small and equal (one failure in 12):
  - 2 in the primary model's favour, 0 against: p = 2·(1/4)/2^4 = 0.031, passes;
  - 1 for, 0 against: 0.0625, fails;
  - 2 for, 1 against: 2·(4/8)/2^4 = 0.0625, fails;
  - 3 for, 1 against: 2·(5/16)/2^4 = 0.039, passes.

  So 4b passes only if the kept tasks give a net of at least two same-direction differences,
  and small failures of the primary model count against it.
- **The new set's probe** (ADR-0053 decision 1, needed before the full run; ADR-0055 decision 3)
  needs at least 6 tasks that can separate. With 4 perfect shape-B tasks it needs at least 2 of
  the 8 kept ones. Under ADR-0055 decision 1's own reading (a uniform 3/48 failure rate shows a
  failure in a task's 4 attempts about 23% of the time), P(at least 2 of 8) ≈ 0.57. So the probe
  is a **ceiling about 43% of the time even if shape B works perfectly**.
- ADR-0055 decision 1 said 4b "has to rest on tasks with large differences … not on single
  failures". Decision 3 here keeps exactly 4 such slots, so 4b rests on single failures of
  tasks that were at ceiling. ADR-0056 states neither the arithmetic nor what follows a
  shape-B set's probe ceiling. Its stop rule covers only the mini guard and the gate, and
  ADR-0053 decision 3's only path after a probe ceiling is shape A, then B, both now used up.

### Count 3. "Fixed before data" in the stop rule's options (decision 4)

"Another measure, fixed before data: first-try success, rounds to pass, or bugs per program."
First-try success and rounds are already observed for the smaller model on the 12-task set
(probe: first try 44/48) and on shape A (every mini-guard attempt passed on its first grade).
ADR-0055 decision 1, "Not chosen", rejected first-try success for exactly that reason. The
listing decides nothing now ("It changes no criterion now"), so on its own this is not a
refutation. But the phrase is not true as written and will be quoted by the later ADR. The cure
corrects it.

## Ground 5: the revert for decisions 1 and 2 does not restore the earlier state

"Decision 1 and 2: go to decision 4's 4b revision now, without shape B." The earlier state is
ADR-0053 decision 3 and ADR-0055 decision 2 item 3. Both order shape B after a too-easy shape-A
mini guard, as ADR-0053's option B describes it: its own grader PR, two references of different
designs, mutation survival, differential fuzzing of the checker. Following the note revises 4b
now instead, which the ADR's own Dissent rejects as "chang[ing] the test because the data came
in".

## Grounds tried that did not hold

- **1 (scope).** No human-only step is treated as done: the token paste is listed as Lumina's.
  No constitution article is touched. The author built and approved nothing of its own.
  ADR-0044 decision 5 lets the decision agent decide stop lines and criteria.
- **2 (principles), contract grading against 4a–4c.** The measure's definition is unchanged:
  "final success: all cases pass" (ADR-0010 decision 5), where a case passes when
  `check(input, output)` is `Ok`. Byte equality is the special case R = {expected}. The checker
  is the same code for all four languages, and it sees no language or attempt. So it is a fair
  equivalent **if the checker accepts exactly R**. A checker that accepts a wrong output class
  is a false pass. It is language-blind in code but not in effect, because languages differ in
  which wrong outputs they produce. A false pass that lifts Onuri moves 4c toward a pass, the
  unsafe direction of ADR-0054. The ADR guards this (two designs accepted, at least 3 wrong
  outputs rejected, 10,000-case differential fuzz against a brute-force checker), but it leaves
  open two things the false-pass side depends on:
  - which outputs the fuzz feeds. Reference outputs test only acceptance.
  - whether the brute-force side computes the optimum itself, or trusts the certificate.

  No reproducer is possible before a checker exists, so this goes into the cure, not the verdict.
  ADR-0008 decision 1's rule (at least 3 plausible mistakes in each reference fail) still applies
  through ADR-0010, and the ADR does not waive it.
- **3, other claims.** The 6/6 record, the four ceilings, and "middle forms … failed only in
  Onuri" hold: the hidden candidate's record (section 8) has two middle forms failing only in
  Onuri. `fairshare`'s `drain` failed in three languages and was found by review, not by the
  design. "It is a bet" is stated as one.
- **"At least 10× under the pool for every plausible middle form"** (prompt question 3). The
  condition is checkable once the forms are listed, because they are written and graded in four
  languages. But nobody is named to list them, and nothing closes the list. Shape A's lessons:
  `drain` was found by the review of #246, and the hidden candidate's middle C missed its
  estimate (`harness` RECORD section 8, "Against the design's estimates"). Missing forms bias
  against Onuri, which is the safe direction for 4c's false pass but is a published bias. This
  goes into the cure as a concern.
- **6.** One recommendation; the gate's thresholds and the redesign bound are fixed.

## Cure (for the revision)

1. **Stop rule.** Only the shape-B mini guard's `too_easy` is "the fifth ceiling". When a slot
   runs out of redesigns, it goes to the decision agent with each rejection's direction. Slots
   rejected by (a) are a floor and say nothing about 4b. For slots rejected only by (b), the last
   draft goes through the mini guard (about USD 0.1) before any 4b revision. Replace "on any task
   the primary model reliably solves" with a statement scoped to the shapes tried.
2. **The gate's smaller-model solve is a pre-filter.** It never ends a shape by itself. The record
   states its scaffold: the subagent type, tools, turn cap, and how rounds were counted. The solver
   runs in a fresh directory that holds only the text and a `grade` wrapper that counts rounds and
   runs the prototype checker. The design notes and the checker source are not readable from it,
   and the record says how this was ensured.
3. **Set arithmetic.** State it in decision 3: 4 shape-B tasks alone give p ≥ 0.125; 4b needs a
   net of at least 2 same-direction differences from the 8 kept tasks; the probe is a ceiling
   about 43% of the time at ADR-0055's rate even with perfect shape-B tasks. Then decide one of
   these:
   - (a) the full set is the 4 maintenance tasks plus 8 shape-B build tasks. No hash rule is
     needed, and every slot goes through the same gate and authoring.
   - (b) keep 4 + 4 + 4, and decide now what follows a shape-B set's probe ceiling. For example,
     further shape-B tasks replace current tasks in the fixed SHA-256 order, outcome-blind, until
     the probe passes or the decision agent stops.

   One option, not both (ground 6).
4. **Decision 4's options.** Drop "fixed before data". The later ADR names the smaller-model data
   already seen for each candidate measure, and fixes any new measure before the shape-B set's
   probe.
5. **Revert for decisions 1 and 2.** Restore ADR-0053 decision 3's fallback B as its option B
   describes it: its own grader PR, two designs, mutation survival, differential checker fuzz,
   no gate. The 4b revision is not the revert.
6. **Checker (decision 2 item 3).** The differential fuzz feeds, for each small input, the
   references' outputs and corrupted ones: random words, single-word edits, swapped parts,
   invalid certificates, and certificates whose bound misses the cost by 1. The brute-force side
   decides R and the optimum by enumeration, never from the certificate. Each reference's 3
   plausible mistakes (ADR-0008 decision 1) fail under the checker in every language.
7. **Middle forms.** The design agent lists them, and the independent review must try to add one.
   Every program written in the gate and in authoring that passes the checker is also graded
   under the limits, with the result recorded. In the probe or the run, a shape-B Onuri attempt
   whose output passes the checker but whose pool ran out goes onto the bias list and to the
   decision agent.

## Security

Recorded as a concern without a reproducer, because no checker exists yet:

- **A checker panic or hang on a program's output.** The checker runs in the grader on untrusted
  words. If a panic or a timeout is classified as a harness failure, a wrong program could turn
  its failure into an untallied attempt (ADR-0053 decision 4: harness failures are never counted
  as a language failure). That is the false-pass direction. The grader-mode PR should state:
  - the checker returns `Err` for every output, and a panic is a test failure in authoring;
  - in a run, a checker panic or a case over 1 s is a harness failure, the checker is fixed under
    review, and the attempt is graded again from its saved output. It is never dropped.
- **Hidden checkers.** A checker states the whole contract. The ADR puts `check` in
  `bench::STAGE2` (the public `interp` crate) and does not say where hidden checkers and the
  hidden prototype checker live. They must live only in `onuri-lang/harness` (`bench-hidden`),
  with the public grader-mode PR carrying public checkers only (ADR-0008 decision 2).

Leak check: the ADR and the log line name no hidden task, text, case or per-task result. They
name only `fairshare`, which is public. Cost: the stated costs are plausible; the last mini
guard cost USD 0.13 against the ADR's estimate of about USD 0.4.

## Routing

Refuted on ground 3 (and 5), with a security concern. The decision agent revises once,
answering counts 1–3, the revert, and the security concern. A fresh judge re-checks it.
#260 does not merge before that re-check. CI at review time: `native-x64`, `qemu-thumb`,
`a64-native`, `wasm-node` and `selfhost-thumb2` passed; `test` and `gpu-lavapipe` were still
running. The PR is docs only.
