# The neighbour cache: which link address ("MAC") answers for an address.
#
# Entries live for NEIGHBOUR_LIFETIME ticks from the moment they are learned. The clock only
# moves with TICK. At most MAX_NEIGHBOURS entries are alive at once; learning one more evicts
# the entry that would die first.
#
# An entry learned at time t is alive while the clock is below t + NEIGHBOUR_LIFETIME. Dead
# entries are dropped lazily (before a NEIGH or a listing) and are never returned by
# resolve(), so their presence in the list in between does not matter.

from codes import BAD_ARG, MAX_NEIGHBOURS, MAX_TICK, NEIGHBOUR_LIFETIME, CommandError


class Entry:
    def __init__(self, addr, mac, expires):
        self.addr = addr
        self.mac = mac
        self.expires = expires


class NeighbourCache:
    def __init__(self):
        self.now = 0
        self.entries = []

    def tick(self, n):
        """TICK: move the clock forward."""
        if n > MAX_TICK:
            raise CommandError(BAD_ARG)
        self.now += n

    def expire(self):
        """Forget the entries that are no longer alive."""
        self.entries = [e for e in self.entries if self.now < e.expires]

    def learn(self, addr, mac):
        """NEIGH: (re)learn `addr` at the current time."""
        if addr == 0 or mac == 0:
            raise CommandError(BAD_ARG)
        self.expire()
        self.entries = [e for e in self.entries if e.addr != addr]
        if len(self.entries) == MAX_NEIGHBOURS:
            # The one that would die first; among equals, the smallest address.
            victim = min(self.entries, key=lambda e: (e.expires, e.addr))
            self.entries.remove(victim)
        self.entries.append(Entry(addr, mac, self.now + NEIGHBOUR_LIFETIME))

    def resolve(self, addr):
        """The MAC of a live entry for `addr`, or None."""
        for e in self.entries:
            if e.addr == addr and self.now < e.expires:
                return e.mac
        return None

    def listing(self):
        """NEIGHBOURS: the live entries by address, with how long each still lives."""
        self.expire()
        out = [len(self.entries)]
        for e in sorted(self.entries, key=lambda e: e.addr):
            out.extend([e.addr, e.mac, e.expires - self.now])
        return out
