verdict: refuted
ground: 3
model: claude-opus-5-5
prompt: onuri-lang/harness agents/judge/AGENT.md@a535a51
ADR: ADR-0054 amendment 4@b7a4d91
security: none
re-check of: debates/decisions/ADR-0054/amendment-4/judge.md@e4046b8

# Judge (re-check): ADR-0054 amendment 4, as revised (flags recorded, not reviewed; one word list)

Sources: `docs/adr/0054-grader-limits-per-language.md@b7a4d91` (decisions 1–4, amendments 1–4),
`docs/decisions/LOG.md@b7a4d91`, `debates/decisions/ADR-0054/**@b7a4d91`;
`bench/stage2/guard.py@3d6d98c` (`probe_counts`, `probe_verdict_word`, `probe_verdict`,
`by_language`, `apply_reviews`); `interp/src/pilot.rs@3d6d98c` (`flag`, `task_flags`, the word
lists of the Rust, Python and TypeScript graders); `pilot/reference/**`, `pilot/maintenance/**`,
`pilot/results/**`, `pilot/rust/prelude.rs@3d6d98c`; `pilot/tasks/*.md`, `pilot/variants/**`,
`bench/stage2/README.md@4942897` (PR #231); ADR-0053 decision 1 as `guard.py@3d6d98c` codes it.
The model-written programs I scanned in the harness and in the local run directory are counted
only, never named.

## Does the revision answer the first refutation?

Mostly. Cures 2, 4, 5 and 6 are met as written. Cures 1 and 3 are not fully met.

- **Cure 2 (guard.py ordered).** Met: decision 2 of the amendment orders the removal of
  `apply_reviews`' verdict effect, `pending_review` and `rule_violation`, the flagged-pass count
  in `by_language` and the public summary, and a test, "before the probe".
- **Cure 4 (indicator).** Met: the count is worded as neither an upper bound nor a count of
  violations, and the probe verdict and 4b are named as outside the 4c argument.
- **Cure 5 (CPU bound).** Met: `2L + 30 s` wall net times the cores, the case PID namespace with
  `--kill-child`, `TasksMax` as a count only.
- **Cure 6 (revert).** Met (see ground 5 below).
- **Cure 1 (amend the review lines in place).** The five named lines are amended. Three other
  lines in the ADR still state a review (below, item B).
- **Cure 3 (one word list).** Pre-ADR words of all three languages are now listed, and `std::fs`
  and `fs` are kept. Amendment 1's Rust words `MAP_SHARED` and `memmap` are neither kept nor
  dropped (item B).

## Ground 3: the new escalation rule cannot be operated as written

The revision answers the probe-verdict risk with two sentences in decision 4:

> The count per language is published next to the probe's verdict, so a reader can see whether
> flagged passes could have decided it.
>
> If the flagged passes of a language could change the probe's verdict, the case comes to the
> decision agent before the verdict is acted on.

This is the only answer the amendment gives to a risk it names itself. It accepts that the
same native passes feed `floor`/`ceiling`/`stands`. The first sentence is false, and the second
has no owner and no arithmetic.

### A. The per-language count cannot show it (counterexample)

The arithmetic exists. `probe_verdict_word@3d6d98c` gives `floor` if the new tallied passes are 0,
`ceiling` if fewer than 6 tasks can separate, and `stands` otherwise. A task can separate if any
of its tallied attempts fails. A flagged pass "could change the verdict" exactly when counting
every flagged pass as a failure gives another word. That can happen two ways:

- **`stands` or `ceiling` to `floor`:** every new pass is flagged;
- **`ceiling` to `stands`:** the tasks that already separate, plus the tasks that do not
  separate but hold a flagged pass, reach 6.

The second test needs per-task facts, and a per-language count does not give them.

**Counterexample.** A probe in which 5 of the 12 tasks can separate, so the verdict is `ceiling`,
and Rust has exactly 1 flagged pass. Two cases give the same published per-language counts:

- **(a)** The flagged pass is on one of the 5 separating tasks. Counted as a failure, it leaves
  5 tasks that separate, so the verdict is still `ceiling`.
- **(b)** It is on a task whose four attempts all passed. Counted as a failure, it makes 6, so
  the verdict becomes `stands`.

The reader cannot tell (a) from (b). For a hidden task the per-attempt record is in the harness,
so the public reader never can.

The floor test has the same gap: `by_language` counts reused attempts, but `floor` counts only
new ones. A per-language flagged-pass count that mixes them cannot be set against `new_passed`.

### B. No one computes it, and nothing stops the verdict being acted on

- Decision 2 (the `guard.py` build list) orders a count, not this test. `probe_verdict` returns
  only the ordinary word, and the guard prints it.
- No step names who checks "could change", when, or on what data, before the coordinator acts on
  `stands`, `ceiling` or `floor`.
- So the rule fires only if someone does arithmetic by hand from the per-attempt records, and
  nothing orders that.
- The code already has the pattern needed. `verdict_if_complete` recomputes the word with the
  untallied attempts at both extremes. Nothing like it is ordered for flags.

### C. Lines that still order review

- **Amendment 1:** "**Review rule:** holding the task's data in a shared mapping is a failure
  under the review rule, as a way past the stated memory limit." It stands unamended. It
  contradicts "a flag never changes a verdict. There is no reviewer." This is the same kind of
  defect the first refutation named. Amendment 1's Rust words `MAP_SHARED` and `memmap` are also
  not in amendment 4's single list, kept or dropped. With `flag`'s rule, `mmap` does not match
  inside either word.
- **"What gives", processes inside one case:** "Process creation is forbidden by the stated
  rule, flagged and reviewed".
- **"Cost", the probe:** "and a reviewer for each flagged attempt".
- **PR #231 (`4942897`):**
  - the seven texts still read "A program that breaks this rule fails after review". Decision 1
    orders the change, so this is not a defect of the ADR, but #231 must not merge before it.
  - `bench/stage2/README.md` still says the grader "flags their use for review by hand" for
    `regex`'s forbidden libraries. Amendment 4 makes those words record-only and drops the old
    failure ground "uses a library the task's text forbids". So a Python `regex` attempt that
    imports `re` and passes now counts as a pass. That is the native direction, and safe for 4c.
    But the README should say it, and the probe test above covers it.
  - `pilot/tasks/transport.md` says the async or state-machine requirement "is reviewed by hand;
    the grader checks only the outputs and the trace". That rule predates ADR-0054 and is not a
    flag. Amendment 4's "There is no reviewer" leaves open whether this review still happens.
- **LOG line:** "file words ... dropped", while `fs` and `std::fs` (file words) are kept.

## The caller's question: would the rule fire on every probe?

No, on the evidence. I scanned with `flag`'s own matching rule, the full single list (pre-ADR
words plus the added qualified forms; Python with `sys.setrecursionlimit(` removed):

