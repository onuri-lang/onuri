"""Second prototype reference for `nandkv` (design O, offline; ADR-0056 decision 6, amendment 2).

Materially different from design G (`nand_ref.py`):
- **It reads the whole script first** and knows, for every record, the last command after which
  it is still needed (`death`): a value record until its key is written again and every snapshot
  that holds it is freed; a delete record until its key is next PUT.
- **Placement by expiry, several pages open at once.** A record (a command's own or a copy) goes
  to the page with a free slot whose records die closest to it, so pages tend to die whole; a
  fresh page is opened only when no open page is close and a spare empty page stays in reserve.
  G has one open page and writes in arrival order.
- **Cleaning by lookahead.** Cleaning starts when the free slots would not cover the writes of
  the next few commands plus a page of reserve; a page whose records are all dead is erased first
  (no copies); otherwise the victim is the page with the fewest records still needed, ties going
  to the page whose needed records live longest (moving those is not wasted). G cleans at a fixed
  threshold and picks only by the count of needed records.
- **Wear is scheduled from counts ahead of time:** before the gap reaches `W`, an empty page at
  the lowest count is erased in spare budget; a cold page (lowest count) becomes the victim when
  nothing else may be erased.

The per-action rules are the contract's, so the needed-record test (what must survive an erase)
is the same relation as in G; the policies around it are different.

run(words) -> output words; raises Stuck if this design finds no valid next step.
"""

NONE = 4294967295
INF = 10 ** 9
LOOK = 3      # commands of writes looked ahead when deciding to clean
NEAR = 8      # expiry distance (commands) under which a record joins an open page


class Stuck(Exception):
    pass


def parse(w):
    P, S, W, M = w[:4]
    ar = {1: 2, 2: 1, 3: 1, 4: 0, 5: 1, 6: 2}
    cmds, i = [], 4
    while i < len(w):
        cmds.append((w[i], tuple(w[i + 1:i + 1 + ar[w[i]]])))
        i += 1 + ar[w[i]]
    return P, S, W, M, cmds


def lifetimes(cmds):
    """death[n]: the last command number after which record n is still needed (INF: to the end).
    writes[c]: 1 if command c writes a record (a PUT, or a DEL of a key some record named)."""
    store, snaps, nsnap = {}, {}, 0
    death, writes, named = {}, {}, set()
    # value records: simulate the needed set after every command
    for idx, (op, a) in enumerate(cmds):
        num = idx + 1
        writes[num] = 0
        if op == 1:
            store[a[0]] = num
            named.add(a[0])
            writes[num] = 1
        elif op == 2:
            if a[0] in named:
                writes[num] = 1
            store.pop(a[0], None)
            named.add(a[0])
        elif op == 4:
            nsnap += 1
            snaps[nsnap] = dict(store)
        elif op == 5:
            del snaps[a[0]]
        need = set(store.values())
        for m in snaps.values():
            need.update(m.values())
        for n in need:
            death[n] = num
    last = len(cmds)
    for n, d in list(death.items()):
        if d == last:
            death[n] = INF
    # delete records: until the key's next PUT
    for idx, (op, a) in enumerate(cmds):
        if op != 2:
            continue
        d = INF
        for j in range(idx + 1, len(cmds)):
            if cmds[j][0] == 1 and cmds[j][1][0] == a[0]:
                d = j + 1
                break
        death[idx + 1] = d
    return death, writes


