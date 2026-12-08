"""Choosing the order of the body: which OP/CONST values to compute where
(including recomputation) so that register pressure fits the machine."""
import random
import time


def pc(x):
    return bin(x).count('1')


class BlockCtx:
    def __init__(self, p, facts, b):
        self.p = p
        self.b = b
        self.k = p.k
        self.c = p.c
        useful = facts.useful
        self.calls = [v for v in b.instrs if p.kind[v] == 'call']
        self.own = [v for v in b.instrs if useful[v]]
        self.entry_mask = 0
        for v in b.params:
            self.entry_mask |= 1 << v
        for v in facts.live_in[b.idx]:
            self.entry_mask |= 1 << v
        self.end_mask = 0
        for v in facts.end_set[b.idx]:
            self.end_mask |= 1 << v
        self.need = {}
        for v in b.instrs:
            m = 0
            if p.kind[v] == 'op':
                for a in p.data[v]:
                    m |= 1 << a
            elif p.kind[v] == 'call':
                for a in p.data[v]:
                    m |= 1 << a
            self.need[v] = m
        self.is_call = {v: p.kind[v] == 'call' for v in b.instrs}

    def evaluate(self, items):
        avail = self.entry_mask
        need = self.need
        for x in items:
            if need[x] & ~avail:
                return None
            avail |= 1 << x
        if self.end_mask & ~avail:
            return None
        k = self.k
        kc = k - self.c
        live = self.end_mask
        p = pc(live)
        exc = max(0, p - k)
        tight = 1 if p >= k else 0
        dead = 0
        for x in reversed(items):
            bx = 1 << x
            if self.is_call[x]:
                live &= ~bx
                p = pc(live)
                if p > kc:
                    exc += p - kc
                if p >= kc:
                    tight += 1
                live |= need[x]
            else:
                if not live & bx:
                    dead += 1
                p = pc(live | bx)
                if p > k:
                    exc += p - k
                if p >= k:
                    tight += 1
                live = (live & ~bx) | need[x]
        p = pc(live)
        if p > k:
            exc += p - k
        return (exc, tight + dead, len(items))

    def closure(self, x):
        """x preceded by recomputation of its own OP/CONST ancestors."""
        p = self.p
        own = set(self.own)
        out = []
        seen = set()

        def go(v, top):
            if v in seen or v not in own:
                return
            if not top and p.kind[v] == 'call':
                return
            seen.add(v)
            if p.kind[v] in ('op', 'call'):
                for a in p.data[v]:
                    go(a, False)
            out.append(v)
        go(x, True)
        return out

    def cleanup(self, items):
        """Remove computes whose result is never used."""
        items = list(items)
        while True:
            live = self.end_mask
            keep = []
            removed = False
            for x in reversed(items):
                bx = 1 << x
                if not self.is_call[x] and not live & bx:
                    removed = True
                    continue
                keep.append(x)
                live = (live & ~bx) | self.need[x]
            keep.reverse()
            items = keep
            if not removed:
                return items


def original(ctx):
    return ctx.cleanup([v for v in ctx.b.instrs if v in set(ctx.own)])


def sunk(ctx, rng=None):
    """Compute each value just before it is first needed."""
    p = ctx.p
    own = set(ctx.own)
    items = []
    avail = set()

    def need(v):
        if v in avail or v not in own:
            return
        if p.kind[v] in ('op', 'call'):
            ds = list(p.data[v])
            if rng is not None:
                rng.shuffle(ds)
            for a in ds:
                need(a)
        items.append(v)
        avail.add(v)

    from facts import end_uses
    order = []
    for v in end_uses(ctx.b) + sorted(v for v in own if ctx.end_mask >> v & 1):
        if v not in order:
            order.append(v)
    if rng is not None:
        rng.shuffle(order)
    for v in order:
        need(v)
    return ctx.cleanup(items)


def random_topo(ctx, rng):
    """Random order of own values, each after the own values it needs."""
    p = ctx.p
    own = set(ctx.own)
    items = []
    avail = set()
    pending = list(ctx.own)

    def ready(v):
        if p.kind[v] in ('op', 'call'):
            return all(a not in own or a in avail for a in p.data[v])
        return True
    while pending:
        opts = [v for v in pending if ready(v)]
        v = rng.choice(opts)
        pending.remove(v)
        items.append(v)
        avail.add(v)
    return ctx.cleanup(items)


