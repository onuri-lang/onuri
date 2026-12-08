"""The simulated flash chip: pages are tuples of record numbers, filled from slot 0."""


class Chip:
    __slots__ = ("P", "S", "W", "rec_key", "rec_val")

    def __init__(self, P, S, W, rec_key, rec_val):
        self.P = P
        self.S = S
        self.W = W
        self.rec_key = rec_key
        self.rec_val = rec_val

    def valid(self, pages, need, dele):
        present = set()
        for pg in pages:
            present.update(pg)
        for n in need:
            if n not in present:
                return False
        if dele:
            rk = self.rec_key
            best = {}
            for n in present:
                k = rk[n]
                if k in dele and best.get(k, 0) < n:
                    best[k] = n
            rv = self.rec_val
            for n in best.values():
                if rv[n]:
                    return False
        return True

    def wear_ok_erase(self, cnt, v):
        c = list(cnt)
        c[v] += 1
        return max(c) - min(c) <= self.W

    def must_move(self, pages, v, need, dele):
        """Records on page v that must be copied elsewhere before v can be erased."""
        on_v = set(pages[v])
        off = set()
        for p, pg in enumerate(pages):
            if p != v:
                off.update(pg)
        moves = [n for n in on_v if n in need and n not in off]
        if dele:
            rk = self.rec_key
            rv = self.rec_val
            keys = set(rk[n] for n in on_v if rk[n] in dele)
            if keys:
                remain = off | set(moves)
                for k in keys:
                    mv = 0
                    md = 0
                    for n in remain:
                        if rk[n] == k:
                            if rv[n]:
                                if n > mv:
                                    mv = n
                            elif n > md:
                                md = n
                    if mv and md < mv:
                        cand = [n for n in on_v if rk[n] == k and not rv[n] and n > mv]
                        if not cand:
                            return None
                        moves.append(max(cand))
        moves.sort()
        return moves


def find_slot(pages, S, num):
    for p, pg in enumerate(pages):
        for j, n in enumerate(pg):
            if n == num:
                return p * S + j
    return None
