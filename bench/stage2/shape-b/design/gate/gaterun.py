"""Gate runner for ADR-0056 cold solves (prototype). Packaged with a checker and a case set as a
bytecode-only zipapp outside the solver's directory.

  <bundle>.pyz rounds DIR   grade DIR/solution on the visible cases; counts rounds (5) per DIR
  <bundle>.pyz final DIR    grade on every case (for the coordinator); prints a JSON summary
  <bundle>.pyz status DIR   rounds used so far

The program is `DIR/solution/main.py` (other modules of `solution/` importable), run as the
pilot runs Python: a `host` module with input_len/input/output, the input as words, at most 256
output words, each a u32. Each case runs in a fresh temp copy of `solution/`, 10 s wall.
"""

import hashlib
import json
import os
import shutil
import subprocess
import sys
import tempfile
import zipfile
import zlib

ROUNDS = 5
CASE_TIMEOUT = 10

SHIM = r'''
import os, sys, types
inp = [int(a) for a in sys.argv[2:]]
outpath = sys.argv[1]
sys.argv = ["main.py"]
res = []
def input_len(): return len(inp)
def input(i):
    if type(i) is not int or not 0 <= i < len(inp):
        raise IndexError(f"input({i!r}) is out of range (len {len(inp)})")
    return inp[i]
def output(v):
    if type(v) is not int or not 0 <= v < 2**32:
        raise ValueError(f"output: {v!r} is not a u32")
    if len(res) >= 256:
        raise ValueError("output: more than 256 words")
    res.append(v)
host = types.ModuleType("host")
for f in (input_len, input, output):
    setattr(host, f.__name__, f)
sys.modules["host"] = host
sys.path.insert(0, os.getcwd())
code = compile(open("main.py", "rb").read(), "main.py", "exec")
exec(code, {"__name__": "__main__", "__file__": "main.py", "__builtins__": __builtins__, "host": host})
with open(outpath, "w") as f:
    f.write(" ".join(map(str, res)))
'''


def bundle_data(name):
    here = os.path.dirname(os.path.abspath(__file__))
    with zipfile.ZipFile(here) as z:
        return json.loads(zlib.decompress(z.read(name)))


def run_case(soldir, words):
    with tempfile.TemporaryDirectory(prefix="gcase") as td:
        work = os.path.join(td, "w")
        shutil.copytree(soldir, work, symlinks=False)
        shim = os.path.join(td, "shim_rt.py")
        with open(shim, "w") as f:
            f.write(SHIM)
        outp = os.path.join(td, "out.txt")
        try:
            p = subprocess.run([sys.executable, "-I", shim, outp] + [str(x) for x in words],
                               cwd=work, capture_output=True, timeout=CASE_TIMEOUT, text=True)
        except subprocess.TimeoutExpired:
            return "timed out", None
        if p.returncode != 0 or not os.path.exists(outp):
            tail = (p.stderr or "").strip().splitlines()[-3:]
            return "crashed: " + " | ".join(tail), None
        txt = open(outp).read().split()
        return None, [int(x) for x in txt]


def grade(soldir, cases, check, show):
    results = []
    for i, w in enumerate(cases):
        err, out = run_case(soldir, w)
        if err is None:
            why = check(w, out)
            if why is None:
                results.append((i + 1, "pass", None))
            else:
                results.append((i + 1, "wrong output", why))
        else:
            results.append((i + 1, err, None))
    if show:
        for n, verdict, why in results:
            print(f"case {n}: {verdict}" + (f": {why}" if why else ""))
    passed = sum(1 for r in results if r[1] == "pass")
    return passed, results


def state_path(d):
    here = os.path.dirname(os.path.abspath(__file__))
    final = here.endswith("-final.pyz")
    tag = os.path.basename(here).replace("-final.pyz", ".pyz")
    sd = os.path.join(os.path.dirname(os.path.dirname(here)) if final else os.path.dirname(here), "state")
    os.makedirs(sd, exist_ok=True)
    key = hashlib.sha256((tag + ":" + os.path.realpath(d)).encode()).hexdigest()[:20]
    return os.path.join(sd, key)


def main():
    import checker  # noqa: the candidate's checker, bundled as checker.pyc
    mode, d = sys.argv[1], sys.argv[2]
    cases = bundle_data("cases.z")
    vis = cases["visible"]
    soldir = os.path.join(d, "solution")
    sp = state_path(d)
    used = int(open(sp).read()) if os.path.exists(sp) else 0
    if mode == "status":
        print(f"rounds used: {used} of {ROUNDS}")
        return
    if mode == "rounds":
        if used >= ROUNDS:
            print("no rounds left")
            return
        if not os.path.isfile(os.path.join(soldir, "main.py")):
            print("solution/main.py not found (this does not use a round)")
            return
        used += 1
        with open(sp, "w") as f:
            f.write(str(used))
        print(f"round {used} of {ROUNDS}: visible cases")
        passed, _ = grade(soldir, vis, checker.check, True)
        print(f"visible: {passed}/{len(vis)} passed")
        return
    if mode == "final":
        if not cases["hidden"]:
            print("this bundle has the visible cases only; run the final bundle")
            return
        allc = vis + cases["hidden"]
        passed, res = grade(soldir, allc, checker.check, False)
        print(json.dumps({"rounds_used": used, "cases": len(allc), "passed": passed,
                          "final_success": passed == len(allc),
                          "failed": [{"case": n, "visible": n <= len(vis), "verdict": v, "why": why}
                                     for n, v, why in res if v != "pass"]}, indent=1))
        return
    print("usage: rounds|final|status DIR")


if __name__ == "__main__":
    main()