def descend(ctx, items, deadline):
    cur = ctx.cleanup(items)
    score = ctx.evaluate(cur)
    if score is None:
        return cur, None
    while score[0] > 0 and time.time() < deadline:
        best = None
        bscore = score
        n = len(cur)
        for i, x in enumerate(cur):
            if time.time() > deadline:
                break
            base = cur[:i] + cur[i + 1:]
            s = ctx.evaluate(base)
            if s is not None and s < bscore:
                best, bscore = base, s
            for j in range(n):
                if j == i:
                    continue
                cand = base[:j] + [x] + base[j:]
                s = ctx.evaluate(cand)
                if s is not None and s < bscore:
                    best, bscore = cand, s
        for x in ctx.own:
            if time.time() > deadline:
                break
            chains = [[x]]
            cl = ctx.closure(x)
            if len(cl) > 1:
                chains.append(cl)
            for ch in chains:
                for j in range(n + 1):
                    cand = cur[:j] + ch + cur[j:]
                    s = ctx.evaluate(cand)
                    if s is not None and s < bscore:
                        best, bscore = cand, s
        if best is None:
            break
        cur = ctx.cleanup(best)
        score = ctx.evaluate(cur)
    return cur, score


def perturb(ctx, items, rng):
    cur = list(items)
    for _ in range(rng.randint(1, 3)):
        r = rng.random()
        if r < 0.5 and ctx.own:
            x = rng.choice(ctx.own)
            ch = ctx.closure(x) if rng.random() < 0.5 else [x]
            j = rng.randint(0, len(cur))
            cand = cur[:j] + ch + cur[j:]
        elif cur:
            i = rng.randrange(len(cur))
            x = cur[i]
            base = cur[:i] + cur[i + 1:]
            j = rng.randint(0, len(base))
            cand = base[:j] + [x] + base[j:]
        else:
            continue
        if ctx.evaluate(cand) is not None:
            cur = cand
    return ctx.cleanup(cur)


def ils(ctx, items, score, deadline, rng):
    best, bscore = items, score
    cur, cs = items, score
    while bscore[0] > 0 and time.time() < deadline:
        cand = perturb(ctx, cur, rng)
        cand, s = descend(ctx, cand, deadline)
        if s is None:
            continue
        if s < bscore:
            best, bscore = cand, s
        if s[0] <= cs[0] or rng.random() < 0.1:
            cur, cs = cand, s
        if rng.random() < 0.2:
            cur, cs = best, bscore
    return best, bscore


def plan(ctx, budget):
    t0 = time.time()
    deadline = t0 + budget
    best, bscore = None, None

    def consider(items):
        nonlocal best, bscore
        if items is None:
            return False
        s = ctx.evaluate(items)
        if s is not None and (bscore is None or s < bscore):
            best, bscore = items, s
        return bscore is not None and bscore[0] == 0

    for st in (original(ctx), sunk(ctx)):
        if consider(st):
            return best, bscore
    if consider(search_plan(ctx, t0 + budget * 0.5)):
        return best, bscore
    b2, s2 = plan_local(ctx, t0 + budget * 0.8)
    if consider(b2):
        return best, bscore
    consider(exact_plan(ctx, deadline))
    return best, bscore


def plan_local(ctx, deadline, seed=12345):
    starts = [original(ctx), sunk(ctx)]
    best = None
    bscore = None
    rng = random.Random(seed + ctx.b.idx)
    i = 0
    while True:
        if i < len(starts):
            st = starts[i]
        else:
            if time.time() >= deadline:
                break
            st = random_topo(ctx, rng) if i % 2 else sunk(ctx, rng)
        i += 1
        s0 = ctx.evaluate(st)
        if s0 is None:
            continue
        if s0[0] > 0:
            st, s0 = descend(ctx, st, deadline)
        if s0 is not None and (bscore is None or s0 < bscore):
            best, bscore = st, s0
        if bscore is not None and bscore[0] == 0 and i >= len(starts):
            break
        if i > 6:
            break
    if bscore is not None and bscore[0] > 0:
        best, bscore = ils(ctx, best, bscore, deadline, rng)
    return best, bscore


