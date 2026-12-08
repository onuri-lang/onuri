"""Prototype Python reference for `lower` (design L: per-block allocation with edge permutations).

lower(words, mistakes=()) -> list of output words. `mistakes` turns on plausible first-try
errors, for the checker's mutation tests:
  'seqmoves'  parallel moves written one by one in list order (no ordering, no cycles)
  'nosave'    a CALL does not move values needed after it out of r0..r(c-1)
  'noloop'    liveness in one backward pass over the blocks (no fixpoint around loops)
  'dupparam'  a parameter register is the argument's register on the first edge seen, even if
              another parameter or a live value already uses it
  'nocopydead' a block's parameters that are never used get no register move on edges
"""

import sys

sys.path.insert(0, __file__.rsplit("/", 1)[0])
from lower_check import parse_input  # noqa: E402


def liveness(prog, mistakes=()):
    blocks = prog["blocks"]
    nb = len(blocks)
    live_in = [set() for _ in range(nb)]

    def end_uses(b):
        end = blocks[b]["end"]
        s = set()
        if end[0] == "ret":
            s |= set(end[1])
        else:
            if end[0] == "branch":
                s.add(end[2])
            for t, args in end[1]:
                s |= set(args)
                s |= live_in[t]
        return s

    def block_pass(b):
        live = end_uses(b)
        after = [None] * len(blocks[b]["instrs"])
        for i in range(len(blocks[b]["instrs"]) - 1, -1, -1):
            vid, kd, ops = blocks[b]["instrs"][i]
            after[i] = set(live)
            live.discard(vid)
            live |= set(ops)
        return live - set(blocks[b]["params"]), after

    changed = True
    afters = [None] * nb
    while changed:
        changed = False
        for b in range(nb - 1, -1, -1):
            li, afters[b] = block_pass(b)
            if li != live_in[b]:
                live_in[b] = li
                changed = True
        if "noloop" in mistakes:
            break
    outs = [end_uses(b) for b in range(nb)]
    return live_in, afters, outs


def rpo(prog):
    blocks = prog["blocks"]
    seen, order = set(), []

    def succs(b):
        end = blocks[b]["end"]
        return [] if end[0] == "ret" else [t for t, _ in end[1]]

    stack = [(0, iter(succs(0)))]
    seen.add(0)
    while stack:
        b, it = stack[-1]
        nxt = next(it, None)
        if nxt is None:
            stack.pop()
            order.append(b)
        elif nxt not in seen:
            seen.add(nxt)
            stack.append((nxt, iter(succs(nxt))))
    return order[::-1]


def par_moves(pairs, mistakes=()):
    """pairs: dict dst -> src (distinct dst). Returns move words (COPY/SWAP)."""
    COPY, SWAP = 2 << 24, 3 << 24
    pend = {d: s for d, s in pairs.items() if d != s}
    if "seqmoves" in mistakes:
        return [COPY | (d << 8) | s for d, s in sorted(pend.items())]
    out = []
    while pend:
        srcs = set(pend.values())
        ready = [d for d in pend if d not in srcs]
        if ready:
            for d in ready:
                out.append(COPY | (d << 8) | pend.pop(d))
            continue
        d0 = next(iter(pend))
        s0 = pend.pop(d0)
        out.append(SWAP | (d0 << 8) | s0)
        for d in list(pend):
            if pend[d] == d0:
                pend[d] = s0
            elif pend[d] == s0:
                pend[d] = d0
        pend = {d: s for d, s in pend.items() if d != s}
    return out


