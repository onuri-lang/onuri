"""Chooses the chip actions (MOVE and ERASE) needed before a write.

The search erases pages one at a time. Before erasing a page it copies the
records of that page that must survive (a subset, tried smallest first) into
writable slots elsewhere, then checks the rules. Iterative deepening on the
number of actions makes the first plan found a shortest one.
"""
from itertools import combinations

from chip import writable_addresses, pick_address, holds, wear_ok


def make_room(chip, store):
    """Ensure a writable slot exists; apply and return the actions used."""
    if writable_addresses(chip.slots, chip.P, chip.S):
        return []
    actions = plan_room(chip.slots, chip.erases, chip.P, chip.S, chip.W, chip.M, store)
    if actions is None:
        raise RuntimeError("no plan within the action limit")
    chip.apply(actions)
    return actions


def plan_room(slots, erases, P, S, W, M, store):
    required = store.required_pairs()
    for budget in range(M + 1):
        seen = set()
        found = _search(slots, erases, budget, P, S, W, store, required, seen)
        if found is not None:
            return found
    return None


def _search(slots, erases, budget, P, S, W, store, required, seen):
    if writable_addresses(slots, P, S):
        return []
    if budget == 0:
        return None
    state = (tuple(slots), tuple(erases), budget)
    if state in seen:
        return None
    seen.add(state)
    for p in sorted(range(P), key=lambda q: (erases[q], q)):
        new_erases = list(erases)
        new_erases[p] += 1
        if not wear_ok(new_erases, W):
            continue
        recs = []
        distinct = set()
        for j in range(S):
            addr = p * S + j
            rec = slots[addr]
            if rec is None or rec in distinct:
                continue
            distinct.add(rec)
            recs.append((addr, rec))
        for size in range(len(recs) + 1):
            if size + 1 > budget:
                break
            for keep in combinations(recs, size):
                s2 = list(slots)
                moves = []
                ok = True
                for src, rec in keep:
                    dst = pick_address(s2, P, S, exclude=p)
                    if dst is None:
                        ok = False
                        break
                    s2[dst] = rec
                    moves.append(('M', src, dst))
                if not ok:
                    continue
                for j in range(S):
                    s2[p * S + j] = None
                if not holds(s2, new_erases, W, store, required):
                    continue
                rest = _search(s2, new_erases, budget - size - 1, P, S, W, store, required, seen)
                if rest is not None:
                    return moves + [('E', p)] + rest
    return None