def exact_plan(ctx, deadline, max_states=400000):
    """Breadth-first search over the set of values held. Returns items or None."""
    from collections import deque
    p = ctx.p
    k, c = ctx.k, ctx.c
    kc = k - c
    needed = ctx.end_mask
    for x in ctx.own:
        needed |= ctx.need[x]
    start = ctx.entry_mask & needed
    goal = ctx.end_mask
    if pc(start) > k or pc(goal) > k:
        return None
    acts = []
    for x in ctx.own:
        bx = 1 << x
        nd = ctx.need[x]
        acts.append((x, bx, nd, ctx.is_call[x]))
    par = {start: None}
    dq = deque([start])
    found = None
    cnt = 0
    while dq:
        h = dq.popleft()
        if h & goal == goal:
            found = h
            break
        cnt += 1
        if cnt % 20 == 0 and (time.time() > deadline or len(par) > max_states):
            return None
        nh = pc(h)
        bits = []
        z = h
        while z:
            lb = z & -z
            bits.append(lb)
            z ^= lb
        for x, bx, nd, isc in acts:
            if nd & ~h:
                continue
            if not isc:
                if h & bx:
                    continue
                if nh < k:
                    t = h | bx
                    if t not in par:
                        par[t] = (h, x)
                        dq.append(t)
                else:
                    for lb in bits:
                        t = (h & ~lb) | bx
                        if t not in par:
                            par[t] = (h, x)
                            dq.append(t)
            else:
                base = h & ~bx
                # keep up to kc of the held values
                hb = [lb for lb in bits if lb != bx]
                if len(hb) <= kc:
                    opts = [base]
                else:
                    from itertools import combinations
                    opts = []
                    for comb in combinations(hb, kc):
                        s = 0
                        for lb in comb:
                            s |= lb
                        opts.append(s)
                for s in opts:
                    t = s | bx
                    if t not in par:
                        par[t] = (h, x)
                        dq.append(t)
        # pure drops are folded into compute transitions above
    if found is None:
        return None
    path = []
    h = found
    while par[h] is not None:
        h, x = par[h]
        path.append(x)
    path.reverse()
    return ctx.cleanup(path)


def search_plan(ctx, deadline, max_states=600000, weight=2.0):
    """Best-first search over the set of values held, guided by the number of
    values still to compute. Returns items or None."""
    import heapq
    from itertools import combinations
    p = ctx.p
    k, c = ctx.k, ctx.c
    kc = k - c
    needed = ctx.end_mask
    for x in ctx.own:
        needed |= ctx.need[x]
    start = ctx.entry_mask & needed
    goal = ctx.end_mask
    if pc(start) > k or pc(goal) > k:
        return None
    own = set(ctx.own)
    goal_list = [v for v in range(len(p.kind)) if goal >> v & 1]
    data = p.data
    kind = p.kind

    def h_of(h):
        cnt = 0
        seen = 0
        stack = list(goal_list)
        while stack:
            v = stack.pop()
            bv = 1 << v
            if h & bv or seen & bv:
                continue
            seen |= bv
            if v not in own:
                return 10 ** 6
            cnt += 1
            if kind[v] != 'const':
                stack.extend(data[v])
        return cnt
    acts = []
    for x in ctx.own:
        acts.append((x, 1 << x, ctx.need[x], ctx.is_call[x]))
    par = {start: None}
    gval = {start: 0}
    heap = [(weight * h_of(start), 0, start)]
    found = None
    cnt = 0
    while heap:
        f, g, h = heapq.heappop(heap)
        if g > gval.get(h, 1 << 30):
            continue
        if h & goal == goal:
            found = h
            break
        cnt += 1
        if cnt % 20 == 0 and (time.time() > deadline or len(par) > max_states):
            return None
        nh = pc(h)
        bits = []
        z = h
        while z:
            lb = z & -z
            bits.append(lb)
            z ^= lb
        succ = []
        for x, bx, nd, isc in acts:
            if nd & ~h:
                continue
            if not isc:
                if h & bx:
                    continue
                if nh < k:
                    succ.append((h | bx, x))
                else:
                    for lb in bits:
                        succ.append(((h & ~lb) | bx, x))
            else:
                hb = [lb for lb in bits if lb != bx]
                if len(hb) <= kc:
                    succ.append(((h & ~bx) | bx, x))
                else:
                    for comb in combinations(hb, kc):
                        s = bx
                        for lb in comb:
                            s |= lb
                        succ.append((s, x))
        g2 = g + 1
        for t, x in succ:
            if g2 < gval.get(t, 1 << 30):
                hv = h_of(t)
                if hv >= 10 ** 6:
                    continue
                gval[t] = g2
                par[t] = (h, x)
                heapq.heappush(heap, (g2 + weight * hv, g2, t))
    if found is None:
        return None
    path = []
    h = found
    while par[h] is not None:
        h, x = par[h]
        path.append(x)
    path.reverse()
    return ctx.cleanup(path)
