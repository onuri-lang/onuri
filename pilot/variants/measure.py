#!/usr/bin/env python3
"""Measures the native limits of ADR-0054 decision 2 and grades the naive variants under them.

    measure.py limits [--runs 5] [--max-load 2] [--out limits.json] [--tasks a,b]
    measure.py grade TASK VARIANT LANG --limit SECS|none [--runs N] [--cases 3,88] [--max-load 2]
                     [--out f.json]

Every case runs as the grader runs it: a fresh directory with the grader's prelude, the program
under `unshare --user --pid --fork --mount-proc --kill-child`, Rust built with the grader's own
`rustc` command (no `-O`), Python as `python3 -I pilot_rt.py`, TypeScript as
`node --no-warnings --max-old-space-size=2048 pilot_rt.ts`. Inside the namespace, `spawn.c`
starts the program with `posix_spawnp` and reads its CPU time (user + system, microseconds) and
peak RSS from `wait4`.

`limits`: `S` (a submission that only returns) and `C` (the reference's largest per-case
median) for each active task and language. The runs go round-robin: each round runs every case
of a task's reference once, each followed by one `S` run of the same language, and the rounds
repeat `--runs` times. A round counts only if the 1-minute load average is below `--max-load`
before and after it; otherwise it is run again once the load has fallen. `L = S + 1000 (C - S)`
is reported unrounded and as the texts state it (rounded up, at least 1 s). `--tasks` measures
those tasks only (candidates included; `S` then runs on the first task's cases).

`grade`: VARIANT is `reference` or a directory under `pilot/variants/<task>/` (a variant is the
reference with its files put over it). The program runs under ADR-0054's case limits:
RLIMIT_CPU = SECS (soft; hard one more), RLIMIT_DATA 2 GiB (TypeScript 3 GiB), RLIMIT_STACK
8 MiB soft and hard (amendment 2), RLIMIT_FSIZE 256 MiB, no RLIMIT_AS (amendment 1), and a
case net of min(2 SECS + 30 s, what is left of the grade's 2,700 s). A grade stops at its
first failing case. With `--runs N`, each case (or each of `--cases`) runs N times round-robin
and the per-case medians are reported. With `--max-load`, a grade starts only below that 1-minute
load and is done again if the load before or after it was not below it.

**Contract tasks** (ADR-0056, shape B; `CONTRACT_TASKS`): the cases come from the task's own
test (`print_cases`) with no expected output; every output is kept and then checked by the
task's Rust checker (`check_outputs_file`), and a rejected output is `wrong_output`. A VARIANT
under `gate/` (the gate's programs) is a whole program, not files over the reference.

The cases and their expected outputs come from `interp/tests/stage2_limits.rs`
(`print_active_cases`; `CASES=<file>` reads them from a file of its output instead). Needs `cc`, `rustc`, `python3`, `node` (or `$NODE`) and `unshare`.
"""
import json
import math
import os
import resource
import secrets
import shutil
import statistics
import subprocess
import sys
import tempfile
import time

REPO = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
# Contract-graded tasks (ADR-0056): task -> the integration test that prints and checks its cases.
CONTRACT_TASKS = {"nandkv": "stage2_nandkv"}
TASKS_ACTIVE = ["minidb", "linker", "regex", "billing", "router", "transport", "sched"]
TASKS = list(TASKS_ACTIVE)
LANGS = ["rust", "python", "ts"]
EXT = {"rust": ".rs", "python": ".py", "ts": ".ts"}
EMPTY = {"rust": "fn main() {}\n", "python": "pass\n", "ts": "export {};\n"}
GIB = 1 << 30
WORK = tempfile.mkdtemp(prefix="onuri-measure-")
NODE = os.environ.get("NODE") or shutil.which("node") or "node"
ENV = dict(os.environ, PATH=os.path.dirname(os.path.abspath(NODE)) + ":" + os.environ["PATH"])


def load1():
    return float(open("/proc/loadavg").read().split()[0])


def wait_for_load(max_load):
    while load1() >= max_load:
        time.sleep(10)


def contract_cases():
    cs = {}
    for t, test in CONTRACT_TASKS.items():
        if t not in TASKS:
            continue
        out = subprocess.run(
            ["cargo", "test", "--release", "-q", "-p", "onuri-interp", "--test", test,
             "--", "--ignored", "--nocapture", "--exact", "print_cases"],
            cwd=REPO, capture_output=True, text=True, check=True).stdout
        for line in out.splitlines():
            if line.startswith("CASE "):
                c = json.loads(line[5:])
                cs.setdefault(c["task"], []).append(c)
    return cs


