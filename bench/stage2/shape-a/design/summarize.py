#!/usr/bin/env python3
"""Summarise a shape-A prototype measurement against ADR-0055's two bars.

Usage: summarize.py WORK.json RESULTS.json [RESULTS.json ...]   (S is read from the last one)

WORK: {"rate_case": "medium-1",
       "work": {"medium-1": {"naive": N, "half": H}, "heavy32-1": {...}, ...},
       "heavy": ["heavy32-1", ...]}
  where N and H are the loop turns of each form on the case (ticks, turns, steps), computed
  exactly from the case.

For each language:
- S: the median CPU time of the empty program; C: the largest median CPU time of `ref` over the
  heavy cases; L (this prototype's) = the smallest grid value >= 3.44 x (S + 1000 (C - S));
- the rate of each slow form: its CPU seconds per loop turn on the rate case (a run that ended);
- its predicted CPU on each heavy case = turns x rate, against the worst case 5 x L = 2,500 s
  and against this prototype's 5 x L;
- the capped heavy runs (killed or not) as measured.
Onuri: the loop turns are a lower bound on steps (every loop turn costs at least 1 step).
"""
import json
import sys

GRID = [1, 2, 5, 10, 20, 50, 100, 200, 500]
G = 1_600_000_000


def grid(x):
    for g in GRID:
        if g >= x:
            return g
    return None  # above 500 s: back to the decision agent


def main():
    work = json.load(open(sys.argv[1]))
    S, runs = {}, []
    for p in sys.argv[2:]:
        r = json.load(open(p))
        runs += r["runs"]
    # S comes from the last results file only: the one measured with each runtime's empty
    # program run the same way as the references (TypeScript: an empty .ts file).
    for lang, v in json.load(open(sys.argv[-1]))["S"].items():
        S.setdefault(lang, []).append(v["median"])
    langs = sorted({r["lang"] for r in runs})
    heavy = work["heavy"]
    print("| Language | S (ms) | C (ms) | L of this prototype | 5 x L | naive s/turn | half s/turn |"
          " naive predicted CPU per heavy case | half predicted | worst-case 5 x L | margin (naive / 2,500 s) |")
    print("|---|---|---|---|---|---|---|---|---|---|---|")
    for lang in langs:
        s = min(S[lang])  # the smallest S: the larger L, the conservative direction
        cs = [r["median"] for r in runs if r["lang"] == lang and r["form"] == "ref" and r["case"] in heavy]
        c = max(cs)
        raw = 3.44 * (s + 1000 * (c - s))
        L = grid(raw)
        rate = {}
        for form in ("naive", "half"):
            rr = [r for r in runs if r["lang"] == lang and r["form"] == form
                  and r["case"] == work["rate_case"]]
            if rr:
                r = rr[-1]
                turns = work["work"][work["rate_case"]][form]
                # a killed run gives a lower bound on the time per turn
                rate[form] = (r["median"] / turns, r["status"][0] != "ok")
        pred = {}
        for form in ("naive", "half"):
            if form in rate:
                pred[form] = min(work["work"][h][form] for h in heavy) * rate[form][0]
        fmt = lambda x: f"{x:.3g}"
        print(f"| {lang} | {s * 1000:.1f} | {c * 1000:.1f} | {L} s (3.44 x {raw / 3.44:.3g} = {raw:.3g}) | {5 * L} s | "
              f"{fmt(rate['naive'][0]) if 'naive' in rate else '-'}{' (lower bound)' if rate.get('naive', (0, 0))[1] else ''} | "
              f"{fmt(rate['half'][0]) if 'half' in rate else '-'}{' (lower bound)' if rate.get('half', (0, 0))[1] else ''} | "
              f"{fmt(pred.get('naive', 0))} s | {fmt(pred.get('half', 0))} s | 2,500 s | "
              f"{fmt(pred.get('naive', 0) / 2500)}x |")
    print()
    print("Capped heavy runs (RLIMIT_CPU):")
    for r in runs:
        if r["form"] in ("naive", "half") and r["case"] in heavy:
            print(f"- {r['lang']} {r['form']} {r['case']}: {r['median']:.1f} s CPU, {r['status'][0]} (limit {r['limit']} s)")
    print()
    for h in heavy:
        n = work["work"][h]["naive"]
        print(f"Onuri, {h}: naive >= {n:.3g} steps (one per loop turn at least): {n / (5 * G):.3g} x the 8e9 bar on this case alone")


if __name__ == "__main__":
    main()
