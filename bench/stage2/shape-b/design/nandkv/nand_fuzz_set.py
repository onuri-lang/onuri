"""Differential check of nand_check.check against nand_brute.valid on a whole case set: for every
case, designs G and O, the mistakes, and the corrupted outputs of nand_fuzz.corrupt (several
seeds per case).

usage: nand_fuzz_set.py CASES.json [ROUNDS] [WORKERS]"""
import json
import random
import sys
from multiprocessing import Pool

sys.path.insert(0, __file__.rsplit("/", 1)[0])
from nand_brute import valid  # noqa: E402
from nand_check import check  # noqa: E402
from nand_fuzz import MISTAKES, corrupt  # noqa: E402
from nand_ref import run  # noqa: E402
import nand_ref_o  # noqa: E402

ROUNDS = 5


def one(arg):
    i, w = arg
    o = run(w)
    cands = [("reference-G", o), ("reference-O", nand_ref_o.run(w))]
    for m in MISTAKES:
        try:
            cands.append(("mistake-" + m, run(w, (m,))))
        except Exception:
            pass
    for r in range(ROUNDS):
        cands += corrupt(random.Random(i * 1000 + r), w, o)
    return i, [(nm, check(w, x) is None, valid(w, x)) for nm, x in cands]


def main():
    global ROUNDS
    c = json.load(open(sys.argv[1]))
    ROUNDS = int(sys.argv[2]) if len(sys.argv) > 2 else 5
    k = int(sys.argv[3]) if len(sys.argv) > 3 else 3
    allc = c["visible"] + c["hidden"]
    summ = {"inputs": len(allc), "pairs": 0, "divergences": 0, "by_kind": {}, "examples": []}
    with Pool(k) as p:
        for i, res in p.imap_unordered(one, list(enumerate(allc))):
            for nm, x, y in res:
                d = summ["by_kind"].setdefault(nm, {"pairs": 0, "accepted": 0})
                d["pairs"] += 1
                d["accepted"] += y
                summ["pairs"] += 1
                if x != y:
                    summ["divergences"] += 1
                    if len(summ["examples"]) < 5:
                        summ["examples"].append({"case": i, "kind": nm, "checker": x, "brute": y})
    print(json.dumps(summ, indent=1, sort_keys=True))


if __name__ == "__main__":
    main()