def contract_verdicts(task, outputs):
    """The task's checker on {case k: output words}: {k: None if accepted, else the reason}."""
    path = os.path.join(WORK, "outputs.txt")
    with open(path, "w") as f:
        for k, o in outputs.items():
            f.write(f"{k}|{' '.join(map(str, o))}\n")
    out = subprocess.run(
        ["cargo", "test", "--release", "-q", "-p", "onuri-interp", "--test", CONTRACT_TASKS[task],
         "--", "--ignored", "--nocapture", "--exact", "check_outputs_file"],
        cwd=REPO, capture_output=True, text=True, check=True, env=dict(os.environ, OUTPUTS=path)).stdout
    res = {}
    for line in out.splitlines():
        if line.startswith("VERDICT "):
            _, k, v = line.split(" ", 2)
            res[int(k)] = None if v == "ok" else v
    return res


def all_cases():
    if any(t in CONTRACT_TASKS for t in TASKS):
        cs = contract_cases()
        if all(t in CONTRACT_TASKS for t in TASKS):
            return cs
    else:
        cs = {}
    if os.environ.get("CASES"):  # a file of `print_active_cases` lines, to skip the build
        out = open(os.environ["CASES"]).read()
    else:
        env = dict(os.environ)
        if any(t not in TASKS_ACTIVE for t in TASKS):  # candidates: print them by name
            env["STAGE2_TASKS"] = ",".join(TASKS)
        out = subprocess.run(
            ["cargo", "test", "--release", "-q", "-p", "onuri-interp", "--test", "stage2_limits",
             "--", "--ignored", "--nocapture", "--exact", "print_active_cases"],
            cwd=REPO, capture_output=True, text=True, check=True, env=env).stdout
    cs = {}
    for line in out.splitlines():
        if line.startswith("CASE "):
            line = line[5:]
        if line.startswith("{"):
            c = json.loads(line)
            cs.setdefault(c["task"], []).append(c)
    return cs


def wrapper():
    exe = os.path.join(WORK, "spawn")
    subprocess.run(["cc", "-O2", "-o", exe, os.path.join(REPO, "pilot/variants/spawn.c")], check=True)
    return exe


def read_dir(d, ext):
    files = {}
    for root, _, fs in os.walk(d):
        for f in fs:
            if f.endswith(ext):
                p = os.path.join(root, f)
                files[os.path.relpath(p, d)] = open(p, "rb").read()
    return files


class Program:
    """A built submission in `lang`: the files each case gets, and the command that runs it."""

    def __init__(self, lang, files):
        self.lang = lang
        self.seen = {}  # case -> output, for a contract task
        prelude = open(os.path.join(REPO, f"pilot/{lang}/prelude{EXT[lang]}"), "rb").read()
        if lang == "rust":
            self.dir = tempfile.mkdtemp(dir=WORK)
            for n, b in files.items():
                p = os.path.join(self.dir, n)
                os.makedirs(os.path.dirname(p), exist_ok=True)
                open(p, "wb").write(b)
            src = files["main.rs"].decode().lstrip("﻿")
            open(os.path.join(self.dir, "main.rs"), "w").write(
                "#![no_main] " + src + "\nmod pilot_rt;\nuse pilot_rt::host;\n")
            open(os.path.join(self.dir, "pilot_rt.rs"), "wb").write(prelude)
            subprocess.run(["rustc", "--edition", "2021", "-A", "warnings", "-o", "main", "main.rs"],
                           cwd=self.dir, check=True, capture_output=True)
            self.files, self.cmd = {}, [os.path.join(self.dir, "main")]
        elif lang == "python":
            self.files = dict(files, **{"pilot_rt.py": prelude})
            self.cmd = ["python3", "-I", "pilot_rt.py"]
        else:
            self.files = dict(files, **{"pilot_rt.ts": prelude, "package.json": b'{"type": "module"}\n'})
            self.cmd = ["node", "--no-warnings", "--max-old-space-size=2048", "pilot_rt.ts"]

    def run(self, spawn, case, limit=None, net=600.0):
        """One case: (cpu_us, rss_kb, failure or None)."""
        d = tempfile.mkdtemp(dir=WORK)
        for n, b in self.files.items():
            p = os.path.join(d, n)
            os.makedirs(os.path.dirname(p), exist_ok=True)
            open(p, "wb").write(b)
        key = secrets.token_hex(8)
        env = dict(ENV, PILOT_OUT=os.path.join(d, "results"))
        if self.lang != "rust":
            env["PILOT_KEY"] = key
        lang = self.lang

        def limits():
            if limit is not None:
                resource.setrlimit(resource.RLIMIT_CPU, (math.ceil(limit), math.ceil(limit) + 1))
            data = (3 if lang == "ts" else 2) * GIB
            resource.setrlimit(resource.RLIMIT_DATA, (data, data))
            resource.setrlimit(resource.RLIMIT_STACK, (8 << 20, 8 << 20))
            resource.setrlimit(resource.RLIMIT_FSIZE, (256 << 20, 256 << 20))
            os.setpgrp()

        report = os.path.join(d, "cpu")
        argv = (["unshare", "--user", "--pid", "--fork", "--mount-proc", "--kill-child", spawn, report]
                + self.cmd + [str(x) for x in case["input"]])
        with open(os.path.join(d, "stderr"), "w") as err:
            p = subprocess.Popen(argv, cwd=d, env=env, stdin=subprocess.DEVNULL,
                                 stdout=subprocess.DEVNULL, stderr=err, preexec_fn=limits)
            try:
                p.wait(timeout=net)
                cut = False
            except subprocess.TimeoutExpired:
                os.killpg(p.pid, 9)
                p.wait()
                cut = True
        try:
            us, rss, status, sig = (int(x) for x in open(report).read().split())
        except (OSError, ValueError):
            us = rss = status = sig = None
        results = open(os.path.join(d, "results")).read() if os.path.exists(os.path.join(d, "results")) else ""
        shutil.rmtree(d)
        end = "end\n" if lang == "rust" else f"end {key}\n"
        if cut:
            why = "wall_net"
        elif sig in (signal_xcpu(), 9) and limit is not None:
            why = "cpu_limit"
        elif status != 0 or not results.endswith(end):
            why = f"crashed (status {status}, signal {sig})"
        else:
            lines = [ln.split() for ln in results.splitlines()]
            outs = [int(w[1]) for w in lines if w[0] == "out"]
            trace = [[w[0], int(w[1])] for w in lines if w[0] in ("out", "open", "send", "close")]
            if case["want"] is None:  # a contract task: checked later (contract_verdicts)
                self.seen[case["k"]] = outs
                why = None
            elif outs != case["want"]:
                why = "wrong_output"
            elif case["trace"] is not None and trace != case["trace"]:
                why = "wrong_trace"
            else:
                why = None
        return us, rss, why


