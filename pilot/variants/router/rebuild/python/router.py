# The router's state and the dispatch of every command.
#
# Each command has a handler method below. A handler makes the checks of its command in the
# order of the task text and raises CommandError on the first one that fails, before it
# changes anything; otherwise it returns the words the command outputs, status first.
#
# The opcodes and their operand counts are in reader.ARITY; this file maps each opcode to its
# handler (COMMANDS at the bottom).

import forwarding
from acl import AccessList
from codes import NO_ROUTE, OK, CommandError
from interfaces import Interfaces
from neighbours import NeighbourCache
from routes import RouteTable


class Router:
    """The interfaces, the routing table, the neighbour cache and the access list."""

    def __init__(self):
        self.interfaces = Interfaces()
        self.routes = RouteTable()
        self.neighbours = NeighbourCache()
        self.acl = AccessList()

    # --- configuration -------------------------------------------------------------------

    def ifup(self, a):
        """IFUP i addr mtu: configure interface i and bring it up."""
        number, addr, mtu = a
        self.interfaces.configure(number, addr, mtu)
        return [OK]

    def ifdown(self, a):
        """IFDOWN i: take interface i down; it keeps its address and counters."""
        (number,) = a
        self.interfaces.shut(number)
        return [OK]

    def route(self, a):
        """ROUTE p l i gw: add a route to p/l out of interface i via gw (0: attached)."""
        prefix, length, ifc, gateway = a
        self.routes.add(prefix, length, ifc, gateway, self.interfaces)
        return [OK]

    def unroute(self, a):
        """UNROUTE p l: remove the route to p/l."""
        prefix, length = a
        self.routes.remove(prefix, length)
        return [OK]

    def neigh(self, a):
        """NEIGH addr mac: learn (or refresh) a neighbour entry at the current time."""
        addr, mac = a
        self.neighbours.learn(addr, mac)
        return [OK]

    def tick(self, a):
        """TICK n: move the clock; neighbour entries age with it."""
        (n,) = a
        self.neighbours.tick(n)
        return [OK]

    def acl_add(self, a):
        """ACL action sp sl dp dl: append a rule to the access list."""
        action, src, src_len, dst, dst_len = a
        self.acl.add(action, src, src_len, dst, dst_len)
        return [OK]

    # --- traffic -------------------------------------------------------------------------

    def packet(self, a):
        """PACKET i src dst ttl len chk: a packet arrives on interface i."""
        number, src, dst, ttl, length, chk = a
        header = forwarding.Header(src, dst, ttl, length, chk)
        return forwarding.receive(self, number, header)

    # --- queries -------------------------------------------------------------------------

    def stats(self, a):
        """STATS i: the counters of interface i."""
        (number,) = a
        return [OK] + self.interfaces.stats(number)

    def lookup(self, a):
        """LOOKUP addr: the interface and gateway of the route for addr."""
        (addr,) = a
        route = self.routes.lookup(addr, self.interfaces)
        if route is None:
            raise CommandError(NO_ROUTE)
        return [OK, route.ifc, route.gateway]

    def list_routes(self, a):
        """ROUTES: every route, longest prefix first."""
        return [OK] + self.routes.listing()

    def list_neighbours(self, a):
        """NEIGHBOURS: every live neighbour entry, by address."""
        return [OK] + self.neighbours.listing()

    def run(self, op, args):
        """Runs one command; the words it outputs, status first."""
        self.neighbours.rebuild()
        handler = COMMANDS.get(op)
        if handler is None:
            raise AssertionError(f"opcode {op} passed the reader")
        try:
            return handler(self, args)
        except CommandError as e:
            return [e.code]

    def report(self):
        """The words output at the end of the run."""
        return self.interfaces.report()


# Opcode -> handler. The reader knows the same opcodes (reader.ARITY).
COMMANDS = {
    1: Router.ifup,
    2: Router.ifdown,
    3: Router.route,
    4: Router.unroute,
    5: Router.neigh,
    6: Router.tick,
    7: Router.packet,
    8: Router.stats,
    9: Router.lookup,
    10: Router.list_routes,
    11: Router.list_neighbours,
    12: Router.acl_add,
}
