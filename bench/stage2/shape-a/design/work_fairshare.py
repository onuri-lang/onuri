#!/usr/bin/env python3
"""Loop turns of the naive and half forms on each measured case, computed exactly from the case
(naive: one turn per tick up to the last finish; half: one per turn, Σ ceil(size / weight),
plus at most one per arrival for a turn cut by an arrival and one per idle stretch).
Writes work-fairshare.json for summarize.py."""
import json
import fairshare as F

out = {"rate_case": "medium-1", "heavy": ["heavy32-1", "heavy32-2", "heavy32-3"], "work": {}}
for c in ["medium-1", "heavy32-1", "heavy32-2", "heavy32-3"]:
    fl = F.parse([int(x) for x in open(f"cases/fairshare-{c}.txt").read().split()])
    done = F.solve_ref(fl)
    out["work"][c] = {"naive": max(done), "half": sum(-(-s // w) for _, w, s in fl)}
json.dump(out, open("work-fairshare.json", "w"), indent=1)
print(out)
