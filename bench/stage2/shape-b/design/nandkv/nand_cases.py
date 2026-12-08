"""The case set for `nandkv` after ADR-0056 amendment 2 (the re-gate). Writes nand-cases.json,
nand-examples.json and nand-cases-meta.json. (The gate-2 set is kept as nand-cases-gate2.json.)

The set is chosen by parameters only:
- the 3 visible cases and the 5 hand-written hidden cases of gate 2 (unchanged);
- NFAM cases from the family profile (P 3-4, M <= S + 1, more SNAPs), taken in seed order and
  kept when they are family members by nand_family's pinned predicate (design G erases a page
  while a snapshot is live);
- NGEN cases from the general profile, taken in seed order.
Every generated case is admitted by amendment 2 item 2: designs G and O both solve it and both
outputs fit 192 words (FAM_CAP for a family case if the family cannot meet 192; not needed so far).
No program's pass or fail is used to choose a case.

usage: nand_cases.py [check]   (check: rebuild in memory and compare with the files)"""
import json
import sys

sys.path.insert(0, __file__.rsplit("/", 1)[0])
from nand_gen import gen3  # noqa: E402
from nand_ref import run  # noqa: E402
import nand_ref_o  # noqa: E402
from nand_check import check  # noqa: E402
from nand_brute import valid  # noqa: E402
from nand_fuzz import MISTAKES  # noqa: E402
from nand_family import why  # noqa: E402

CAP = 192
FAM_CAP = 224
VISIBLE = [
    [3,2,1,2, 1,1,10, 1,2,20, 3,1, 1,1,11, 3,1, 3,3],
    [3,2,2,3, 1,1,5, 4, 2,1, 6,1,1, 3,1, 5,1, 2,1],
    [3,2,2,3, 1,1,1, 1,1,2, 1,1,3, 1,1,4, 1,1,5, 1,1,6, 3,1],
]
# One line per visible case for the text's examples (gate 2's, unchanged).
EXAMPLE_NOTES = [
    "every command uses no chip action; the PUTs fill slots 0, 1 and 2, and each GET names the slot of the key's current version.",
    "the snapshot keeps the first PUT's record (slot 0); the DEL must write a delete record (slot 1), because that value record stays on the chip; the second DEL writes another one (slot 2): the key's older record is still on the chip.",
    "page 0 holds only old versions by the fourth PUT, so the program erases it first (`1 2 0`, one ERASE of page 0); likewise page 1 before the sixth PUT. Erase counts end 1 1 0: a wear gap of 1.",
]
HAND = [
    [3,2,1,2] + [1,1,0, 1,8,0, 2,8] * 6 + [3,1, 3,8],                # tombstones come and go
    [4,2,1,3, 1,1,1, 1,2,2, 1,3,3] + [1,4,9] * 8 + [3,1, 3,2, 3,3],   # cold data, small wear gap (gate 2: 14 PUTs)
    [4,2,2,2, 1,1,1, 4, 1,1,2, 4, 1,1,3, 2,1, 6,1,1, 6,2,1, 5,1, 1,1,4, 1,1,5, 6,2,1, 3,1],
    [3,3,1,1] + [1,1,0, 1,2,0] * 8 + [3,1, 3,2],                     # one action per command
    [5,2,1,8, 4] + [1,1,1, 1,2,2, 2,1, 2,2] * 4 + [6,1,1, 3,1],      # deletes under a snapshot of nothing (gate 2: 5 rounds)
]
# The scale (amendment 2): the profiles lie within the text's input bounds (P <= 5, S <= 4,
# W <= 3, M <= 8, at most 128 input words).
# Measured with the Onuri port of the Opus gate program (nandkv-rescale.md): 1.46e8 steps for the
# whole set, against the 1.6e8 bar of item 1.
FAM = {"P": [3, 4], "S": [2, 4], "W": [1, 3], "M": [1, 5], "N": [25, 35], "fam": 1, "psnap": 0.12,
       "maxw": 128}
GEN = {"P": [3, 5], "S": [2, 4], "W": [1, 3], "M": [1, 5], "N": [12, 20], "maxw": 128}
NFAM = 6
NGEN = 12
SEED_FAM = 810000
SEED_GEN = 820000


def build():
    for w in VISIBLE + HAND:
        o = run(w)
        assert check(w, o) is None and valid(w, o), w
    fam, seed = [], SEED_FAM
    while len(fam) < NFAM:
        seed += 1
        w = gen3(seed, FAM, CAP)
        if w is not None and all(why(w)):
            fam.append(w)
    gen, seed = [], SEED_GEN
    while len(gen) < NGEN:
        seed += 1
        w = gen3(seed, GEN, CAP)
        if w is not None:
            gen.append(w)
    hidden = HAND + fam + gen
    return {"visible": VISIBLE, "hidden": hidden}


def meta(cases):
    per_case = []
    for i, w in enumerate(cases["visible"] + cases["hidden"]):
        g, o = run(w), nand_ref_o.run(w)
        assert check(w, g) is None and check(w, o) is None
        f = why(w)
        nsnap = sum(1 for x in commands(w) if x == 4)
        per_case.append({"case": i, "P": w[0], "S": w[1], "W": w[2], "M": w[3], "input_words": len(w),
                     "commands": len(commands(w)), "snaps": nsnap,
                     "G_words": len(g), "O_words": len(o), "cap": CAP,
                     "headroom": CAP - max(len(g), len(o)),
                     "family": all(f), "family_clauses": list(f)})
    return per_case


def commands(w):
    ar = {1: 2, 2: 1, 3: 1, 4: 0, 5: 1, 6: 2}
    ops, i = [], 4
    while i < len(w):
        ops.append(w[i])
        i += 1 + ar[w[i]]
    return ops


def coverage(cases):
    allc = cases["visible"] + cases["hidden"]
    res = {}
    for m in MISTAKES:
        vis = hid = 0
        for i, w in enumerate(allc):
            try:
                bad = check(w, run(w, (m,))) is not None
            except Exception:
                bad = True
            if bad:
                if i < len(cases["visible"]):
                    vis += 1
                else:
                    hid += 1
        res[m] = [vis, hid]
    return res


def main():
    cases = build()
    per_case = meta(cases)
    ex = [[w, run(w), note] for w, note in zip(VISIBLE, EXAMPLE_NOTES)]
    if sys.argv[1:] == ["check"]:
        old = json.load(open("nand-cases.json"))
        print("same" if old == cases else "DIFFERENT")
        return
    json.dump(cases, open("nand-cases.json", "w"))
    json.dump(ex, open("nand-examples.json", "w"))
    n = len(per_case)
    nf = sum(r["family"] for r in per_case)
    json.dump({"profiles": {"family": FAM, "general": GEN}, "nfam_generated": NFAM, "ngen": NGEN,
               "cases": n, "family_members": nf, "family_share": nf / n,
               "mistakes_fail_on_visible_hidden": coverage(cases), "per_case": per_case},
              open("nand-cases-meta.json", "w"), indent=1)
    print("cases", n, "family", nf, "max G", max(r["G_words"] for r in per_case),
          "max O", max(r["O_words"] for r in per_case), "min headroom", min(r["headroom"] for r in per_case),
          file=sys.stderr)


if __name__ == "__main__":
    main()
