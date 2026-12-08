verdict: not refuted
ground: none
model: claude-opus-5-5
prompt: onuri-lang/harness agents/judge/AGENT.md@0526682
ADR: ADR-0056@1858944
security: the checker-fault rule can grade one task's attempts under two checker versions, and nothing caps the output a checker must read; see "Security" (no reproducer: no checker exists yet)
re-check of: debates/decisions/ADR-0056/judge.md@ca9ecaf

# Judge (re-check): ADR-0056 as revised

Sources: `docs/adr/0056-shape-b-contract-graded-tasks.md@1858944`, `docs/decisions/LOG.md@1858944`,
`debates/decisions/ADR-0056/judge.md@ca9ecaf`; on `main` at `601b625`: ADR-0010 (decision 5,
criteria 4a–4c, section 6), ADR-0016 decision 5, ADR-0053, ADR-0054, ADR-0055 (with amendment 1),
`bench/stage2/shape-a/DESIGN.md`, `interp/src/pilot.rs` (`tally`, `RUN_REPORT_BYTES`,
`GRADE_NET`); `onuri-lang/harness` at `0526682`: `bench-hidden/stage2/shape-a/<hidden>/RECORD.md`
section 8 and `bench-hidden/results/2026-12-08/mini-guard-shapeA/RUN.md`. Nothing below names or
locates a hidden task.

## Does the revision answer the first refutation?

Yes, on every count.

- **Count 1 (stop rule).** Decision 4 now counts only the shape-B mini guard's `too_easy` as the
  fifth ceiling. Gate rejections go to the decision agent with their direction. A rejection by the
  Opus solve is named a floor. A slot rejected only by the Haiku pre-filter is authored and
  mini-guarded before anything else. The conclusion is scoped to "the shapes tried". The Haiku
  solve is a pre-filter that never ends a shape. It runs in a fresh directory with only the text
  and a `grade` wrapper, and its scaffold is recorded. All as the cure asked.
- **Count 2 (set arithmetic).** Option (a) was taken, and only (a): 4 maintenance + 8 shape-B, no
  hash rule. The stated figures check out:
  - 2/2^4 = 0.125;
  - "a net of at least 2" from the kept tasks;
  - P(fewer than 2 of 8 separate) at 0.23 per task = 0.77^8 + 8·0.23·0.77^7 ≈ 0.42, which the
    ADR states as "about 43%".
- **Count 3.** "Fixed before data" is gone. The later ADR names what was already seen for each
  measure.
- **Ground 5.** Decisions 1–2 now revert to ADR-0053 option B as written: its own grader PR, two
  designs, mutation survival, differential fuzz, no gate.
- **Security.** Both items are adopted in decision 1:
  - the checker never panics, and a panic or a check over 1 s is a harness failure, regraded from
    saved output and never tallied as a pass;
  - hidden checkers and prototypes live only in the harness.
- **Cure 6.** The fuzz feeds the listed corruptions, the brute force decides by enumeration, and
  the 3 mistakes fail in every language.
- **Cure 7.** Middle forms are listed, the reviewer must try to add one, and every passing program
  is graded under the limits. A pool-out Onuri pass goes on the bias list.

## Grounds tried again

### 1. Scope: does not hold

- No human-only step is treated as done. "The benchmark token is now kept between runs (the
  maintainer's decision)" is Lumina's word, recorded in the harness:
  `bench-hidden/results/2026-12-08/mini-guard-shapeA/RUN.md@0526682`, step 3: "keep it until the
  benchmark phase ends; empty it after the full run".
  - It departs from ADR-0016 decision 5 ("emptied after the run") and from `LOG.md`'s waiting item
    1. Both still say otherwise on `main`.
  - The ADR cites no source for it. That is a citation gap, not a scope breach.
- No constitution article is amended and no security objection is waived. The author built and
  approved nothing of its own.

### 2. Principles: does not hold