def signal_xcpu():
    import signal
    return signal.SIGXCPU


def submission(task, variant, lang):
    ref = os.path.join(REPO, "pilot/reference", task, "a" if lang == "a" else lang)
    files = read_dir(ref, EXT[lang])
    if variant.startswith("gate/"):  # a gate program: a whole program of its own
        return read_dir(os.path.join(REPO, "pilot/variants", task, variant, lang), EXT[lang])
    if variant != "reference":
        files.update(read_dir(os.path.join(REPO, "pilot/variants", task, variant, lang), EXT[lang]))
    return files


def limits_cmd(runs, max_load, out):
    spawn, cs = wrapper(), all_cases()
    res = {"host": os.uname().nodename, "start": time.strftime("%Y-%m-%dT%H:%M:%S%z"),
           "runs": runs, "max_load": max_load, "S": {}, "tasks": {t: {} for t in TASKS}, "rounds": []}
    for lang in LANGS:
        empty = Program(lang, {f"main{EXT[lang]}": EMPTY[lang].encode()})
        s_cases = cs["regex" if "regex" in TASKS else TASKS[0]]
        s_samples, s_i = [], 0
        for t in TASKS:
            prog = Program(lang, submission(t, "reference", lang))
            per = [[] for _ in cs[t]]
            rss = [0] * len(cs[t])
            r = 0
            while r < runs:
                wait_for_load(max_load)
                before = load1()
                c_round, s_round = [], []
                for k, case in enumerate(cs[t]):
                    us, m, why = prog.run(spawn, case)
                    if why:
                        sys.exit(f"{t} {lang} reference failed case {k}: {why}")
                    c_round.append((us, m))
                    us, _, _ = empty.run(spawn, s_cases[(s_i + k) % len(s_cases)])
                    s_round.append(us)
                after = load1()
                ok = before < max_load and after < max_load
                res["rounds"].append({"task": t, "lang": lang, "round": r, "load_before": before,
                                      "load_after": after, "kept": ok})
                print(f"{t} {lang} round {r}: load {before} -> {after} {'kept' if ok else 'redone'}",
                      file=sys.stderr)
                if not ok:
                    continue
                for k, (us, m) in enumerate(c_round):
                    per[k].append(us)
                    rss[k] = max(rss[k], m)
                s_samples += s_round
                s_i += len(cs[t])
                r += 1
            if t in CONTRACT_TASKS:
                bad = {k: v for k, v in contract_verdicts(t, prog.seen).items() if v}
                if bad or len(prog.seen) != len(cs[t]):
                    sys.exit(f"{t} {lang} reference rejected by the checker: {bad}")
            med = [statistics.median(x) for x in per]
            c = max(med)
            res["tasks"][t][lang] = {"C_us": c, "C_case": med.index(c), "per_case_us": med,
                                     "peak_rss_kb": max(rss)}
        res["S"][lang] = {"S_us": statistics.median(s_samples), "samples": len(s_samples),
                          "lowest_us": min(s_samples), "highest_us": max(s_samples)}
    for t in TASKS:
        for lang in LANGS:
            row, s = res["tasks"][t][lang], res["S"][lang]["S_us"]
            row["L_unrounded_s"] = (s + 1000 * (row["C_us"] - s)) / 1e6
            row["L_s"] = max(1, math.ceil(row["L_unrounded_s"]))
    res["end"] = time.strftime("%Y-%m-%dT%H:%M:%S%z")
    json.dump(res, open(out, "w"), indent=1)
    print(json.dumps({"S_us": {l: res["S"][l]["S_us"] for l in LANGS},
                      "L": {t: {l: [round(res["tasks"][t][l]["L_unrounded_s"], 3),
                                    res["tasks"][t][l]["L_s"]] for l in LANGS} for t in TASKS}}, indent=1))


