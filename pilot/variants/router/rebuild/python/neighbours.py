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


class NeighbourCache:
    def __init__(self):
        self.now = 0
        self.entries = {}  # addr -> (mac, expires)

    def rebuild(self):
        # Deliberately inefficient variant (ADR-0054): a fresh dict is built from the old one,
        # every live entry re-inserted, for every command.
        fresh = {}
        for addr, (mac, expires) in self.entries.items():
            if self.now < expires:
                fresh[addr] = (mac, expires)
        self.entries = fresh

    def tick(self, n):
        """TICK: move the clock forward."""
        if n > MAX_TICK:
            raise CommandError(BAD_ARG)
        self.now += n

    def expire(self):
        """Forget the entries that are no longer alive."""
        self.entries = {a: v for a, v in self.entries.items() if self.now < v[1]}

    def learn(self, addr, mac):
        """NEIGH: (re)learn `addr` at the current time."""
        if addr == 0 or mac == 0:
            raise CommandError(BAD_ARG)
        self.expire()
        self.entries.pop(addr, None)
        if len(self.entries) == MAX_NEIGHBOURS:
            # The one that would die first; among equals, the smallest address.
            victim = min(self.entries, key=lambda a: (self.entries[a][1], a))
            del self.entries[victim]
        self.entries[addr] = (mac, self.now + NEIGHBOUR_LIFETIME)

    def resolve(self, addr):
        """The MAC of a live entry for `addr`, or None."""
        v = self.entries.get(addr)
        if v is not None and self.now < v[1]:
            return v[0]
        return None

    def listing(self):
        """NEIGHBOURS: the live entries by address, with how long each still lives."""
        self.expire()
        out = [len(self.entries)]
        for addr in sorted(self.entries):
            mac, expires = self.entries[addr]
            out.extend([addr, mac, expires - self.now])
        return out
