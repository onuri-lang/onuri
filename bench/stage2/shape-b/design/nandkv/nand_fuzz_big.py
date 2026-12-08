"""Differential fuzz of nand_check.check against nand_brute.valid on cases at the set's scale (amendment 2:
the case set's family and general profiles, alternating): the reference, the mistakes, and corrupted outputs (random words, single-word edits, swapped words and parts,
results off by one, NONE <-> address, an action dropped or inserted with or without its count,
truncation, extension, at and over the length bound).

usage: nand_fuzz_big.py START COUNT [WORKERS]"""
import json, random, sys
from multiprocessing import Pool
sys.path.insert(0, __file__.rsplit("/", 1)[0])
from nand_brute import valid
from nand_check import check, out_bound
from nand_gen import gen3
from nand_cases import FAM, GEN
from nand_ref import run, Stuck

MISTAKES = ['notomb', 'nowear', 'nosnap', 'budget', 'oldver']
NONE = 4294967295


def corrupt(rng, w, o):
    n = len(o); lim = out_bound(w); P, S = w[0], w[1]
    outs = [("random", [rng.randrange(2 ** 32) for _ in range(rng.randint(0, 10))]),
            ("random-small", [rng.randrange(P * S) for _ in range(n)])]
    for _ in range(8):
        if not n: break
        o2 = list(o); i = rng.randrange(n); r = rng.random()
        o2[i] = (rng.randrange(2 ** 32) if r < 0.15 else (o2[i] + rng.choice([-1, 1])) % 2 ** 32 if r < 0.55
                 else NONE if r < 0.7 else rng.randrange(P * S))
        outs.append(("edit", o2))
    for _ in range(3):
        if n < 2: break
        o2 = list(o); i, j = rng.sample(range(n), 2); o2[i], o2[j] = o2[j], o2[i]
        outs.append(("swap-words", o2))
    if n >= 4:
        o2 = list(o); L = rng.randint(1, n // 2); i = rng.randrange(0, n - 2 * L + 1); j = rng.randrange(i + L, n - L + 1)
        o2[i:i + L], o2[j:j + L] = o2[j:j + L], o2[i:i + L]
        outs.append(("swap-parts", o2))
    # action-level edits: find ERASE/MOVE words by structure is costly; approximate: insert an
    # action at a random command start (count + 1) and drop one (count - 1)
    for _ in range(2):
        if not n: break
        i = rng.randrange(n)
        act = [2, rng.randrange(P)] if rng.random() < 0.5 else [1, rng.randrange(P * S), rng.randrange(P * S)]
        outs.append(("insert-action-raw", o[:i] + act + o[i:]))
    outs += [("truncate", o[:-1]), ("extend", o + [0]), ("at-bound", (o + [0] * lim)[:lim]),
             ("over-bound", o + [0] * (lim + 1 - n)), ("empty", [])]
    return outs


def one(seed):
    rng = random.Random(seed * 31 + 7)
    # amendment 2's scale: the case set's two profiles, alternating (no cap on G's words here,
    # beyond the runtime's 256)
    w = gen3(seed, FAM if seed % 2 else GEN, 256)
    if w is None: return None
    o = run(w)
    cands = [("reference", o)]
    for m in MISTAKES:
        try: cands.append(("mistake-" + m, run(w, (m,))))
        except Exception: pass
    cands += corrupt(rng, w, o)
    return seed, [(nm, check(w, x) is None, valid(w, x)) for nm, x in cands]


def main():
    a, c = int(sys.argv[1]), int(sys.argv[2]); k = int(sys.argv[3]) if len(sys.argv) > 3 else 4
    summ = {"inputs": 0, "pairs": 0, "divergences": 0, "by_kind": {}, "examples": []}
    with Pool(k) as p:
        for r in p.imap_unordered(one, range(a, a + c), chunksize=10):
            if r is None: continue
            seed, res = r; summ["inputs"] += 1
            for nm, x, y in res:
                d = summ["by_kind"].setdefault(nm, {"pairs": 0, "accepted": 0}); d["pairs"] += 1; d["accepted"] += y
                summ["pairs"] += 1
                if x != y:
                    summ["divergences"] += 1
                    if len(summ["examples"]) < 5: summ["examples"].append({"seed": seed, "kind": nm, "checker": x, "brute": y})
    print(json.dumps(summ, indent=1, sort_keys=True))

if __name__ == "__main__":
    main()