def grade_cmd(task, variant, lang, limit, runs, only, out, max_load=None):
    """Grade once; with `max_load`, wait until the load is below it, and grade again while the
    load before or after the grade is not below it."""
    while True:
        if max_load is not None:
            wait_for_load(max_load)
        res = grade_once(task, variant, lang, limit, runs, only)
        if max_load is None or (res["load_start"] < max_load and res["load_end"] < max_load):
            break
        print(f"load {res['load_start']} -> {res['load_end']}: grading again", file=sys.stderr)
    if out:
        json.dump(res, open(out, "w"), indent=1)
    # The stdout line is a full record too: it keeps the per-case times (amendment 7).
    print(json.dumps(res))


def grade_once(task, variant, lang, limit, runs, only):
    spawn, cs = wrapper(), all_cases()[task]
    prog = Program(lang, submission(task, variant, lang))
    picked = [c for c in cs if only is None or c["k"] in only]
    res = {"task": task, "variant": variant, "lang": lang, "limit_s": limit,
           "load_start": load1(), "start": time.strftime("%Y-%m-%dT%H:%M:%S%z")}
    if runs > 1:
        per = {c["k"]: [] for c in picked}
        fails = []
        for _ in range(runs):
            for c in picked:
                us, _, why = prog.run(spawn, c, limit, 2 * (limit or 300) + 30)
                per[c["k"]].append(us)
                if why:
                    fails.append([c["k"], why])
        res.update(per_case_median_us={k: statistics.median(v) for k, v in per.items()},
                   per_case_us=per, failures=fails)
    else:
        start, passed, cpu, failure = time.monotonic(), 0, [], None
        for c in picked:
            left = 2700 - (time.monotonic() - start)
            if left <= 0:
                failure = [c["k"], "wall_net"]
                break
            us, _, why = prog.run(spawn, c, limit, min(2 * (limit or 300) + 30, left))
            cpu.append(us or 0)
            if why:
                failure = [c["k"], why]
                break
            passed += 1
        if task in CONTRACT_TASKS and prog.seen:
            verdicts = contract_verdicts(task, prog.seen)
            first = next((k for k in sorted(verdicts) if verdicts[k]), None)
            if first is not None:
                passed = sum(1 for k in verdicts if k < first)
                failure = [first, "wrong_output: " + verdicts[first]]
        # The per-case times are kept in the record, on stdout and in `--out` alike (a reference's
        # grade run is a draw of `L`, ADR-0054 amendment 7, whose per-case records are committed).
        res.update(passed=passed, total=len(picked), failure=failure, max_case_cpu_us=max(cpu or [0]),
                   per_case_cpu_us={c["k"]: us for c, us in zip(picked, cpu)},
                   grade_wall_s=round(time.monotonic() - start, 1))
    res["load_end"] = load1()
    return res


def main():
    a = sys.argv[1:]
    opt = {a[i]: a[i + 1] for i in range(len(a)) if a[i].startswith("--") and i + 1 < len(a)}
    try:
        if "--tasks" in opt:
            TASKS[:] = opt["--tasks"].split(",")
        if a and a[0] == "limits":
            limits_cmd(int(opt.get("--runs", 5)), float(opt.get("--max-load", 2)),
                       opt.get("--out", "limits.json"))
        elif a and a[0] == "grade" and len(a) >= 4:
            if a[1] not in TASKS:  # a candidate task
                TASKS[:] = [a[1]]
            lim = opt.get("--limit", "none")
            only = [int(x) for x in opt["--cases"].split(",")] if "--cases" in opt else None
            grade_cmd(a[1], a[2], a[3], None if lim == "none" else float(lim),
                      int(opt.get("--runs", 1)), only, opt.get("--out"),
                      float(opt["--max-load"]) if "--max-load" in opt else None)
        else:
            sys.exit(__doc__)
    finally:
        shutil.rmtree(WORK, ignore_errors=True)


if __name__ == "__main__":
    main()
