"""Differential fuzz of lower_check.check against lower_brute.valid (ADR-0056 decision 2 item 3).

For each small generated input: the reference's output, each mistake variant's output, and
corrupted outputs (random words, single-word edits, field edits, swapped words, swapped parts,
count off by one, inserted/deleted moves, changed parameter registers, length at and over the
bound). Every pair is decided by both sides; any difference is a divergence.

usage: lower_fuzz.py START COUNT [WORKERS]   (prints a JSON summary)
"""

import json
import random
import sys
from multiprocessing import Pool

sys.path.insert(0, __file__.rsplit("/", 1)[0])
from lower_brute import valid  # noqa: E402
from lower_check import check  # noqa: E402
from lower_gen import gen  # noqa: E402
from lower_ref import lower  # noqa: E402

MISTAKES = ["seqmoves", "nosave", "noloop", "dupparam", "nocopydead"]


def word(kind, x, y, z):
    return (kind << 24) | (x << 16) | (y << 8) | z


def corruptions(rng, w, o):
    k = w[0]
    n = len(o)
    lim = 2 * len(w) + 32
    outs = []
    # random words
    outs.append(("random", [rng.randrange(2 ** 32) for _ in range(rng.randint(0, 12))]))
    outs.append(("random-small", [rng.randrange(8) for _ in range(rng.randint(0, n + 2))]))
    outs.append(("random-plausible", [rng.choice([rng.randrange(k + 1), word(rng.randint(1, 4), rng.randrange(6), rng.randrange(k), rng.randrange(16 * k))]) for _ in range(n)]))
    for _ in range(6):
        if n == 0:
            break
        o2 = list(o)
        i = rng.randrange(n)
        r = rng.random()
        if r < 0.2:
            o2[i] = rng.randrange(2 ** 32)
        elif r < 0.4:
            o2[i] = (o2[i] + rng.choice([-1, 1])) % 2 ** 32
        elif r < 0.6:
            o2[i] = o2[i] ^ (1 << rng.choice([0, 1, 2, 3, 4, 5, 8, 9, 10, 16, 17, 24, 25]))
        elif r < 0.8:
            o2[i] = rng.randrange(k + 1)
        else:
            kind = o2[i] >> 24
            if kind in (2, 3):
                o2[i] = o2[i] ^ (1 << 24)  # COPY <-> SWAP
            else:
                o2[i] = word(rng.randint(1, 4), rng.randrange(8), rng.randrange(k), rng.randrange(256))
        outs.append(("edit", o2))
    for _ in range(3):
        if n < 2:
            break
        o2 = list(o)
        i, j = rng.sample(range(n), 2)
        o2[i], o2[j] = o2[j], o2[i]
        outs.append(("swap-words", o2))
    # swap two parts (equal-length slices)
    if n >= 4:
        o2 = list(o)
        L = rng.randint(1, n // 2)
        i = rng.randrange(0, n - 2 * L + 1)
        j = rng.randrange(i + L, n - L + 1)
        o2[i:i + L], o2[j:j + L] = o2[j:j + L], o2[i:i + L]
        outs.append(("swap-parts", o2))
    # move-level edits: delete or insert a move word next to an existing COPY/SWAP, with its count
    movepos = [i for i, x in enumerate(o) if (x >> 24) in (2, 3)]
    if movepos:
        i = rng.choice(movepos)
        o2 = o[:i] + o[i + 1:]
        outs.append(("drop-move-keep-count", o2))
        o3 = o[:i] + [word(rng.choice([2, 3]), 0, rng.randrange(k), rng.randrange(k))] + o[i:]
        outs.append(("insert-move-keep-count", o3))
        # adjust the nearest count word before it (a count is the last small word before a run)
        j = i - 1
        while j >= 0 and (o[j] >> 24) in (2, 3):
            j -= 1
        if j >= 0:
            o4 = list(o2)
            o4[j] = max(0, o4[j] - 1)
            outs.append(("drop-move", o4))
            o5 = list(o3)
            o5[j] = o5[j] + 1
            outs.append(("insert-move", o5))
    # off-by-one on any small word (counts, registers)
    small = [i for i, x in enumerate(o) if x < 256]
    if small:
        i = rng.choice(small)
        for d in (-1, 1):
            o2 = list(o)
            o2[i] = (o2[i] + d) % 2 ** 32
            outs.append(("small-off-by-one", o2))
    # length: drop the last word, add one, and outputs at and over the bound
    outs.append(("truncate", o[:-1]))
    outs.append(("extend", o + [0]))
    outs.append(("at-bound", (o + [0] * lim)[:lim]))
    outs.append(("over-bound", o + [0] * (lim + 1 - n)))
    outs.append(("empty", []))
    return outs


def one(seed):
    rng = random.Random(seed * 7919 + 1)
    w = gen(seed, rng.choice([6, 10, 14, 20, 30, 40]), slack=rng.random() < 0.2)
    if w is None:
        return None
    o = lower(w)
    cands = [("reference", o)]
    for m in MISTAKES:
        cands.append(("mistake-" + m, lower(w, (m,))))
    cands += corruptions(rng, w, o)
    res = []
    for name, out in cands:
        a = check(w, out) is None
        b = valid(w, out)
        res.append((name, a, b))
    return seed, w, res


def main():
    start, count = int(sys.argv[1]), int(sys.argv[2])
    workers = int(sys.argv[3]) if len(sys.argv) > 3 else 4
    summary = {"inputs": 0, "pairs": 0, "divergences": 0, "by_kind": {}, "examples": []}
    with Pool(workers) as p:
        for r in p.imap_unordered(one, range(start, start + count), chunksize=20):
            if r is None:
                continue
            seed, w, res = r
            summary["inputs"] += 1
            for name, a, b in res:
                kind = name.split("-")[0] if name.startswith("mistake") else name
                d = summary["by_kind"].setdefault(kind, {"pairs": 0, "accepted": 0, "rejected": 0})
                d["pairs"] += 1
                d["accepted" if b else "rejected"] += 1
                summary["pairs"] += 1
                if a != b:
                    summary["divergences"] += 1
                    if len(summary["examples"]) < 5:
                        summary["examples"].append({"seed": seed, "kind": name, "checker": a, "brute": b})
    print(json.dumps(summary, indent=1, sort_keys=True))


if __name__ == "__main__":
    main()