def run(w):
    P, S, W, M, cmds = parse(w)
    death, writes = lifetimes(cmds)
    slot = [None] * (P * S)
    ec = [0] * P
    recs = {}
    store, snaps = {}, {}
    nsnap = 0
    victim = [None]
    out = []

    def fill(p):
        n = 0
        while n < S and slot[p * S + n] is not None:
            n += 1
        return n

    def needed(n, v):
        """Must record n survive the erase of page v?"""
        if any(slot[a] == n for a in range(P * S) if a // S != v):
            return False
        isv, k = recs[n]
        if isv:
            return store.get(k) == n or any(m.get(k) == n for m in snaps.values())
        if k in store:
            return False
        newest = max((x for x in slot if x is not None and recs[x][1] == k), default=None)
        if newest != n:
            return False
        return any(slot[a] is not None and recs[slot[a]][1] == k and slot[a] < n
                   for a in range(P * S) if a // S != v)

    def gap(e):
        return max(e) - min(e)

    def can_erase(p):
        e = list(ec)
        e[p] += 1
        return gap(e) <= W

    def tag(p):
        """When page p's records are all dead: the latest death among them."""
        return max((death.get(slot[p * S + j], INF) for j in range(fill(p))), default=None)

    def empties(excl=None):
        return [p for p in range(P) if fill(p) == 0 and p != excl and p != victim[0]]

    def dest(d, excl):
        """The page for a record that dies after command d."""
        open_ = [p for p in range(P) if 0 < fill(p) < S and p != excl and p != victim[0]]
        emp = empties(excl)
        best = None
        if open_:
            best = min(open_, key=lambda p: (abs(min(tag(p), 10 ** 6) - min(d, 10 ** 6)), -fill(p), p))
            if abs(min(tag(best), 10 ** 6) - min(d, 10 ** 6)) <= NEAR or len(emp) < 2:
                return best
        if emp:
            return min(emp, key=lambda p: (ec[p], p))
        if best is not None:
            return best
        raise Stuck("no page to write")

    def free_slots():
        return sum(S - fill(p) for p in range(P) if p != victim[0])

    def upcoming(num):
        return sum(writes.get(c, 0) for c in range(num, num + LOOK))

    def actions(num):
        acts = []
        guard = 0
        while len(acts) < M and guard < 64:
            guard += 1
            v = victim[0]
            if v is None:
                # a page with nothing needed costs one ERASE: take it when space is short
                short = free_slots() < S + upcoming(num)
                dead = [p for p in range(P) if fill(p) > 0
                        and not any(needed(slot[p * S + j], p) for j in range(fill(p)))]
                dead = [p for p in dead if can_erase(p)]
                if dead and short:
                    p = min(dead, key=lambda p: (ec[p], p))
                    for j in range(S):
                        slot[p * S + j] = None
                    ec[p] += 1
                    acts.append((2, p))
                    continue
                # wear ahead: an empty page at the lowest count, when the gap is at W - 0
                lo = min(ec)
                if gap(ec) >= W:
                    low_empty = [p for p in empties() if ec[p] == lo and can_erase(p)]
                    if low_empty and short:
                        p = low_empty[0]
                        ec[p] += 1
                        acts.append((2, p))
                        continue
                if not short:
                    break
                cand = [p for p in range(P) if fill(p) > 0 and can_erase(p)]
                if cand:
                    def key(p):
                        live = [slot[p * S + j] for j in range(fill(p)) if needed(slot[p * S + j], p)]
                        return (len(live), -min((death.get(x, INF) for x in live), default=INF),
                                ec[p], p)
                    victim[0] = min(cand, key=key)
                else:
                    low_empty = [p for p in empties() if ec[p] == lo]
                    if low_empty and can_erase(low_empty[0]):
                        p = low_empty[0]
                        ec[p] += 1
                        acts.append((2, p))
                        continue
                    lowp = [p for p in range(P) if ec[p] == lo and fill(p) > 0]
                    if not lowp:
                        raise Stuck("wear: no low page")
                    victim[0] = lowp[0]
                continue
            todo = [slot[v * S + j] for j in range(fill(v)) if needed(slot[v * S + j], v)]
            if todo:
                n = max(todo, key=lambda x: (death.get(x, INF), x))
                src = next(v * S + j for j in range(S) if slot[v * S + j] == n)
                p = dest(death.get(n, INF), v)
                d = p * S + fill(p)
                slot[d] = n
                acts.append((1, src, d))
                continue
            if not can_erase(v):
                lo = min(ec)
                low_empty = [p for p in empties() if ec[p] == lo and can_erase(p)]
                if low_empty:
                    p = low_empty[0]
                    ec[p] += 1
                    acts.append((2, p))
                    continue
                victim[0] = None
                break
            for j in range(S):
                slot[v * S + j] = None
            ec[v] += 1
            acts.append((2, v))
            victim[0] = None
        return acts

    def write(num):
        p = dest(death.get(num, INF), None)
        d = p * S + fill(p)
        slot[d] = num
        return d

    for ci, (op, a) in enumerate(cmds):
        num = ci + 1
        acts = actions(num)
        out.append(len(acts))
        for x in acts:
            out.extend(x)
        if op == 1:
            k, _ = a
            recs[num] = (True, k)
            out.append(write(num))
            store[k] = num
        elif op == 2:
            (k,) = a
            store.pop(k, None)
            if any(x is not None and recs[x][1] == k for x in slot):
                recs[num] = (False, k)
                out.append(write(num))
            else:
                out.append(NONE)
        elif op in (3, 6):
            want = store.get(a[0]) if op == 3 else snaps[a[0]].get(a[1])
            out.append(NONE if want is None else next(i for i, x in enumerate(slot) if x == want))
        elif op == 4:
            nsnap += 1
            snaps[nsnap] = dict(store)
        else:
            del snaps[a[0]]
    return out
