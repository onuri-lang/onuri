# What happens to a packet: header checks, local delivery, TTL, route, MTU, neighbour.
#
# receive() is the whole path of one PACKET command. It returns the words the command
# outputs: the verdict, and for a forwarded packet the outgoing interface, the MAC of the
# next hop, the new TTL and the new checksum.
#
# The order of the steps is part of the router's behaviour, because each verdict is counted
# in a different counter of the interface the packet arrived on:
#
#   interface exists and is up, TTL and length in range   command errors, nothing counted
#   (from here on the packet counts in rx)
#   checksum                                               BAD_CHECKSUM, counted in bad
#   access list                                            DENIED, counted in dropped
#   addressed to the router                                LOCAL, counted in local
#   TTL 0 or 1                                             TTL_EXCEEDED, counted in dropped
#   route for the destination                              NO_ROUTE, counted in dropped
#   length within the MTU of the outgoing interface        TOO_BIG, counted in dropped
#   live neighbour entry for the next hop                  NO_NEIGHBOUR, counted in dropped
#   forwarded                                              counted in tx of the outgoing one
#
# A packet for the router is delivered whatever its TTL: the TTL only matters to packets the
# router passes on.

from codes import (
    BAD_ARG, BAD_CHECKSUM, DENIED, FORWARDED, LOCAL, MAX_LEN, MAX_TTL, NO_NEIGHBOUR, NO_ROUTE,
    TOO_BIG, TTL_EXCEEDED, WORD, CommandError,
)


def checksum(src, dst, ttl, length):
    """NOT(src + dst + (ttl * 65536 + length)), the sum taken modulo 2^32."""
    total = (src + dst + (ttl << 16 | length)) & WORD
    return ~total & WORD


class Header:
    def __init__(self, src, dst, ttl, length, chk):
        self.src = src
        self.dst = dst
        self.ttl = ttl
        self.length = length
        self.chk = chk

    def valid_checksum(self):
        return checksum(self.src, self.dst, self.ttl, self.length) == self.chk


def drop(port, verdict):
    """Count a dropped packet on the interface it arrived on."""
    port.counters.dropped += 1
    return [verdict]


def forward(router, port, h):
    """Route a packet that is not for the router: TTL, route, MTU, neighbour."""
    if h.ttl <= 1:
        return drop(port, TTL_EXCEEDED)
    route = router.routes.lookup(h.dst, router.interfaces)
    if route is None:
        return drop(port, NO_ROUTE)
    if h.length > router.interfaces.mtu(route.ifc):
        return drop(port, TOO_BIG)
    mac = router.neighbours.resolve(route.next_hop(h.dst))
    if mac is None:
        return drop(port, NO_NEIGHBOUR)
    ttl = h.ttl - 1
    router.interfaces.ports[route.ifc].counters.tx += 1
    return [FORWARDED, route.ifc, mac, ttl, checksum(h.src, h.dst, ttl, h.length)]


def receive(router, number, h):
    """PACKET: a packet with header `h` arrives on interface `number`."""
    port = router.interfaces.receiving(number)
    if h.ttl > MAX_TTL or h.length > MAX_LEN:
        raise CommandError(BAD_ARG)
    port.counters.rx += 1
    if not h.valid_checksum():
        port.counters.bad += 1
        return [BAD_CHECKSUM]
    if not router.acl.permits(h.src, h.dst):
        return drop(port, DENIED)
    if router.interfaces.is_local(h.dst):
        port.counters.local += 1
        return [LOCAL]
    return forward(router, port, h)
