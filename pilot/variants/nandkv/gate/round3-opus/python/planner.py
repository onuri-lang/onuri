# Choosing what to do on the chip: depth-first search with failure memo.
import sys
import time
from model import DELETE, VALUE
from writer import NONE


class Abort(Exception):
    pass


class Planner(object):
    nodes = 0
    node_limit = 1 << 60
    rng = None
    deadline = 1e18

    def __init__(self, chip, M, cmds, pre, post, info):
        self.chip = chip
        self.M = M
        self.cmds = cmds
        self.pre = pre
        self.post = post
        self.info = info
        self.n = len(cmds)
        self.fail = {}
        self.out = [None] * self.n
        self.acts = []
        self.limit = 256
        self.base = [0] * (self.n + 1)
        self.words = 0

    # ---- helpers -------------------------------------------------------
    def needed(self, pages, phase):
        """Records that must survive: required value records and useful delete records,
        mapped to their copy counts."""
        chip = self.chip
        rkey = chip.rkey
        rkind = chip.rkind
        cnt = {}
        maxrec = {}
        haveval = set()
        for pg in pages:
            for r in pg:
                cnt[r] = cnt.get(r, 0) + 1
                k = rkey[r]
                if r > maxrec.get(k, -1):
                    maxrec[k] = r
                if rkind[r] == VALUE:
                    haveval.add(k)
        need = set()
        for r in cnt:
            if r in phase.req:
                need.add(r)
            elif rkind[r] == DELETE and maxrec[rkey[r]] == r and rkey[r] in haveval:
                need.add(r)
        return need, cnt

    def action_options(self, pages, counts, phase, free):
        chip = self.chip
        S = chip.S
        P = chip.P
        need, cnt = self.needed(pages, phase)
        mn = min(counts)
        W = chip.W
        # per page: number of sole-copy needed records
        cost = []
        for p in range(P):
            c = 0
            for r in pages[p]:
                if r in need and cnt[r] == 1:
                    c += 1
            cost.append(c)
        erases = []
        for p in range(P):
            pg = pages[p]
            if not pg and counts[p] != mn:
                continue
            nc = list(counts)
            nc[p] += 1
            if max(nc) - min(nc) > W:
                continue
            np_ = list(pages)
            np_[p] = ()
            np_ = tuple(np_)
            if not chip.valid(np_, phase):
                continue
            garbage = len(pg)
            # priority: reclaim more garbage, lower erase count
            erases.append(((0 if garbage else 1, -garbage, counts[p]), ("E", p, np_, tuple(nc))))
        moves = []
        targets = [q for q in range(P) if len(pages[q]) < S]
        for p in range(P):
            pg = pages[p]
            if not cost[p]:
                continue
            garbage = len(pg) - cost[p]
            # can p be erased by wear afterwards?
            nc = list(counts)
            nc[p] += 1
            wear_bad = max(nc) - min(nc) > W
            for j, r in enumerate(pg):
                if r in need and cnt[r] == 1:
                    for q in targets:
                        if q == p:
                            continue
                        prio = (2 if wear_bad else 0, cost[p], -garbage - (S - len(pg)) * 0, counts[p],
                                -len(pages[q]), counts[q])
                        moves.append((prio, ("M", p * S + j, q, r)))
                    
        opts = erases + moves
        opts.sort(key=lambda x: x[0])
        return [o[1] for o in opts]

    def _jitter(self, opts):
        r = self.rng
        opts = list(opts)
        for i in range(len(opts) - 1):
            if r.random() < 0.25:
                j = min(len(opts) - 1, i + 1 + int(r.random() * 3))
                opts[i], opts[j] = opts[j], opts[i]
        return opts

    def finish_targets(self, pages, counts):
        S = self.chip.S
        t = [q for q in range(self.chip.P) if len(pages[q]) < S]
        t.sort(key=lambda q: (-len(pages[q]), counts[q]))
        return t

    def setup_budget(self, N):
        self.limit = min(256, (N - 4) * (3 * self.M + 2))
        b = [0] * (self.n + 1)
        for i in range(self.n - 1, -1, -1):
            op = self.info[i]["op"]
            b[i] = b[i + 1] + (1 if op in (4, 5) else 2)
        self.base = b

    # ---- search ---------------------------------------------------------
    def solve(self, c, used, pages, counts):
        if c == self.n:
            return True
        self.nodes += 1
        if self.nodes > self.node_limit:
            raise Abort()
        if not (self.nodes & 1023) and time.process_time() > self.deadline:
            raise Abort()
        chip = self.chip
        words = self.words
        if words + self.base[c] > self.limit:
            return False
        key = (c, chip.canon(pages, counts, c))
        fl = self.fail.get(key)
        if fl is not None:
            for fu, fw in fl:
                if used >= fu and words >= fw:
                    return False
        d = self.info[c]
        op = d["op"]
        num = d["num"]
        S = chip.S
        phase = self.pre[c]
        post = self.post[c]
        free = sum(S - len(pg) for pg in pages)

        finishes = []
        if op == 1 or (op == 2 and d["exists"]):
            for q in self.finish_targets(pages, counts):
                np_ = chip.write(pages, q, num)
                if chip.valid(np_, post):
                    finishes.append((np_, q * S + len(pages[q])))
        else:
            res = None
            if op == 2:
                res = [NONE]
            elif op == 3 or op == 6:
                w = d["want"]
                res = [NONE if w is None else chip.find(pages, w)]
            else:
                res = []
            if chip.valid(pages, post):
                finishes.append((pages, res))
        free_after = free - (1 if (op == 1 or (op == 2 and d["exists"])) else 0)
        lazy = free_after >= S + 1
        order = []
        acts_opts = None
        if used < self.M:
            acts_opts = self.action_options(pages, counts, phase, free)
        if self.rng is not None:
            if acts_opts:
                acts_opts = self._jitter(acts_opts)
            if len(finishes) > 1 and self.rng.random() < 0.3:
                self.rng.shuffle(finishes)
            if self.rng.random() < 0.15:
                lazy = not lazy
        if lazy:
            order = [("F", x) for x in finishes] + ([("A", a) for a in acts_opts] if acts_opts else [])
        else:
            order = ([("A", a) for a in acts_opts] if acts_opts else []) + [("F", x) for x in finishes]

        for kind, o in order:
            if kind == "F":
                np_, res = o
                if not isinstance(res, list):
                    res = [res]
                words_ = [len(self.acts)]
                for a in self.acts:
                    words_.extend(a)
                words_.extend(res)
                self.out[c] = words_
                saved = self.acts
                self.acts = []
                self.words = words + 1 + len(res)
                if self.solve(c + 1, 0, np_, counts):
                    return True
                self.words = words
                self.acts = saved
            else:
                if o[0] == "E":
                    _, p, np_, nc = o
                    self.acts.append((2, p))
                    self.words = words + 2
                    if self.solve(c, used + 1, np_, nc):
                        return True
                    self.words = words
                    self.acts.pop()
                else:
                    _, a, q, r = o
                    np_ = chip.write(pages, q, r)
                    b = q * S + len(pages[q])
                    if chip.valid(np_, phase):
                        self.acts.append((1, a, b))
                        self.words = words + 3
                        if self.solve(c, used + 1, np_, counts):
                            return True
                        self.words = words
                        self.acts.pop()
        nl = [(fu, fw) for fu, fw in (fl or ()) if not (fu >= used and fw >= words)]
        nl.append((used, words))
        self.fail[key] = nl
        return False
