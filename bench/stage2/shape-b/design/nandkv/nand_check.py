"""Prototype checker for the shape-B candidate `nandkv` (onuri ADR-0056, amendment 1 redesign).

check(inp, out) -> None if `out` is valid for `inp`, else the first violated rule. Deterministic,
stateless across cases, never raises (unexpected exceptions become a rejection reason). Only
small integers (addresses < 20, counts < 2^31); the Rust port needs no wide arithmetic.
"""

NONE = 4294967295
MAX_IN = 128      # input words (amendment 2's scale; gate 2: 256, P <= 12, S <= 6, W <= 4)
ARITY = {1: 2, 2: 1, 3: 1, 4: 0, 5: 1, 6: 2}


class Bad(Exception):
    pass


def parse_input(w):
    if len(w) < 4:
        raise Bad("input header missing")
    if len(w) > MAX_IN:
        raise Bad("input longer than the bound")
    P, S, W, M = w[:4]
    if not (3 <= P <= 5 and 2 <= S <= 4 and 1 <= W <= 3 and 1 <= M <= 8):
        raise Bad("input header out of range")
    cmds, i = [], 4
    while i < len(w):
        op = w[i]
        if op not in ARITY or i + 1 + ARITY[op] > len(w):
            raise Bad("malformed input command")
        cmds.append((op, tuple(w[i + 1:i + 1 + ARITY[op]])))
        i += 1 + ARITY[op]
    return P, S, W, M, cmds


def out_bound(w):
    P, S, W, M, cmds = parse_input(w)
    return min(256, (len(w) - 4) * (3 * M + 2))


class Chip:
    def __init__(self, P, S):
        self.P, self.S = P, S
        self.slot = [None] * (P * S)   # record number or None
        self.ec = [0] * P

    def next_free(self, p):
        S = self.S
        n = 0
        while n < S and self.slot[p * S + n] is not None:
            n += 1
        return p * S + n if n < S else None


def check_raw(inp, out):
    lim = out_bound(inp)
    if len(out) > lim:
        raise Bad(f"output has {len(out)} words, more than the bound {lim}")
    for v in out:
        if not (isinstance(v, int) and 0 <= v < 2 ** 32):
            raise Bad("output word out of range")
    P, S, W, M, cmds = parse_input(inp)
    chip = Chip(P, S)
    recs = {}          # number -> (is_value, key)
    store = {}         # key -> version number
    snaps = {}         # snapshot number -> dict key -> version
    nsnap = 0
    named = set()
    pos = 0

    def take(what):
        nonlocal pos
        if pos >= len(out):
            raise Bad(f"output ends early (expected {what})")
        pos += 1
        return out[pos - 1]

    def rules(where):
        best = {}
        present = set()
        for n in chip.slot:
            if n is None:
                continue
            present.add(n)
            k = recs[n][1]
            if k not in best or n > best[k]:
                best[k] = n
        for k in named:
            b = best.get(k)
            if k in store:
                if b != store[k]:
                    raise Bad(f"{where}: rule 1: key {k} is in the store at version {store[k]}, "
                              f"but its newest record on the chip is {b}")
            elif b is not None and recs[b][0]:
                raise Bad(f"{where}: rule 1: key {k} is not in the store, but its newest record "
                          f"on the chip ({b}) is a value record")
        for s, m in snaps.items():
            for k, v in m.items():
                if v not in present:
                    raise Bad(f"{where}: rule 2: snapshot {s} needs record {v} (key {k}), not on the chip")
        if max(chip.ec) - min(chip.ec) > W:
            raise Bad(f"{where}: rule 3: wear gap {max(chip.ec) - min(chip.ec)} is above W={W}")

    def write(addr, n, where):
        if addr >= P * S:
            raise Bad(f"{where}: address {addr} is not on the chip")
        if chip.next_free(addr // S) != addr:
            raise Bad(f"{where}: slot {addr} is not the one its page may write next")
        chip.slot[addr] = n

    for ci, (op, a) in enumerate(cmds):
        num = ci + 1
        w = f"command {num}"
        A = take(f"{w} action count")
        if A > M:
            raise Bad(f"{w}: {A} actions, more than M={M}")
        for j in range(A):
            ww = f"{w} action {j + 1}"
            kind = take(f"{ww} kind")
            if kind == 1:
                src, dst = take(f"{ww} source"), take(f"{ww} target")
                if src >= P * S or chip.slot[src] is None:
                    raise Bad(f"{ww}: MOVE from slot {src}, which holds no record")
                write(dst, chip.slot[src], ww)
            elif kind == 2:
                p = take(f"{ww} page")
                if p >= P:
                    raise Bad(f"{ww}: ERASE of page {p}, not on the chip")
                for j2 in range(S):
                    chip.slot[p * S + j2] = None
                chip.ec[p] += 1
            else:
                raise Bad(f"{ww}: unknown action kind {kind}")
            rules(ww)
        if op == 1:
            k, v = a
            addr = take(f"{w} result")
            recs[num] = (True, k)
            write(addr, num, w)
            store[k] = num
            named.add(k)
        elif op == 2:
            (k,) = a
            addr = take(f"{w} result")
            named.add(k)
            store.pop(k, None)
            if addr != NONE:
                recs[num] = (False, k)
                write(addr, num, w)
        elif op in (3, 6):
            if op == 3:
                (k,) = a
                want = store.get(k)
            else:
                s, k = a
                if s not in snaps:
                    raise Bad("input reads a snapshot that is not live")
                want = snaps[s].get(k)
            addr = take(f"{w} result")
            if want is None:
                if addr != NONE:
                    raise Bad(f"{w}: key {k} is absent, so the result must be 4294967295")
            else:
                if addr >= P * S or chip.slot[addr] != want:
                    raise Bad(f"{w}: slot {addr} does not hold record {want} (key {k})")
        elif op == 4:
            nsnap += 1
            snaps[nsnap] = dict(store)
        elif op == 5:
            (s,) = a
            if s not in snaps:
                raise Bad("input frees a snapshot that is not live")
            del snaps[s]
        rules(f"{w} end")
    if pos != len(out):
        raise Bad(f"{len(out) - pos} words after the last command's result")
    return None


def check(inp, out):
    try:
        return check_raw(list(inp), list(out))
    except Bad as e:
        return str(e)
    except Exception as e:
        return f"malformed output ({type(e).__name__})"
