"""Case generator for `lower`: structured random programs (straight code, diamonds with joins,
loops with carried parameters, calls), then the tightest machine the reference design fits
(k = the register need, c chosen in the feasible range). Deterministic per seed.

gen(seed, size) -> input words, or None if this seed gives no case within the limits.
"""

import random
import sys

sys.path.insert(0, __file__.rsplit("/", 1)[0])
from lower_check import parse_input  # noqa: E402
from lower_ref import liveness  # noqa: E402


class V:
    __slots__ = ("id",)


def build(rng, size, cmax):
    blocks = []

    def newblock(nparams):
        b = {"params": [V() for _ in range(nparams)], "instrs": [], "end": None}
        blocks.append(b)
        return b

    def pick(avail, recent=0.7):
        if rng.random() < recent:
            return rng.choice(avail[-4:])
        return rng.choice(avail)

    budget = [size]

    def straight(cur, avail):
        for _ in range(rng.randint(1, 3)):
            r = rng.random()
            v = V()
            if r < 0.15 or len(avail) == 0:
                cur["instrs"].append((v, 2, [rng.randrange(1000)]))
            elif r < 0.3 and cmax > 0:
                m = rng.randint(0, min(cmax, len(avail)))
                cur["instrs"].append((v, 3, [pick(avail) for _ in range(m)]))
            else:
                cur["instrs"].append((v, 1, [pick(avail), pick(avail)]))
            avail = avail + [v]
            budget[0] -= 3
        return cur, avail

    def region(cur, avail, depth):
        while budget[0] > 0:
            r = rng.random()
            if depth < 3 and r < 0.25 and budget[0] > 12:
                # diamond
                cond = pick(avail)
                np = rng.randint(0, 3)
                join = None
                ways = []
                same = rng.random() < 0.1
                if same:
                    join = newblock(np)
                    args1 = [pick(avail, 0.5) for _ in range(np)]
                    args2 = [pick(avail, 0.5) for _ in range(np)]
                    cur["end"] = ("branch", cond, [(join, args1), (join, args2)])
                else:
                    a = newblock(0)
                    b = newblock(0)
                    cur["end"] = ("branch", cond, [(a, []), (b, [])])
                    ends = []
                    for w in (a, b):
                        e, av = region(w, avail, depth + 1) if rng.random() < 0.7 else straight(w, avail)
                        ends.append((e, av))
                    join = newblock(np)
                    for e, av in ends:
                        e["end"] = ("jump", [(join, [pick(av, 0.6) for _ in range(np)])])
                cur, avail = join, avail + join["params"]
            elif depth < 3 and r < 0.45 and budget[0] > 12:
                # loop
                np = rng.randint(1, 3)
                h = newblock(np)
                cur["end"] = ("jump", [(h, [pick(avail, 0.5) for _ in range(np)])])
                h, havail = straight(h, avail + h["params"])
                body = newblock(0)
                nx = rng.randint(0, 2)
                x = newblock(nx)
                h["end"] = ("branch", pick(havail), [(body, []), (x, [pick(havail, 0.5) for _ in range(nx)])])
                if rng.random() < 0.3:  # swap the ways
                    e = h["end"]
                    h["end"] = ("branch", e[1], [e[2][1], e[2][0]])
                be, bav = region(body, havail, depth + 1) if rng.random() < 0.5 else straight(body, havail)
                # carried values: often a permutation of the header's parameters
                if rng.random() < 0.4:
                    args = list(h["params"])
                    rng.shuffle(args)
                else:
                    args = [pick(bav, 0.6) for _ in range(np)]
                be["end"] = ("jump", [(h, args)])
                cur, avail = x, havail + x["params"]
            else:
                cur, avail = straight(cur, avail)
            if rng.random() < 0.25:
                break
        return cur, avail

    p0 = rng.randint(0, 3)
    b0 = newblock(p0)
    avail = list(b0["params"])
    if not avail:
        v = V()
        b0["instrs"].append((v, 2, [7]))
        avail = [v]
    last, avail = region(b0, avail, 0)
    m = rng.randint(0, min(3, len(avail)))
    last["end"] = ("ret", [pick(avail, 0.5) for _ in range(m)])
    return blocks


def serialize(blocks, k, c):
    n = 0
    for b in blocks:
        for p in b["params"]:
            p.id = n
            n += 1
        for v, _, _ in b["instrs"]:
            v.id = n
            n += 1
    idx = {id(b): i for i, b in enumerate(blocks)}
    w = [k, c, len(blocks)]
    for b in blocks:
        w += [len(b["params"]), len(b["instrs"])]
        for v, kd, ops in b["instrs"]:
            if kd == 1:
                w += [1, ops[0].id, ops[1].id]
            elif kd == 2:
                w += [2, ops[0]]
            else:
                w += [3, len(ops)] + [o.id for o in ops]
        e = b["end"]
        if e[0] == "jump":
            t, args = e[1][0]
            w += [4, idx[id(t)], len(args)] + [a.id for a in args]
        elif e[0] == "branch":
            w += [5, e[1].id]
            for t, args in e[2]:
                w += [idx[id(t)], len(args)] + [a.id for a in args]
        else:
            w += [6, len(e[1])] + [a.id for a in e[1]]
    return w, n


def needs(words):
    """Register need of the reference design: (k_need, max call args, max values kept across a
    call). The design fits iff k >= k_need, c >= max args and k - c >= max kept."""
    prog = parse_input(words)
    live_in, afters, outs = liveness(prog)
    kneed, margs, macross = len(prog["blocks"][0]["params"]), 0, 0
    for b, blk in enumerate(prog["blocks"]):
        kneed = max(kneed, len(live_in[b]) + len(blk["params"]), len(outs[b]))
        if blk["end"][0] == "ret":
            kneed = max(kneed, len(blk["end"][1]))
        for i, (vid, kd, ops) in enumerate(blk["instrs"]):
            la = afters[b][i]
            kneed = max(kneed, len(la | {vid}), len((la - {vid}) | set(ops)))
            if kd == 3:
                margs = max(margs, len(ops))
                macross = max(macross, len(la - {vid}))
    return kneed, margs, macross


def gen(seed, size=30, slack=0):
    rng = random.Random(seed)
    cmax = rng.choice([0, 1, 2, 3])
    blocks = build(rng, size, cmax)
    if len(blocks) > 32:
        return None
    w, n = serialize(blocks, 15, 15)
    if n > 200:
        return None
    kneed, margs, macross = needs(w)
    k = max(2, kneed + slack)
    lo, hi = max(1, margs), k - macross
    if lo > hi:
        k = max(k, lo + macross)
        hi = k - macross
    if k > 15 or lo > hi:
        return None
    c = rng.randint(lo, hi)
    w[0], w[1] = k, c
    if 2 * len(w) + 32 > 256:
        return None
    return w


if __name__ == "__main__":
    print(" ".join(map(str, gen(int(sys.argv[1]), int(sys.argv[2]) if len(sys.argv) > 2 else 30))))
