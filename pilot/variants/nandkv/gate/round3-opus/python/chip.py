# The simulated chip: pages as tuples of record numbers (filled from slot 0).
from model import DELETE


class Chip(object):
    def __init__(self, P, S, W, rkey, rkind):
        self.P = P
        self.S = S
        self.W = W
        self.rkey = rkey
        self.rkind = rkind

    def valid(self, pages, phase):
        rkey = self.rkey
        maxrec = {}
        present = set()
        for pg in pages:
            for r in pg:
                present.add(r)
                k = rkey[r]
                if r > maxrec.get(k, -1):
                    maxrec[k] = r
        for r in phase.req:
            if r not in present:
                return False
        instore = phase.instore
        rkind = self.rkind
        for k, m in maxrec.items():
            v = instore.get(k)
            if v is not None:
                if m != v:
                    return False
            elif rkind[m] != DELETE:
                return False
        return True

    def wear_ok(self, counts):
        return max(counts) - min(counts) <= self.W

    def erase(self, pages, counts, p):
        np_ = list(pages)
        np_[p] = ()
        nc = list(counts)
        nc[p] += 1
        return tuple(np_), tuple(nc)

    def write(self, pages, p, r):
        np_ = list(pages)
        np_[p] = pages[p] + (r,)
        return tuple(np_)

    def find(self, pages, r):
        S = self.S
        for p, pg in enumerate(pages):
            for j, x in enumerate(pg):
                if x == r:
                    return p * S + j
        return None

    def set_life(self, live_until):
        self.live_until = live_until  # record -> last command index needing it

    def canon(self, pages, counts, c):
        rkey = self.rkey
        rkind = self.rkind
        lu = self.live_until
        bykey = {}
        for pg in pages:
            for r in pg:
                k = rkey[r]
                s = bykey.get(k)
                if s is None:
                    bykey[k] = {r}
                else:
                    s.add(r)
        tok = {}
        for k, s in bykey.items():
            run = 0
            prev = None
            for r in sorted(s):
                if lu.get(r, -1) >= c:
                    tok[r] = (0, r, 0, 0)
                    prev = None
                else:
                    kd = rkind[r]
                    if kd != prev:
                        run += 1
                        prev = kd
                    tok[r] = (1, k, kd, run)
        mn = min(counts)
        return tuple(sorted((ct - mn, tuple(sorted([tok[r] for r in pg])))
                            for ct, pg in zip(counts, pages)))
