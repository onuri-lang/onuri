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

Usage:

  guard.py --out DIR --model MODEL --onuri ONURI_ROOT --pilot PILOT_BIN
           [--bench-hidden BENCH_HIDDEN_BIN --harness HARNESS_ROOT] [--oir OIR_BIN]
           [--lang onuri,rust,python,ts] [--probe]
           [--reuse EARLIER_DIR [--reuse-onuri-rev REV] [--reuse-harness-rev REV]]
           [--token-file FILE | --fake-agent DIR] TASK...

Each TASK is `public:<name>` (graded and prompted with `pilot`) or `hidden:<name>` (with
`bench-hidden`), a build or a maintenance task: a maintenance task is one whose prompt has the
line `**Kind:** maintenance`; its attempt starts with the starting program of its language in
`solution/` (`ONURI_ROOT/pilot/maintenance/<name>/<dir>` or
`HARNESS_ROOT/bench-hidden/maintenance/<name>/<dir>`). `--lang` takes the languages `onuri`
(the grader's `A`), `rust`, `python`, `ts`; the probe's default is all four, the old guard's
`python`. Copy the grader binaries out of the build directories first, so that the run uses
frozen graders (the sandbox mounts them read-only in the grading view only).

Before anything costs a token, the guard (1) reads the token, (2) runs `sandbox.py`'s
`preflight` for every grader and the languages of the run (#223 item 1), and refuses to start
when a grader cannot isolate its runs in a language of the run, or grades a native program
without a PID namespace, and (3) checks the attempts to reuse.

**Reuse** (`--reuse EARLIER_DIR`): attempts in EARLIER_DIR/guard.json whose task and language
are in this run are taken instead of new ones, only if (a) their grading version matches: the
task's grading inputs (its text, the grader's model of it, the language's prelude, a
maintenance task's starting program; `grading_inputs`) are the same at the revisions they were
graded with as at the current `--onuri` (and `--harness`) checkout, which must be clean there.
Records made by this script carry the revisions and the digest (`grading`); for older ones give
the revisions (`--reuse-onuri-rev`, `--reuse-harness-rev`, from the earlier run's record); and
(b) their final program, graded again now with the current grader in the grading view, gets
the recorded result (`final_ok`, and the case counts when recorded). This covers the rest of
the grader. Otherwise the guard refuses to start and names the attempts: rerun them instead
(drop `--reuse`). A reused attempt that the harness could not grade is not reused.

Each attempt goes to DIR/<task>.<language>/ and the summary to DIR/guard.json:
`attempts` (one record per attempt: `final_ok`, `failure_kind`, `harness_rounds`,
`grading`, ...), `by_language` (passes, failures, harness failures, failure kinds, harness
rounds), and in the probe `by_task` and `public_summary`.

`final_ok` null (a grade the harness could not finish, `harness_failure` says why) or a runner
error is not a result: it is never tallied, it is counted apart per language, and the verdict
is `incomplete` (ADR-0042 decision 12, ADR-0053 decision 4): grade or run it again after a fix.
`verdict_if_complete` says when the tallied attempts already decide the verdict however the
others end.

Where results go (ADR-0008 decision 2): DIR holds per-task results, hidden ones included, so
for a guard with hidden tasks DIR must be under `onuri-lang/harness`. The public record carries
only `public_summary` (the verdict, the count of tasks that can separate, per-language totals).

`--fake-agent DIR` replaces the model with a script, for testing the pipeline without tokens:
it copies DIR/<task>/<language dir>/ (else DIR/<task>/) into the attempt's `solution/` and runs
`grade` once inside the sandbox; `pilot/reference` has that layout.

Agent mode needs a `claude setup-token` token, in CLAUDE_CODE_OAUTH_TOKEN or --token-file
(see sandbox.py and README.md, "The token"); emptied after; revoke if claude.ai lists it.
"""

import argparse
import hashlib
import json
import os
import shutil
import subprocess
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
SANDBOX = os.path.join(HERE, "sandbox.py")
sys.path.insert(0, HERE)
import sandbox as sbx  # noqa: E402

BUILD_TASKS = 8
# ADR-0053 decision 1.
PROBE_TASKS = 12
PROBE_BUILD = 8
PROBE_SEPARATE = 6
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
    finish its final grade (`final_ok` null)."""
    return "error" in r or r.get("final_ok") is None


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
        verdict = f"incomplete: {'; '.join(parts)} (harness failures, not counted as failed)"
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
           "untallied": bad, "verdict_if_complete": None}
    if any(r.get("isolated") is False for r in results):
        out.update(verdict="invalid", text="invalid: an attempt was not isolated")
        return out
    if bad:
        # The two extremes bound every outcome: failures only add tasks that can separate,
        # passes only add new passes, and the verdict is monotone in both.
        ends = set()
        for ok in (True, False):
            filled = [dict({k: v for k, v in r.items() if k != "error"}, final_ok=ok) if untallied(r) else r
                      for r in results]
            s, p, n = probe_counts(filled, tasks)
            ends.add(probe_verdict_word(len(s), p, n))
        settled = ends.pop() if len(ends) == 1 else None
        out.update(verdict="incomplete", verdict_if_complete=settled,
                   text=(f"incomplete: no result for {', '.join(bad)} (harness failures, not tallied; "
                         "grade or run them again after a fix)"
                         + (f"; the others already decide: {settled}" if settled else "")))
        return out
    word = probe_verdict_word(len(sep), new_passed, new_total)
    out.update(verdict=word, text=VERDICT_TEXT[word])
    return out


def by_language(results):
    """Per language: attempts (new, reused), passes, failures, harness failures (no result:
    the grader could not finish, `harness_failures`, or the runner broke, `runner_errors`),
    failure kinds of the failures (`sandbox.FAILURE_KINDS`), and the fix rounds the harness
    could not grade (`harness_rounds`, and the attempts with any)."""
    out = {}
    for r in results:
        lang = r.get("lang", "python")
        b = out.setdefault(lang, {
            "attempts": 0, "new": 0, "reused": 0, "passed": 0, "failed": 0,
            "harness_failures": 0, "runner_errors": 0,
            "failure_kinds": {k: 0 for k in sbx.FAILURE_KINDS},
            "harness_rounds": 0, "attempts_with_harness_rounds": 0,
        })
        b["attempts"] += 1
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
    langs = by_language(results)
    return {
        "verdict": pv["verdict"],
        "verdict_if_complete": pv["verdict_if_complete"],
        "tasks_that_can_separate": f"{len(pv['can_separate'])}/{len(tasks)}",
        "new_attempts_passed": f"{pv['new_passed']}/{pv['new_total']}",
        "untallied_attempts": len(pv["untallied"]),
        "by_language": {k: {x: v[x] for x in ("attempts", "new", "reused", "passed", "failed",
                                              "harness_failures", "runner_errors", "failure_kinds",
                                              "harness_rounds")}
                        for k, v in langs.items()},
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


def check_reuse(earlier, planned, roots, graders, out_dir, revs_now, old_revs=None, regrade_fn=None):
    """The attempts of `earlier` (a guard directory) to reuse for `planned` ({(task, lang): kind}),
    as records, and the refusals. A record is reused only if the harness graded it, its
    grading version matches (`task_digest` at its revisions and now) and its final program,
    graded again now, gets the recorded result. `old_revs` gives the revisions of records that
    carry none. Returns (records, refusals)."""
    regrade_fn = regrade_fn or regrade
    with open(os.path.join(earlier, "guard.json")) as f:
        g = json.load(f)
    reused, refusals = [], []
    for r in g.get("attempts", []):
        lang = r.get("lang", "python")
        key = (r["task"], lang)
        if key not in planned:
            continue
        name = f"{r['task']}.{lang}"
        kind = planned[key]
        if untallied(r) or r.get("isolated") is not True:
            refusals.append(f"{name}: no result to reuse (final_ok {r.get('final_ok')}, isolated {r.get('isolated')})")
            continue
        rec = r.get("grading") or {}
        old = {k: rec.get(f"{k}_rev") or (old_revs or {}).get(k) for k in ("onuri", "harness")}
        try:
            then = rec.get("task_digest") or task_digest(roots, old, kind, r["task"], lang)
            now = task_digest(roots, revs_now, kind, r["task"], lang)
        except RuntimeError as e:
            refusals.append(f"{name}: no grading version to compare ({e}); give --reuse-onuri-rev/--reuse-harness-rev")
            continue
        if then != now:
            refusals.append(f"{name}: its grading inputs changed since it was graded ({old}); rerun it")
            continue
        adir = attempt_dir_of(earlier, r)
        sub = final_program(adir) if adir else None
        if not sub:
            refusals.append(f"{name}: its final program is not in {earlier}")
            continue
        copy = os.path.join(out_dir, ".reuse", name, "sub")
        shutil.rmtree(os.path.dirname(copy), ignore_errors=True)
        sbx.copy_tree(sub, copy)
        fin = {}
        if adir and os.path.exists(os.path.join(adir, "final.json")):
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


def parse_langs(spec, probe):
    langs = [x.strip() for x in (spec or ("onuri,rust,python,ts" if probe else "python")).split(",") if x.strip()]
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


def run_attempt(a, kind, name, lang, grader, prompt, maintenance, roots, grading):
    """One new attempt: lay out, run the agent (or the fake), grade. The attempt record."""
    glang = LANGS[lang][0]
    adir = f"{name}.{lang}"
    attempt = os.path.join(os.path.abspath(a.out), adir)
    base = {"task": name, "kind": kind, "lang": lang, "dir": adir, "maintenance": maintenance,
            "reused": False, "grading": grading}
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
            with open(os.path.join(attempt, "agent.json")) as f:
                agent = json.load(f)
        sandbox("final", attempt)
        with open(os.path.join(attempt, "final.json")) as f:
            fin = json.load(f)
        with open(os.path.join(attempt, "check.json")) as f:
            chk = json.load(f)
        return dict(base, **{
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
            "wall_s": round(time.time() - start, 1),
            "num_turns": agent.get("num_turns"),
            "usage": agent.get("usage"),
            "cost_usd": agent.get("total_cost_usd"),
        })
    except (Exception, SystemExit) as e:  # noqa: BLE001 - one bad attempt fails, the guard goes on
        isolated = None
        try:
            with open(os.path.join(attempt, "check.json")) as f:
                isolated = json.load(f).get("ok")
        except (OSError, ValueError):
            pass
        return dict(base, isolated=isolated, final_ok=None, first_try_ok=None,
                    error=f"{type(e).__name__}: {e}"[:500])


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
        if native and not res["fails_closed"]:
            why.append("the grader grades a native program without a PID namespace: rebuild it with "
                       "the fail-closed change (ADR-0042 decisions 12 and 13)")
        if not res["ok"] and not why:
            why.append("a preflight check failed")
        if why:
            print(json.dumps(res, indent=1), file=sys.stderr)
            sys.exit(f"preflight of {grader} failed, nothing started: {'; '.join(why)}")
    return out


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("tasks", nargs="+")
    ap.add_argument("--out", required=True)
    ap.add_argument("--model", required=True, help="the smaller model, e.g. haiku")
    ap.add_argument("--onuri", required=True, help="the onuri checkout (for `pilot prompt`)")
    ap.add_argument("--pilot", required=True)
    ap.add_argument("--bench-hidden")
    ap.add_argument("--harness", help="the onuri-lang/harness checkout (hidden tasks)")
    ap.add_argument("--oir")
    ap.add_argument("--lang", help="languages, comma-separated: onuri, rust, python, ts")
    ap.add_argument("--probe", action="store_true", help="the 4b feasibility probe (ADR-0053)")
    ap.add_argument("--reuse", help="an earlier guard directory whose attempts to reuse")
    ap.add_argument("--reuse-onuri-rev", help="onuri revision the reused attempts were graded with")
    ap.add_argument("--reuse-harness-rev", help="harness revision the reused hidden attempts were graded with")
    ap.add_argument("--max-turns", type=int, default=200)
    ap.add_argument("--fake-agent")
    ap.add_argument("--token-file")
    ap.add_argument("--allow-partial", action="store_true",
                    help="give a verdict on fewer tasks or languages than the design (testing only)")
    a = ap.parse_args()

    tasks = parse_tasks(a.tasks)
    langs = parse_langs(a.lang, a.probe)
    if any(k == "hidden" for k, _ in tasks) and not (a.bench_hidden and a.harness):
        sys.exit("hidden tasks need --bench-hidden and --harness")
    if len({n for _, n in tasks}) != len(tasks):
        sys.exit("a task is named twice")
    roots = {"onuri": os.path.abspath(a.onuri), "harness": os.path.abspath(a.harness) if a.harness else None}
    graders = {"public": os.path.realpath(a.pilot), "hidden": os.path.realpath(a.bench_hidden) if a.bench_hidden else None}

    # 1. The token, before anything else: a run without one stops here.
    if not a.fake_agent:
        tok = (open(a.token_file).read() if a.token_file else os.environ.get("CLAUDE_CODE_OAUTH_TOKEN", "")).strip()
        if not tok:
            sys.exit("no token: paste the `claude setup-token` token into --token-file (or use --fake-agent)")
        del tok

    # 2. Prompts and kinds (no tokens).
    prompts, maint = {}, {}
    for kind, name in tasks:
        for lang in langs:
            cwd = roots["onuri"] if kind == "public" else None
            p = subprocess.run([graders[kind], "prompt", name, LANGS[lang][0], "--agentic"], cwd=cwd,
                               capture_output=True, text=True)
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
    builds = sum(not maint[n] for _, n in tasks)
    if a.probe:
        if (len(tasks) != PROBE_TASKS or builds != PROBE_BUILD or sorted(langs) != sorted(LANGS)) and not a.allow_partial:
            sys.exit(f"the probe runs the {PROBE_TASKS} active tasks ({PROBE_BUILD} build, "
                     f"{PROBE_TASKS - PROBE_BUILD} maintenance) in all four languages; got {len(tasks)} "
                     f"({builds} build) in {', '.join(langs)}")
    elif (len(tasks) != BUILD_TASKS or builds != BUILD_TASKS) and not a.allow_partial:
        sys.exit(f"the guard runs all {BUILD_TASKS} build tasks; got {len(tasks)} ({builds} build)")

    # 3. Grading versions: the checkouts must be clean where they grade.
    kinds = {k for k, _ in tasks}
    revs = current_revs(roots, kinds)
    dirty = [f"{n}.{lang}: {d}" for k, n in tasks for lang in langs for d in dirty_inputs(roots, k, n, lang)]
    if dirty:
        sys.exit("grading inputs differ from the checkout's HEAD; commit or stash first:\n" + "\n".join(dirty))

    # 4. The preflight of every grader, in the languages of the run.
    first = {}
    for kind, name in tasks:
        first.setdefault(kind, name)
    preflights = run_preflights({(graders[k], t): langs for k, t in first.items()})

    # 5. Reuse.
    os.makedirs(a.out, exist_ok=True)
    planned = {(n, lang): k for k, n in tasks for lang in langs}
    reused = []
    if a.reuse:
        reused, refusals = check_reuse(a.reuse, planned, roots, graders, os.path.abspath(a.out), revs,
                                       {"onuri": a.reuse_onuri_rev, "harness": a.reuse_harness_rev})
        if refusals:
            sys.exit("refusing to reuse (nothing started):\n" + "\n".join(refusals))
        for r in reused:
            r["maintenance"] = maint[r["task"]]
            print(json.dumps({k: r.get(k) for k in ("task", "lang", "final_ok", "reused", "regrade")}), flush=True)
    done = {(r["task"], r["lang"]) for r in reused}

    # 6. The attempts.
    results = list(reused)
    for kind, name in tasks:
        for lang in langs:
            if (name, lang) in done:
                continue
            grading = {"onuri_rev": revs.get("onuri"), "harness_rev": revs.get("harness") if kind == "hidden" else None,
                       "task_digest": task_digest(roots, revs, kind, name, lang),
                       "grader_sha256": sha256_file(graders[kind])}
            r = run_attempt(a, kind, name, lang, graders[kind], prompts[(name, lang)], maint[name], roots, grading)
            results.append(r)
            print(json.dumps({k: r.get(k) for k in ("task", "lang", "final_ok", "failure_kind", "harness_failure",
                                                    "error", "cost_usd")}), flush=True)

    names = [n for _, n in tasks]
    summary = {
        "mode": "probe" if a.probe else "guard",
        "model": a.model,
        "languages": langs,
        "tasks": len(tasks),
        "mechanism": "bubblewrap namespace sandbox (bench/stage2/sandbox.py); see each check.json",
        "fake_agent": bool(a.fake_agent),
        "revisions": revs,
        "preflight": preflights,
    }
    if a.probe:
        pv = probe_verdict(results, names)
        summary.update({
            "verdict": pv["verdict"],
            "verdict_text": pv["text"],
            "verdict_if_complete": pv["verdict_if_complete"],
            "tasks_that_can_separate": f"{len(pv['can_separate'])}/{len(names)}",
            "can_separate": pv["can_separate"],
            "new_attempts_passed": f"{pv['new_passed']}/{pv['new_total']}",
            "untallied": pv["untallied"],
            "public_summary": public_summary(pv, results, names),
            "by_task": by_task(results, names),
        })
    else:
        verdict, passed, failures = verdict_of(results)
        summary.update({"verdict": verdict, "final_success": f"{passed}/{len(results) - len(failures)}",
                        "harness_failures": failures})
    summary["by_language"] = by_language(results)
    summary["cost_usd"] = round(sum(r.get("cost_usd") or 0 for r in results if not r.get("reused")), 4)
    summary["attempts"] = results
    with open(os.path.join(a.out, "guard.json"), "w") as f:
        json.dump(summary, f, indent=1)
    print(json.dumps(summary.get("public_summary") or {k: summary[k] for k in ("verdict", "final_success", "model")}))
    return 0


if __name__ == "__main__":
    sys.exit(main())
