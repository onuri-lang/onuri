#!/usr/bin/env python3
"""The guard of the stage-2 benchmark: the ADR-0053 probe, or ADR-0010's ceiling and floor guard.

**The 4b feasibility probe** (`--probe`, ADR-0053 decision 1). The smaller model makes one
attempt per task x language, with fix rounds, each in its own sandbox (`sandbox.py`), on the 12
active tasks (8 build, 4 maintenance) in all four languages. Attempts of an earlier guard can be
reused (`--reuse`) when their grading is unchanged. A task **can separate** if at least one of
its attempts fails final success. Then:

- **ceiling**: fewer than 6 of the 12 tasks can separate (ADR-0053 decision 3's path starts);
- **floor**: none of the new attempts (not reused) passes (the pilot's primary-model attempts
  show whether the tasks are within reach);
- otherwise the set **stands** (the full run follows after the pilot's budget check).

**The ceiling and floor guard** (without `--probe`, ADR-0010 decision 5, replaced by the probe
and kept as ADR-0053 "To revert" says): the 8 build tasks in Python; 8/8 ceiling, 0/8 floor,
otherwise proceed.

**The mini guard** (`--mini-guard`, ADR-0055 decision 2 item 3 for shape A, ADR-0056 decision 2
item 4 for shape B). The smaller model makes 3 attempts per task, with fix rounds, in Python, on
the 2 candidates of one shape (one public, one hidden): each task must be in its registry's
`CANDIDATES` and in its `SHAPE_A` or `SHAPE_B` at the graders' revisions, all of one shape
(recorded as `shape`). Attempts go to DIR/<task>.python.<n>/ (n = 1..3). **too_easy** at 5 or 6
passes of 6 (after shape A, shape B follows; after shape B, the fifth ceiling: a new ADR
revisits 4b); otherwise the shape **stands**. Untallied attempts, a held contract grade among
them (`held`), make it `incomplete` (`verdict_if_complete` says when the others already decide)
and flagged passes can make it `flag_sensitive`, as in the probe. No `--reuse`: every attempt is
new.

**The gate mode** (`guard.py gate`, ADR-0056 amendment 4 item 1): one attempt (two with
`--sequential`, the second only if the first passed) on a draft task that has no registered task,
with the benchmark's prompt, sandbox, proxy, token handling and fix rounds, graded by the draft's
prototype Python checker in a view of its own (README.md, "The gate mode"). Its settings are fixed
(`gate_settings`); its results go to DIR/gate.json only, marked `gate: true, tallied: false`, and
never into a verdict, a probe or a ceiling.

Usage:

  guard.py --out DIR --model MODEL --onuri ONURI_CHECKOUT --pilot PILOT_BIN
           [--bench-hidden BENCH_HIDDEN_BIN --harness HARNESS_CHECKOUT] [--oir OIR_BIN]
           --built-from-onuri REV [--built-from-harness REV]
           [--lang onuri,rust,python,ts] [--probe | --mini-guard]
           [--reuse EARLIER_DIR [--reuse-onuri-rev REV] [--reuse-harness-rev REV]]
           [--token-file FILE | --fake-agent DIR] TASK...
  guard.py recheck --out DIR --task TASK --checker-version V --grader FIXED_GRADER_BIN
  guard.py gate --out DIR --draft DRAFT_DIR --onuri ONURI_CHECKOUT --pilot PILOT_BIN
           [--built-from-onuri REV] [--token-file FILE | --fake-agent DIR] [--sequential]

`recheck` (ADR-0056 decision 6 rule 1): after a contract checker is fixed, every attempt of TASK
in DIR, in every language, is checked again from its saved outputs under the fixed checker (no
program runs), only that version is tallied, and the verdict is given again. Run it on each
model's directory. A held attempt (a checker faulted on one of its cases) is never run again:
it waits, untallied, for this.

Each TASK is `public:<name>` (graded and prompted with `pilot`) or `hidden:<name>` (with
`bench-hidden`), a build or a maintenance task: a maintenance task is one whose prompt has the
line `**Kind:** maintenance`; its attempt starts with the starting program of its language in
`solution/` (`ONURI_CHECKOUT/pilot/maintenance/<name>/<dir>` or
`HARNESS_CHECKOUT/bench-hidden/maintenance/<name>/<dir>`). `--lang` takes the languages `onuri`
(the grader's `A`), `rust`, `python`, `ts`; the probe's default is all four, the old guard's
`python`. Copy the grader binaries out of the build directories first, so that the run uses
frozen graders (the sandbox mounts them read-only in the grading view only).

Before anything costs a token, the guard checks, and refuses to start when one fails:
1. the token is there;
2. the checkouts are the revisions the graders were built from (`--built-from-onuri`,
   `--built-from-harness`, recorded in `guard.json` `graders`), clean in every task's grading
   inputs; in the probe, the tasks are exactly the active ones of both registries
   (`stage2::active()`: `NAMES` without `CANDIDATES`);
3. every prompt of a language carries the same language material (`bench-hidden` reads it from
   `ONURI_ROOT`, which the guard sets to `--onuri`); each attempt records its prompt's SHA-256;
4. `sandbox.py`'s `preflight` for every grader in the run's languages (#223 item 1): a grader
   that cannot isolate its runs in a language of the run, or grades a native program without a
   PID namespace, stops the run;
5. the attempts to reuse.

**Reuse** (`--reuse EARLIER_DIR`): attempts in EARLIER_DIR/guard.json whose task and language
are in this run are taken instead of new ones, only if: the earlier run was a model run (not
`--fake-agent`) of the same `--model`, with the same fix rounds and (when recorded) max turns;
each task and language is there once; the harness graded it; its grading inputs (its text, the
grader's model of it, the language's prelude, a maintenance task's starting program;
`grading_inputs`) are the same git objects at the revisions it was graded with (recorded by
this script, else `--reuse-onuri-rev`/`--reuse-harness-rev`; a recorded digest must match its
recorded revisions) as now; and its final program, graded again now with the current grader in
the grading view, gets the recorded result. Otherwise the guard names the attempts and refuses:
rerun them instead (drop `--reuse`).

Each attempt goes to DIR/<task>.<language>/ and the summary to DIR/guard.json:
`attempts` (one record per attempt: `final_ok`, `failure_kind`, `harness_rounds`, `grading`,
`prompt_sha256`, ...), `by_language` (passes, failures, harness failures, failure kinds,
harness rounds), and in the probe `by_task` and `public_summary`.

**Not results.** An attempt is never tallied, is counted apart per language, and makes the
verdict `incomplete` (ADR-0042 decision 12, ADR-0053 decision 4) when its final grade is one
the harness could not finish (`final_ok` null) or its runner broke. An agent run is the
runner's fault only on positive evidence (`agent_ending`): no normal result while the runner's
own record of Claude Code's stream (`agent.stream.jsonl`, host side) shows no tool call, or an
API error status with API retries in that record. Such an attempt is run again **once**
(`run_with_rerun`); a second runner error is tallied on what was graded (`graded_final_ok`).
The agent's own commands share Claude Code's user and PID namespace and can end it or write
into its stdout, so any other run without its normal result is tallied on its grade, flagged
`agent_crashed`. Per language, `by_language` and `public_summary` count crashes, runner errors
seen, reruns, and attempts tallied after a second runner error. `verdict_if_complete` says
when the tallied attempts already decide the verdict however the others end.

Where results go (ADR-0008 decision 2): DIR holds per-task results, hidden ones included. It
must be outside every work tree of the public onuri repository (the guard refuses a path in
any clone, worktree or fork's clone with a remote naming it or its root commit) and outside the harness clone
(the sandbox's protected path); copy it into `onuri-lang/harness`
(`bench-hidden/results/<date>/`) afterwards. Everything the guard prints, refusals and
tracebacks included, goes in full to DIR/guard.log; the console shows hidden task names as
`hidden-<n>`. The public record carries
only `public_summary` (the verdict, the count of tasks that can separate, per-language totals).

**ADR-0054.** Every grade runs under `sandbox.py`'s host nets (a 7 GiB cgroup scope per grader
run; `/tmp` 1 GiB, `/home` 16 MiB, `/dev` read-only); the preflight checks them. A final grade cut
by the wall net is graded again once the load is below 2 (`--idle-wait`). Flags are record-only
(Amendment 4): per language, flagged attempts and flagged passes are counted; the probe's
verdict is `flag_sensitive` if counting every flagged pass as a failure would change it.
`criterion_4c` gives 4c three ways, on the ordinary counts; `criterion_4b` (for the full run)
gives 4b as the rule says and with flagged passes failed.

`--fake-agent DIR` replaces the model with a script, for testing the pipeline without tokens:
it copies DIR/<task>/<language dir>/ (else DIR/<task>/) into the attempt's `solution/` and runs
`grade` once inside the sandbox; `pilot/reference` has that layout. `--built-from-*` may then be
left out.

Agent mode needs a `claude setup-token` token, in CLAUDE_CODE_OAUTH_TOKEN or --token-file
(see sandbox.py and README.md, "The token"); emptied after; revoke if claude.ai lists it.
"""

import argparse
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import time
import traceback

HERE = os.path.dirname(os.path.abspath(__file__))
SANDBOX = os.path.join(HERE, "sandbox.py")
sys.path.insert(0, HERE)
import sandbox as sbx  # noqa: E402

BUILD_TASKS = 8
# ADR-0053 decision 1.
PROBE_TASKS = 12
PROBE_BUILD = 8
PROBE_SEPARATE = 6
# ADR-0055 decision 2 item 3: 2 candidates x 3 attempts in Python; too easy at 5 or 6 of 6.
MINI_TASKS = 2
MINI_ATTEMPTS = 3
MINI_LANGS = ["python"]
MINI_TOO_EASY = 5
# Language names of this script: (the graders' name, the directory of references and starting
# programs: `stage2::LANG_DIRS`).
LANGS = {"onuri": ("A", "a"), "rust": ("rust", "rust"), "python": ("python", "python"), "ts": ("ts", "ts")}
LANG_OF_GRADER = {g: name for name, (g, _) in LANGS.items()}
NATIVE = ("rust", "python", "ts")
# The language's prelude in the onuri checkout, part of its grading inputs.
PRELUDE = {"rust": "pilot/rust/prelude.rs", "python": "pilot/python/prelude.py", "ts": "pilot/ts/prelude.ts"}
MAINTENANCE_MARK = "**Kind:** maintenance"


def sandbox(*args, check=True):
    p = subprocess.run([sys.executable, SANDBOX, *args], capture_output=True, text=True)
    if check and p.returncode not in (0, 1):
        sys.exit(f"sandbox.py {args[0]} failed ({p.returncode}): {p.stderr.strip()}")
    return p


# ---------------------------------------------------------------- verdicts


def untallied(r):
    """Whether attempt record `r` is not a result: the runner broke, or the harness could not
    finish its final grade (`final_ok` null), or the final grade is held (a contract checker
    faulted on a case, ADR-0056 decision 6: `final_ok` null too)."""
    # A gate attempt (ADR-0056 amendment 4 item 1) is never tallied, whatever it gave.
    return "error" in r or r.get("final_ok") is None or bool(r.get("gate"))


def held(r):
    """Whether attempt record `r`'s final grade is held (ADR-0056 decision 6): neither a pass nor
    a failure, and not run again: `guard.py recheck` checks its saved outputs under the fixed
    checker, with every other attempt of the task."""
    return "error" not in r and r.get("final_ok") is None and "final" in (r.get("held") or [])


def held_note(results, label):
    """The verdict text's note on held attempts, or ''."""
    hs = [label(r) for r in results if held(r)]
    if not hs:
        return ""
    return (f"; held for a recheck under a fixed checker, not run again (ADR-0056 decision 6): "
            f"{', '.join(hs)}")


def verdict_of(results):
    """The ceiling and floor guard's verdict on the attempts' `results`, the attempts that
    passed, and the tasks whose attempt is a harness failure.

    A run that broke, or a final grade the harness could not finish (`final.json`'s
    `final_ok` null, `harness_failure` says why: the grader killed at its timeout or past its
    own deadline), is not a
    failure of the model or the language: it is counted apart, the verdict is `incomplete`,
    and the task runs again (ADR-0042 decision 12)."""
    passed = sum(r["final_ok"] is True for r in results)
    errors = [r["task"] for r in results if "error" in r]
    # The verdict goes by `final_ok` alone: a first try the harness could not grade stays in
    # the attempt's `harness_failure` without making the guard incomplete.
    harness = [r["task"] for r in results if "error" not in r and r["final_ok"] is None]
    if any(r["isolated"] is False for r in results):
        verdict = "invalid: an attempt was not isolated"
    elif errors or harness:
        parts = []
        if errors:
            parts.append(f"the runner failed on {', '.join(errors)}")
        if harness:
            parts.append(f"the grader did not finish on {', '.join(harness)}")
        verdict = (f"incomplete: {'; '.join(parts)} (harness failures, not counted as failed)"
                   + held_note(results, lambda r: r["task"]))
    elif passed == len(results):
        verdict = "ceiling: make the tasks harder and run the guard again"
    elif passed == 0:
        verdict = "floor: make the tasks easier and run the guard again"
    else:
        verdict = "proceed to the pilot"
    return verdict, passed, errors + harness


def probe_counts(results, tasks):
    """(tasks that can separate, new attempts that passed, new attempts tallied) over the tallied
    attempts of `results`; `tasks` are the probe's task names."""
    sep = {r["task"] for r in results if not untallied(r) and r["final_ok"] is False}
    new = [r for r in results if not untallied(r) and not r.get("reused")]
    return sorted(t for t in tasks if t in sep), sum(r["final_ok"] is True for r in new), len(new)


def probe_verdict_word(separate, new_passed, new_total):
    """ADR-0053 decision 1 on complete counts: `floor`, `ceiling` or `stands`."""
    if new_total and new_passed == 0:
        return "floor"
    if separate < PROBE_SEPARATE:
        return "ceiling"
    return "stands"


