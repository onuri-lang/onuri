"""Choosing what to do on the chip: a beam search over the whole command script."""
import time

OUT_LIMIT = 256


class Node:
    __slots__ = ("pages", "cnt", "words", "parent", "acts", "target", "score")

    def __init__(self, pages, cnt, words, parent, acts, target):
        self.pages = pages
        self.cnt = cnt
        self.words = words
        self.parent = parent
        self.acts = acts
        self.target = target


def _dest_order(pages, cnt, v, S, policy):
    cands = [p for p in range(len(pages)) if p != v and len(pages[p]) < S]
    if policy == 0:
        cands.sort(key=lambda p: (-len(pages[p]), -cnt[p], p))
    elif policy == 1:
        cands.sort(key=lambda p: (-len(pages[p]), cnt[p], p))
    else:
        cands.sort(key=lambda p: (-cnt[p], -len(pages[p]), p))
    return cands


def _do_moves(pages, cnt, v, recs, S, policy):
    pl = [list(pg) for pg in pages]
    acts = []
    src = pl[v]
    for n in recs:
        order = _dest_order(pl, cnt, v, S, policy)
        if not order:
            return None
        d = order[0]
        a = v * S + src.index(n)
        b = d * S + len(pl[d])
        pl[d].append(n)
        acts.append((1, a, b))
    return pl, acts


class Planner:
    def __init__(self, chip, steps, M, beam, wfree, wdead, deadline, wdebt=1.0):
        self.chip = chip
        self.steps = steps
        self.M = M
        self.beam = beam
        self.wfree = wfree
        self.wdead = wdead
        self.wdebt = wdebt
        self.deadline = deadline
        n = len(steps)
        suf = [0] * (n + 1)
        for i in range(n - 1, -1, -1):
            suf[i] = suf[i + 1] + steps[i].min_words
        self.suf = suf

    def gc_options(self, pages, cnt, need, dele):
        chip = self.chip
        S = chip.S
        M = self.M
        out = [(pages, cnt, ())]
        seen = {(pages, cnt)}

        def add(pg, c, acts):
            k = (pg, c)
            if k in seen:
                return False
            seen.add(k)
            out.append((pg, c, acts))
            return True

        def explore(pages, cnt, acts, depth):
            rem = M - len(acts)
            if rem <= 0:
                return
            info = []
            for v in range(len(pages)):
                if not pages[v]:
                    continue
                L = chip.must_move(pages, v, need, dele)
                if L is None:
                    continue
                info.append((len(L), v, L))
            if not info:
                return
            if depth > 0:
                m = min(x[0] for x in info)
                info = [x for x in info if x[0] == m]
                pols = (0,)
            else:
                pols = (0, 1, 2)
            for ln, v, L in info:
                can_erase = chip.wear_ok_erase(cnt, v)
                for pol in (pols if ln else (0,)):
                    if can_erase and ln + 1 <= rem:
                        r = _do_moves(pages, cnt, v, L, S, pol)
                        if r is None:
                            continue
                        pl, mv = r
                        pl[v] = []
                        c2 = list(cnt)
                        c2[v] += 1
                        c2 = tuple(c2)
                        pg2 = tuple(tuple(x) for x in pl)
                        if not chip.valid(pg2, need, dele):
                            continue
                        acts2 = acts + tuple(mv) + ((2, v),)
                        if add(pg2, c2, acts2) and depth < 2:
                            explore(pg2, c2, acts2, depth + 1)
                    elif ln > 0 and depth == 0:
                        k = min(rem, ln)
                        r = _do_moves(pages, cnt, v, L[:k], S, pol)
                        if r is None:
                            continue
                        pl, mv = r
                        pg2 = tuple(tuple(x) for x in pl)
                        add(pg2, cnt, acts + tuple(mv))

        explore(pages, cnt, (), 0)
        return out

    def score(self, node, need):
        pages = node.pages
        S = self.chip.S
        free = 0
        filled = 0
        present = set()
        for pg in pages:
            free += S - len(pg)
            filled += len(pg)
            present.update(pg)
        live = len(present & need)
        dead = filled - live
        cnt = node.cnt
        lo = min(cnt)
        gap = max(cnt) - lo
        debt = 0
        slack = self.chip.W - gap
        if slack <= 1:
            for p, pg in enumerate(pages):
                if cnt[p] == lo:
                    debt += len(pg) - sum(1 for r in pg if r not in need) * 0.5
            if slack == 1:
                debt *= 0.4
        return node.words - self.wfree * free - self.wdead * dead + self.wdebt * debt

    def run(self):
        chip = self.chip
        P = chip.P
        S = chip.S
        root = Node(tuple(() for _ in range(P)), tuple(0 for _ in range(P)), 0, None, (), None)
        beam = [root]
        steps = self.steps
        for i, st in enumerate(steps):
            if time.time() > self.deadline:
                return None
            best = {}
            limit = OUT_LIMIT - self.suf[i + 1]
            for node in beam:
                for pg, c, acts in self.gc_options(node.pages, node.cnt, st.need_pre, st.del_pre):
                    w = node.words + st.min_words + sum(3 if a[0] == 1 else 2 for a in acts)
                    if w > limit:
                        continue
                    if st.writes:
                        groups = set()
                        for t in range(P):
                            if len(pg[t]) >= S:
                                continue
                            g = (len(pg[t]), c[t])
                            if g in groups:
                                continue
                            groups.add(g)
                            pl = list(pg)
                            pl[t] = pg[t] + (st.num,)
                            pl = tuple(pl)
                            key = tuple(sorted(zip(c, pl)))
                            old = best.get(key)
                            if old is None or old.words > w:
                                best[key] = Node(pl, c, w, node, acts, t)
                    else:
                        key = tuple(sorted(zip(c, pg)))
                        old = best.get(key)
                        if old is None or old.words > w:
                            best[key] = Node(pg, c, w, node, acts, None)
            if not best:
                return None
            cands = list(best.values())
            need = st.need_post
            for nd in cands:
                nd.score = self.score(nd, need)
            cands.sort(key=lambda nd: nd.score)
            beam = cands[:self.beam]
        node = beam[0]
        seq = []
        while node.parent is not None:
            seq.append(node)
            node = node.parent
        seq.reverse()
        return seq
