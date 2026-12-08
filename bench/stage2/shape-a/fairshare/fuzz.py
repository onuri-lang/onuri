#!/usr/bin/env python3
"""Differential fuzzing of `fairshare` (ADR-0020 decision 1, ADR-0055 decision 2).

    cargo test --release -p onuri-interp --test stage2_fairshare -- --ignored --nocapture \
        --exact print_fuzz_cases > cases.txt          # FUZZ_N=10000 seeded cases, any shape
    fuzz.py cases.txt [--jobs 3] [--langs rust,python,ts] [--variant naive|half|drain]
            [--shapes Small,ShortSpanLarge] [--first N]

The cases come from the grader's model (`interp/src/stage2/fairshare.rs`, `fuzz_case`): small,
short-span large and heavy cases in the ratio 13 : 6 : 1, each with the model's output. This
script checks, against that output:
- the design's model (`../design/fairshare_full.py`, form `ref`) on every case, and its
  tick-by-tick form `naive` on every small case;
- the Rust, Python and TypeScript references, each case run as the grader runs it
  (`pilot/variants/measure.py`'s `Program`: the prelude, `unshare`, the grader's `rustc`).
The Onuri reference runs in `stage2_fairshare.rs` `onuri_on_cases` (`CASES=cases.txt`).
With `--variant`, the native variant of `pilot/variants/fairshare/` runs instead of the
reference (and the design's model is skipped); `--shapes` and `--first` pick the cases (the
naive and half variants end only on small cases, `drain` also on short-span ones).
Prints one JSON line per checker and exits non-zero on any divergence.
"""
import concurrent.futures
import importlib.util
import json
import os
import shutil
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.abspath(os.path.join(HERE, "..", "..", "..", ".."))
sys.path.insert(0, os.path.join(HERE, "..", "design"))
import fairshare_full as FF  # noqa: E402


def load_measure():
    spec = importlib.util.spec_from_file_location(
        "measure", os.path.join(REPO, "pilot/variants/measure.py"))
    m = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(m)
    return m


def read_cases(path):
    out = []
    for line in open(path):
        if line.startswith("CASE "):
            out.append(json.loads(line[5:]))
    return out


def design(cases):
    """The design's model on every case, with the coverage it sees (as `xcheck_fairshare.py`)."""
    bad, naive = 0, 0
    status, opcodes = {}, {}
    jumps = kept = held_end = trunc = 0
    for c in cases:
        r, _ = FF.execute(c["input"], "ref")
        bad += r != c["want"]
        L = FF.execute.last
        jumps += getattr(L, "jumps", 0) > 0
        kept += getattr(L, "kept", 0) > 0
        held_end += L.held
        for op, st in L.trace:
            status[st] = status.get(st, 0) + 1
            key = str(op) if 1 <= op <= 6 else "other"
            opcodes[key] = opcodes.get(key, 0) + 1
        trunc += bool(L.trace) and L.trace[-1][1] == 1
        if c["shape"] == "Small":
            naive += 1
            bad += FF.execute(c["input"], "naive")[0] != c["want"]
    print(json.dumps({"checker": "design fairshare_full.py", "cases": len(cases),
                      "naive_on_small": naive, "divergences": bad}))
    print(json.dumps({"coverage": {
        "statuses": dict(sorted(status.items())),
        "opcodes": dict(sorted(opcodes.items())),
        "cases_with_whole_passes": jumps, "cases_with_a_turn_kept_across_a_class_switch": kept,
        "cases_held_at_the_end": held_end, "cases_ending_in_error_1": trunc}}))
    return bad


def native(m, lang, cases, jobs, variant="reference"):
    spawn = m.wrapper()
    prog = m.Program(lang, m.submission("fairshare", variant, lang))

    def one(c):
        _, _, why = prog.run(spawn, c, limit=60)
        return c["k"], why

    bad = []
    with concurrent.futures.ThreadPoolExecutor(jobs) as ex:
        for k, why in ex.map(one, cases):
            if why:
                bad.append([k, why])
    print(json.dumps({"checker": f"{lang} {variant}", "cases": len(cases),
                      "divergences": len(bad), "first": bad[:5]}))
    return len(bad)


def main():
    a = sys.argv[1:]
    if not a:
        sys.exit(__doc__)
    opt = {a[i]: a[i + 1] for i in range(len(a)) if a[i].startswith("--") and i + 1 < len(a)}
    cases = read_cases(a[0])
    if "--shapes" in opt:
        cases = [c for c in cases if c["shape"] in opt["--shapes"].split(",")]
    if "--first" in opt:
        cases = cases[:int(opt["--first"])]
    variant = opt.get("--variant", "reference")
    shapes = {}
    for c in cases:
        shapes[c["shape"]] = shapes.get(c["shape"], 0) + 1
    print(json.dumps({"cases": len(cases), "shapes": shapes}), flush=True)
    bad = design(cases) if variant == "reference" else 0
    m = load_measure()
    try:
        for lang in [x for x in opt.get("--langs", "rust,python,ts").split(",") if x != "none"]:
            bad += native(m, lang, cases, int(opt.get("--jobs", 3)), variant)
    finally:
        shutil.rmtree(m.WORK, ignore_errors=True)
    sys.exit(1 if bad else 0)


if __name__ == "__main__":
    main()
