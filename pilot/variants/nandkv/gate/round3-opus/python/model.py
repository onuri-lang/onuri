# Logical store and snapshots: per-command phase information.

VALUE = 0
DELETE = 1


class Phase(object):
    __slots__ = ("req", "instore")

    def __init__(self, req, instore):
        self.req = req          # frozenset of record numbers that must be present
        self.instore = instore  # dict key -> version


def build_phases(cmds):
    """Returns (pre, post, rkey, rkind, info) lists indexed by command index."""
    store = {}
    snaps = {}
    nsnap = 0
    rkey = {}
    rkind = {}
    pre = []
    post = []
    info = []  # per command: dict with details

    def phase():
        req = set(store.values())
        for s in snaps.values():
            req.update(s.values())
        return Phase(frozenset(req), dict(store))

    for idx, c in enumerate(cmds):
        num = idx + 1
        pre.append(phase())
        op = c[0]
        d = {"op": op, "num": num}
        if op == 1:
            k, v = c[1], c[2]
            rkey[num] = k
            rkind[num] = VALUE
            store[k] = num
            d["key"] = k
        elif op == 2:
            k = c[1]
            d["key"] = k
            d["exists"] = k in store
            rkey[num] = k
            rkind[num] = DELETE
            if k in store:
                del store[k]
        elif op == 3:
            k = c[1]
            d["want"] = store.get(k)
        elif op == 4:
            nsnap += 1
            snaps[nsnap] = dict(store)
        elif op == 5:
            del snaps[c[1]]
        elif op == 6:
            d["want"] = snaps[c[1]].get(c[2])
        post.append(phase())
        info.append(d)
    live_until = {}
    for i in range(len(cmds)):
        for r in pre[i].req:
            live_until[r] = i
        for r in post[i].req:
            live_until[r] = i + 1
    return pre, post, rkey, rkind, info, live_until