VERDICT_TEXT = {
    "ceiling": "ceiling: fewer than 6 of the tasks can separate; 4b is unlikely to pass on this set "
               "(ADR-0053 decision 3: shape A)",
    "floor": "floor: none of the new attempts passes; the pilot's primary-model attempts show "
             "whether the tasks are within reach (ADR-0053 decision 1)",
    "stands": "stands: the set stands; the full run follows after the pilot's budget check "
              "(ADR-0053 decision 1)",
}


def probe_verdict(results, tasks):
    """The probe's verdict (ADR-0053 decision 1) on the attempt records `results` of the probe's
    `tasks`. Returns a dict: `verdict` (`invalid`, `incomplete`, `ceiling`, `floor` or
    `stands`), `text`, `can_separate` (task names), `new_passed`, `new_total` (tallied new
    attempts), `untallied` (`task.language` of attempts that are no result), and
    `verdict_if_complete`: for an incomplete probe, the verdict the untallied attempts cannot
    change (the same whether all of them pass or all fail), else null."""
    sep, new_passed, new_total = probe_counts(results, tasks)
    bad = [f"{r['task']}.{r.get('lang', 'python')}" for r in results if untallied(r)]
    out = {"can_separate": sep, "new_passed": new_passed, "new_total": new_total,
           "untallied": bad, "verdict_if_complete": None, "verdict_ordinary": None,
           "verdict_if_flagged_fail": None}
    if any(r.get("isolated") is False for r in results):
        out.update(verdict="invalid", text="invalid: an attempt was not isolated")
        return out
    if bad:
        # The two extremes bound every outcome: failures only add tasks that can separate,
        # passes only add new passes, and the verdict is monotone in both. The same, with every
        # flagged pass counted as a failure (Amendment 4 item 5): a settled verdict needs both.
        ends, flag_ends = set(), set()
        for ok in (True, False):
            filled = [dict({k: v for k, v in r.items() if k != "error"}, final_ok=ok) if untallied(r) else r
                      for r in results]
            s, p, n = probe_counts(filled, tasks)
            ends.add(probe_verdict_word(len(s), p, n))
            s, p, n = probe_counts(as_flagged_fail(filled), tasks)
            flag_ends.add(probe_verdict_word(len(s), p, n))
        ordinary = next(iter(ends)) if len(ends) == 1 else None
        flagged = next(iter(flag_ends)) if len(flag_ends) == 1 else None
        settled = ordinary if ordinary is not None and ordinary == flagged else None
        note = ""
        if settled:
            note = f"; the others already decide: {settled}"
        elif ordinary is not None and flagged is not None:
            note = (f"; the others already decide {ordinary} as the rule says and {flagged} with flagged passes "
                    "failed: flag_sensitive once complete")
        out.update(verdict="incomplete", verdict_if_complete=settled, verdict_ordinary=ordinary,
                   verdict_if_flagged_fail=flagged,
                   text=(f"incomplete: no result for {', '.join(bad)}{held_note(results, attempt_label)} "
                         "(harness failures, not tallied; "
                         "grade or run them again after a fix)" + note))
        return out
    word = probe_verdict_word(len(sep), new_passed, new_total)
    # ADR-0054 Amendment 4 item 5: the verdict with every tallied flagged pass counted as a
    # failure (new and reused attempts count for separation, only new ones for the floor).
    fs, fp, fn = probe_counts(as_flagged_fail(results), tasks)
    flagged = probe_verdict_word(len(fs), fp, fn)
    out.update(verdict=word, text=VERDICT_TEXT[word], verdict_ordinary=word, verdict_if_flagged_fail=flagged)
    if flagged != word:
        out.update(verdict="flag_sensitive",
                   text=(f"flag_sensitive: {word} as the rule says, {flagged} with every flagged pass counted "
                         "as a failure; the decision agent decides (ADR-0054 Amendment 4 item 5)"))
    return out


def by_language(results):
    """Per language: attempts (new, reused), passes, failures, harness failures (no result:
    the grader could not finish, `harness_failures`, or the runner broke, `runner_errors`),
    failure kinds of the failures (`sandbox.FAILURE_KINDS`), and the fix rounds the harness
    could not grade (`harness_rounds`, and the attempts with any), the tallied attempts whose
    agent run ended without its normal result after the model acted (`agent_crashed`), and
    the runner errors: all seen (a rerun's first run included), reruns, and attempts tallied
    after a second runner error (`run_with_rerun`)."""
    out = {}
    for r in results:
        lang = r.get("lang", "python")
        b = out.setdefault(lang, {
            "attempts": 0, "new": 0, "reused": 0, "passed": 0, "failed": 0,
            "harness_failures": 0, "runner_errors": 0,
            "failure_kinds": {k: 0 for k in sbx.FAILURE_KINDS},
            "harness_rounds": 0, "attempts_with_harness_rounds": 0, "agent_crashed": 0,
            "runner_errors_seen": 0, "reruns": 0, "tallied_after_second_runner_error": 0,
            "wall_net_regrades": 0, "wall_net_regrades_skipped": 0, "flagged": 0, "flagged_passes": 0,
        })
        b["attempts"] += 1
        b["agent_crashed"] += bool(r.get("agent_crashed"))
        b["reruns"] += "rerun_of" in r
        b["runner_errors_seen"] += ("rerun_of" in r) + ("error" in r or "runner_error_tallied" in r)
        b["tallied_after_second_runner_error"] += "runner_error_tallied" in r
        b["wall_net_regrades"] += bool(r.get("wall_net_regraded"))
        b["wall_net_regrades_skipped"] += bool(r.get("wall_net_regrade_skipped"))
        b["flagged"] += bool(r.get("flags"))
        b["flagged_passes"] += flagged_pass(r)
        b["reused" if r.get("reused") else "new"] += 1
        if "error" in r:
            b["runner_errors"] += 1
        elif r.get("final_ok") is None:
            b["harness_failures"] += 1
        elif r["final_ok"]:
            b["passed"] += 1
        else:
            b["failed"] += 1
            b["failure_kinds"][r.get("failure_kind") or "other"] += 1
        hr = r.get("harness_rounds") or []
        b["harness_rounds"] += len(hr)
        b["attempts_with_harness_rounds"] += bool(hr)
    return out


def by_task(results, tasks):
    """Per task: its attempts' `final_ok` by language, and whether it can separate (harness
    only: hidden task names)."""
    out = {}
    for t in tasks:
        rs = [r for r in results if r["task"] == t]
        out[t] = {
            "attempts": {r.get("lang", "python"): (None if untallied(r) else r["final_ok"]) for r in rs},
            "can_separate": any(not untallied(r) and r["final_ok"] is False for r in rs),
        }
    return out


def public_summary(pv, results, tasks):
    """What the public record may carry (ADR-0053 decision 1, ADR-0008 decision 2): the
    verdict, the count of tasks that can separate, per-language totals; no task name."""
    return {
        "verdict": pv["verdict"],
        "verdict_if_complete": pv["verdict_if_complete"],
        "tasks_that_can_separate": f"{len(pv['can_separate'])}/{len(tasks)}",
        "new_attempts_passed": f"{pv['new_passed']}/{pv['new_total']}",
        "untallied_attempts": len(pv["untallied"]),
        "by_language": public_by_language(results),
    }


def public_by_language(results):
    """`by_language`'s totals that the public record may carry."""
    return {k: {x: v[x] for x in ("attempts", "new", "reused", "passed", "failed",
                                  "harness_failures", "runner_errors", "failure_kinds",
                                  "harness_rounds", "agent_crashed", "runner_errors_seen",
                                  "reruns", "tallied_after_second_runner_error",
                                  "wall_net_regrades", "wall_net_regrades_skipped", "flagged",
                                  "flagged_passes")}
            for k, v in by_language(results).items()}


# ---------------------------------------------------------------- the mini guard (shapes A and B)


def attempt_label(r):
    """`task.language`, with the attempt's number in the mini guard (`task.python.2`)."""
    n = r.get("attempt")
    return f"{r['task']}.{r.get('lang', 'python')}" + (f".{n}" if n else "")


def mini_verdict_word(passed):
    """ADR-0055 decision 2 item 3 on complete counts: `too_easy` at 5 or more passes of 6, else
    `stands`."""
    return "too_easy" if passed >= MINI_TOO_EASY else "stands"


MINI_TEXT = {
    "A": {
        "too_easy": "too_easy: 5 or 6 of the 6 attempts pass; shape A is too easy, shape B starts "
                    "(ADR-0055 decision 2 item 3, ADR-0053 decision 3)",
        "stands": "stands: fewer than 5 of the 6 attempts pass; shape A stands and the remaining "
                  "shape-A tasks are written (ADR-0055 decisions 2 and 3)",
    },
    "B": {
        "too_easy": "too_easy: 5 or 6 of the 6 attempts pass; shape B is too easy: the fifth ceiling, a new "
                    "ADR revisits criterion 4b (ADR-0056 decisions 2 item 4 and 4)",
        "stands": "stands: fewer than 5 of the 6 attempts pass; shape B stands and six more shape-B tasks "
                  "go through the gate (ADR-0056 decisions 3 and 5)",
    },
}


def mini_verdict(results, shape="A"):
    """The mini guard's verdict (ADR-0055 decision 2 item 3, ADR-0056 decision 2 item 4) on its
    attempt records, for the candidates of `shape` (`A` or `B`). Returns a dict: `verdict`
    (`invalid`, `incomplete`, `too_easy`, `stands` or `flag_sensitive`), `text`, `passed`,
    `tallied`, `untallied` (attempt labels), `held` (the untallied attempts whose final grade a
    contract checker's fault holds, ADR-0056 decision 6), `verdict_if_complete` (for an incomplete
    run, the verdict however the untallied attempts end, both as the rule says and with flagged
    passes failed; else null), `verdict_ordinary`, `verdict_if_flagged_fail`."""
    tallied = [r for r in results if not untallied(r)]
    passed = sum(r["final_ok"] is True for r in tallied)
    bad = [attempt_label(r) for r in results if untallied(r)]
    out = {"passed": passed, "tallied": len(tallied), "untallied": bad,
           "held": [attempt_label(r) for r in results if held(r)], "verdict_if_complete": None,
           "verdict_ordinary": None, "verdict_if_flagged_fail": None}
    if any(r.get("isolated") is False for r in results):
        out.update(verdict="invalid", text="invalid: an attempt was not isolated")
        return out

    def words(rs):
        n = sum(r["final_ok"] is True for r in rs if not untallied(r))
        return mini_verdict_word(n), mini_verdict_word(sum(r["final_ok"] is True for r in as_flagged_fail(rs)
                                                           if not untallied(r)))
    if bad:
        # Passes only add passes: the two extremes bound every outcome.
        ends = {words([dict({k: v for k, v in r.items() if k != "error"}, final_ok=ok) if untallied(r) else r
                       for r in results]) for ok in (True, False)}
        ordinary = {o for o, _ in ends}
        flagged = {f for _, f in ends}
        o = next(iter(ordinary)) if len(ordinary) == 1 else None
        f = next(iter(flagged)) if len(flagged) == 1 else None
        settled = o if o is not None and o == f else None
        out.update(verdict="incomplete", verdict_if_complete=settled, verdict_ordinary=o, verdict_if_flagged_fail=f,
                   text=(f"incomplete: no result for {', '.join(bad)} (harness failures, not tallied; run them "
                         "again after a fix)" + held_note(results, attempt_label)
                         + (f"; the others already decide: {settled}" if settled else "")))
        return out
    word, flagged = words(results)
    out.update(verdict=word, text=MINI_TEXT[shape][word], verdict_ordinary=word, verdict_if_flagged_fail=flagged)
    if flagged != word:
        out.update(verdict="flag_sensitive",
                   text=(f"flag_sensitive: {word} as the rule says, {flagged} with every flagged pass counted "
                         "as a failure; the decision agent decides (ADR-0054 Amendment 4 item 5)"))
    return out


def mini_by_task(results, tasks):
    """Per task: each attempt's `final_ok` in order (null: no result). Harness only: hidden
    task names."""
    return {t: [None if untallied(r) else r["final_ok"]
                for r in sorted((r for r in results if r["task"] == t), key=lambda r: r.get("attempt") or 0)]
            for t in tasks}


def mini_public_summary(mv, results):
    """What the public record may carry of the mini guard: the verdict, the passes of 6, the
    per-language totals; no task name and no per-task result (ADR-0008 decision 2)."""
    return {
        "verdict": mv["verdict"],
        "verdict_ordinary": mv["verdict_ordinary"],
        "verdict_if_flagged_fail": mv["verdict_if_flagged_fail"],
        "verdict_if_complete": mv["verdict_if_complete"],
        "passed": f"{mv['passed']}/{mv['tallied']}",
        "untallied_attempts": len(mv["untallied"]),
        "held_attempts": len(mv["held"]),
        "by_language": public_by_language(results),
    }


# ---------------------------------------------------------------- grading versions


def git(root, *args):
    p = subprocess.run(["git", "-C", root, *args], capture_output=True, text=True)
    if p.returncode != 0:
        raise RuntimeError(f"git {' '.join(args)} in {root}: {p.stderr.strip()}")
    return p.stdout


def grading_inputs(kind, task, lang):
    """The files that define how `task` is graded in `lang`, as {repository: [paths]}: the
    task's text and the grader's model of it, the language's prelude, and a maintenance task's
    starting program in that language. The rest of the grader (the runners in `pilot.rs`) is
    checked by grading again (`check_reuse`)."""
    d = LANGS[lang][1]
    onuri = [PRELUDE[lang]] if lang in PRELUDE else []
    if kind == "public":
        onuri += [f"pilot/tasks/{task}.md", f"interp/src/stage2/{task}.rs", f"pilot/maintenance/{task}/{d}"]
        return {"onuri": onuri, "harness": []}
    return {"onuri": onuri, "harness": [f"bench-hidden/tasks/{task}.md", f"bench-hidden/src/stage2/{task}.rs",
                                        f"bench-hidden/maintenance/{task}/{d}"]}


