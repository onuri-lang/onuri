"""Facts about the program: useful values, liveness, block order."""


def end_uses(b):
    e = b.end
    if e[0] == 'ret':
        return list(e[1])
    out = []
    if e[0] == 'branch':
        out.append(e[1])
    for _, args in e[-1]:
        out.extend(args)
    return out


def successors(b):
    if b.end[0] == 'ret':
        return []
    return [t for t, _ in b.end[-1]]


class Facts:
    def __init__(self, p):
        self.p = p
        nv = len(p.kind)
        useful = [False] * nv
        stack = []
        for b in p.blocks:
            for v in b.instrs:
                if p.kind[v] == 'call':
                    stack.extend(p.data[v])
            stack.extend(end_uses(b))
        while stack:
            v = stack.pop()
            if useful[v]:
                continue
            useful[v] = True
            if p.kind[v] == 'op':
                stack.extend(p.data[v])
        self.useful = useful
        nb = len(p.blocks)
        own = []
        uses = []
        for b in p.blocks:
            o = set(b.params) | set(b.instrs)
            u = set(end_uses(b))
            for v in b.instrs:
                if p.kind[v] == 'call':
                    u |= set(p.data[v])
                elif p.kind[v] == 'op' and useful[v]:
                    u |= set(p.data[v])
            own.append(o)
            uses.append(u - o)
        live_in = [set() for _ in range(nb)]
        live_out = [set() for _ in range(nb)]
        changed = True
        while changed:
            changed = False
            for b in reversed(p.blocks):
                lo = set()
                for t in successors(b):
                    lo |= live_in[t]
                li = (uses[b.idx] | lo) - own[b.idx]
                if lo != live_out[b.idx] or li != live_in[b.idx]:
                    live_out[b.idx] = lo
                    live_in[b.idx] = li
                    changed = True
        self.live_in = live_in
        self.live_out = live_out
        self.end_set = [live_out[b.idx] | set(end_uses(b)) for b in p.blocks]
        # reverse postorder from block 0
        seen = [False] * nb
        post = []

        def dfs(u):
            seen[u] = True
            for t in successors(p.blocks[u]):
                if not seen[t]:
                    dfs(t)
            post.append(u)
        dfs(0)
        self.order = post[::-1]