def lower(words, mistakes=()):
    prog = parse_input(words)
    k, c = prog["k"], prog["c"]
    blocks = prog["blocks"]
    nb = len(blocks)
    live_in, afters, live_out = liveness(prog, mistakes)
    order = rpo(prog)
    entry = [None] * nb       # list reg -> value
    pregs = [None] * nb
    exit_st = [None] * nb
    bodies = [None] * nb
    creg = [None] * nb
    first_pred = [None] * nb  # (pred, args) of the first processed edge into each block

    def where(st, v):
        for r, x in enumerate(st):
            if x == v:
                return r
        if mistakes:
            return 0  # a wrong program goes on with a wrong register
        raise RuntimeError(f"value {v} not in registers")

    pregs[0] = list(range(len(blocks[0]["params"])))
    e0 = [None] * k
    for j, p in enumerate(blocks[0]["params"]):
        e0[j] = p
    entry[0] = e0
    for b in order:
        blk = blocks[b]
        if b != 0:
            pb, args = first_pred[b]
            ps = exit_st[pb]
            st = [None] * k
            taken = set()
            for u in sorted(live_in[b]):
                r = where(ps, u)
                st[r] = u
                taken.add(r)
            pr = []
            for j, p in enumerate(blk["params"]):
                cand = [r for r, x in enumerate(ps) if x == args[j]]
                if "dupparam" in mistakes:
                    r = cand[0] if cand else min(set(range(k)) - taken or {0})
                else:
                    free = [r for r in cand if r not in taken]
                    r = free[0] if free else min(set(range(k)) - taken or {0})
                taken.add(r)
                pr.append(r)
                st[r] = p
            pregs[b] = pr
            entry[b] = st
        st = list(entry[b])
        code = []
        for i, (vid, kd, ops) in enumerate(blk["instrs"]):
            la = afters[b][i]
            if kd in (1, 2):
                if kd == 1:
                    ra, rb = where(st, ops[0]), where(st, ops[1])
                dst = None
                for pref in ([ra, rb] if kd == 1 else []) + list(range(k)):
                    if st[pref] is None or st[pref] not in la or st[pref] == vid:
                        dst = pref
                        break
                if dst is None:
                    if not mistakes:
                        raise RuntimeError("no free register")
                    dst = 0
                st = [None if x == vid else x for x in st]
                if kd == 1:
                    code.append((1 << 24) | (vid << 16) | (dst << 8) | (ra << 4) | rb)
                else:
                    code.append((1 << 24) | (vid << 16) | (dst << 8))
                st[dst] = vid
            else:
                across = sorted(x for x in la if x != vid)
                pairs = {}
                for j, a in enumerate(ops):
                    pairs[j] = where(st, a)
                if "nosave" not in mistakes:
                    keep = set()
                    need = []
                    for u in across:
                        hi = [r for r in range(c, k) if st[r] == u and r not in keep]
                        if hi:
                            keep.add(hi[0])
                        else:
                            need.append(u)
                    freehi = [r for r in range(c, k) if r not in keep]
                    for u in need:
                        if not freehi:
                            if mistakes:
                                break
                            raise RuntimeError("no callee-kept register")
                        pairs[freehi.pop(0)] = where(st, u)
                mv = par_moves(pairs, mistakes)
                code.extend(mv)
                st = apply(st, mv)
                code.append((4 << 24) | (vid << 16))
                st = [None if (r < c or x == vid) else x for r, x in enumerate(st)]
                st[0] = vid
        end = blk["end"]
        if end[0] == "ret":
            pairs = {j: where(st, a) for j, a in enumerate(end[1])}
            mv = par_moves(pairs, mistakes)
            code.extend(mv)
            st = apply(st, mv)
        else:
            if end[0] == "branch":
                creg[b] = where(st, end[2])
            for t, args in end[1]:
                if first_pred[t] is None:
                    first_pred[t] = (b, args)
        exit_st[b] = st
        bodies[b] = code
    out = []
    for b in range(nb):
        blk = blocks[b]
        if b > 0:
            out.extend(pregs[b])
        out.append(len(bodies[b]))
        out.extend(bodies[b])
        end = blk["end"]
        if end[0] == "ret":
            continue
        if end[0] == "branch":
            out.append(creg[b])
        for t, args in end[1]:
            ps = exit_st[b]
            pairs = {}
            for u in live_in[t]:
                if u in entry[t]:
                    pairs[entry[t].index(u)] = where(ps, u)
            for j, a in enumerate(args):
                if "nocopydead" in mistakes and not any(
                        blocks[t]["params"][j] in x for x in [live_in[t]] + afters[t] + [live_out[t]]):
                    continue
                pairs[pregs[t][j]] = where(ps, a)
            mv = par_moves(pairs, mistakes)
            out.append(len(mv))
            out.extend(mv)
    return out


def apply(st, mv):
    st = list(st)
    for w in mv:
        kind, y, z = w >> 24, (w >> 8) & 255, w & 255
        if kind == 2:
            st[y] = st[z]
        else:
            st[y], st[z] = st[z], st[y]
    return st


if __name__ == "__main__":
    w = [int(x) for x in sys.stdin.read().split()]
    print(" ".join(map(str, lower(w))))
