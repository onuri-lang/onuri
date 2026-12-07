# The routing table: at most 8 routes, looked up by longest prefix match.
#
# A route says that the addresses inside `prefix/length` are reached out of interface `ifc`,
# either directly (gateway 0: the destination itself is the next hop) or through the router
# at `gateway`. The table keeps the routes in the order they were added; that order is never
# visible, because lookups pick by prefix length and ROUTES sorts.
#
# Routes over an interface that is down (or not configured yet) stay in the table but are
# skipped by lookups, so a shorter route over an interface that is up can take over until the
# interface comes back.

from codes import (
    BAD_ARG, EXISTS, FULL, MAX_ROUTES, NOT_FOUND, CommandError, covers, valid_prefix,
)


class Route:
    """`prefix/length` is reached through interface `ifc`, via `gateway` (0: attached)."""

    def __init__(self, prefix, length, ifc, gateway):
        self.prefix = prefix
        self.length = length
        self.ifc = ifc
        self.gateway = gateway

    def next_hop(self, dst):
        """The address the packet is handed to: the gateway, or `dst` itself."""
        if self.gateway != 0:
            return self.gateway
        return dst

    def words(self):
        return [self.prefix, self.length, self.ifc, self.gateway]


class RouteTable:
    def __init__(self):
        self.routes = []

    def find(self, prefix, length):
        for i, r in enumerate(self.routes):
            if r.prefix == prefix and r.length == length:
                return i
        return None

    def add(self, prefix, length, ifc, gateway, interfaces):
        """ROUTE: checks in the order of the text, then adds the route."""
        if not valid_prefix(prefix, length):
            raise CommandError(BAD_ARG)
        interfaces.check(ifc)
        if self.find(prefix, length) is not None:
            raise CommandError(EXISTS)
        if len(self.routes) == MAX_ROUTES:
            raise CommandError(FULL)
        self.routes.append(Route(prefix, length, ifc, gateway))

    def remove(self, prefix, length):
        """UNROUTE."""
        if length > 32:
            raise CommandError(BAD_ARG)
        i = self.find(prefix, length)
        if i is None:
            raise CommandError(NOT_FOUND)
        del self.routes[i]

    def lookup(self, dst, interfaces):
        """The route for `dst`: the longest prefix that covers it, over interfaces that are up.

        Two routes never have the same prefix and length, so two covering routes of the same
        length cannot exist and there is no tie to break.
        """
        # Deliberately inefficient variant (ADR-0054): each candidate is checked against every
        # other route, and each of those is looked up again by a scan of the table (O(n^3)).
        for r in self.routes:
            if not interfaces.is_up(r.ifc) or not covers(r.prefix, r.length, dst):
                continue
            beaten = False
            for o in self.routes:
                k = self.find(o.prefix, o.length)
                if interfaces.is_up(o.ifc) and covers(o.prefix, o.length, dst) and self.routes[k].length > r.length:
                    beaten = True
            if not beaten:
                return r
        return None

    def listing(self):
        """ROUTES: longest prefix first, then the smallest prefix."""
        ordered = sorted(self.routes, key=lambda r: (-r.length, r.prefix))
        out = [len(ordered)]
        for r in ordered:
            out.extend(r.words())
        return out