The measure is unchanged: a case passes when the trusted, language-blind `check(input, output)` is
`Ok`. Byte equality is the special case R = {expected}. The false-pass side of a checker is now
guarded by:
- the corrupted-output fuzz;
- the enumeration brute force;
- the 3 plausible mistakes in every language;
- two accepted designs.

Two residual paths remain. Neither has a reproducer, because no checker exists. They go to
"Security" as concerns, the way the first judge treated the fuzz's inputs.

### 3. Unsupported: does not hold. The attacks the brief named:

**(1) Eight shape-B tasks: feasibility, and what dropping the 4 current build tasks costs 4c.**

*Does ADR-0010 require a mix?*
- ADR-0010 decision 5 fixes 8 build + 4 maintenance. The revised set keeps exactly that split.
- Nothing in ADR-0010 or a later ADR requires a mix of kinds inside the build tasks. ADR-0010's
  build examples (assembler, database, regex engine, protocol state machine) are examples.
- ADR-0053's proposal and ADR-0055's revert of decision 3 both already contemplated 8 new build
  tasks. Dropping the current 4 adds no selection on outcome: all 4 slots go, by arithmetic.
- If it tilts anything, it tilts against Onuri, the safe direction. On those tasks Onuri was
  12/12 in the probe, and natives were not (ADR-0055 table).

*Is the set representative for 4c?* 4c asks whether agents write correct Onuri, against the worst
native language. Eight contract tasks still demand multi-part programs graded on every case, so
4c stays meaningful. It is narrower in kind than a mixed set. That is a limit to state in the run
record, not a refutation.

*Feasibility.* Not shown, but not refuted either. Per task, the plan needs:
- up to three gate rounds;
- a Rust checker and an enumeration brute force;
- "two references of different designs in each language", which reads as 8 references per task
  and 64 for the set. ADR-0053's option B asked for two per task.
- middle forms in four languages;
- review.

The ADR states cost and lost progress only up to the first mini guard. For the other six it says
"the same way" and gives no estimate. ADR-0055's two shape-A candidates were authored and guarded
within one day (#246, #249, #252), so the plan is not out of reach.

Also unsettled:
- **The size rule.** ADR-0010/0020 call for at least 600 lines and at least 6 files, and
  ADR-0055 amendment 1 set 500 for shape A only. So `MIN_LINES` = 600 binds shape B by default.
  With 8 references per task, that is the largest cost driver.
- **The public/hidden split** of the eight. ADR-0010's default is 5 public and 3 hidden.

These are gaps a builder will bring back. They do not refute the decision. The cure asks the ADR to
state them.

**(2) The arithmetic with 12 tasks.**
- The bar of at least 6 separable tasks (ADR-0053 decision 1) is unchanged and still right: the
  smallest attainable p with n non-zero differences is 2/2^n, so 5 gives 0.0625 and 6 gives 0.031.
- **p < 0.05 is reachable with this set.**
  - 6 shape-B tasks in the primary model's favour and 6 zero differences give p = 0.031.
  - Add one small maintenance difference against: the 6 large differences dominate, only the
    small sign is free, and p = 2·2/2^7 = 0.031.
  - 8 shape-B tasks in favour give 2/2^8 ≈ 0.008 before the maintenance tasks are counted.
- **The probe's own risk.** If shape B only marginally passes its mini guard (4 of 6, so about 1/3
  failure per attempt), a shape-B task shows a failure in its 4 probe attempts with probability
  1 − (2/3)^4 ≈ 0.80. Then P(at least 6 of 8) ≈ 0.80. So about one probe in five is a ceiling
  even when shape B "stands".
- **What follows a ceiling on the new set's probe is still undefined.** ADR-0053's path (A, then
  B) is used up. Decision 4 covers only the mini guard. The case defaults to the decision agent,
  which is lawful. The ADR should say it.

**(3) A checker defect that biases 4c toward Onuri.**

