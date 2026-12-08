"""The gate's case set for `nandkv`. Writes nand-cases.json and nand-examples.json."""
import json, sys
sys.path.insert(0, __file__.rsplit("/", 1)[0])
from nand_gen import gen
from nand_ref import run, Stuck
from nand_check import check
from nand_brute import valid
from nand_fuzz import MISTAKES

VISIBLE = [
    [3,2,1,2, 1,1,10, 1,2,20, 3,1, 1,1,11, 3,1, 3,3],
    [3,2,2,3, 1,1,5, 4, 2,1, 6,1,1, 3,1, 5,1, 2,1],
    [3,2,2,3, 1,1,1, 1,1,2, 1,1,3, 1,1,4, 1,1,5, 1,1,6, 3,1],
]
HAND = [
    [3,2,1,2] + [1,1,0, 1,8,0, 2,8] * 6 + [3,1, 3,8],                # tombstones come and go
    [4,2,1,3, 1,1,1, 1,2,2, 1,3,3] + [1,4,9] * 14 + [3,1, 3,2, 3,3],  # cold data, small wear gap
    [4,2,2,2, 1,1,1, 4, 1,1,2, 4, 1,1,3, 2,1, 6,1,1, 6,2,1, 5,1, 1,1,4, 1,1,5, 6,2,1, 3,1],
    [3,3,1,1] + [1,1,0, 1,2,0] * 8 + [3,1, 3,2],                     # one action per command
    [5,2,1,8, 4] + [1,1,1, 1,2,2, 2,1, 2,2] * 5 + [6,1,1, 3,1],      # deletes under a snapshot of nothing
]

def feats(w):
    o = run(w); f = set()
    for m in MISTAKES:
        try:
            if check(w, run(w, (m,))): f.add(m)
        except Exception:
            f.add(m)
    return f

def main():
    for w in VISIBLE + HAND:
        o = run(w)
        assert check(w, o) is None and valid(w, o), w
    want = {m: 8 for m in MISTAKES}
    got = {m: 0 for m in MISTAKES}
    out = []
    seed = 700000
    while len(out) < 32 and seed < 760000:
        seed += 1
        w = gen(seed, 40 + seed % 30, small=False)
        if w is None:
            continue
        f = feats(w)
        if all(got[x] >= want[x] for x in want):
            if len(out) >= 24: break
        if not any(got[x] < want[x] for x in f) and len(out) >= 24:
            continue
        if not f:
            continue
        for x in f: got[x] += 1
        out.append(w)
    print("generated", len(out), "coverage", got, file=sys.stderr)
    hidden = HAND + out
    json.dump({"visible": VISIBLE, "hidden": hidden}, open("nand-cases.json", "w"))
    allc = VISIBLE + hidden
    for m in MISTAKES:
        vis = hid = 0
        for i, w in enumerate(allc):
            try: bad = check(w, run(w, (m,))) is not None
            except Exception: bad = True
            if bad:
                if i < 3: vis += 1
                else: hid += 1
        print(m, "fails on visible", vis, "hidden", hid, "of", len(hidden), file=sys.stderr)
    ex = [[w, run(w), ""] for w in VISIBLE]
    json.dump(ex, open("nand-examples.json", "w"))
    for e in ex: print(e[1], file=sys.stderr)

main()
