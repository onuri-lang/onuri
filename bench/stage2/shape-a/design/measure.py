#!/usr/bin/env python3
"""Measure a shape-A design prototype: CPU seconds (user + system, from wait4) of each form on
each case, single-threaded, one process at a time, optionally under RLIMIT_CPU.

Usage:
  measure.py CONFIG.json OUT.json

CONFIG: {"langs": {"python": ["python3", "x.py"], ...},       # argv prefix; the form is appended
         "empty": {"python": ["python3", "-c", "pass"], ...}, # the S program per language
         "cases": {"heavy-1": "path/to/words.txt", ...},
         "runs": [["ref", "heavy-1", 3, 0], ["naive", "medium-1", 1, 600], ...]}
         # each run: form, case, repetitions, CPU limit in s (0 = none)
Writes per (language, form, case): every CPU time, the median, the status (ok, killed by
SIGXCPU/SIGKILL, error), and an output digest, so that forms can be checked to agree.
The load average is recorded before every run.
"""
import hashlib
import json
import os
import resource
import signal
import statistics
import subprocess
import sys
import time


def run(argv, data, limit):
    def pre():
        if limit:
            resource.setrlimit(resource.RLIMIT_CPU, (limit, limit + 1))

    p = subprocess.Popen(argv, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                         stderr=subprocess.DEVNULL, preexec_fn=pre)
    p.stdin.write(data)
    p.stdin.close()
    out = p.stdout.read()
    _, st, ru = os.wait4(p.pid, 0)
    p.returncode = 0
    cpu = ru.ru_utime + ru.ru_stime
    if os.WIFSIGNALED(st):
        sig = os.WTERMSIG(st)
        status = "killed:" + signal.Signals(sig).name
    else:
        status = "ok" if os.WEXITSTATUS(st) == 0 else f"exit:{os.WEXITSTATUS(st)}"
    return cpu, status, hashlib.sha256(out).hexdigest()[:16]


def main():
    cfg = json.load(open(sys.argv[1]))
    res = {"host_load_start": os.getloadavg()[0], "S": {}, "runs": []}
    for lang, argv in cfg["empty"].items():
        ts = [run(argv, b"", 0)[0] for _ in range(5)]
        res["S"][lang] = {"median": statistics.median(ts), "all": ts}
        print(f"S {lang}: {statistics.median(ts) * 1000:.3f} ms", flush=True)
    for form, case, reps, limit in cfg["runs"]:
        data = open(cfg["cases"][case], "rb").read()
        for lang, argv in cfg["langs"].items():
            ts, sts, dg = [], [], set()
            for _ in range(reps):
                load = os.getloadavg()[0]
                cpu, st, d = run(argv + [form], data, limit)
                ts.append(cpu)
                sts.append(st)
                dg.add(d)
            row = {"lang": lang, "form": form, "case": case, "limit": limit, "cpu": ts,
                   "median": statistics.median(ts), "status": sts, "digest": sorted(dg),
                   "load": load, "at": time.strftime("%H:%M:%S")}
            res["runs"].append(row)
            print(f"{form:6} {case:10} {lang:7} {statistics.median(ts):10.4f} s {sts[0]} {sorted(dg)}",
                  flush=True)
            json.dump(res, open(sys.argv[2], "w"), indent=1)
    json.dump(res, open(sys.argv[2], "w"), indent=1)


if __name__ == "__main__":
    main()
