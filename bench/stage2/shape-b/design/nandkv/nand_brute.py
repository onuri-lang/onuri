"""Brute-force decider for `nandkv`, written apart from nand_check.py: its own decoding, a chip
kept as per-page lists, the store kept as the full history of every key (the version at any
moment is recomputed from the history, never cached), and every rule re-derived by scanning
all records. There is no certificate in `nandkv`; the output's choices are replayed.

valid(inp, out) -> bool
"""

NONE = 4294967295


def valid(inp, out):
    P, S, W, M = inp[0], inp[1], inp[2], inp[3]
    ops = []
    i = 4
    while i < len(inp):
        n = [0, 2, 1, 1, 0, 1, 2][inp[i]]
        ops.append((inp[i], inp[i + 1:i + 1 + n]))
        i += 1 + n
    if len(out) > 256 or len(out) > (len(inp) - 4) * (3 * M + 2):
        return False
    pages = [[] for _ in range(P)]   # list of record numbers, filled from slot 0
    erases = [0] * P
    hist = []                        # (number, key, is_value) of every PUT and DEL so far
    snapshots = []                   # [number of the SNAP command, live?]
    q = list(out)

    def pop():
        if not q:
            raise IndexError
        return q.pop(0)

    def version(key, upto):
        """The key's version after commands 1..upto (None if absent)."""
        v = None
        for n, k, isv in hist:
            if n <= upto and k == key:
                v = n if isv else None
        return v

    def kinds():
        return {n: (k, isv) for n, k, isv in hist}

    def ok(upto):
        info = kinds()
        allrec = [n for pg in pages for n in pg]
        for key in {k for n, k, isv in hist if n <= upto}:
            mine = [n for n in allrec if info[n][0] == key]
            top = max(mine) if mine else None
            cur = version(key, upto)
            if cur is not None and top != cur:
                return False
            if cur is None and top is not None and info[top][1]:
                return False
        for snum, live in snapshots:
            if live:
                for key in {k for n, k, _ in hist if n < snum}:
                    v = version(key, snum)
                    if v is not None and v not in allrec:
                        return False
        return max(erases) - min(erases) <= W

    def put(addr, n):
        if addr >= P * S:
            return False
        p, j = divmod(addr, S)
        if len(pages[p]) != j:
            return False
        pages[p].append(n)
        return True

    try:
        for idx, (op, a) in enumerate(ops):
            num = idx + 1
            A = pop()
            if A > M:
                return False
            for _ in range(A):
                kd = pop()
                if kd == 1:
                    src, dst = pop(), pop()
                    if src >= P * S:
                        return False
                    p, j = divmod(src, S)
                    if j >= len(pages[p]):
                        return False
                    if not put(dst, pages[p][j]):
                        return False
                elif kd == 2:
                    p = pop()
                    if p >= P:
                        return False
                    pages[p] = []
                    erases[p] += 1
                else:
                    return False
                if not ok(num - 1):
                    return False
            if op == 1:
                hist.append((num, a[0], True))
                if not put(pop(), num):
                    return False
            elif op == 2:
                r = pop()
                hist.append((num, a[0], False))
                if r != NONE and not put(r, num):
                    return False
            elif op in (3, 6):
                if op == 3:
                    want = version(a[0], num - 1)
                else:
                    want = version(a[1], snapshots[a[0] - 1][0])
                r = pop()
                if want is None:
                    if r != NONE:
                        return False
                else:
                    if r >= P * S:
                        return False
                    p, j = divmod(r, S)
                    if j >= len(pages[p]) or pages[p][j] != want:
                        return False
            elif op == 4:
                snapshots.append([num, True])
            elif op == 5:
                snapshots[a[0] - 1][1] = False
            if not ok(num):
                return False
    except IndexError:
        return False
    return not q