def task_digest(roots, revs, kind, task, lang):
    """SHA-256 over the git objects (`git ls-tree -r`) of `grading_inputs` at `revs`
    ({"onuri": rev, "harness": rev}) in `roots`."""
    h = hashlib.sha256()
    for repo, paths in grading_inputs(kind, task, lang).items():
        if not paths:
            continue
        if not roots.get(repo) or not revs.get(repo):
            raise RuntimeError(f"the {repo} checkout and revision are needed for {kind}:{task}")
        listing = git(roots[repo], "ls-tree", "-r", "--full-tree", revs[repo], "--", *paths)
        if not listing.strip():
            raise RuntimeError(f"{kind}:{task} has no grading inputs at {repo} {revs[repo]}")
        h.update(f"{repo}\n{listing}".encode())
    return h.hexdigest()


def current_revs(roots, kinds):
    """HEAD of the checkouts the run grades from; each must be clean in the paths that grade."""
    revs = {}
    for repo in ("onuri", "harness"):
        if roots.get(repo) and (repo == "onuri" or "hidden" in kinds):
            revs[repo] = git(roots[repo], "rev-parse", "HEAD").strip()
    return revs


def dirty_inputs(roots, kind, task, lang):
    out = []
    for repo, paths in grading_inputs(kind, task, lang).items():
        if paths and roots.get(repo):
            st = git(roots[repo], "status", "--porcelain", "--", *paths).strip()
            if st:
                out.append(f"{repo}: {st}")
    return out


