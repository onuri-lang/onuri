#!/usr/bin/env python3
"""The ceiling and floor guard of the stage-2 benchmark (ADR-0010 decision 5).

It runs first, before the pilot. The smaller model writes Python for all 8 build tasks, once
each, with fix rounds, each attempt in its own sandbox (`sandbox.py`):

- 8/8 final success: **ceiling**. The tasks are made harder and the guard runs again.
- 0/8 final success: **floor**. The tasks are made easier and the guard runs again.
- otherwise: **proceed** to the pilot.

Usage:

  guard.py --out DIR --model MODEL --onuri ONURI_ROOT --pilot PILOT_BIN \\
           [--bench-hidden BENCH_HIDDEN_BIN] [--oir OIR_BIN] TASK...

Each TASK is `public:<name>` (graded and prompted with `pilot`) or `hidden:<name>` (with
`bench-hidden`). Copy the grader binaries out of the build directories first, so that the run
uses frozen graders (the sandbox mounts them read-only in the grading view only).

The prompt is `<grader> prompt <task> python --agentic`, made outside the sandbox. Each
attempt goes to DIR/<task>/ and the summary to DIR/guard.json.

Where results go (ADR-0008 decision 2): DIR holds per-task results, hidden ones included, so
for a guard with hidden tasks DIR must be under `onuri-lang/harness`
(`bench-hidden/results/<date>/guard/`). The public record carries only the verdict and the
count (for example "proceed, 5/8").

`--fake-agent DIR` replaces the model with a script, for testing the pipeline without tokens:
it copies DIR/<task>/ into the attempt's `solution/` and runs `grade` once inside the sandbox.

Agent mode needs a `claude setup-token` token, in CLAUDE_CODE_OAUTH_TOKEN or --token-file
(see sandbox.py and README.md, "The token"); emptied after; revoke if claude.ai lists it.
"""

import argparse
import json
import os
import shutil
import subprocess
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
SANDBOX = os.path.join(HERE, "sandbox.py")
BUILD_TASKS = 8


def sandbox(*args, check=True):
    p = subprocess.run([sys.executable, SANDBOX, *args], capture_output=True, text=True)
    if check and p.returncode not in (0, 1):
        sys.exit(f"sandbox.py {args[0]} failed ({p.returncode}): {p.stderr.strip()}")
    return p


def verdict_of(results):
    """The guard's verdict on the attempts' `results`, the attempts that passed, and the tasks
    whose attempt is a harness failure.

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


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("tasks", nargs="+")
    ap.add_argument("--out", required=True)
    ap.add_argument("--model", required=True, help="the smaller model, e.g. haiku")
    ap.add_argument("--onuri", required=True, help="the onuri checkout (for `pilot prompt`)")
    ap.add_argument("--pilot", required=True)
    ap.add_argument("--bench-hidden")
    ap.add_argument("--oir")
    ap.add_argument("--fake-agent")
    ap.add_argument("--token-file")
    ap.add_argument("--allow-partial", action="store_true",
                    help="give a verdict with fewer than 8 tasks (testing only)")
    a = ap.parse_args()

    tasks = []
    for t in a.tasks:
        kind, _, name = t.partition(":")
        if kind not in ("public", "hidden") or not name:
            sys.exit(f"task `{t}`: write public:<name> or hidden:<name>")
        if kind == "hidden" and not a.bench_hidden:
            sys.exit("hidden tasks need --bench-hidden")
        tasks.append((kind, name))
    if len(tasks) != BUILD_TASKS and not a.allow_partial:
        sys.exit(f"the guard runs all {BUILD_TASKS} build tasks; got {len(tasks)}")

    os.makedirs(a.out, exist_ok=True)
    results = []
    for kind, name in tasks:
        grader = os.path.realpath(a.pilot if kind == "public" else a.bench_hidden)
        cwd = a.onuri if kind == "public" else None
        p = subprocess.run([grader, "prompt", name, "python", "--agentic"], cwd=cwd,
                           capture_output=True, text=True)
        if p.returncode != 0:
            sys.exit(f"{name}: no prompt: {p.stderr.strip()}")
        attempt = os.path.join(os.path.abspath(a.out), name)
        if os.path.exists(attempt):
            sys.exit(f"{attempt} exists; use a fresh --out")
        prompt_file = os.path.join(os.path.abspath(a.out), f".{name}.prompt.md")
        with open(prompt_file, "w") as f:
            f.write(p.stdout)
        try:
            new = ["new", attempt, "--task", name, "--lang", "python", "--grader", grader,
                   "--prompt", prompt_file]
            if a.oir:
                new += ["--tool", a.oir]
            sandbox(*new)
            os.unlink(prompt_file)
            start = time.time()
            if a.fake_agent:
                shutil.rmtree(os.path.join(attempt, "work", "solution"))
                shutil.copytree(os.path.join(a.fake_agent, name), os.path.join(attempt, "work", "solution"))
                run = sandbox("exec", attempt, "--", "/opt/bin/grade")
                agent = {"fake": True, "grade_stdout": run.stdout.strip()}
            else:
                extra = ["--token-file", a.token_file] if a.token_file else []
                run = sandbox("agent", attempt, "--model", a.model, *extra)
                with open(os.path.join(attempt, "agent.json")) as f:
                    agent = json.load(f)
            sandbox("final", attempt)
            with open(os.path.join(attempt, "final.json")) as f:
                fin = json.load(f)
            with open(os.path.join(attempt, "check.json")) as f:
                chk = json.load(f)
            r = {
                "task": name,
                "kind": kind,
                "isolated": chk.get("ok"),
                "final_ok": fin["final_ok"],
                "first_try_ok": fin["first_try_ok"],
                "rounds_used": fin["rounds_used"],
                "rounds_to_pass": fin["rounds_to_pass"],
                "harness_failure": fin.get("harness_failure"),
                "wall_s": round(time.time() - start, 1),
                "usage": agent.get("usage"),
                "cost_usd": agent.get("total_cost_usd"),
            }
        except (Exception, SystemExit) as e:  # noqa: BLE001 - one bad attempt fails, the guard goes on
            isolated = None
            try:
                with open(os.path.join(attempt, "check.json")) as f:
                    isolated = json.load(f).get("ok")
            except (OSError, ValueError):
                pass
            r = {"task": name, "kind": kind, "isolated": isolated, "final_ok": None,
                 "first_try_ok": None, "error": f"{type(e).__name__}: {e}"[:500]}
        results.append(r)
        print(json.dumps(r), flush=True)

    verdict, passed, failures = verdict_of(results)
    summary = {
        "verdict": verdict,
        "final_success": f"{passed}/{len(results) - len(failures)}",
        "harness_failures": failures,
        "model": a.model,
        "mechanism": "bubblewrap namespace sandbox (bench/stage2/sandbox.py); see each check.json",
        "fake_agent": bool(a.fake_agent),
        "attempts": results,
    }
    with open(os.path.join(a.out, "guard.json"), "w") as f:
        json.dump(summary, f, indent=1)
    print(json.dumps({k: summary[k] for k in ("verdict", "final_success", "model")}))
    return 0


if __name__ == "__main__":
    sys.exit(main())
