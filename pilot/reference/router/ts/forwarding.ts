// What happens to a packet: header checks, local delivery, TTL, route, MTU, neighbour.
//
// receive() is the whole path of one PACKET command. It returns the words the command
// outputs: the verdict, and for a forwarded packet the outgoing interface, the MAC of the
// next hop, the new TTL and the new checksum.
//
// The order of the steps is part of the router's behaviour, because each verdict is counted
// in a different counter of the interface the packet arrived on:
//
//   interface exists and is up, TTL and length in range   command errors, nothing counted
//   (from here on the packet counts in rx)
//   checksum                                               BAD_CHECKSUM, counted in bad
//   access list                                            DENIED, counted in dropped
//   addressed to the router                                LOCAL, counted in local
//   TTL 0 or 1                                             TTL_EXCEEDED, counted in dropped
//   route for the destination                              NO_ROUTE, counted in dropped
//   length within the MTU of the outgoing interface        TOO_BIG, counted in dropped
//   live neighbour entry for the next hop                  NO_NEIGHBOUR, counted in dropped
//   forwarded                                              counted in tx of the outgoing one
//
// A packet for the router is delivered whatever its TTL: the TTL only matters to packets the
// router passes on.

import {
  BAD_ARG,
  BAD_CHECKSUM,
  CommandError,
  DENIED,
  FORWARDED,
  LOCAL,
  MAX_LEN,
  MAX_TTL,
  NO_NEIGHBOUR,
  NO_ROUTE,
  TOO_BIG,
  TTL_EXCEEDED,
} from "./codes.ts";
import type { Interface } from "./interfaces.ts";
import type { Router } from "./router.ts";

/** NOT(src + dst + (ttl * 65536 + length)), the sum taken modulo 2^32. */
export function checksum(src: number, dst: number, ttl: number, length: number): number {
  const total = (src + dst + ttl * 65536 + length) % 2 ** 32;
  return ~total >>> 0;
}

export class Header {
  src: number;
  dst: number;
  ttl: number;
  length: number;
  chk: number;

  constructor(src: number, dst: number, ttl: number, length: number, chk: number) {
    this.src = src;
    this.dst = dst;
    this.ttl = ttl;
    this.length = length;
    this.chk = chk;
  }

  validChecksum(): boolean {
    return checksum(this.src, this.dst, this.ttl, this.length) === this.chk;
  }
}

/** Count a dropped packet on the interface it arrived on. */
function drop(port: Interface, verdict: number): number[] {
  port.counters.dropped++;
  return [verdict];
}

/** Route a packet that is not for the router: TTL, route, MTU, neighbour. */
function forward(router: Router, port: Interface, h: Header): number[] {
  if (h.ttl <= 1) return drop(port, TTL_EXCEEDED);
  const route = router.routes.lookup(h.dst, router.interfaces);
  if (route === null) return drop(port, NO_ROUTE);
  if (h.length > router.interfaces.mtu(route.ifc)) return drop(port, TOO_BIG);
  const mac = router.neighbours.resolve(route.nextHop(h.dst));
  if (mac === null) return drop(port, NO_NEIGHBOUR);
  const ttl = h.ttl - 1;
  router.interfaces.ports[route.ifc].counters.tx++;
  return [FORWARDED, route.ifc, mac, ttl, checksum(h.src, h.dst, ttl, h.length)];
}

/** PACKET: a packet with header `h` arrives on interface `number`. */
export function receive(router: Router, number: number, h: Header): number[] {
  const port = router.interfaces.receiving(number);
  if (h.ttl > MAX_TTL || h.length > MAX_LEN) throw new CommandError(BAD_ARG);
  port.counters.rx++;
  if (!h.validChecksum()) {
    port.counters.bad++;
    return [BAD_CHECKSUM];
  }
  if (!router.acl.permits(h.src, h.dst)) return drop(port, DENIED);
  if (router.interfaces.isLocal(h.dst)) {
    port.counters.local++;
    return [LOCAL];
  }
  return forward(router, port, h);
}