The checker is the same code for every language and sees no language. A static checker defect is
blind in code and differs in effect only through which wrong outputs each language produces. The
corrupted-output fuzz and the 3 mistakes in every language now cover that much better.

Two paths remain:
- **Mixed checker versions.** In "Security" below.
- **Large inputs.** The brute force runs only on small inputs, so a checker fault that shows only
  near 256 words is not covered differentially.
  - The likeliest such fault is wrapping arithmetic in a release build: a sum of costs that wraps
    to equal a certificate's bound.
  - Authoring tests run with overflow checks, where it would panic, and the fuzz's "random words"
    would reach it on small inputs too. So the remaining gap is narrow.
  - The cure asks for checked or 64-bit arithmetic in checkers and overflow checks in the grader's
    build. An overflow then becomes a harness failure, never a silent pass.

**(4) Can the regrade-from-saved-output rule be gamed?** Not for a pass, but it has two holes.
- **No pass path.**
  - A panic or a check over 1 s is "never tallied as a pass", and the attempt is regraded after
    the fix.
  - Aiming at a panic needs the checker's source. Hidden checkers are only in the harness, and the
    attempt sandbox has no checkout (ADR-0010 decision 5).
  - Even a deliberate panic leads to a regrade, which returns `Err` for a wrong output.
- **Hole 1: the time bound assumes a bounded output.** "Polynomial in the input (at most 256
  words)" covers the input only.
  - The grader reads up to `RUN_REPORT_BYTES` = 64 MiB of results per case
    (`interp/src/pilot.rs@601b625`), which is millions of words.
  - A program that prints far too much, by bug or on purpose, can push a checker that is
    superlinear in its output past 1 s.
  - The verdict is unchanged: a regrade fails it. But each such attempt stops the grade as a
    harness failure and forces a checker "fix" mid-run.
  - The cure: each checker first rejects any output longer than the contract allows, a bound
    stated in the input's size, before any other work.
- **Hole 2: the current grader cannot regrade "from saved output".**
  - `tally` returns at the first harness fault (`harness_fault`). Cases after it are never run,
    and no case's output is kept.
  - So "graded again from its saved output" needs the grader-mode PR to do two things: save every
    case's output, with hidden ones only in the harness, and keep grading past a per-case checker
    fault.
  - Otherwise the rule silently becomes "rerun the submission", which is a fresh draw for
    nondeterministic native programs.
  - This is a builder requirement. The cure states it.
- **Wall-clock net.** The checker runs inside the grade's shared wall-clock net (`GRADE_NET`,
  2,700 s). Checker time is not the program's time. At up to 1 s per case it is small against the
  net, but it should be excluded from the net or stated as included.

**(5) Leak check, revert lines, cost.**

*Leak check.* The ADR and the log line name only `fairshare`, which is public. They give no hidden
name, text, case or per-attempt result. "Middle forms such as per-command table rebuilds and
binary-search queries failed only in Onuri" is a loose paraphrase of the hidden candidate's two
Onuri-only middle forms (RECORD section 8). By elimination it is attributable to the hidden
candidate, since `fairshare`'s forms fail everywhere (`DESIGN.md`).
- It names no task.
- That candidate is outside runs.
- It was cleared in the first check.

I record it as low risk. If decision 3's "available as easier tasks" is ever used, that candidate
should first be judged under ADR-0008 decision 2's leak rule.

*Revert lines.*
- Decisions 1–2 restore ADR-0053 option B as written.
- Decision 3 restores ADR-0055 decision 3's set. That is the earlier state as written, though its
  condition ("if shape A stands") did not hold. The note is usable.
- Decision 4 drops the stop rule.
- Decision 5 has no line of its own. Its rules for shape B fall with decisions 1–2. Its order and
  cost lines are not decisions. Not a refutation.

*Cost.*
- The gate: within the Max plan, no token.
- The mini guard: USD 0.1–0.4, against USD 0.13 last time. Plausible.
- No Fable, matching the relayed brief.
- The six further tasks are unestimated; see (1).

