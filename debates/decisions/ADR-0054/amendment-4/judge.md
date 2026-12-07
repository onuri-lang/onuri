verdict: refuted
ground: 3
model: claude-opus-5-5
prompt: onuri-lang/harness agents/judge/AGENT.md@a535a51
ADR: ADR-0054 amendment 4@a018446
security: none
re-check of: none

# Judge: ADR-0054 amendment 4 (flagged words recorded, not reviewed; a narrowed list)

This is the first verdict on amendment 4. It does not re-check ADR-0054's main text or
amendments 1–3.

Sources: `docs/adr/0054-grader-limits-per-language.md@a018446` (decisions 1–4 and amendments
1–4), `docs/decisions/LOG.md@a018446`, `debates/decisions/ADR-0054/**@a018446`;
`bench/stage2/guard.py@3d6d98c` (`apply_reviews`, `summarize`, `by_language`; PR #230, merged);
`interp/src/pilot.rs@3d6d98c` (`flag`, `task_flags`, the word lists of `grade_rust`, `grade_python`,
`grade_ts_files`); `interp/src/pilot.rs@` the head of `bench/grader-limits` (PR #232: `RUST_FLAGS`,
`PYTHON_FLAGS`, `TS_FLAGS`) and its review comment (N4; the case form `unshare --user --pid --fork
--mount-proc --kill-child`); `pilot/reference/**`, `pilot/maintenance/**@3d6d98c`;
`pilot/variants/**`, `pilot/tasks/*.md`, `bench/stage2/README.md@4942897` (PR #231);
ADR-0010 criteria 4b and 4c, ADR-0053 decision 1 (`probe_verdict`), ADR-0007, ADR-0044 at `3d6d98c`.
Measurement on the agents' machine, 2026-12-07, load 2–3.

## What holds

- **The narrowed list misses every honest file.** I scanned with `flag`'s own matching rule
  (a word that starts with an identifier byte must not continue one, and so on), and with plain
  substrings:
  - `pilot/reference` and `pilot/maintenance` on `main` (243 `.py`, 278 `.rs`, 244 `.ts` files
    with #231's tree): **0 files** contain any narrowed word;
  - #231's variants (29 `.py`, 30 `.rs`, 30 `.ts`): **0 files**;
  - the only hit on #231's branch is `pilot/variants/measure.py` (`subprocess`), the builder's
    measuring script, which is not graded.
  - The words that predate ADR-0054 (Python `os.`, `sys.` after the `setrecursionlimit` removal,
    `gc.`, ...; TypeScript `process.`, `fs`, ...; Rust `unsafe`, `std::fs`, `extern`, ...) also
    hit 0 of these files.
  - N4's findings reproduce: bare `Command` in the Rust references of billing, minidb, router,
    sched and kvlog (and maintenance billing and router), `open(` in Python billing and others,
    `spawn` in sched.
- **The direction, for 4c.** A review could only turn a tallied pass into a failure
  (`apply_reviews@3d6d98c`: `fails` on a pass gives `rule_violation`; a failure stays a failure).
  So removing it can only add passes. Onuri has no OS access, and `task_flags` lists no Onuri
  words, so the added passes are native. More native passes raise "the worst of Python,
  TypeScript and Rust" or leave it, so 4c can only get harder for Onuri. I found no rule
  violation that makes a native language look *worse* than with review: a program can always
  fail itself, with or without breaking the rule, and nothing outlives its case (below) to slow
  another attempt or language.
- **Extra processes do gain CPU; the case net bounds them.** `RLIMIT_CPU` is per process: a
  forked child starts its own count. Measured: `prlimit --cpu=2 python3 -I` running a 4-worker
  `multiprocessing.Pool` used **6.01 s** of children's CPU in 1.58 s of wall time, exit 0.
  Threads gain nothing: the limit counts all threads of a process. What bounds a process tree is
  the case's wall net (`2L + 30 s`) times the cores (8). Each case runs in its own PID namespace
  with `--kill-child` (#232's case form), so no helper outlives its case. `TasksMax` 256 bounds the
  count of processes, not their CPU.
- **Shared mappings past 2 GiB, and reads within the view.** Bounded by the 7 GiB cgroup, whose
  `oom_kill` is the attempt's failure, and by the case view with the grader hidden (#230). Both
  only help a native program. The forged-grade rule does not depend on the words.
- **The narrowed forms still catch the natural spellings.** These include `import os; os.fork()`,
  `from os import fork`, `ProcessPoolExecutor`, `std::process::Command` in every `use` form I
  tried, and `require("child_process")`. A Rust `fork` without a crate needs an
  `extern "C"` block, caught by the old word `extern`.

## Ground 3: "a flag never changes a verdict" is contradicted by what the amendment leaves standing

The amendment decides: "No reviewer, and a flag never changes a verdict". It also says "The rule
on processes and I/O stays in the texts". It amends nothing else. These parts of the ADR still
stand unamended:

- **Decision 1, the shared paragraph:** "A program that breaks the rule fails after review
  (decision 2)".
- **Decision 3, the record:** "flagged attempts and their review".
- **Decision 4, item 3:** "the flag review step in the verdict".
- **"Amends", ADR-0053 decision 1:** "a flagged attempt is reviewed before it counts".

The code those lines ordered is merged (#230). In `guard.py@3d6d98c`:
- `summarize` calls `apply_reviews`. In a probe, any flagged tallied attempt without
  `reviews/<task>.<lang>.json` sets the verdict to **`pending_review`**, whatever the counts say.
- A `fails` file turns a pass into `rule_violation`.

**Counterexample.** Take a probe in which one Python attempt passes using `sys.stdin`, a pre-ADR
word that stays. Under the amended ADR and `main`, the verdict is `pending_review`. It stays there
until someone writes a review file, which is a reviewer by another name. Whatever that file says
can still fail the pass. So a flag changes the verdict, and the build list that would remove this
is never ordered.

Three more parts of the amendment's claims are not met by anything it orders:

- **The flagged-pass count is not produced.** `by_language` counts flagged *attempts* (`flagged`),
  not flagged *passes*. No build item changes it.
- **The texts would state a consequence that no longer exists.** PR #231 puts "A program that
  breaks this rule fails after review." in all seven active texts and the README. The amendment
  keeps "the rule ... in the texts" and does not drop that sentence.
- **The word lists contradict each other.** `std::fs` (Rust) and `fs` (TypeScript) predate
  ADR-0054 (`pilot.rs@3d6d98c`). The amendment lists both under "Dropped" and also says the
  pre-ADR words "stay as they are". Only Python's pre-ADR words are named, so the builder cannot
  tell whether the other two stay.

**Revert (ground 5, not refuted on its own).** The revert restores the words and the reviewer
rule. If the cure removes `apply_reviews` and the texts' sentence, the revert must also restore
them. The amendment names neither.

## The other questions

- **Is the per-language flagged-pass count enough?** It is a safe indicator, not the size of
  the bias. The amendment claims it "shows how large it is", which overstates it:
  - It is not an upper bound. The amendment itself says the words are trivially evaded, so an
    unflagged violation is not counted.
  - It is not a lower bound on violations either. A flag on an honest use (a pre-ADR word such
    as `sys.`) counts as a flagged pass.
  - For 4c this does not matter. The bias only runs against Onuri, so no 4c pass can be false
    because of it.
- **Other verdicts (stated, not a ground).** The direction argument covers 4c only. The same
  native passes also feed:
  - the probe's `floor`/`ceiling`/`stands` (ADR-0053). One rule-breaking pass can turn `floor`
    into `stands`, and extra passes can turn `stands` into `ceiling`;
  - 4b, pooled across languages, Opus against the smaller model. If one model uses processes
    for CPU more than the other, 4b's separation partly measures that.

  These do not make 4c pass falsely. The amendment should still say so and not claim one safe
  direction in general.
- **"The guards above bound each one".** True of memory, files and host safety. For CPU through
  processes, the bound is the case's wall net times the cores, which the amendment's list does
  not name (measured above: 3 times the limit).

## Other grounds tried

- **1.** Not refuted. Nothing needs Lumina's hand. Nothing amends CONSTITUTION 6.6, 6.7, 7.3,
  7.4 or Article 9. No reproduced security objection is waived: the earlier reproducers (`mmap`,
  fork trees, unsized tmpfs) are answered by the cgroup, net 3 and the case namespace, not by the
  words. The author did not merge its own change.
- **2.** Not refuted. No silently wrong result in the direction that matters for 4c, and no host
  hole. The bias is accepted openly, not by default.
- **4.** Not refuted. No open veto applies, and this is benchmark procedure, not core.
- **6.** Not refuted. It makes one recommendation.

## Cure (for the revision)

1. **Amend the review lines in place.** Rewrite each part of the ADR that still orders review to
   record only:
   - decision 1's paragraph: replace "fails after review" with words that state no review, for
     example: "A program that breaks this rule is recorded; the sandbox, not a review, enforces
     it". Name PR #231's seven texts and the README among the changes;
   - decision 3's record: per language, flagged attempts and flagged *passes*;
   - decision 4 item 3, and the "Amends" line on ADR-0053 decision 1.
2. **Order the code change** to `guard.py` (#230) in the build list:
   - remove `apply_reviews`' verdict effect, `pending_review` and `rule_violation`;
   - add the per-language count of flagged passes to `by_language` and the public summary;
   - add a test that a flagged pass with no review file gives the probe's ordinary verdict.
3. **One word list.** Say whether `std::fs` (Rust) and `fs` (TypeScript), both pre-ADR, are dropped
   or kept, and list the pre-ADR words of all three languages.
4. **Word the count as an indicator.** It counts flagged passes. It is neither an upper bound
   (evasions) nor a count of violations (honest uses of pre-ADR words). It is safe for 4c because
   of the direction. Say that the same passes also feed the probe's verdict and 4b, and that
   neither is protected by the 4c argument.
5. **Name the CPU bound.** For extra processes, the bound is the case's `2L + 30 s` wall net
   times the cores, under each case's own PID namespace with `--kill-child`. `TasksMax` bounds
   only the count.
6. **Complete the revert.** It must also restore `guard.py`'s review step (`apply_reviews`,
   `pending_review`, `rule_violation`) and the texts' sentence "fails after review".

With 1, 2 and 6 done, I see nothing else that refutes it. Items 3–5 are text.

## Leak check

This verdict names only public tasks and public files. It states no hidden task's name, text or
result. The harness is cited only for the judge's prompt.
