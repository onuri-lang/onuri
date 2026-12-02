# The router's interfaces: their addresses, MTUs, state and counters.
#
# Interfaces are numbered 1 to 4. One is "configured" once IFUP has succeeded on it, and
# stays configured (IFDOWN only takes it down). Counters are kept per interface for the
# whole run and are reported by STATS and at the end.
#
# Which packets count where:
#   rx       every packet that got past the interface and range checks of PACKET
#   tx       counted on the outgoing interface when a packet is forwarded
#   local    the packet was for the router (one of its addresses, or broadcast)
#   bad      the packet's checksum was wrong
#   dropped  denied, TTL exceeded, no route, too big, no neighbour

from codes import (
    BAD_ARG, BAD_IF, BROADCAST, EXISTS, IF_DOWN, INTERFACES, MAX_MTU, MIN_MTU,
    CommandError,
)


class Counters:
    """What happened to the packets of one interface."""

    def __init__(self):
        self.rx = 0       # packets received on the interface
        self.tx = 0       # packets forwarded out of it
        self.local = 0    # received and delivered to the router itself
        self.bad = 0      # received with a wrong checksum
        self.dropped = 0  # received and dropped for any other reason

    def words(self):
        """The counters in the order STATS and the final report use."""
        return [self.rx, self.tx, self.local, self.bad, self.dropped]


class Interface:
    """One port of the router."""

    def __init__(self, number):
        self.number = number
        self.addr = 0
        self.mtu = 0
        self.up = False
        self.counters = Counters()

    @property
    def configured(self):
        # Address 0 is refused by IFUP, so a non-zero address means IFUP succeeded.
        return self.addr != 0


class Interfaces:
    """The four interfaces, indexed by their number."""

    def __init__(self):
        self.ports = {n: Interface(n) for n in range(1, INTERFACES + 1)}

    def check(self, number):
        """The interface `number`; BAD_IF if there is none."""
        if number not in self.ports:
            raise CommandError(BAD_IF)
        return self.ports[number]

    def receiving(self, number):
        """The interface a packet arrives on: it must exist and be up."""
        port = self.check(number)
        if not port.up:
            raise CommandError(IF_DOWN)
        return port

    def is_up(self, number):
        port = self.ports.get(number)
        return port is not None and port.up

    def mtu(self, number):
        return self.ports[number].mtu

    def configure(self, number, addr, mtu):
        """IFUP: set the address and MTU and bring the interface up."""
        port = self.check(number)
        if addr == 0 or addr == BROADCAST:
            raise CommandError(BAD_ARG)
        if mtu < MIN_MTU or mtu > MAX_MTU:
            raise CommandError(BAD_ARG)
        for other in self.ports.values():
            if other.number != number and other.addr == addr:
                raise CommandError(EXISTS)
        port.addr = addr
        port.mtu = mtu
        port.up = True

    def shut(self, number):
        """IFDOWN: take an interface that is up down."""
        port = self.check(number)
        if not port.up:
            raise CommandError(IF_DOWN)
        port.up = False

    def is_local(self, dst):
        """Whether a packet for `dst` is for the router: broadcast, or the address of any
        interface that is up, whichever interface the packet arrived on."""
        if dst == BROADCAST:
            return True
        return any(p.up and p.addr == dst for p in self.ports.values())

    def stats(self, number):
        return self.check(number).counters.words()

    def report(self):
        """The final report: number and counters of every configured interface."""
        out = []
        for number in sorted(self.ports):
            port = self.ports[number]
            if port.configured:
                out.append(number)
                out.extend(port.counters.words())
        return out
