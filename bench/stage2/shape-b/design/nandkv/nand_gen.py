"""Case generator for `nandkv`.

gen(seed, ncmd, small) -> input words or None: the gate-2 generator (still used by the fuzz).
Keeps only inputs the reference design solves (so every input has a valid output) and whose
output fits 256 words.

gen3(seed, prof) -> input words or None: the amendment-2 generator. Every choice is a parameter
of the profile `prof` (bounds for P, S, W, M and the number of commands; the share of SNAPs;
`fam`: draw P in 3..4 and M <= S + 1, the parameter part of the separating family). An input is
kept only if both prototype designs (G, `nand_ref`, and O, `nand_ref_o`) solve it and both outputs
fit `cap` words (amendment 2 item 2: 192, or 224 for the family's fallback)."""

import random
import sys

sys.path.insert(0, __file__.rsplit("/", 1)[0])
from nand_ref import run, Stuck  # noqa: E402
import nand_ref_o  # noqa: E402
from nand_check import check  # noqa: E402


def gen(seed, ncmd=40, small=False):
    rng = random.Random(seed)
    for _ in range(30):
        P = rng.randint(3, 5 if small else 8)
        S = rng.randint(2, 3 if small else 4)
        W = rng.randint(1, 3)
        M = rng.randint(2, 8)
        nkeys = rng.randint(1, max(1, min(8, (P - 2) * S - 2)))
        w = [P, S, W, M]
        live = []
        nsnap = 0
        for _ in range(ncmd):
            r = rng.random()
            if r < 0.45:
                w += [1, rng.randrange(nkeys) * 7 + 1, rng.randrange(1000)]
            elif r < 0.6:
                w += [2, rng.randrange(nkeys + 1) * 7 + 1]
            elif r < 0.75:
                w += [3, rng.randrange(nkeys + 1) * 7 + 1]
            elif r < 0.83 and len(live) < (2 if small else 4):
                nsnap += 1
                live.append(nsnap)
                w += [4]
            elif r < 0.9 and live:
                s = rng.choice(live)
                live.remove(s)
                w += [5, s]
            elif live:
                w += [6, rng.choice(live), rng.randrange(nkeys + 1) * 7 + 1]
            else:
                w += [3, rng.randrange(nkeys) * 7 + 1]
            if len(w) > 250:
                break
        try:
            o = run(w)
        except Stuck:
            continue
        if len(o) <= 256 and len(w) <= 256:
            return w
    return None


def gen3(seed, prof, cap=192):
    rng = random.Random(seed)
    for _ in range(50):
        S = rng.randint(*prof["S"])
        W = rng.randint(*prof["W"])
        if prof.get("fam"):
            P = rng.randint(prof["P"][0], min(4, prof["P"][1]))
            M = rng.randint(prof["M"][0], min(prof["M"][1], S + 1))
        else:
            P = rng.randint(*prof["P"])
            M = rng.randint(*prof["M"])
        ncmd = rng.randint(*prof["N"])
        nkeys = rng.randint(1, max(1, min(8, (P - 2) * S - 2)))
        psnap = prof.get("psnap", 0.08)
        w = [P, S, W, M]
        live = []
        nsnap = 0
        for _ in range(ncmd):
            r = rng.random()
            if r < 0.45:
                w += [1, rng.randrange(nkeys) * 7 + 1, rng.randrange(1000)]
            elif r < 0.6:
                w += [2, rng.randrange(nkeys + 1) * 7 + 1]
            elif r < 0.75:
                w += [3, rng.randrange(nkeys + 1) * 7 + 1]
            elif r < 0.75 + psnap and len(live) < 4:
                nsnap += 1
                live.append(nsnap)
                w += [4]
            elif r < 0.9 and live:
                s = rng.choice(live)
                live.remove(s)
                w += [5, s]
            elif live:
                w += [6, rng.choice(live), rng.randrange(nkeys + 1) * 7 + 1]
            else:
                w += [3, rng.randrange(nkeys) * 7 + 1]
            if len(w) > prof.get("maxw", 250):
                break
        try:
            g = run(w)
            o = nand_ref_o.run(w)
        except (Stuck, nand_ref_o.Stuck):
            continue
        if check(w, g) is None and check(w, o) is None and len(g) <= cap and len(o) <= cap:
            return w
    return None


if __name__ == "__main__":
    print(" ".join(map(str, gen(int(sys.argv[1])))))
