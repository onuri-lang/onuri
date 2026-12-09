#!/usr/bin/python3 -I
"""The gate mode's checker step (ADR-0056 amendment 4 item 1): check a draft's saved outputs with
its prototype Python checker. `sandbox.py` runs this as `python3 -I`, in a view of its own (no
network, `/` read-only, the grade's cgroup scope and sized `/tmp` and `/home`): the checker
bundle, this file and the outputs are the only files there. No program under test runs in it,
and no program under test ever sees the bundle or the cases.

  gate_check.py BUNDLE OUTPUTS

BUNDLE is the draft's `checker.pyz`: a zip with a top-level module `checker` (`checker.py` or
`checker.pyc`) that defines

  check(case_input, output)

`case_input` and `output` are lists of int (u32 words). It returns:
  - `None`, `True` or `(True, anything)`: the output is valid;
  - a `str` (the reason), `False` or `(False, reason)`: the output is invalid.
Anything else it returns, any exception it raises, and a check that takes more than
CASE_LIMIT_S seconds is a **fault** of the checker: a fault of the harness, never the program's.

OUTPUTS is JSON `{"cases": [{"case": K, "input": [...], "output": [...]}, ...]}`. This prints one
line on stdout, `{"results": [{"case": K, "ok": true} | {"case": K, "ok": false, "reason": R} |
{"case": K, "fault": WHY}, ...]}`; the checker's own prints go nowhere (stdout is /dev/null while
it runs). A checker that cannot be loaded makes every case a fault.
"""

import json
import os
import resource
import signal
import sys

CASE_LIMIT_S = 10
DATA_BYTES = 2 << 30
REASON_MAX = 500


class CheckTimeout(BaseException):
    pass


def on_alarm(signum, frame):
    raise CheckTimeout()


def verdict(v):
    if v is None or v is True:
        return {"ok": True}
    if v is False:
        return {"ok": False, "reason": "rejected (no reason given)"}
    if isinstance(v, str):
        return {"ok": False, "reason": v[:REASON_MAX] or "rejected (no reason given)"}
    if isinstance(v, tuple) and len(v) == 2 and isinstance(v[0], bool):
        if v[0]:
            return {"ok": True}
        return {"ok": False, "reason": str(v[1])[:REASON_MAX] if v[1] is not None else "rejected (no reason given)"}
    return {"fault": f"check returned {type(v).__name__}, not None, a bool, a str or (bool, reason)"}


def main(argv):
    bundle, path = argv[1], argv[2]
    out = os.fdopen(os.dup(1), "w")
    null = os.open(os.devnull, os.O_WRONLY)
    os.dup2(null, 1)
    sys.stdout = open(os.devnull, "w")
    resource.setrlimit(resource.RLIMIT_DATA, (DATA_BYTES, DATA_BYTES))
    with open(path) as f:
        cases = json.load(f)["cases"]
    try:
        sys.path.insert(0, bundle)
        import checker  # noqa: E402 - from the bundle
        check = checker.check
        load_fault = None
    except BaseException as e:  # noqa: BLE001 - a checker that does not load faults every case
        load_fault = f"the checker does not load: {type(e).__name__}: {e}"[:REASON_MAX]
    signal.signal(signal.SIGALRM, on_alarm)
    results = []
    for c in cases:
        k = c["case"]
        if load_fault:
            results.append({"case": k, "fault": load_fault})
            continue
        try:
            signal.setitimer(signal.ITIMER_REAL, CASE_LIMIT_S)
            try:
                v = check(list(c["input"]), list(c["output"]))
            finally:
                signal.setitimer(signal.ITIMER_REAL, 0)
            r = verdict(v)
        except CheckTimeout:
            r = {"fault": f"the check took more than {CASE_LIMIT_S} s"}
        except BaseException as e:  # noqa: BLE001 - SystemExit and the like are faults too
            r = {"fault": f"{type(e).__name__}: {e}"[:REASON_MAX]}
        results.append(dict(r, case=k))
    out.write(json.dumps({"results": results}) + "\n")
    out.flush()
    os._exit(0)


if __name__ == "__main__":
    main(sys.argv)