### 4. Veto or RFC: does not hold

No open domain veto or security veto is overridden. Contract grading is a benchmark-grader mode,
not a core language change. It has its own PR and review (decision 1).

### 5. No usable revert: does not hold

See (5) above.

### 6. Not one recommendation: does not hold

One set (option (a) only), one gate with fixed thresholds and a fixed redesign bound, one stop rule.

## Cure (to answer in the ADR or in the grader-mode PR, before dependent work merges)

1. **One checker version per task.** When a checker is fixed after a fault in the probe or a run:
   - every attempt of that task, in every language and for both models, is graded again from its
     saved output under the fixed checker, and only the fixed version's verdicts are tallied;
   - the fixed checker passes the whole authoring suite again: references, the 3 mistakes in
     every language, and the corrupted-output fuzz against the brute force;
   - the fix is reviewed by an agent that is not shown which language's attempt raised the fault.
2. **Bounded output.** Each checker rejects, before any other work, an output longer than the
   contract's maximum. That maximum is stated as a function of the input's length. "Polynomial in
   the input" then holds for every output.
3. **Saved outputs, and no abort.**
   - The grader saves every case's output; hidden cases' outputs go only to the harness.
   - A checker fault fails only its case's check, as a harness fault. The grade goes on, and the
     attempt is held untallied until the regrade.
   - Checker time is excluded from `GRADE_NET`, or the ADR states that it is included.
4. **Arithmetic.** Checkers use checked or 64-bit arithmetic. The grader's build keeps overflow
   checks, so an overflow is a panic (a harness failure), never a wrapped pass.
5. **State what the ADR leaves open:**
   - the size rule for shape-B references (600 lines and 6 files by default, or another floor
     with reasons);
   - whether "two references of different designs in each language" means 8 references per task;
   - the public/hidden split of the 8 (ADR-0010: 5 and 3);
   - a cost and progress estimate for the six further tasks;
   - that a ceiling in the new set's probe goes to the decision agent;
   - a source for the token decision (`RUN.md@0526682`), so ADR-0016 decision 5 and `LOG.md` item
     1 can be noted.

## Security

There is no reproducer, because no checker exists. The concern is that a checker can bias 4c by
how it is maintained during a run, not by its code.

**Mixed checker versions.** Decision 1 fixes the checker after a fault and regrades "the attempt",
the one that faulted. A fix can also change verdicts on outputs that did not fault. The other
attempts of the same task then keep verdicts from the old version. A counterexample trace:
1. Checker v1 wrongly rejects a valid output class X, and panics on class Y.
2. A Python attempt prints X and fails under v1.
3. An Onuri attempt prints Y. The checker panics, which is a harness failure.
4. The fix v2 removes the panic and, in passing, accepts X.
5. The Onuri attempt is regraded under v2 and passes. The Python attempt stays failed under v1.

The result is a 4c difference toward Onuri, the unsafe direction of ADR-0054, made by the
regrade rule itself. The checker's "verdict depends only on the input and the output" holds per
version, not across a run. Cure 1 closes it.

**Unbounded output.** Up to 64 MiB of results per case can push a checker past 1 s, which forces
mid-run fixes, and each fix opens the path above. Cure 2 closes it.

Neither is a pass for a wrong program under the rule as written. Both are ways a run ends up
graded by more than one checker. The ADR states the grader mode's rules, so the concern goes to
the decision agent to answer in the ADR, and to the 6.6 security reviewer before the grader-mode
PR merges.

## Routing

Not refuted, with a security concern. The decision agent answers the concern (cure 1–4) in the ADR.
The 6.6 security reviewer sees it before the grader-mode PR, the dependent work, merges. #260 may
merge, once its required CI is green.

CI at review time on #260:
- passed: `native-x64`, `a64-native`, `wasm-node`, `gpu-lavapipe`;
- still running: `test`, `qemu-thumb`, `selfhost-thumb2`.

The PR is docs only.
