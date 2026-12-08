"""The simulated flash chip: slots, erase counts, and the rules it must keep.

A record is a tuple (kind, key, value, number); kind is VALUE or DELETE.
Slots hold None (empty) or a record. Pages fill from slot 0 upward, so a
page's fill count is the number of its occupied slots.
"""

VALUE = 0
DELETE = 1
NONE_ADDR = 4294967295


def page_fill(slots, S, p):
    base = p * S
    count = 0
    for j in range(S):
        if slots[base + j] is not None:
            count += 1
    return count


def writable_addresses(slots, P, S):
    result = []
    for p in range(P):
        f = page_fill(slots, S, p)
        if f < S:
            result.append(p * S + f)
    return result


def pick_address(slots, P, S, exclude=None):
    """Writable slot in the page with the most records (packs writes), lowest page on ties."""
    best = None
    best_fill = -1
    for p in range(P):
        if p == exclude:
            continue
        f = page_fill(slots, S, p)
        if f < S and f > best_fill:
            best = p * S + f
            best_fill = f
    return best


def wear_ok(erases, W):
    return max(erases) - min(erases) <= W


def holds(slots, erases, W, store, required):
    """Check rules 1-3 for the chip state against the store before the command."""
    if not wear_ok(erases, W):
        return False
    best = {}
    for rec in slots:
        if rec is None:
            continue
        key = rec[1]
        cur = best.get(key)
        if cur is None or rec[3] > cur[3]:
            best[key] = rec
    for key in store.named:
        top = best.get(key)
        entry = store.current.get(key)
        if entry is not None:
            if top is None or top[0] != VALUE or top[3] != entry[1]:
                return False
        elif top is not None and top[0] == VALUE:
            return False
    if required:
        present = set()
        for rec in slots:
            if rec is not None and rec[0] == VALUE:
                present.add((rec[1], rec[3]))
        for pair in required:
            if pair not in present:
                return False
    return True


class Chip:
    def __init__(self, P, S, W, M):
        self.P = P
        self.S = S
        self.W = W
        self.M = M
        self.slots = [None] * (P * S)
        self.erases = [0] * P

    def _check_writable(self, addr):
        p = addr // self.S
        if addr not in writable_addresses(self.slots, self.P, self.S):
            raise RuntimeError("slot %d is not writable (page %d)" % (addr, p))

    def move(self, src, dst):
        if self.slots[src] is None:
            raise RuntimeError("move from empty slot")
        self._check_writable(dst)
        self.slots[dst] = self.slots[src]

    def erase(self, p):
        base = p * self.S
        for j in range(self.S):
            self.slots[base + j] = None
        self.erases[p] += 1

    def write(self, addr, record):
        self._check_writable(addr)
        self.slots[addr] = record

    def apply(self, actions):
        for act in actions:
            if act[0] == 'M':
                self.move(act[1], act[2])
            else:
                self.erase(act[1])

    def pick_write_address(self):
        return pick_address(self.slots, self.P, self.S)

    def find(self, kind, key, num):
        for addr, rec in enumerate(self.slots):
            if rec is not None and rec[0] == kind and rec[1] == key and rec[3] == num:
                return addr
        return NONE_ADDR
