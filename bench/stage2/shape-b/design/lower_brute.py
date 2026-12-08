"""Brute-force decider for `lower`: explores every reachable (block, register contents) pair from
the start, along every path, with no merging of states. Written apart from lower_check.py (own
input and output decoding) so that the fuzz compares two implementations of the relation.

valid(inp, out) -> bool. Small cases only (the state space is enumerated).
"""

from collections import deque


def _prog(w):
    it = iter(w)
    k, c, nb = next(it), next(it), next(it)
    blocks, nv = [], 0
    for _ in range(nb):
        P, n = next(it), next(it)
        params = list(range(nv, nv + P))
        nv += P
        ins = []
        for _ in range(n):
            kd = next(it)
            if kd == 1:
                ins.append((nv, "op", [next(it), next(it)]))
            elif kd == 2:
                next(it)
                ins.append((nv, "const", []))
            else:
                m = next(it)
                ins.append((nv, "call", [next(it) for _ in range(m)]))
            nv += 1
        kd = next(it)
        if kd == 4:
            t = next(it)
            m = next(it)
            end = ("jump", None, [(t, [next(it) for _ in range(m)])])
        elif kd == 5:
            v = next(it)
            ways = []
            for _ in range(2):
                t = next(it)
                m = next(it)
                ways.append((t, [next(it) for _ in range(m)]))
            end = ("branch", v, ways)
        else:
            m = next(it)
            end = ("ret", None, [next(it) for _ in range(m)])
        blocks.append((params, ins, end))
    return k, c, blocks


def valid(inp, out):
    if len(out) > 2 * len(inp) + 32:
        return False
    if any(not (0 <= v < 2 ** 32) for v in out):
        return False
    k, c, blocks = _prog(inp)
    # decode the output
    words = list(out)
    p = 0
    code = []
    try:
        for b, (params, ins, end) in enumerate(blocks):
            kinds = {vid: (kd, ops) for vid, kd, ops in ins}
            if b == 0:
                pregs = list(range(len(params)))
            else:
                pregs = words[p:p + len(params)]
                if len(pregs) < len(params):
                    return False
                p += len(params)
                if any(r >= k for r in pregs) or len(set(pregs)) < len(pregs):
                    return False
            L = words[p]
            p += 1
            if p + L > len(words):
                return False
            body = []
            for wd in words[p:p + L]:
                kind, x, y, z = wd // 16777216, (wd // 65536) % 256, (wd // 256) % 256, wd % 256
                if kind == 1:
                    if x not in kinds or kinds[x][0] == "call" or y >= k:
                        return False
                    if kinds[x][0] == "op":
                        ra, rb = z // 16, z % 16
                        if ra >= k or rb >= k:
                            return False
                        body.append(("C", x, y, ra, rb))
                    else:
                        if z != 0:
                            return False
                        body.append(("C", x, y, None, None))
                elif kind in (2, 3):
                    if x != 0 or y >= k or z >= k:
                        return False
                    body.append(("M" if kind == 2 else "S", y, z))
                elif kind == 4:
                    if x not in kinds or kinds[x][0] != "call" or y or z:
                        return False
                    body.append(("K", x))
                else:
                    return False
            p += L
            ways_moves = []
            creg = None
            if end[0] == "branch":
                creg = words[p]
                p += 1
                if creg >= k:
                    return False
            for _ in range({"jump": 1, "branch": 2, "ret": 0}[end[0]]):
                M = words[p]
                p += 1
                if p + M > len(words):
                    return False
                mv = []
                for wd in words[p:p + M]:
                    kind, x, y, z = wd // 16777216, (wd // 65536) % 256, (wd // 256) % 256, wd % 256
                    if kind not in (2, 3) or x != 0 or y >= k or z >= k:
                        return False
                    mv.append(("M" if kind == 2 else "S", y, z))
                p += M
                ways_moves.append(mv)
            code.append((pregs, body, creg, ways_moves))
        if p != len(words):
            return False
    except IndexError:
        return False

    def step(st, op):
        st = list(st)
        if op[0] == "M":
            st[op[1]] = st[op[2]]
        elif op[0] == "S":
            st[op[1]], st[op[2]] = st[op[2]], st[op[1]]
        return st

    start = [None] * k
    for j, pv in enumerate(blocks[0][0]):
        start[j] = pv
    seen = {(0, tuple(start))}
    q = deque(seen)
    while q:
        b, st = q.popleft()
        st = list(st)
        params, ins, end = blocks[b]
        kinds = {vid: (kd, ops) for vid, kd, ops in ins}
        pregs, body, creg, ways_moves = code[b]
        for op in body:
            if op[0] == "C":
                _, x, rd, ra, rb = op
                if ra is not None:
                    a, bb = kinds[x][1]
                    if st[ra] != a or st[rb] != bb:
                        return False
                st = [None if v == x else v for v in st]
                st[rd] = x
            elif op[0] == "K":
                x = op[1]
                for j, a in enumerate(kinds[x][1]):
                    if st[j] != a:
                        return False
                st = [None if (r < c or v == x) else v for r, v in enumerate(st)]
                st[0] = x
            else:
                st = step(st, op)
        if end[0] == "ret":
            for j, a in enumerate(end[2]):
                if st[j] != a:
                    return False
            continue
        if end[0] == "branch" and st[creg] != end[1]:
            return False
        for wi, (t, args) in enumerate(end[2]):
            s2 = st
            for op in ways_moves[wi]:
                s2 = step(s2, op)
            tparams, tins, _ = blocks[t]
            tpregs = code[t][0]
            for j, a in enumerate(args):
                if s2[tpregs[j]] != a:
                    return False
            kill = set(tparams) | {vid for vid, _, _ in tins}
            s3 = [None if v in kill else v for v in s2]
            for j, pv in enumerate(tparams):
                s3[tpregs[j]] = pv
            key = (t, tuple(s3))
            if key not in seen:
                seen.add(key)
                q.append(key)
    return True