def sha256_file(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


# ---------------------------------------------------------------- reuse


def regrade(grader, task, lang, sub):
    """Grade `sub` again on every case with `grader`, in the grading view: (grade, detail, why)."""
    try:
        out, err, code = sbx.run_grader_as(grader, task, LANGS[lang][0], sub, False)
    except Exception as e:  # noqa: BLE001
        return {}, {}, f"the grader failed: {type(e).__name__}: {e}"
    g, why = sbx.classify(out, err, code)
    return g, sbx.parse_grade(err), why


def attempt_dir_of(base, r):
    for name in filter(None, (r.get("dir"), f"{r['task']}.{r.get('lang', 'python')}", r["task"])):
        d = os.path.join(base, name)
        if os.path.isdir(d):
            return d
    return None


def final_program(adir):
    """The program `final` graded: `final/sub` of an attempt, or `solution/` of a copied record."""
    for p in ("final/sub", "solution", "work/solution"):
        d = os.path.join(adir, p)
        if os.path.isdir(d):
            return d
    return None


def check_reuse(earlier, planned, roots, graders, out_dir, revs_now, old_revs=None, regrade_fn=None,
                model=None, max_turns=None):
    """The attempts of `earlier` (a guard directory) to reuse for `planned` ({(task, lang): kind}),
    as records, and the refusals. A record is reused only if:
    - the earlier run was a model run (not `--fake-agent`) of the same `model`, with the same
      fix rounds (`meta.json`) and, when it recorded them, the same `max_turns`;
    - it is the only record of its task and language there;
    - the harness graded it (not untallied) and it was isolated;
    - its grading version matches: `task_digest` at the revisions it was graded with (recorded,
      else `old_revs`) equals the digest now, and a recorded digest equals the one recomputed
      at its recorded revisions (it is never trusted alone when there are revisions);
    - its final program, graded again now, gets the recorded result.
    Returns (records, refusals)."""
    regrade_fn = regrade_fn or regrade
    with open(os.path.join(earlier, "guard.json")) as f:
        g = json.load(f)
    reused, refusals = [], []
    if g.get("fake_agent"):
        return [], [f"{earlier}: a --fake-agent run, not a model's attempts"]
    if model is not None and g.get("model") != model:
        return [], [f"{earlier}: attempts of model {g.get('model')!r}, not {model!r}"]
    if max_turns is not None and g.get("max_turns") not in (None, max_turns):
        return [], [f"{earlier}: attempts with max_turns {g.get('max_turns')}, not {max_turns}"]
    seen, refused_dups = {}, set()
    for r in g.get("attempts", []):
        key = (r["task"], r.get("lang", "python"))
        seen[key] = seen.get(key, 0) + 1
    for r in g.get("attempts", []):
        lang = r.get("lang", "python")
        key = (r["task"], lang)
        if key not in planned:
            continue
        name = f"{r['task']}.{lang}"
        kind = planned[key]
        if seen[key] > 1:
            if key not in refused_dups:
                refused_dups.add(key)
                refusals.append(f"{name}: {seen[key]} records of it in {earlier}")
            continue
        if untallied(r) or r.get("isolated") is not True:
            refusals.append(f"{name}: no result to reuse (final_ok {r.get('final_ok')}, isolated {r.get('isolated')})")
            continue
        adir = attempt_dir_of(earlier, r)
        m = {}
        if adir and os.path.exists(os.path.join(adir, "meta.json")):
            with open(os.path.join(adir, "meta.json")) as f:
                m = json.load(f)
        if not m:
            refusals.append(f"{name}: no meta.json in its attempt directory: its protocol is unknown")
            continue
        if m.get("rounds") != sbx.ROUNDS or m.get("lang") != LANGS[lang][0]:
            refusals.append(f"{name}: another protocol (rounds {m.get('rounds')}, language {m.get('lang')})")
            continue
        rec = r.get("grading") or {}
        recorded_revs = any(rec.get(f"{k}_rev") for k in ("onuri", "harness"))
        old = {k: rec.get(f"{k}_rev") or (old_revs or {}).get(k) for k in ("onuri", "harness")}
        try:
            now = task_digest(roots, revs_now, kind, r["task"], lang)
            if recorded_revs or not rec.get("task_digest"):
                then = task_digest(roots, old, kind, r["task"], lang)
                if rec.get("task_digest") and rec["task_digest"] != then:
                    refusals.append(f"{name}: its recorded digest is not the one of its recorded revisions ({old})")
                    continue
            else:
                then = rec["task_digest"]
        except RuntimeError as e:
            refusals.append(f"{name}: no grading version to compare ({e}); give --reuse-onuri-rev/--reuse-harness-rev")
            continue
        if then != now:
            refusals.append(f"{name}: its grading inputs changed since it was graded ({old}); rerun it")
            continue
        sub = final_program(adir) if adir else None
        if not sub:
            refusals.append(f"{name}: its final program is not in {earlier}")
            continue
        copy = os.path.join(out_dir, ".reuse", name, "sub")
        shutil.rmtree(os.path.dirname(copy), ignore_errors=True)
        sbx.copy_tree(sub, copy)
        fin = {}
        if os.path.exists(os.path.join(adir, "final.json")):
            with open(os.path.join(adir, "final.json")) as f:
                fin = json.load(f)
        grade, detail, why = regrade_fn(graders[kind], r["task"], lang, copy)
        want = fin.get("final_detail") or {}
        same = (why is None and grade.get("ok") is r["final_ok"]
                and all(detail.get(k) == want[k] for k in ("passed", "total") if k in want))
        if not same:
            refusals.append(f"{name}: graded again now it gives ok {grade.get('ok')} "
                            f"({detail.get('passed')}/{detail.get('total')}; {why or 'a grade'}), "
                            f"recorded {r['final_ok']} ({want.get('passed')}/{want.get('total')}); rerun it")
            continue
        new = dict(r)
        new.update(lang=lang, kind=kind, reused=True, reused_from=os.path.abspath(adir),
                   maintenance=r.get("maintenance", False),
                   failure_kind=r.get("failure_kind", fin.get("final_failure_kind")
                                      or sbx.failure_kind(fin.get("final"), fin.get("final_detail"))),
                   harness_rounds=r.get("harness_rounds", fin.get("harness_rounds", [])),
                   grading={"onuri_rev": old["onuri"], "harness_rev": old["harness"] if kind == "hidden" else None,
                            "task_digest": then},
                   regrade={"ok": grade.get("ok"), "passed": detail.get("passed"), "total": detail.get("total"),
                            "grader_sha256": sha256_file(graders[kind])})
        reused.append(new)
    return reused, refusals


# ---------------------------------------------------------------- the run


def parse_tasks(specs):
    tasks = []
    for t in specs:
        kind, _, name = t.partition(":")
        if kind not in ("public", "hidden") or not name:
            sys.exit(f"task `{t}`: write public:<name> or hidden:<name>")
        tasks.append((kind, name))
    return tasks


def parse_langs(spec, probe, mini=False):
    default = "onuri,rust,python,ts" if probe else ",".join(MINI_LANGS) if mini else "python"
    langs = [x.strip() for x in (spec or default).split(",") if x.strip()]
    for lang in langs:
        if lang not in LANGS:
            sys.exit(f"language `{lang}`: one of {', '.join(LANGS)}")
    return langs


def starting_dir(kind, task, lang, roots):
    d = LANGS[lang][1]
    if kind == "public":
        return os.path.join(roots["onuri"], "pilot", "maintenance", task, d)
    return os.path.join(roots["harness"], "bench-hidden", "maintenance", task, d) if roots.get("harness") else None


def fake_solution(base, task, lang):
    d = os.path.join(base, task, LANGS[lang][1])
    return d if os.path.isdir(d) else os.path.join(base, task)


# What Claude Code's result may say for an agent run that ended because of the model (its own
# answer, or the turn limit, which is part of the protocol).
AGENT_ENDINGS = ("success", "error_max_turns")


def agent_ending(agent, acted):
    """How the agent run of agent.json (`agent`) ended: ("normal", None), ("crashed", why) or
    ("runner", why).

    The model acted if the runner's own record of Claude Code's stream (`host_stream`, written
    on the host as the events arrived, outside the agent's view) shows a tool call, or a fix
    round was used, or `solution/` differs from its start, or the result records a turn
    (`acted` carries the last two). No command of the agent runs before its tool call is in the
    host record, and a line the agent writes into Claude Code's stdout can add events, never
    remove one: so an agent cannot make a run look as if it never acted.

    A runner error (not tallied, run again once: `run_with_rerun`) needs positive evidence of a
    fault of the harness or the service (review rounds 2 and 3):
    - no normal result and the model never acted: whatever ended the run, it was not the
      agent's code;
    - or an API error status in the result together with `api_retry` events in the host
      record. After the model acted these lines can be forged by the agent (its commands share
      Claude Code's user and PID namespace), which is why a runner error is rerun at most once.
    Anything else that ends without the normal result (`kill $PPID`, `pkill node`, the OOM
    killer, an API error with no retry events) is tallied on its grade, flagged
    `agent_crashed`."""
    if not isinstance(agent, dict):
        agent = {}
    host = agent.get("host_stream") if isinstance(agent.get("host_stream"), dict) else {}
    parsed = "subtype" in agent and "raw_stdout" not in agent
    if parsed and agent["subtype"] in AGENT_ENDINGS and not (agent["subtype"] == "success" and agent.get("is_error")):
        if agent.get("api_error_status") is None:
            return "normal", None
    acted = acted or bool(host.get("acted")) or (parsed and (agent.get("num_turns") or 0) > 0)
    why = (f"the run ended with {agent['subtype']!r}" + (" (an error result)" if agent.get("is_error") else "")
           if parsed else "agent.json holds no Claude Code result")
    status = agent.get("api_error_status")
    if status is not None:
        why += f", API error status {status}"
    if not acted:
        return "runner", f"{why}, before the model acted"
    if status is not None and host.get("api_retry_statuses"):
        return "runner", f"{why}, with API retries {host['api_retry_statuses'][:5]} in the runner's record"
    return "crashed", why


def attempt_record(base, agent, fin, chk, wall_s, acted=True):
    """The record of a new attempt from its agent.json (`agent`), final.json and check.json.
    `acted`: whether the model left any sign of work (`model_acted`). A runner error
    (`agent_ending`) is not tallied and keeps its grade in `graded_final_ok`; a run that
    crashed after the model acted is tallied, with `agent_crashed`."""
    r = dict(base, **{
        "isolated": chk.get("ok"),
        "final_ok": fin["final_ok"],
        "first_try_ok": fin["first_try_ok"],
        "rounds_used": fin["rounds_used"],
        "rounds_to_pass": fin["rounds_to_pass"],
        "harness_rounds": fin.get("harness_rounds", []),
        "harness_failure": fin.get("harness_failure"),
        "failure_kind": fin.get("final_failure_kind",
                                sbx.failure_kind(fin.get("final"), fin.get("final_detail"))),
        "first_try_failure_kind": fin.get("first_try_failure_kind"),
        "wall_s": wall_s,
        "num_turns": agent.get("num_turns"),
        "usage": agent.get("usage"),
        "cost_usd": agent.get("total_cost_usd"),
        "agent_crashed": False,
        # ADR-0054 decision 3: the grader's per-case Onuri steps and flagged words, the load
        # before the final grade, and a regrade after a wall-net cut.
        "final_steps": (fin.get("final_detail") or {}).get("steps"),
        "flags": (fin.get("final_detail") or {}).get("flags") or [],
        "load_before_final": (fin.get("final_detail") or {}).get("load_before"),
        "wall_net_regraded": "final_before_regrade" in fin,
        "wall_net_regrade_skipped": bool((fin.get("wall_net_regrade") or {}).get("skipped")),
        # ADR-0056 decision 6: the held grades and the contract checker's version.
        "held": fin.get("held") or [],
        "checker_version": fin.get("checker_version") or (fin.get("final_detail") or {}).get("checker_version"),
    })
    if agent.get("fake"):
        return r
    ending, why = agent_ending(agent, acted or (fin.get("rounds_used") or 0) > 0)
    if ending == "runner":
        r.update(error=f"the agent run did not end normally: {why}", graded_final_ok=r["final_ok"],
                 graded_first_try_ok=r["first_try_ok"], graded_failure_kind=r["failure_kind"],
                 final_ok=None, first_try_ok=None, failure_kind=None)
    elif ending == "crashed":
        r.update(agent_crashed=True, agent_crash=why)
    return r


def tree_of(path):
    """{relative path: bytes} of the regular files under `path` (empty if it does not exist)."""
    out = {}
    for d, _, files in os.walk(path):
        for name in files:
            p = os.path.join(d, name)
            with open(p, "rb") as f:
                out[os.path.relpath(p, path)] = f.read()
    return out


def model_acted(attempt, start):
    """Whether the program `final` graded differs from what the attempt started with (`start`:
    a maintenance task's starting program, or nothing). A program that could not be copied
    (`final/sub` missing) was left there by the agent: it acted."""
    sub = os.path.join(attempt, "final", "sub")
    if not os.path.isdir(sub):
        return True
    return tree_of(sub) != (tree_of(start) if start else {})


def run_with_rerun(run_once):
    """An attempt with at most one rerun for a runner error (review round 3, R3-B1, the
    coordinator's decision): `run_once(suffix)` makes one attempt and gives its record. A
    first runner error (`error` set) is run again once (suffix `.rerun`); the first record is
    kept in `rerun_of`. A second runner error is tallied on what was graded
    (`graded_final_ok`), its error kept in `runner_error_tallied`, so no evaluated program can
    re-roll itself more than once. A second error with no grade at all (the runner itself
    broke twice) stays untallied."""
    first = run_once("")
    if "error" not in first:
        return first
    second = run_once(".rerun")
    second["rerun_of"] = first
    if "error" in second and second.get("graded_final_ok") is not None:
        second["runner_error_tallied"] = second.pop("error")
        second["final_ok"] = second["graded_final_ok"]
        second["first_try_ok"] = second.get("graded_first_try_ok")
        second["failure_kind"] = second.get("graded_failure_kind")
    return second


def run_attempt(a, kind, name, lang, grader, prompt, maintenance, roots, grading, suffix="", n=None, draft=None):
    """One new attempt: lay out, run the agent (or the fake), grade. The attempt record. `n`:
    the attempt's number when a task has several in one language (the mini guard). `draft`: a
    draft's directory (the gate mode, `gate_main`)."""
    glang = LANGS[lang][0]
    adir = f"{name}.{lang}" + (f".{n}" if n else "") + suffix
    attempt = os.path.join(os.path.abspath(a.out), adir)
    base = {"task": name, "kind": kind, "lang": lang, "dir": adir, "maintenance": maintenance,
            "reused": False, "grading": grading,
            "prompt_sha256": hashlib.sha256(prompt.encode()).hexdigest()}
    if n:
        base["attempt"] = n
    if os.path.exists(attempt):
        sys.exit(f"{attempt} exists; use a fresh --out")
    prompt_file = os.path.join(os.path.abspath(a.out), f".{adir}.prompt.md")
    with open(prompt_file, "w") as f:
        f.write(prompt)
    try:
        new = ["new", attempt, "--task", name, "--lang", glang, "--grader", grader, "--prompt", prompt_file]
        if maintenance:
            new += ["--files", starting_dir(kind, name, lang, roots)]
        if a.oir:
            new += ["--tool", a.oir]
        if draft:
            new += ["--draft", draft]
        sandbox(*new)
        os.unlink(prompt_file)
        start = time.time()
        if a.fake_agent:
            shutil.rmtree(os.path.join(attempt, "work", "solution"))
            shutil.copytree(fake_solution(a.fake_agent, name, lang), os.path.join(attempt, "work", "solution"))
            run = sandbox("exec", attempt, "--", "/opt/bin/grade")
            agent = {"fake": True, "grade_stdout": run.stdout.strip()}
        else:
            extra = ["--token-file", a.token_file] if a.token_file else []
            sandbox("agent", attempt, "--model", a.model, "--max-turns", str(a.max_turns), *extra)
            try:
                with open(os.path.join(attempt, "agent.json")) as f:
                    agent = json.load(f)
            except (OSError, ValueError):
                agent = {}
        sandbox("final", attempt)
        with open(os.path.join(attempt, "final.json")) as f:
            fin = json.load(f)
        if fin.get("final_failure_kind") == "wall_net":
            fin = regrade_when_idle(attempt, a.idle_wait)
        with open(os.path.join(attempt, "check.json")) as f:
            chk = json.load(f)
        acted = model_acted(attempt, starting_dir(kind, name, lang, roots) if maintenance else None)
        r = attempt_record(base, agent, fin, chk, round(time.time() - start, 1), acted)
        if r.get("flags"):
            r["flag_locations"] = flag_locations(os.path.join(attempt, "final", "sub"), r["flags"])
        return r
    except (Exception, SystemExit) as e:  # noqa: BLE001 - one bad attempt fails, the guard goes on
        isolated = None
        try:
            with open(os.path.join(attempt, "check.json")) as f:
                isolated = json.load(f).get("ok")
        except (OSError, ValueError):
            pass
        return dict(base, isolated=isolated, final_ok=None, first_try_ok=None,
                    error=f"{type(e).__name__}: {e}"[:500])


IDLE_LOAD = 2.0


def mem_available():
    """The host's MemAvailable, in bytes."""
    with open("/proc/meminfo") as f:
        for line in f:
            if line.startswith("MemAvailable:"):
                return int(line.split()[1]) * 1024
    return 0


def wait_for_memory(need, max_wait, poll=30, avail=mem_available, sleep=time.sleep):
    """Before an attempt: wait until the host has `need` bytes available (the agent's scope and a
    grade's, `sandbox.AGENT_MEMORY` + `sandbox.SCOPE_MEMORY`, 11 GiB), so that the two scopes at
    their limits cannot drive the host into a global OOM (security review of #230, round 2). If
    the room does not come within `max_wait` seconds, the run stops before the attempt starts:
    no token is spent on it. Returns the seconds waited."""
    waited = 0
    while avail() < need:
        if waited >= max_wait:
            sys.exit(f"the host has {avail() >> 20} MiB available, not the {need >> 20} MiB an attempt needs "
                     f"(agent scope and grade scope), after {waited} s: pause the other lanes and start again")
        sleep(poll)
        waited += poll
    return waited


def regrade_when_idle(attempt, max_wait, poll=30, load=os.getloadavg, sleep=time.sleep, regrade=None):
    """ADR-0054 decision 3: an attempt whose final grade ended in `wall_net` is graded again, with
    no model and no tokens, once the 1-minute load is below 2; the second grade is its result
    (`sandbox.py regrade`). If the load stays at 2 or more for `max_wait` seconds, the first grade
    stands, tallied as the `wall_net` failure, and `wall_net_regrade.skipped` says why."""
    waited = 0
    while load()[0] >= IDLE_LOAD:
        if waited >= max_wait:
            # The first grade stands as the attempt's `wall_net` failure, tallied (4c's second
            # computation leaves it out); never a runner error and a fresh model run (security
            # review of #230, O4).
            with open(os.path.join(attempt, "final.json")) as f:
                fin = json.load(f)
            fin["wall_net_regrade"] = {"skipped": True, "waited_s": waited, "load": load()[0],
                                       "why": f"the 1-minute load stayed at {IDLE_LOAD} or more for {max_wait} s"}
            return fin
        sleep(poll)
        waited += poll
    (regrade or (lambda: sandbox("regrade", attempt)))()
    with open(os.path.join(attempt, "final.json")) as f:
        fin = json.load(f)
    fin["wall_net_regrade"] = {"waited_s": waited, "load": load()[0]}
    return fin


def run_preflights(graders_langs):
    """`sandbox.preflight` for each (grader, task) and its languages; exits when a language of
    the run cannot be graded. Returns the results."""
    out = []
    for (grader, task), langs in graders_langs.items():
        glangs = [LANGS[lang][0] for lang in langs]
        res = sbx.preflight(grader, task, glangs)
        out.append(res)
        native = [lang for lang in langs if lang in NATIVE]
        why = []
        if "onuri" in langs and not res["onuri_ok"]:
            why.append("Onuri runs cannot be isolated (every language's grade would be a harness failure)")
        if native and not res["native_ok"]:
            why.append("native runs cannot be isolated in a PID namespace nested in the grading view "
                       f"(languages {', '.join(native)})")
        if native and res.get("case_view_ok") is not True:
            why.append("a native case can reach the grader or the submission in the grading view "
                       "(security review of #230, V1): nothing starts")
        if res.get("host_nets_ok") is False:
            why.append("the grade's host nets are missing (the cgroup scope, its limits, or the sized and "
                       "read-only file systems): no grade runs without them (ADR-0054 decision 2)")
        if native and not res["fails_closed"]:
            why.append("the grader grades a native program without a PID namespace: rebuild it with "
                       "the fail-closed change (ADR-0042 decisions 12 and 13)")
        if not res["ok"] and not why:
            why.append("a preflight check failed")
        if why:
            say(json.dumps(res, indent=1))
            sys.exit(f"preflight of {grader} failed, nothing started: {'; '.join(why)}")
    return out


# ---------------------------------------------------------------- flags (record-only)
#
# ADR-0054 Amendment 4: a flag (a word of the grader's list in the program, its `flags` field) is
# recorded and never changes a result by itself. There is no reviewer. A verdict that flagged
# passes could change is `flag_sensitive` and goes to the decision agent.


def flagged_pass(r):
    """Whether `r` is a tallied pass the grader flagged."""
    return bool(r.get("flags")) and not untallied(r) and r.get("final_ok") is True


def _ident(c):
    return c.isalnum() or c == "_"


def word_used(text, w):
    """Whether `w` occurs in `text` as the grader matches a flagged word (`pilot::flag`): a word
    that starts with an identifier character must not continue an identifier (`os.` is not in
    `pos.`), and one that ends with an identifier character must not run on into one (`fs` is not
    in `offset`); a word that starts or ends with punctuation (`.match(`) may touch anything there."""
    i = text.find(w)
    while i >= 0:
        before = not _ident(w[0]) or i == 0 or not _ident(text[i - 1])
        after = i + len(w) >= len(text) or not _ident(text[i + len(w)])
        if before and (after or not _ident(w[-1])):
            return True
        i = text.find(w, i + 1)
    return False


def flag_locations(program, words, per_word=10):
    """Where each flagged word occurs in `program` (the final program's directory), by the
    grader's rule (`word_used`; in Python, `sys.setrecursionlimit(` is not a use of `sys.`):
    [{word, file, line}], at most `per_word` for each word, files in sorted order. The grader's
    line names the words only. A flag that is no literal word (a heuristic's) has no location."""
    out, count = [], {w: 0 for w in words}
    for d, dirs, files in os.walk(program or ""):
        dirs.sort()
        for name in sorted(files):
            path = os.path.join(d, name)
            try:
                with open(path, encoding="utf-8", errors="replace") as f:
                    lines = f.read().splitlines()
            except OSError:
                continue
            for n, text in enumerate(lines, 1):
                if name.endswith(".py"):
                    text = text.replace("sys.setrecursionlimit(", "")
                for w in words:
                    if count[w] < per_word and word_used(text, w):
                        count[w] += 1
                        out.append({"word": w, "file": os.path.relpath(path, program), "line": n})
    return out


def flagged_attempts(results):
    """The flagged attempts, with their words, where they are, and whether they passed."""
    return [{"task": r["task"], "lang": r.get("lang", "python"), "kind": r.get("kind"), "passed": flagged_pass(r),
             "words": r.get("flags"), "where": r.get("flag_locations") or []}
            for r in results if r.get("flags")]


def as_flagged_fail(results):
    """`results` with every tallied flagged pass counted as a failure (Amendment 4 item 5)."""
    return [dict(r, final_ok=False, failure_kind="flagged") if flagged_pass(r) else r for r in results]


def sign_flip_p(diffs):
    """Two-sided exact paired permutation test over tasks (sign flips of the per-task differences;
    ADR-0010 decision 5, "Primary test"): the share of sign assignments whose summed difference is at
    least as far from zero as the observed one."""
    diffs = [d for d in diffs]
    if not diffs:
        return 1.0
    obs = abs(sum(diffs))
    n, hits = len(diffs), 0
    for mask in range(1 << n):
        t = sum(-d if mask >> i & 1 else d for i, d in enumerate(diffs))
        hits += abs(t) >= obs - 1e-12
    return hits / (1 << n)


def criterion_4b(primary, smaller, alpha=0.05):
    """Criterion 4b at the full run (ADR-0010 decision 5): final success, the primary model against
    the smaller one, pooled across languages, paired by task; p < 0.05 under the two-sided paired
    permutation test. Computed twice (ADR-0054 Amendment 4 item 5): as the rule says, and with
    every tallied flagged pass counted as a failure; if the pass/fail outcome differs, 4b is
    `flag_sensitive` and goes to the decision agent."""
    def once(p_rs, s_rs):
        tasks = sorted({r["task"] for r in p_rs + s_rs})
        diffs = []
        for t in tasks:
            def rate(rs):
                tallied = [r for r in rs if r["task"] == t and not untallied(r)]
                return sum(r["final_ok"] is True for r in tallied) / len(tallied) if tallied else None
            a, b = rate(p_rs), rate(s_rs)
            if a is not None and b is not None:
                diffs.append(a - b)
        p = sign_flip_p(diffs)
        return {"tasks": len(diffs), "tasks_that_differ": sum(d != 0 for d in diffs), "p": p, "met": p < alpha}
    plain = once(primary, smaller)
    flagged = once(as_flagged_fail(primary), as_flagged_fail(smaller))
    # ADR-0053 decision 2: the record breaks the 4b result down by language (the pooled test is
    # the criterion; a language's own test is reported, not gated).
    langs = sorted({r.get("lang", "python") for r in primary + smaller})
    by_lang = {}
    for lang in langs:
        p_l = [r for r in primary if r.get("lang", "python") == lang]
        s_l = [r for r in smaller if r.get("lang", "python") == lang]
        by_lang[lang] = {"as_the_rule_says": once(p_l, s_l),
                         "with_flagged_passes_failed": once(as_flagged_fail(p_l), as_flagged_fail(s_l))}
    return {"as_the_rule_says": plain, "with_flagged_passes_failed": flagged,
            "flag_sensitive": plain["met"] != flagged["met"], "by_language": by_lang}


# ---------------------------------------------------------------- criterion 4c, three ways


def onuri_over_steps(r, ref_steps):
    """Whether Onuri attempt `r` spent more than 1,000 times the reference's steps on some case
    (None if the steps are not known)."""
    steps, ref = r.get("final_steps"), ref_steps.get(r["task"]) if ref_steps else None
    if not isinstance(steps, list) or not isinstance(ref, list) or len(ref) < len(steps):
        return None
    return any(s is not None and rs is not None and s > 1000 * max(rs, 1) for s, rs in zip(steps, ref))


def criterion_4c(results, ref_steps=None):
    """ADR-0054 decision 3: criterion 4c (Onuri's final success no more than 20 points below the
    worst of Python, TypeScript and Rust; ADR-0010) on this record, three ways: (1) as the rule
    says; (2) with `wall_net` failures left out; (3) with every Onuri pass counted as a failure
    whose steps on some case exceed 1,000 times the reference's on that case. If two give
    different verdicts, the case goes to the decision agent before 4c is declared."""
    def way(drop_wall_net=False, steps_rule=False):
        rates, unknown = {}, 0
        for lang in LANGS:
            rs = [r for r in results if r.get("lang", "python") == lang and not untallied(r)]
            if drop_wall_net:
                rs = [r for r in rs if r.get("failure_kind") != "wall_net"]
            passed = 0
            for r in rs:
                ok = r["final_ok"] is True
                if ok and steps_rule and lang == "onuri":
                    over = onuri_over_steps(r, ref_steps)
                    unknown += over is None
                    ok = over is False
                passed += ok
            rates[lang] = round(100 * passed / len(rs), 1) if rs else None
        if unknown:
            rates["onuri"] = None
        if any(v is None for v in rates.values()):
            return {"rates": rates, "met": None, "unknown_steps": unknown}
        worst = min(rates[n] for n in NATIVE)
        return {"rates": rates, "worst_native": worst, "met": rates["onuri"] >= worst - 20}
    ways = {"as_the_rule_says": way(), "without_wall_net": way(drop_wall_net=True),
            "onuri_steps_rule": way(steps_rule=True)}
    verdicts = {w["met"] for w in ways.values()}
    return dict(ways, agree=(len(verdicts) == 1 and None not in verdicts) if None not in verdicts else None,
                to_decision_agent=len(verdicts - {None}) > 1)


def reference_steps(results, roots, graders, cache):
    """Per-case steps of each task's Onuri reference, for the third 4c computation: read from
    `cache` (JSON {task: [steps]}) or graded now (no model) from the reference package
    (`pilot/reference/<task>/a`, or the harness's `bench-hidden/reference/<task>/a`), then cached."""
    try:
        with open(cache) as f:
            known = json.load(f)
    except (OSError, ValueError):
        known = {}
    for r in results:
        t = r["task"]
        if r.get("lang") != "onuri" or r.get("final_ok") is not True or t in known:
            continue
        base = roots["onuri"] if r.get("kind") == "public" else os.path.join(roots.get("harness") or "", "bench-hidden")
        ref = os.path.join(base, "pilot" if r.get("kind") == "public" else "", "reference", t, "a")
        if not os.path.isdir(ref):
            continue
        g, detail, why = regrade(graders[r.get("kind", "public")], t, "onuri", ref)
        if why is None and g.get("ok") is True and isinstance(detail.get("steps"), list):
            known[t] = detail["steps"]
    with open(cache, "w") as f:
        json.dump(known, f, indent=1)
    return known


# ---------------------------------------------------------------- what the prompts show


def language_material(prompt):
    """The part of a prompt that comes from the onuri checkout (the Onuri spec, or the language
    notes): after its first line, up to the task text."""
    body = prompt.split("\n", 1)[1] if "\n" in prompt else ""
    return body.split("\n---\n\n# Task:", 1)[0]


def material_mismatches(prompts):
    """Languages whose prompts ({(task, lang): text}) do not all carry the same language material:
    for example a hidden grader reading an older onuri checkout than `pilot`."""
    out = []
    for lang in sorted({lang for _, lang in prompts}):
        if len({language_material(p) for (_, la), p in prompts.items() if la == lang}) > 1:
            out.append(lang)
    return out


# ---------------------------------------------------------------- the active tasks


RAW_STRING = re.compile(r'b?r(#*)"')
CHAR_LITERAL = re.compile(r"b?'(?:\\(?:x[0-9a-fA-F]{2}|u\{[0-9a-fA-F]{1,6}\}|.)|[^\\'\n])'")


def rust_lex(src):
    """(code, mask) of Rust source `src`, both of its length: `code` has every comment (`//`, and
    `/* */` nested) blanked, string and char literals kept whole, so `//` in `"http://"` is no
    comment; `mask` also blanks the literals' contents, so nothing inside a literal reads as code."""
    code, mask, i, n = list(src), list(src), 0, len(src)

    def blank(buf, j, k, keep_ends=False):
        for x in range(j + (1 if keep_ends else 0), k - (1 if keep_ends else 0)):
            if buf[x] != "\n":
                buf[x] = " "
    while i < n:
        ident_before = i > 0 and (src[i - 1].isalnum() or src[i - 1] == "_")
        if src.startswith("//", i):
            j = src.find("\n", i)
            j = n if j < 0 else j
            blank(code, i, j), blank(mask, i, j)
            i = j
        elif src.startswith("/*", i):
            j, depth = i + 2, 1
            while j < n and depth:
                if src.startswith("/*", j):
                    depth, j = depth + 1, j + 2
                elif src.startswith("*/", j):
                    depth, j = depth - 1, j + 2
                else:
                    j += 1
            blank(code, i, j), blank(mask, i, j)
            i = j
        elif not ident_before and RAW_STRING.match(src, i):
            m = RAW_STRING.match(src, i)
            end = src.find('"' + m.group(1), m.end())
            j = n if end < 0 else end + 1 + len(m.group(1))
            blank(mask, m.end(), max(m.end(), j - 1 - len(m.group(1))))
            i = j
        elif src[i] == '"' or (src.startswith('b"', i) and not ident_before):
            j = i + (2 if src[i] == "b" else 1)
            while j < n and src[j] != '"':
                j += 2 if src[j] == "\\" else 1
            blank(mask, i, min(j + 1, n), keep_ends=True)
            i = j + 1
        elif not ident_before and CHAR_LITERAL.match(src, i):
            m = CHAR_LITERAL.match(src, i)
            blank(mask, i, m.end(), keep_ends=True)
            i = m.end()
        else:
            i += 1
    return "".join(code), "".join(mask)


def rust_source(root, rev, path):
    """`rust_lex` of the Rust file `path` at `rev`: a name commented out of a list is not in it."""
    return rust_lex(git(root, "show", f"{rev}:{path}"))


def sole_definition(lexed, path, rev, name):
    """Where `const <name>` is defined in `lexed` (`rust_lex`), or None if nowhere. It must be the
    only definition of that name in the file, `pub`, at the file's top level (not in a `mod`, `fn`
    or `impl` block), and under no `#[cfg...]` attribute: else the guard stops, because the
    compiled registry might be another definition than the one read here (security review of
    #272)."""
    code, mask = lexed
    hits = list(re.finditer(rf"\bconst\s+{name}\b", mask))
    if not hits:
        return None
    where = f"{path} at {rev}: `{name}`"
    if len(hits) > 1:
        raise RuntimeError(f"{where} is defined {len(hits)} times; the guard reads only a sole definition")
    at = hits[0].start()
    if mask[:at].count("{") != mask[:at].count("}"):
        raise RuntimeError(f"{where} is defined inside a block (a nested `mod`, `fn` or `impl`), not at the top level")
    rest = mask[:at].rstrip()
    if not re.search(r"(?<![A-Za-z0-9_])pub$", rest):
        raise RuntimeError(f"{where} is not a plain `pub const`")
    rest = rest[:-3].rstrip()
    while rest.endswith("]"):
        k = rest.rfind("#[")
        if k < 0:
            break
        if re.match(r"#\[\s*cfg", rest[k:]):
            raise RuntimeError(f"{where} is under a `#[cfg...]` attribute")
        rest = rest[:k].rstrip()
    return at


def module_name(root, rev, path, module):
    """`<module>::NAME` of the registry `path` at `rev`: the sole `pub const NAME: &str` of its
    module (`<dir>/<module>/mod.rs`, else `<dir>/<module>.rs`)."""
    d = os.path.dirname(path)
    for p in (f"{d}/{module}/mod.rs", f"{d}/{module}.rs"):
        try:
            lexed = rust_source(root, rev, p)
        except RuntimeError:
            continue
        at = sole_definition(lexed, p, rev, "NAME")
        m = at is not None and re.match(r'const NAME\s*:\s*&(?:\'static\s+)?str\s*=\s*"([^"]+)"\s*;', lexed[0][at:])
        if m:
            return m.group(1)
        break
    raise RuntimeError(f"{path} at {rev}: `{module}::NAME` names no `pub const NAME` of a module")


def registry_list(root, rev, path, name):
    """The names of the list `pub const <name>` of a registry at `rev`, or None if it has none.
    An entry is a string literal or `<module>::NAME`; any other entry, and a list that is not the
    file's sole top-level definition of that name (`sole_definition`), stops the guard (a list it
    cannot read is never read as shorter, nor another than the compiled one)."""
    lexed = rust_source(root, rev, path)
    at = sole_definition(lexed, path, rev, name)
    if at is None:
        return None
    m = re.match(rf"const {name}\b[^=]*=\s*&?\[(.*?)\];", lexed[0][at:], re.S)
    if not m:
        raise RuntimeError(f"{path} at {rev}: `{name}` is not a list the guard can read")
    out = []
    for item in (x.strip() for x in m.group(1).split(",")):
        if not item:
            continue
        lit = re.fullmatch(r'"([^"]+)"', item)
        ref = re.fullmatch(r"([a-z_][a-z0-9_]*)::NAME", item)
        if lit:
            out.append(lit.group(1))
        elif ref:
            out.append(module_name(root, rev, path, ref.group(1)))
        else:
            raise RuntimeError(f"{path} at {rev}: an entry of `{name}` the guard cannot read: {item}")
    return out


def registry(root, rev, path, every=False):
    """The active stage-2 tasks of a registry (`NAMES` without `CANDIDATES`) at `rev`; with
    `every`, all its names."""
    def const(name):
        return registry_list(root, rev, path, name)
    names = const("NAMES")
    if names is None:
        raise RuntimeError(f"no NAMES in {path} at {rev}")
    candidates = set(() if every else const("CANDIDATES") or [])
    return [n for n in names if n not in candidates]


REGISTRY = {"public": ("onuri", "interp/src/stage2/mod.rs"), "hidden": ("harness", "bench-hidden/src/stage2/mod.rs")}


def inactive(tasks, roots, revs, exact):
    """Problems with `tasks` [(kind, name)] against the graders' registries of active tasks
    (`stage2::active()` in onuri and in the harness), at the revisions the graders were built
    from: a task that is not active, and, when `exact`, an active task that is missing."""
    problems = []
    for kind in ("public", "hidden"):
        repo, path = REGISTRY[kind]
        given = {n for k, n in tasks if k == kind}
        if not roots.get(repo) or repo not in revs:
            if given or exact:
                problems.append(f"the {kind} registry needs the {repo} checkout (--{repo})")
            continue
        active = set(registry(roots[repo], revs[repo], path))
        problems += [f"{kind}:{n} is not an active task" for n in sorted(given - active)]
        if exact:
            problems += [f"{kind}:{n} is active and missing" for n in sorted(active - given)]
    return problems


# The shapes a mini guard can run: the registry list that names each shape's tasks.
SHAPES = {"A": "SHAPE_A", "B": "SHAPE_B"}


def mini_candidates(tasks, roots, revs):
    """(problems, shape) for the mini guard's `tasks` [(kind, name)] (ADR-0055 decision 2 item 3,
    ADR-0056 decision 2 item 4): every task must be a candidate (`CANDIDATES`) of its registry,
    at the revision its grader was built from, and in that registry's list of one shape
    (`SHAPE_A` or `SHAPE_B`); all tasks must be of the same shape, which is returned (None with
    problems). So no active task, no candidate of another shape, and no mix of shapes stands in
    for a shape's candidates."""
    problems, shapes = [], {}
    for kind in ("public", "hidden"):
        repo, path = REGISTRY[kind]
        given = sorted({n for k, n in tasks if k == kind})
        if not given:
            continue
        if not roots.get(repo) or repo not in revs:
            problems.append(f"the {kind} registry needs the {repo} checkout (--{repo})")
            continue
        cands = set(registry_list(roots[repo], revs[repo], path, "CANDIDATES") or [])
        lists = {s: set(registry_list(roots[repo], revs[repo], path, c) or []) for s, c in SHAPES.items()}
        for n in given:
            of = [s for s, names in lists.items() if n in names]
            if n not in cands or len(of) != 1:
                problems.append(f"{kind}:{n} is not a shape-A or shape-B candidate (CANDIDATES and one of "
                                f"{', '.join(SHAPES.values())} of {path})")
            else:
                shapes[f"{kind}:{n}"] = of[0]
    if not problems and len(set(shapes.values())) > 1:
        problems.append("the tasks are of different shapes: "
                        + ", ".join(f"{t} {s}" for t, s in sorted(shapes.items())))
    shape = next(iter(set(shapes.values()))) if not problems and shapes else None
    return problems, shape


# ---------------------------------------------------------------- the console


PUBLIC_REPO = re.compile(r"onuri-lang/onuri(\.git)?/?$")


def root_commits(path):
    """The root commits of the repository at `path` (empty if none)."""
    p = subprocess.run(["git", "-C", path, "rev-list", "--max-parents=0", "HEAD"], capture_output=True, text=True)
    return set(p.stdout.split()) if p.returncode == 0 else set()


def public_work_tree(path, checkouts=(), public_roots=()):
    """Why `path` must not hold the guard's output, or None: it lies in one of `checkouts`, or
    in a git work tree (a clone, a worktree, a fork's clone) of the public onuri repository:
    one with any remote that names it, or with a root commit of it (`public_roots`, from the
    guard's own checkout)."""
    path = os.path.realpath(path)
    for repo in checkouts:
        repo = os.path.realpath(repo)
        if path == repo or path.startswith(repo + "/"):
            return f"inside the onuri checkout {repo}"
    d = path
    while not os.path.isdir(d):
        d = os.path.dirname(d)
    p = subprocess.run(["git", "-C", d, "rev-parse", "--show-toplevel"], capture_output=True, text=True)
    if p.returncode != 0:
        return None
    top = p.stdout.strip()
    remotes = subprocess.run(["git", "-C", top, "remote", "-v"], capture_output=True, text=True).stdout.split()
    for url in remotes:
        if PUBLIC_REPO.search(url):
            return f"inside {top}, a work tree of the public repository (remote {url})"
    shared = root_commits(top) & set(public_roots)
    if shared:
        return f"inside {top}, which shares the public repository's root commit {sorted(shared)[0][:12]}"
    return None


class Console:
    """Every line goes in full to `<out>/guard.log`; the console gets it with each hidden task's
    name replaced by `hidden-<n>` (ADR-0008 decision 2): a terminal log can end up anywhere."""

    def __init__(self):
        self.hidden, self.path, self.pending = [], None, []

    def redact(self, text):
        for i, n in enumerate(self.hidden, 1):
            text = re.sub(rf"(?<![A-Za-z0-9_]){re.escape(n)}(?![A-Za-z0-9_])", f"hidden-{i}", text)
        return text

    def log(self, text):
        if self.path is None:
            self.pending.append(text)
            return
        with open(self.path, "a") as f:
            for t in self.pending + [text]:
                f.write(f"{time.strftime('%Y-%m-%dT%H:%M:%S%z')} {t}\n")
        self.pending = []

    def say(self, text, err=False):
        self.log(text)
        print(self.redact(text), file=sys.stderr if err else sys.stdout, flush=True)


CONSOLE = Console()


def say(text):
    CONSOLE.say(text, err=True)


RECHECKED = ("final_ok", "first_try_ok", "failure_kind", "first_try_failure_kind", "harness_failure", "held",
             "checker_version")


def recheck(summary, out, task, version, grader, run=None):
    """ADR-0056 decision 6 rule 1: after a contract checker fix, every attempt of `task` in the
    guard directory `out` (every language; run it on each model's directory) is checked again
    from its saved outputs under the fixed checker (`grader`, version `version`), and only that
    version is tallied. No program runs. Each record keeps what it was in `recheck_of`; an
    attempt that cannot be rechecked (its directory is not here, or the recheck failed) is
    untallied (`error`), so no tally mixes two checker versions. Then the verdict is given
    again (`summarize`). `run(attempt)` runs `sandbox.py recheck` (tests replace it)."""
    results = summary["attempts"]
    mine = [r for r in results if r["task"] == task]
    if not mine:
        sys.exit(f"no attempt of {task} in {out}")
    run = run or (lambda adir: sandbox("recheck", adir, "--checker-version", version, "--grader", grader))
    for r in mine:
        before = {k: r.get(k) for k in RECHECKED}
        adir = attempt_dir_of(out, r)
        if adir is None or not os.path.isfile(os.path.join(adir, "final.json")):
            r.update(recheck_of=before, final_ok=None, error=f"not rechecked under checker {version}: "
                     "its attempt directory is not in this guard directory")
            continue
        try:
            run(adir)
            with open(os.path.join(adir, "final.json")) as f:
                fin = json.load(f)
        except (Exception, SystemExit) as e:  # noqa: BLE001 - one bad recheck is untallied, not fatal
            r.update(recheck_of=before, final_ok=None, error=f"not rechecked under checker {version}: "
                     f"{type(e).__name__}: {e}"[:500])
            continue
        new = {
            "final_ok": fin["final_ok"],
            "first_try_ok": fin["first_try_ok"],
            "failure_kind": fin.get("final_failure_kind"),
            "first_try_failure_kind": fin.get("first_try_failure_kind"),
            "harness_failure": fin.get("harness_failure"),
            "held": fin.get("held") or [],
            "checker_version": fin.get("checker_version"),
        }
        if "error" in r and "graded_final_ok" in r:
            # A runner error keeps its grade apart, untallied (`attempt_record`).
            r.update(graded_final_ok=new["final_ok"], graded_first_try_ok=new["first_try_ok"],
                     graded_failure_kind=new["failure_kind"], checker_version=version, recheck_of=before)
        else:
            r.update(new, recheck_of=before)
            if new["failure_kind"] == "wall_net" and not r.get("wall_net_regraded"):
                # ADR-0054 decision 3's idle regrade runs the program again under the run's
                # frozen grader, which carries the old checker version: here it would bring a
                # second version into the tally (ADR-0056 decision 6 rule 1). The wall-net
                # failure stands, tallied, and is counted as a skipped regrade, as when the
                # machine never went idle.
                r["wall_net_regrade_skipped"] = True
                r["wall_net_regrade_skipped_why"] = ("held, then rechecked: the idle regrade would run the "
                                                     "run's grader, an older checker version")
    summary.setdefault("rechecks", []).append({
        "task": task, "checker_version": version, "grader": grader, "grader_sha256": sha256_file(grader),
        "at": time.strftime("%Y-%m-%dT%H:%M:%S%z"), "attempts": len(mine)})
    ref = {}
    if summary.get("mode") == "probe":
        try:
            with open(os.path.join(out, "reference_steps.json")) as f:
                ref = json.load(f)
        except (OSError, ValueError):
            ref = {}
    return summarize(summary, results, out, ref)


def recheck_main(argv):
    """`guard.py recheck --out DIR --task T --checker-version V --grader BIN`."""
    ap = argparse.ArgumentParser(prog="guard.py recheck", description=recheck.__doc__)
    ap.add_argument("--out", required=True, help="the guard directory (its guard.json and attempts)")
    ap.add_argument("--task", required=True)
    ap.add_argument("--checker-version", required=True)
    ap.add_argument("--grader", required=True, help="the grader built at the fixed checker")
    a = ap.parse_args(argv)
    out = os.path.realpath(a.out)
    if os.path.exists(os.path.join(out, GATE_JSON)):
        sys.exit(f"{out} is a gate directory: gate results are never tallied or rechecked into a tally")
    try:
        with open(os.path.join(out, "guard.json")) as f:
            summary = json.load(f)
    except (OSError, ValueError) as e:
        sys.exit(f"{out}: no guard.json ({type(e).__name__})")
    CONSOLE.hidden = sorted({r["task"] for r in summary.get("attempts", []) if r.get("kind") == "hidden"})
    CONSOLE.path = os.path.join(out, "guard.log")
    CONSOLE.log(f"guard.py recheck {' '.join(argv)}")
    recheck(summary, out, a.task, a.checker_version, os.path.realpath(a.grader))
    return 0


def main():
    if sys.argv[1:2] == ["recheck"]:
        return recheck_main(sys.argv[2:])
    if sys.argv[1:2] == ["gate"]:
        return gate_main(sys.argv[2:])
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("tasks", nargs="+")
    ap.add_argument("--out", required=True, help="outside the onuri checkout; copy it into the harness after")
    ap.add_argument("--model", required=True, help="the smaller model, e.g. haiku")
    ap.add_argument("--onuri", required=True,
                    help="the onuri checkout the graders were built from (prompts, grading inputs)")
    ap.add_argument("--pilot", required=True)
    ap.add_argument("--bench-hidden")
    ap.add_argument("--harness", help="the onuri-lang/harness checkout `bench-hidden` was built from")
    ap.add_argument("--built-from-onuri", help="the onuri revision `pilot` and `bench-hidden` were built from")
    ap.add_argument("--built-from-harness", help="the harness revision `bench-hidden` was built from")
    ap.add_argument("--oir")
    ap.add_argument("--lang", help="languages, comma-separated: onuri, rust, python, ts")
    ap.add_argument("--probe", action="store_true", help="the 4b feasibility probe (ADR-0053)")
    ap.add_argument("--mini-guard", action="store_true",
                    help="the mini guard of shape A or B (ADR-0055, ADR-0056): 3 attempts per candidate, Python")
    ap.add_argument("--reuse", help="an earlier guard directory whose attempts to reuse")
    ap.add_argument("--reuse-onuri-rev", help="onuri revision the reused attempts were graded with")
    ap.add_argument("--reuse-harness-rev", help="harness revision the reused hidden attempts were graded with")
    ap.add_argument("--max-turns", type=int, default=200)
    ap.add_argument("--mem-wait", type=int, default=3600,
                    help="seconds to wait for room for the agent's and a grade's scopes before an attempt")
    ap.add_argument("--idle-wait", type=int, default=3 * 3600,
                    help="seconds to wait for a 1-minute load below 2 before a wall-net regrade")
    ap.add_argument("--fake-agent")
    ap.add_argument("--token-file")
    ap.add_argument("--allow-partial", action="store_true",
                    help="give a verdict on fewer tasks or languages than the design (testing only)")
    a = ap.parse_args()

    tasks = parse_tasks(a.tasks)
    CONSOLE.hidden = [n for k, n in tasks if k == "hidden"]
    if a.mini_guard and a.probe:
        sys.exit("--mini-guard and --probe are two runs: give one")
    if a.mini_guard and a.reuse:
        sys.exit("the mini guard makes new attempts only: drop --reuse")
    langs = parse_langs(a.lang, a.probe, a.mini_guard)
    if any(k == "hidden" for k, _ in tasks) and not (a.bench_hidden and a.harness):
        sys.exit("hidden tasks need --bench-hidden and --harness")
    if len({n for _, n in tasks}) != len(tasks):
        sys.exit("a task is named twice")
    roots = {"onuri": os.path.abspath(a.onuri), "harness": os.path.abspath(a.harness) if a.harness else None}
    graders = {"public": os.path.realpath(a.pilot), "hidden": os.path.realpath(a.bench_hidden) if a.bench_hidden else None}
    out = os.path.realpath(a.out)
    own = git(HERE, "rev-parse", "--show-toplevel").strip()
    why = public_work_tree(out, [roots["onuri"], own], root_commits(own) | root_commits(roots["onuri"]))
    if why:
        sys.exit(f"--out {out}: {why}; per-task results and the log stay out of it")
    os.makedirs(out, exist_ok=True)
    CONSOLE.path = os.path.join(out, "guard.log")
    CONSOLE.log(f"guard.py {' '.join(sys.argv[1:])}")

    # 1. The token, before anything else: a run without one stops here.
    if not a.fake_agent:
        tok = (open(a.token_file).read() if a.token_file else os.environ.get("CLAUDE_CODE_OAUTH_TOKEN", "")).strip()
        if not tok:
            sys.exit("no token: paste the `claude setup-token` token into --token-file (or use --fake-agent)")
        del tok

    # 2. Grading versions: the checkouts are the ones the graders were built from, and clean
    # where they grade.
    kinds = {k for k, _ in tasks}
    revs = current_revs(roots, kinds)
    if "harness" in revs:
        # Every hidden stage-2 name, not only the run's: refusals can name the others.
        try:
            names = registry(roots["harness"], revs["harness"], REGISTRY["hidden"][1], every=True)
        except RuntimeError:
            names = []
        CONSOLE.hidden += [n for n in names if n not in CONSOLE.hidden]
    built = {"onuri": a.built_from_onuri, "harness": a.built_from_harness if "hidden" in kinds else None}
    for repo, rev in built.items():
        if repo not in revs:
            continue
        if not rev:
            if not a.fake_agent:
                sys.exit(f"give --built-from-{repo}: the revision the graders were built from")
            continue
        if git(roots[repo], "rev-parse", f"{rev}^{{commit}}").strip() != revs[repo]:
            sys.exit(f"the graders were built from {repo} {rev}, but --{repo} is at {revs[repo]}")
    dirty = [f"{n}.{lang}: {d}" for k, n in tasks for lang in langs for d in dirty_inputs(roots, k, n, lang)]
    if dirty:
        sys.exit("grading inputs differ from the checkout's HEAD; commit or stash first:\n" + "\n".join(dirty))
    if a.probe:
        problems = inactive(tasks, roots, revs, exact=not a.allow_partial)
        if problems:
            sys.exit("the probe runs the active tasks (stage2::active() in onuri and in the harness):\n"
                     + "\n".join(problems))
    shape = None
    if a.mini_guard:
        # Even with --allow-partial: the mini guard runs one shape's candidates and nothing else.
        problems, shape = mini_candidates(tasks, roots, revs)
        if problems:
            sys.exit("the mini guard runs the candidates of one shape, A or B (ADR-0055 decision 2 item 3, "
                     "ADR-0056 decision 2 item 4):\n" + "\n".join(problems))

    # 3. Prompts and kinds (no tokens). `bench-hidden` reads its language material from the
    # same onuri checkout as `pilot` (ONURI_ROOT).
    prompts, maint = {}, {}
    for kind, name in tasks:
        for lang in langs:
            cwd = roots["onuri"] if kind == "public" else None
            p = subprocess.run([graders[kind], "prompt", name, LANGS[lang][0], "--agentic"], cwd=cwd,
                               capture_output=True, text=True, env=dict(os.environ, ONURI_ROOT=roots["onuri"]))
            if p.returncode != 0:
                sys.exit(f"{name}: no prompt: {p.stderr.strip()}")
            prompts[(name, lang)] = p.stdout
            m = any(line.strip() == MAINTENANCE_MARK for line in p.stdout.splitlines())
            if maint.setdefault(name, m) != m:
                sys.exit(f"{name}: a maintenance task in one language and not in another")
            if m:
                d = starting_dir(kind, name, lang, roots)
                if not d or not os.path.isdir(d):
                    sys.exit(f"{name} is a maintenance task, but its starting program {d} is missing")
    differ = material_mismatches(prompts)
    if differ:
        sys.exit(f"the prompts do not carry the same language material in {', '.join(differ)} (a grader "
                 "reading another onuri checkout: rebuild `bench-hidden` with ONURI_ROOT support)")
    builds = sum(not maint[n] for _, n in tasks)
    if a.mini_guard:
        layout = (len(tasks) == MINI_TASKS and builds == MINI_TASKS and langs == MINI_LANGS
                  and sorted(k for k, _ in tasks) == ["hidden", "public"])
        if not layout and not a.allow_partial:
            sys.exit(f"the mini guard runs {MINI_TASKS} shape-{shape} build candidates (one public, one hidden) in "
                     f"{', '.join(MINI_LANGS)}; got {len(tasks)} ({builds} build) in {', '.join(langs)}")
    elif a.probe:
        if (len(tasks) != PROBE_TASKS or builds != PROBE_BUILD or sorted(langs) != sorted(LANGS)) and not a.allow_partial:
            sys.exit(f"the probe runs the {PROBE_TASKS} active tasks ({PROBE_BUILD} build, "
                     f"{PROBE_TASKS - PROBE_BUILD} maintenance) in all four languages; got {len(tasks)} "
                     f"({builds} build) in {', '.join(langs)}")
    elif (len(tasks) != BUILD_TASKS or builds != BUILD_TASKS) and not a.allow_partial:
        sys.exit(f"the guard runs all {BUILD_TASKS} build tasks; got {len(tasks)} ({builds} build)")

    # 4. The preflight of every grader, in the languages of the run.
    first = {}
    for kind, name in tasks:
        first.setdefault(kind, name)
    preflights = run_preflights({(graders[k], t): langs for k, t in first.items()})

    # 5. Reuse.
    planned = {(n, lang): k for k, n in tasks for lang in langs}
    reused = []
    if a.reuse:
        reused, refusals = check_reuse(a.reuse, planned, roots, graders, out, revs,
                                       {"onuri": a.reuse_onuri_rev, "harness": a.reuse_harness_rev},
                                       model=a.model, max_turns=a.max_turns)
        if refusals:
            sys.exit("refusing to reuse (nothing started):\n" + "\n".join(refusals))
        for r in reused:
            r["maintenance"] = maint[r["task"]]
            CONSOLE.say(json.dumps({k: r.get(k) for k in ("task", "lang", "final_ok", "reused", "regrade")}))
    done = {(r["task"], r["lang"]) for r in reused}

    # 6. The attempts.
    results = list(reused)
    numbers = range(1, MINI_ATTEMPTS + 1) if a.mini_guard else [None]
    for kind, name in tasks:
        for lang in langs:
            if (name, lang) in done:
                continue
            grading = {"onuri_rev": revs.get("onuri"), "harness_rev": revs.get("harness") if kind == "hidden" else None,
                       "task_digest": task_digest(roots, revs, kind, name, lang),
                       "grader_sha256": sha256_file(graders[kind])}
            need = sbx.SCOPE_MEMORY + (0 if a.fake_agent else sbx.AGENT_MEMORY)
            for n in numbers:
                def once(suffix, kind=kind, name=name, lang=lang, grading=grading, need=need, n=n):
                    waited = wait_for_memory(need, a.mem_wait)
                    r = run_attempt(a, kind, name, lang, graders[kind], prompts[(name, lang)], maint[name], roots,
                                    grading, suffix, n)
                    r["memory_wait_s"] = waited
                    return r
                r = run_with_rerun(once)
                results.append(r)
                CONSOLE.say(json.dumps({k: r.get(k) for k in ("task", "lang", "attempt", "final_ok", "failure_kind",
                                                              "harness_failure", "error", "cost_usd")}))

    names = [n for _, n in tasks]
    summary = {
        "mode": "probe" if a.probe else "mini_guard" if a.mini_guard else "guard",
        "attempts_per_task": MINI_ATTEMPTS if a.mini_guard else 1,
        "shape": shape,
        "model": a.model,
        "max_turns": a.max_turns,
        "rounds": sbx.ROUNDS,
        "languages": langs,
        "tasks": len(tasks),
        "task_names": names,
        "mechanism": "bubblewrap namespace sandbox (bench/stage2/sandbox.py) in a cgroup scope per grade; "
                     "see each check.json and the preflight",
        "fake_agent": bool(a.fake_agent),
        "revisions": revs,
        "graders": {kind: {"path": graders[kind], "sha256": sha256_file(graders[kind]),
                           "built_from": {r: built[r] for r in (("onuri",) if kind == "public" else ("onuri", "harness"))}}
                    for kind in sorted(kinds)},
        "preflight": preflights,
    }
    ref = reference_steps(results, roots, graders, os.path.join(out, "reference_steps.json")) if a.probe else {}
    summarize(summary, results, out, ref)
    return 0


# ---------------------------------------------------------------- the gate mode
#
# ADR-0056 amendment 4 item 1: the gate's Haiku side runs through the benchmark's own runner. One
# attempt (two with `--sequential`: the second only if the first passed, amendment 3 item 2) on a
# draft task that has no registered task: the benchmark's prompt (`pilot draft prompt`), the
# benchmark's sandbox, proxy, token handling and fix rounds (`run_attempt`, unchanged), graded in
# two steps that never meet (`sandbox.draft_grade`): the cases in the grading view, then the
# draft's prototype checker on the saved outputs in a view of its own, with no program.
#
# Every setting is fixed here, the same for every draft, and recorded in gate.json (the judge of
# #277, requirement 4). Gate results are never tallied: they go to `<out>/gate.json` only, marked
# `gate: true, tallied: false`; the gate never writes guard.json, never runs in or under a guard
# directory, and `summarize`, `untallied` and `recheck` refuse or set aside its records.

GATE_JSON = "gate.json"
GATE_MODEL = "haiku"
GATE_LANG = "python"
GATE_MAX_TURNS = 200
GATE_TASK = "draft"
# The per-case CPU limits every draft's text states (ADR-0054's shared paragraph,
# `bench::limits_paragraph`): Rust, Python, TypeScript seconds. `pilot` checks the paragraph
# word for word.
GATE_LIMITS_SECS = {"rust": 5, "python": 100, "ts": 200}
GATE_LIMITS = re.compile(r"Rust (\d+) s, Python (\d+) s and TypeScript (\d+) s of CPU time")
# The task text's place in the prompt template.
GATE_TEXT_SLOT = "{TASK_TEXT}"
# Files the gate refuses to run in or under: a directory with one of these is a guard's, a
# probe's or another gate's.
TALLY_FILES = ("guard.json", GATE_JSON)


def rust_const(root, path, name):
    """The value of `pub const NAME: … = N;` in `path` of the onuri checkout `root` at HEAD (the
    revision `pilot` was built from: `gate_main` checks it), as an int."""
    src = git(root, "show", f"HEAD:{path}")
    m = re.findall(rf"^pub const {re.escape(name)}: \w+ = ([0-9_]+);$", src, re.M)
    if len(m) != 1:
        raise RuntimeError(f"{path}: `pub const {name}` is not defined once as a number")
    return int(m[0].replace("_", ""))


def gate_settings(root):
    """The gate's fixed settings (recorded in gate.json `settings`). The grade's net and the
    output cap are read from `pilot`'s own constants in `root` (security review of #278, L4)."""
    net = rust_const(root, "interp/src/bench.rs", "GRADE_NET_SECS")
    cap = rust_const(root, "interp/src/pilot.rs", "DRAFT_OUTPUT_MAX")
    if cap != sbx.DRAFT_OUTPUT_MAX:
        raise RuntimeError(f"pilot's DRAFT_OUTPUT_MAX is {cap}, sandbox.py's {sbx.DRAFT_OUTPUT_MAX}")
    return {
        "model": GATE_MODEL,
        "language": GATE_LANG,
        "max_turns": GATE_MAX_TURNS,
        "fix_rounds": sbx.ROUNDS,
        "attempts": "1; with --sequential a second only if the first passed (amendment 3 item 2)",
        "reply_format": sbx.AGENT_NOTE.format(rounds=sbx.ROUNDS),
        "reply_format_sha256": hashlib.sha256(sbx.AGENT_NOTE.format(rounds=sbx.ROUNDS).encode()).hexdigest(),
        "limits": {
            "per_case_cpu_s": GATE_LIMITS_SECS,
            "stated_by": "the draft's text, ADR-0054's shared paragraph (bench::limits_paragraph), checked by pilot",
            "grade_wall_net_s": net,
            "output_words_per_case": cap,
            "output_past_the_cap": "the program's wrong_output, decided inside pilot; only its length leaves it",
            "reply_output_words": sbx.REPLY_WORDS,
            "native_memory": "2 GiB (RLIMIT_DATA), 8 MiB stack",
            "grade_scope": f"{sbx.SCOPE_MEMORY >> 30} GiB, {sbx.SCOPE_TASKS} tasks, /tmp {sbx.TMP_SIZE}, /home {sbx.HOME_SIZE}",
            "checker_per_case_s": sbx.CHECK_CASE_S,
            "checker_step_s": f"{sbx.CHECK_STEP_BASE_S} + {sbx.CHECK_CASE_S} per case",
            "checker_view": "python3 -I gate_check.py; no network, / read-only, the grade's scope and sized "
                            "mounts, no program",
        },
        "checker_fault": "the held grade's saved outputs are checked again (draft-recheck), no program run; the "
                         "attempt is run again once only if a fault reached a visible round the agent saw",
    }


def gate_out_refusal(out):
    """Why the gate may not write to `out`, or None: it must be a new or empty directory, and
    neither it nor any directory above it may hold a guard's, a probe's or a gate's record."""
    p = out
    while True:
        for name in TALLY_FILES:
            if os.path.exists(os.path.join(p, name)):
                return f"{p} holds {name}: a gate never runs in or under a guard, probe or gate directory"
        parent = os.path.dirname(p)
        if parent == p:
            break
        p = parent
    if os.path.exists(out) and (not os.path.isdir(out) or os.listdir(out)):
        return f"{out} exists and is not empty: give a new directory"
    return None


def write_gate_json(out, record):
    """The only file the gate's summary goes to: `<out>/gate.json`, marked untallied."""
    if record.get("gate") is not True or record.get("tallied") is not False:
        raise ValueError("a gate record is marked gate: true, tallied: false")
    if any(r.get("gate") is not True or r.get("tallied") is not False for r in record.get("attempts", [])):
        raise ValueError("every gate attempt is marked gate: true, tallied: false")
    for name in TALLY_FILES[:-1]:
        if os.path.exists(os.path.join(out, name)):
            raise ValueError(f"{out} holds {name}: the gate does not write there")
    path = os.path.join(out, GATE_JSON)
    with open(path + ".tmp", "w") as f:
        json.dump(record, f, indent=1)
    os.replace(path + ".tmp", path)
    return path


def gate_limits_problem(text):
    """Why the draft's text does not state the gate's limits, or None."""
    if "**Time limit per case:**" in text:
        return "the text states per-case limits; a draft states ADR-0054's shared paragraph"
    at = text.find("**Limits per grade:**")
    if at < 0:
        return "the text has no `**Limits per grade:**` paragraph (ADR-0054's, with the gate's limits)"
    m = GATE_LIMITS.search(" ".join(text[at:].split("\n\n")[0].split()))
    want = (GATE_LIMITS_SECS["rust"], GATE_LIMITS_SECS["python"], GATE_LIMITS_SECS["ts"])
    if not m or tuple(int(x) for x in m.groups()) != want:
        return f"the limits paragraph must state Rust {want[0]} s, Python {want[1]} s and TypeScript {want[2]} s"
    return None


def prompt_template(prompt, text):
    """The prompt with the task text replaced by GATE_TEXT_SLOT, or None if the text is not in it
    exactly once."""
    if prompt.count(text) != 1:
        return None
    return prompt.replace(text, GATE_TEXT_SLOT, 1)


def held_rounds(attempt):
    """The fix rounds whose reply was a held grade: a checker fault the agent saw."""
    rdir = os.path.join(attempt, "rounds")
    out = []
    for n in sorted(int(x) for x in os.listdir(rdir) if x.isdigit()) if os.path.isdir(rdir) else []:
        try:
            with open(os.path.join(rdir, str(n), "code")) as f:
                code = f.read().strip()
            with open(os.path.join(rdir, str(n), "stdout")) as f:
                g = sbx.parse_grade(f.read().strip())
        except OSError:
            continue
        if code == "3" and isinstance(g, dict) and g.get("held") is True:
            out.append(n)
    return out


def gate_recheck(r, adir, run=None):
    """A held final or first-try grade: its saved outputs checked again (`sandbox.py
    draft-recheck`), no program run. The record with the new grades (`recheck_of`: before)."""
    before = {k: r.get(k) for k in RECHECKED}
    try:
        (run or (lambda d: sandbox("draft-recheck", d)))(adir)
        with open(os.path.join(adir, "final.json")) as f:
            fin = json.load(f)
    except (Exception, SystemExit) as e:  # noqa: BLE001 - a recheck that fails leaves it held
        return dict(r, recheck_error=f"{type(e).__name__}: {e}"[:500])
    r = dict(r, final_ok=fin["final_ok"], first_try_ok=fin["first_try_ok"],
             failure_kind=fin.get("final_failure_kind"), first_try_failure_kind=fin.get("first_try_failure_kind"),
             harness_failure=fin.get("harness_failure"), held=fin.get("held") or [], recheck_of=before)
    return r


def gate_attempt(run_once, out, recheck_run=None):
    """One gate attempt: `run_once(suffix)` makes it and gives its record (`run_attempt`).
    - a runner error is run again once (`run_with_rerun`, as in every guard);
    - a fix round whose reply was a held grade (a checker fault the agent saw): the attempt is run
      again once; if it happens again, the attempt is untallied (`held_round_twice`);
    - a held final or first-try grade (a fault the agent never saw): its saved outputs are checked
      again, no program run (`gate_recheck`); still held, it stays untallied.
    The record is marked `gate: true, tallied: false`."""
    def rounds_of(r):
        return held_rounds(os.path.join(out, r["dir"])) if r.get("dir") else []
    r = run_with_rerun(run_once)
    r["held_rounds"] = rounds_of(r)
    if r["held_rounds"]:
        first = r
        r = run_with_rerun(lambda s: run_once(".held-rerun" + s))
        r["held_rounds"] = rounds_of(r)
        r["rerun_of_held_round"] = first
        if r["held_rounds"]:
            r.update(held_round_twice=True, final_ok=None, first_try_ok=None,
                     untallied_why="a checker fault reached a visible round twice")
    if "error" not in r and not r.get("held_round_twice") and set(r.get("held") or []) & {"final", "first_try"}:
        r = gate_recheck(r, os.path.join(out, r["dir"]), recheck_run)
    r.update(gate=True, tallied=False)
    return r


def draft_digests(d):
    """The SHA-256s of a loaded draft (`sandbox.load_draft`) as `sandbox.draft_new` records them."""
    return {"text_sha256": hashlib.sha256(d["text"].encode()).hexdigest(),
            "cases_sha256": hashlib.sha256(json.dumps({"visible": d["visible"], "hidden": d["hidden"]}).encode()).hexdigest(),
            "checker_sha256": hashlib.sha256(d["checker"]).hexdigest()}


def draft_changed(out, r, digests):
    """Why attempt `r`'s copy of the draft (its meta.json) is not the draft the gate read, or None."""
    try:
        with open(os.path.join(out, r["dir"], "meta.json")) as f:
            got = json.load(f)["draft"]
    except (OSError, ValueError, KeyError, TypeError) as e:
        return f"the attempt's draft record cannot be read: {type(e).__name__}"
    bad = [k for k, v in digests.items() if got.get(k) != v]
    return f"the draft changed between the gate's reads ({', '.join(bad)})" if bad else None


def gate_attempts(run_n, sequential):
    """Attempt 1; with `sequential`, attempt 2 only if attempt 1 passed (amendment 3 item 2)."""
    rs = [run_n(1)]
    if sequential and rs[0].get("final_ok") is True and "error" not in rs[0]:
        rs.append(run_n(2))
    return rs


def gate_outcome(results):
    """What the attempts say, for the decision agent (never a tally): `incomplete` if one has no
    result; else `a_failure` if one failed (amendment 4 item 2: the draft passes the gate's Haiku
    side); else `all_passed`."""
    if any("error" in r or r.get("final_ok") is None for r in results):
        return "incomplete"
    if any(r.get("final_ok") is False for r in results):
        return "a_failure"
    return "all_passed"


GATE_OUTCOME_TEXT = {
    "incomplete": "an attempt has no result (untallied: a runner error, an unfinished grade or a held grade)",
    "a_failure": "a runner attempt failed: under amendment 4 item 2 the draft passes the gate's Haiku side",
    "all_passed": "every runner attempt passed",
}


def gate_main(argv):
    """`guard.py gate --out DIR --draft DRAFT --onuri ONURI --pilot PILOT [--built-from-onuri REV]
    [--token-file F | --fake-agent DIR] [--sequential]`."""
    ap = argparse.ArgumentParser(prog="guard.py gate", description=__doc__,
                                 formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--out", required=True, help="a new directory outside the onuri checkout and any guard directory")
    ap.add_argument("--draft", required=True, help="the draft's directory: TASK.md, cases.json, checker.pyz")
    ap.add_argument("--onuri", required=True, help="the onuri checkout `pilot` was built from")
    ap.add_argument("--pilot", required=True)
    ap.add_argument("--built-from-onuri")
    ap.add_argument("--sequential", action="store_true",
                    help="a second attempt, only if the first passed (amendment 3 item 2)")
    ap.add_argument("--mem-wait", type=int, default=3600)
    ap.add_argument("--idle-wait", type=int, default=3 * 3600)
    ap.add_argument("--fake-agent")
    ap.add_argument("--token-file")
    a = ap.parse_args(argv)
    a.model, a.max_turns, a.oir = GATE_MODEL, GATE_MAX_TURNS, None
    root = os.path.abspath(a.onuri)
    pilot = os.path.realpath(a.pilot)
    out = os.path.realpath(a.out)
    own = git(HERE, "rev-parse", "--show-toplevel").strip()
    why = public_work_tree(out, [root, own], root_commits(own) | root_commits(root)) or gate_out_refusal(out)
    if why:
        sys.exit(f"--out {out}: {why}")
    os.makedirs(out, exist_ok=True)
    CONSOLE.path = os.path.join(out, "gate.log")
    CONSOLE.log(f"guard.py gate {' '.join(argv)}")
    # 1. The token, before anything else: from --token-file only, never from the environment
    # (security review of #278, L2). The variable is dropped, so no sandbox call can fall back on it.
    os.environ.pop("CLAUDE_CODE_OAUTH_TOKEN", None)
    if not a.fake_agent:
        tok = open(a.token_file).read().strip() if a.token_file else ""
        if not tok:
            sys.exit("no token: paste the `claude setup-token` token into --token-file (the gate reads no "
                     "environment variable for it), or use --fake-agent")
        del tok
    # 2. The grader's revision, and the language material it reads, clean.
    revs = current_revs({"onuri": root}, {"public"})
    if a.built_from_onuri:
        if git(root, "rev-parse", f"{a.built_from_onuri}^{{commit}}").strip() != revs["onuri"]:
            sys.exit(f"pilot was built from onuri {a.built_from_onuri}, but --onuri is at {revs['onuri']}")
    elif not a.fake_agent:
        sys.exit("give --built-from-onuri: the revision pilot was built from")
    material = ["pilot/python/README.md", PRELUDE["python"]]
    if git(root, "status", "--porcelain", "--", *material).strip():
        sys.exit(f"the language material differs from the checkout's HEAD: {', '.join(material)}")
    # 3. The draft and its prompt: the benchmark's, around the draft's text.
    draft = os.path.realpath(a.draft)
    try:
        d = sbx.load_draft(draft)
    except ValueError as e:
        sys.exit(f"draft {draft}: {e}")
    if any(line.strip() == MAINTENANCE_MARK for line in d["text"].splitlines()):
        sys.exit("the gate runs build drafts only")
    why = gate_limits_problem(d["text"])
    if why:
        sys.exit(f"draft {draft}: {why}")
    p = subprocess.run([pilot, "draft", "prompt", os.path.join(draft, "TASK.md"), GATE_LANG, "--agentic"], cwd=root,
                       capture_output=True, text=True)
    if p.returncode != 0:
        sys.exit(f"draft: no prompt: {p.stderr.strip()}")
    prompt = p.stdout
    template = prompt_template(prompt, d["text"])
    if template is None:
        sys.exit("draft: the task text is not in the prompt exactly once")
    settings = gate_settings(root)
    # 4. The preflights: the grader in the grading view (Python), and the check view.
    preflights = run_preflights({(pilot, "router"): [GATE_LANG]})
    chk = sbx.checker_preflight()
    if not chk["ok"]:
        say(json.dumps(chk, indent=1))
        sys.exit("the check view is not isolated: nothing started")
    # 5. The attempts. The draft as read for the prompt (security review of #278, L3): every
    # attempt's copy, and the draft at the end, must have the same digests.
    digests = draft_digests(d)
    grading = {"onuri_rev": revs["onuri"], "grader_sha256": sha256_file(pilot), "draft": draft}
    need = sbx.SCOPE_MEMORY + (0 if a.fake_agent else sbx.AGENT_MEMORY)

    def run_n(n):
        def once(suffix):
            waited = wait_for_memory(need, a.mem_wait)
            r = run_attempt(a, "gate", GATE_TASK, GATE_LANG, pilot, prompt, False, {"onuri": root}, grading,
                            suffix, n, draft=draft)
            r["memory_wait_s"] = waited
            return r
        r = gate_attempt(once, out)
        changed = draft_changed(out, r, digests)
        if changed:
            r.update(final_ok=None, error=changed)
        CONSOLE.say(json.dumps({k: r.get(k) for k in ("task", "attempt", "final_ok", "failure_kind", "harness_failure",
                                                      "held", "error", "cost_usd")}))
        return r
    results = gate_attempts(run_n, a.sequential)
    try:
        after = draft_digests(sbx.load_draft(draft))
    except ValueError as e:
        after = {"unreadable": str(e)}
    if after != digests:
        for r in results:
            r.update(final_ok=None, error=f"the draft changed during the gate run: {after} != {digests}")
    outcome = gate_outcome(results)
    record = {
        "gate": True,
        "tallied": False,
        "mode": "gate",
        "adr": "ADR-0056 amendment 4 item 1",
        "settings": settings,
        "prompt_template": template,
        "prompt_template_sha256": hashlib.sha256(template.encode()).hexdigest(),
        "prompt_sha256": hashlib.sha256(prompt.encode()).hexdigest(),
        "draft": dict(digests, path=draft, visible=len(d["visible"]), hidden=len(d["hidden"])),
        "sequential": a.sequential,
        "fake_agent": bool(a.fake_agent),
        "revisions": revs,
        "grader": {"path": pilot, "sha256": sha256_file(pilot), "built_from": a.built_from_onuri},
        "preflight": preflights,
        "checker_preflight": chk,
        "outcome": outcome,
        "outcome_text": GATE_OUTCOME_TEXT[outcome],
        "cost_usd": round(sum(r.get("cost_usd") or 0 for r in results), 4),
        "attempts": results,
    }
    write_gate_json(out, record)
    CONSOLE.say(json.dumps({k: record[k] for k in ("gate", "tallied", "outcome", "cost_usd")}))
    return 0


def checker_versions(results):
    """{task: sorted checker versions} over the attempts of contract-graded tasks (ADR-0056
    decision 6 rule 1: one version per task in a tally)."""
    out = {}
    for r in results:
        v = r.get("checker_version")
        if v is not None:
            out.setdefault(r["task"], set()).add(v)
    return {t: sorted(v) for t, v in out.items()}


def versions_record(results):
    """The checker versions for the record: every task's (harness only, `guard.json`), and what
    the public record may carry, the public tasks' alone. A hidden task's version is not
    published in any form, not even hashed: its name and version are guessable inputs
    (security re-review of #267); two models' directories are compared in the harness."""
    vs = checker_versions(results)
    kinds = {r["task"]: r.get("kind", "public") for r in results}
    return vs, {t: v for t, v in vs.items() if kinds.get(t) == "public"}


def summarize(summary, results, out, ref_steps):
    """The verdict and the record of `results` into `summary`, written to `<out>/guard.json`.
    Flags are recorded (`flagged_attempts`, per-language counts) and never change a result; the
    probe's verdict is `flag_sensitive` when flagged passes could change it (ADR-0054 Amendment 4)."""
    if any(r.get("gate") or r.get("tallied") is False for r in results):
        # ADR-0056 amendment 4 item 1: gate results never go into a tally or toward a ceiling.
        raise ValueError("gate attempts are never tallied: they go to gate.json only")
    names = summary["task_names"]
    flagged = flagged_attempts(results)
    summary["flagged_attempts"] = flagged
    # ADR-0056 decision 6 rule 1: a task whose attempts were checked under different checker
    # versions is not tallied until `guard.py recheck` brings them all to one.
    attempts = results
    versions, public_versions = versions_record(results)
    mixed = {t: v for t, v in versions.items() if len(v) > 1}
    summary["checker_versions"] = versions
    summary["mixed_checker_versions"] = mixed
    if mixed:
        results = [dict(r, final_ok=None, error=f"checker versions differ within {r['task']}: {mixed[r['task']]}")
                   if r["task"] in mixed else r for r in results]
    if summary["mode"] == "probe":
        pv = probe_verdict(results, names)
        summary.update({
            "verdict": pv["verdict"],
            "verdict_text": pv["text"],
            "verdict_ordinary": pv["verdict_ordinary"],
            "verdict_if_flagged_fail": pv["verdict_if_flagged_fail"],
            "verdict_if_complete": pv["verdict_if_complete"],
            "tasks_that_can_separate": f"{len(pv['can_separate'])}/{len(names)}",
            "can_separate": pv["can_separate"],
            "new_attempts_passed": f"{pv['new_passed']}/{pv['new_total']}",
            "untallied": pv["untallied"],
            "criterion_4c": criterion_4c(results, ref_steps),
            "by_task": by_task(results, names),
        })
        # Hidden tasks' flagged attempts are listed only in this record (the harness's).
        summary["public_summary"] = dict(public_summary(pv, results, names),
                                         verdict_ordinary=pv["verdict_ordinary"],
                                         verdict_if_flagged_fail=pv["verdict_if_flagged_fail"],
                                         criterion_4c=summary["criterion_4c"],
                                         flagged_public_attempts=[f for f in flagged if f["kind"] == "public"])
    elif summary["mode"] == "mini_guard":
        mv = mini_verdict(results, summary.get("shape") or "A")
        summary.update({
            "verdict": mv["verdict"],
            "verdict_text": mv["text"],
            "verdict_ordinary": mv["verdict_ordinary"],
            "verdict_if_flagged_fail": mv["verdict_if_flagged_fail"],
            "verdict_if_complete": mv["verdict_if_complete"],
            "passed": f"{mv['passed']}/{mv['tallied']}",
            "untallied": mv["untallied"],
            "held": mv["held"],
            "by_task": mini_by_task(results, names),
        })
        summary["public_summary"] = mini_public_summary(mv, results)
    else:
        verdict, passed, failures = verdict_of(results)
        summary.update({"verdict": verdict, "final_success": f"{passed}/{len(results) - len(failures)}",
                        "harness_failures": failures})
    if mixed:
        note = (f"; not tallied: checker versions differ within a task ({len(mixed)} task(s)); recheck every "
                "attempt under one version (ADR-0056 decision 6 rule 1)")
        for key in ("verdict_text", "verdict"):
            if key in summary and (key == "verdict_text" or summary.get("mode") == "guard"):
                summary[key] += note
                break
    if isinstance(summary.get("public_summary"), dict):
        summary["public_summary"]["checker_versions"] = public_versions
    summary["by_language"] = by_language(attempts)
    summary["cost_usd"] = round(sum(r.get("cost_usd") or 0 for r in attempts if not r.get("reused")), 4)
    summary["attempts"] = attempts
    with open(os.path.join(out, "guard.json"), "w") as f:
        json.dump(summary, f, indent=1)
    CONSOLE.say(json.dumps(summary.get("public_summary") or {k: summary[k] for k in ("verdict", "final_success", "model")}))
    return summary


def entry(run=None):
    """`main` with every way out through the console: a refusal (`sys.exit` with a text) and
    any other exception go in full to the log, and to the console without hidden names."""
    try:
        return (run or main)()
    except SystemExit as e:
        if isinstance(e.code, str):
            say(e.code)
            return 1
        raise
    except BaseException:  # noqa: BLE001 - nothing leaves unredacted
        tb = traceback.format_exc()
        say(tb.rstrip())
        return 1


if __name__ == "__main__":
    sys.exit(entry())
