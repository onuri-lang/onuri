"""Parallel register moves built from COPY and SWAP words."""

from words import copy_word, swap_word, PlanFail


def parallel_moves(regs, dest, k, keep=()):
    """Rewrite regs (a list, in place) so that regs[r] == dest[r] for each r in dest.

    Registers not in dest are free to change, except that a value in keep must
    stay held by some register. Returns the COPY/SWAP words in execution order.
    """
    keep = set(keep)
    words = []
    limit = 100 + 20 * k * k
    for _ in range(limit):
        pending = [r for r in sorted(dest) if regs[r] != dest[r]]
        if not pending:
            return words
        for r in pending:
            if dest[r] not in regs:
                raise PlanFail('value missing for a move')

        def holders(w):
            return [f for f in range(k) if regs[f] == w]

        def wanted_elsewhere(w, excl):
            if w in keep:
                return True
            for q in pending:
                if q != excl and dest[q] == w:
                    return True
            return False

        def safe(r):
            # overwriting register r loses nothing that is still needed
            w = regs[r]
            if w is None or not wanted_elsewhere(w, r):
                return True
            return len(holders(w)) >= 2

        # Step A: copy a value straight into its destination.
        moved = False
        for r in pending:
            v = dest[r]
            srcs = [s for s in range(k) if s != r and regs[s] == v]
            if srcs and safe(r):
                words.append(copy_word(r, srcs[0]))
                regs[r] = v
                moved = True
                break
        if moved:
            continue

        # Step B: every pending destination holds something still needed.
        blocked = None
        for q in pending:
            if not safe(q):
                blocked = q
                break
        if blocked is None:
            raise PlanFail('move stuck')
        dkeys = set(dest)
        w = regs[blocked]
        for f in range(k):
            if f in dkeys:
                continue
            if safe(f):
                # park the needed value in a spare register
                words.append(copy_word(f, blocked))
                regs[f] = w
                moved = True
                break
        if moved:
            continue

        # No spare register: exchange with a holder of the wanted value.
        v = dest[blocked]
        srcs = [s for s in range(k) if s != blocked and regs[s] == v]
        if not srcs:
            raise PlanFail('no source for a move')
        srcs.sort(key=lambda s: 1 if (s in dkeys and regs[s] == dest[s]) else 0)
        s = srcs[0]
        words.append(swap_word(blocked, s))
        regs[blocked], regs[s] = regs[s], regs[blocked]
    raise PlanFail('move limit reached')
