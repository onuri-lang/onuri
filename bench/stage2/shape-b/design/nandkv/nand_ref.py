"""Prototype Python reference for `nandkv` (design G: one open page, incremental cleaning of one
victim page at a time within the action budget, wear kept by choosing victims and erasing empty
low-count pages).

run(words, mistakes=()) -> output words; raises Stuck if this design finds no valid next step.
Mistake switches (plausible first-try errors):
  'notomb'     DEL never writes a delete record
  'nowear'     victims chosen and erased without regard to the wear gap
  'nosnap'     records kept only for the store's current versions, not for snapshots
  'budget'     a victim is cleaned in one go, even past M actions
  'oldver'     GET answers with the first slot holding any value record of the key
  'eraseopen'  the page being written may be chosen as a victim
"""

NONE = 4294967295


class Stuck(Exception):
    pass


def run(w, mistakes=()):
    P, S, W, M = w[:4]
    ar = {1: 2, 2: 1, 3: 1, 4: 0, 5: 1, 6: 2}
    cmds, i = [], 4
    while i < len(w):
        cmds.append((w[i], w[i + 1:i + 1 + ar[w[i]]]))
        i += 1 + ar[w[i]]
    slot = [None] * (P * S)
    ec = [0] * P
    recs = {}
    store, snaps = {}, {}
    nsnap = 0
    st = {"open": None, "victim": None}
    out = []

    def fill(p):
        n = 0
        while n < S and slot[p * S + n] is not None:
            n += 1
        return n

    def empty_pages():
        return [p for p in range(P) if fill(p) == 0 and p != st["open"] and p != st["victim"]]

    def dest():
        o = st["open"]
        if o is None or fill(o) == S:
            cands = empty_pages()
            if not cands:
                raise Stuck("no page to write")
            o = min(cands, key=lambda p: (ec[p], p))
            st["open"] = o
        return o * S + fill(o)

    def needed(n, victim):
        """Must record n survive the erase of page `victim`?"""
        if any(slot[a] == n for a in range(P * S) if a // S != victim):
            return False
        isv, k = recs[n]
        if isv:
            if store.get(k) == n:
                return True
            if "nosnap" not in mistakes and any(m.get(k) == n for m in snaps.values()):
                return True
            return False
        if k in store:
            return False
        newest = max((x for x in slot if x is not None and recs[x][1] == k), default=None)
        if newest != n:
            return False
        return any(slot[a] is not None and recs[slot[a]][1] == k and slot[a] < n
                   for a in range(P * S) if a // S != victim)

    def gap_after(p):
        e = list(ec)
        e[p] += 1
        return max(e) - min(e)

    def free_slots():
        o = st["open"]
        f = (S - fill(o)) if o is not None else 0
        return f + S * len(empty_pages())

    def pick_victim():
        cand = [p for p in range(P) if fill(p) > 0 and (p != st["open"] or "eraseopen" in mistakes)]
        def cost(p):
            return sum(1 for j in range(S) if slot[p * S + j] is not None and needed(slot[p * S + j], p))
        ok = [p for p in cand if "nowear" in mistakes or gap_after(p) <= W]
        if ok:
            return min(ok, key=lambda p: (cost(p), ec[p], p))
        return None

    def actions():
        acts = []
        limit = 10 ** 6 if "budget" in mistakes else M
        guard = 0
        while len(acts) < limit:
            guard += 1
            if guard > 100:
                break
            v = st["victim"]
            if v is None:
                if free_slots() >= S + 2:
                    break
                lo = min(ec)
                low_empty = [p for p in empty_pages() if ec[p] == lo]
                v = pick_victim()
                if v is None:
                    if low_empty and gap_after(low_empty[0]) <= W:
                        p = low_empty[0]
                        acts.append((2, p))
                        ec[p] += 1
                        continue
                    lowp = [p for p in range(P) if ec[p] == lo and p != st["open"]]
                    if not lowp:
                        raise Stuck("wear: no low page")
                    v = lowp[0]
                st["victim"] = v
                continue
            todo = [slot[v * S + j] for j in range(S)
                    if slot[v * S + j] is not None and needed(slot[v * S + j], v)]
            if todo:
                n = todo[0]
                src = next(v * S + j for j in range(S) if slot[v * S + j] == n)
                d = dest()
                slot[d] = n
                acts.append((1, src, d))
                continue
            if "nowear" not in mistakes and gap_after(v) > W:
                lo = min(ec)
                low_empty = [p for p in empty_pages() if ec[p] == lo]
                if low_empty:
                    p = low_empty[0]
                    acts.append((2, p))
                    ec[p] += 1
                    continue
                st["victim"] = None
                break
            for j in range(S):
                slot[v * S + j] = None
            ec[v] += 1
            acts.append((2, v))
            st["victim"] = None
            if st["open"] == v:
                st["open"] = None
        return acts

    for ci, (op, a) in enumerate(cmds):
        num = ci + 1
        acts = actions()
        out.append(len(acts))
        for x in acts:
            out.extend(x)
        if op == 1:
            k, v = a
            recs[num] = (True, k)
            d = dest()
            slot[d] = num
            store[k] = num
            out.append(d)
        elif op == 2:
            (k,) = a
            store.pop(k, None)
            if "notomb" not in mistakes and any(x is not None and recs[x][1] == k for x in slot):
                recs[num] = (False, k)
                d = dest()
                slot[d] = num
                out.append(d)
            else:
                out.append(NONE)
        elif op in (3, 6):
            if op == 3:
                k = a[0]
                want = store.get(k)
            else:
                k = a[1]
                want = snaps[a[0]].get(k)
            if want is None:
                out.append(NONE)
            elif "oldver" in mistakes and op == 3:
                out.append(next(i for i, x in enumerate(slot) if x is not None and recs[x] == (True, k)))
            else:
                out.append(next(i for i, x in enumerate(slot) if x == want))
        elif op == 4:
            nsnap += 1
            snaps[nsnap] = dict(store)
        else:
            del snaps[a[0]]
    return out