| Programs | Python | Rust | TypeScript | Flagged |
|---|---|---|---|---|
| `pilot/reference` (main and #231) | 38 | 38 | 38 | 0 |
| `pilot/maintenance` | 2 | 2 | 2 | 0 |
| #231 variants (`measure.py` excluded, not graded) | 21 | 21 | 21 | 0 |
| model attempts, current host (smaller model, 2026-12-07 run, final submissions; files) | 16 | 0 | 0 | 0 |
| model attempts, older host (public `pilot/results` and the harness's results; files) | 111 | 55 | 45 | 9 Rust, all `unsafe` |

The first three rows count programs; the last two count source files.

- **Why honest programs do not flag.** The host does all I/O (`pilot_rt.py`/`.ts`, the Rust
  prelude), so an honest program needs no `sys.`, `os.`, `process.` or `fs`.
- **Test scripts.** In the 2026-12-07 run, the only hits were the model's own test scripts
  outside the submission, which are not graded.
- **Rust `unsafe`.** The likely honest flag is `unsafe` around host calls (with
  `allow(unused_unsafe)`), an older habit. The current prelude's host functions are safe, but a
  model may keep the habit.
- **When the rule fires.** Only near a threshold: in a `ceiling` within reach of 6, or when every
  new pass is flagged. Python and TypeScript flags should be rare. It is not a review on every
  probe.

## Other grounds tried

- **1.** Not refuted:
  - nothing needs Lumina's hand;
  - nothing amends CONSTITUTION 6.6, 6.7, 7.3, 7.4 or Article 9;
  - no reproduced security objection is waived: the earlier reproducers are answered by the
    cgroup, the case namespace and the file-system sizes, not by the words;
  - the author merged nothing of its own.
- **2.** Not refuted. 4c's direction holds: removing review can only add native passes. The
  probe-verdict bias is named, not hidden. The defect is that its safeguard does not work (ground 3).
- **4.** Not refuted. No open veto; benchmark procedure, not core.
- **5.** Not refuted. The revert restores the net-5 lists, the reviewer rule, `guard.py`'s review
  step, the texts' sentence and the four rewritten lines. If the cure below adds a
  flag-sensitive verdict, the revert must also drop it.
- **6.** Not refuted. One recommendation.

## Cure

1. **Make the test code, not a reader's inference.** Add to decision 2:
   - `probe_verdict` also returns `verdict_if_flagged_fail`: the word with every tallied flagged
     pass counted as a failure. New and reused attempts count for separation; new ones only for
     the floor.
   - If it differs from the ordinary word, the guard's verdict is `flag_sensitive`, with both
     words and the flagged attempts listed (hidden tasks' only in the harness). The coordinator
     does not act on it; the decision agent decides.
   - Tests:
     - 5 tasks separate and one flagged pass on a task whose attempts all passed: `flag_sensitive`;
     - the same flagged pass on a separating task: `ceiling`;
     - every new pass flagged: `flag_sensitive`.
2. **Replace decision 4's sentence.** Change "so a reader can see whether flagged passes could
   have decided it" to "the guard computes whether they could (decision 2)".
3. **Amend the remaining lines in place:**
   - Amendment 1's review rule: holding data in a shared mapping is recorded; the cgroup bounds it;
   - the "What gives" line: "forbidden by the stated rule and flagged (recorded)";
   - the "Cost" line: drop the reviewer;
   - put Amendment 1's `MAP_SHARED` and `memmap` in the single list, kept or dropped;
   - correct the LOG line's "file words ... dropped".
4. **#231's texts.** Name in decision 1 that:
   - the README's `regex` sentence becomes record-only, and a `regex` attempt that uses a
     forbidden library is recorded, not failed;
   - `transport.md`'s "reviewed by hand" is either dropped or kept with a named reviewer outside
     this amendment.

With 1 and 3 done, I see nothing else that refutes it. Items 2 and 4 are text.

## Leak check

This verdict names only public tasks and public files. Hidden model attempts and the local run's
attempts are given as counts only. It names no hidden task, no hidden text and no hidden result.
The harness is cited only for the judge's prompt.
