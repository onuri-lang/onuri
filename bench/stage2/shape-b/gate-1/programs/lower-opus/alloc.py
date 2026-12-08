"""Choosing registers: walk each block's planned body, keep every live value in a
register, and produce body instructions and edge moves."""
from moves import parallel_move


def live_after_list(ctx, items):
    p = ctx.p
    live = set(v for v in range(len(p.kind)) if ctx.end_mask >> v & 1)
    res = [None] * len(items)
    for i in range(len(items) - 1, -1, -1):
        res[i] = set(live)
        x = items[i]
        live.discard(x)
        if p.kind[x] in ('op', 'call'):
            live |= set(p.data[x])
    return res


class Allocator:
    def __init__(self, p, facts):
        self.p = p
        self.f = facts
        self.entry = {}          # block -> dict reg -> ('param', j) or value
        self.out = {}            # block -> (param_regs, body, end_part)

    def run_block(self, ctx, items):
        p = self.p
        k, c = p.k, p.c
        b = ctx.b
        emap = self.entry[b.idx]
        state = [None] * k
        loc = {}
        for r, v in emap.items():
            state[r] = v
            loc[v] = r
        body = []
        emit = body.append
        la = live_after_list(ctx, items)
        nvals = len(p.kind)
        # hints and call crossing
        hint = {}
        e = b.end
        if e[0] == 'ret':
            for j, a in enumerate(e[1]):
                hint.setdefault(a, j)
        else:
            for t, args in e[-1]:
                if t in self.entry:
                    em = self.entry[t]
                    for r, v in em.items():
                        tp = p.blocks[t].params
                        if v in tp:
                            hint.setdefault(args[tp.index(v)], r)
                        else:
                            hint.setdefault(v, r)
        crosses = set()
        for i in range(len(items) - 1, -1, -1):
            x = items[i]
            if p.kind[x] == 'call':
                after = la[i] - {x}
                crosses |= after
                for j, a in enumerate(p.data[x]):
                    if a not in after:
                        hint[a] = j
                for v in after:
                    if v in hint and hint[v] < c:
                        del hint[v]
        hinted_regs = {}

        def occupied(r, live):
            v = state[r]
            return v is not None and v in live and loc.get(v) == r

        def place(r, x):
            for rr in range(k):
                if state[rr] == x:
                    state[rr] = None
            state[r] = x
            loc[x] = r

        for i, x in enumerate(items):
            live = la[i]
            kd = p.kind[x]
            if kd == 'call':
                args = p.data[x]
                after = live - {x}
                desired = {}
                for j, a in enumerate(args):
                    desired[j] = a
                need_high = []
                for v in sorted(after):
                    r = loc.get(v)
                    if r is not None and r >= c and state[r] == v and r not in desired:
                        desired[r] = v
                    else:
                        need_high.append(v)
                for v in need_high:
                    free = [r for r in range(c, k) if r not in desired]
                    h = hint.get(v)
                    if h in free:
                        r = h
                    else:
                        free.sort(key=lambda r: (state[r] is not None and state[r] in live, r))
                        r = free[0] if free else None
                    if r is None:
                        raise ValueError('no high reg')
                    desired[r] = v
                parallel_move(state, desired, emit)
                for r, v in desired.items():
                    if r >= c:
                        loc[v] = r
                emit(('call', x))
                for r in range(c):
                    state[r] = None
                place(0, x)
            else:
                ops = p.data[x] if kd == 'op' else ()
                regs = []
                for a in ops:
                    ra = loc.get(a)
                    if ra is None or state[ra] != a:
                        raise ValueError('operand not held')
                    regs.append(ra)
                keep = live - {x}
                free = [r for r in range(k) if not occupied(r, keep)]
                if not free:
                    raise ValueError('no reg')
                h = hint.get(x)
                if h in free:
                    rd = h
                else:
                    other_h = set(hint.get(v) for v in keep)
                    if x in crosses:
                        key = lambda r: (r in other_h, r < c, state[r] is not None, r)
                    else:
                        key = lambda r: (r in other_h, r >= c, state[r] is not None, r)
                    rd = min(free, key=key)
                if kd == 'op':
                    emit(('compute', x, rd, regs[0], regs[1]))
                else:
                    emit(('const', x, rd))
                place(rd, x)
        # ending
        end = []
        if e[0] == 'ret':
            desired = {j: a for j, a in enumerate(e[1])}
            parallel_move(state, desired, emit)
        else:
            if e[0] == 'branch':
                v = e[1]
                r = loc.get(v)
                if r is None or state[r] != v:
                    raise ValueError('branch value')
                end.append(r)
            for t, args in e[-1]:
                tp = p.blocks[t].params
                if t not in self.entry:
                    em = {}
                    used = set()
                    for v in sorted(self.f.live_in[t]):
                        r = loc[v]
                        em[r] = v
                        used.add(r)
                    for j, a in enumerate(args):
                        r = loc[a]
                        if r in used:
                            fr = [rr for rr in range(k) if rr not in used]
                            fr.sort(key=lambda rr: (state[rr] is not None and state[rr] in self.f.end_set[b.idx], rr))
                            r = fr[0]
                        em[r] = tp[j]
                        used.add(r)
                    self.entry[t] = em
                em = self.entry[t]
                desired = {}
                for r, v in em.items():
                    if v in tp:
                        desired[r] = args[tp.index(v)]
                    else:
                        desired[r] = v
                st = list(state)
                mv = []
                parallel_move(st, desired, mv.append)
                end.append(len(mv))
                end.extend(mv)
        return body, end


def param_regs(alloc, b):
    if b.idx == 0:
        return []
    em = alloc.entry[b.idx]
    inv = {v: r for r, v in em.items()}
    out = []
    for v in b.params:
        r = inv.get(v)
        if r is None:
            r = next(x for x in range(alloc.p.k) if x not in out)
        out.append(r)
    return out
