// The router's interfaces: their addresses, MTUs, state and counters.
//
// Interfaces are numbered 1 to 4. One is "configured" once IFUP has succeeded on it, and
// stays configured (IFDOWN only takes it down). Counters are kept per interface for the
// whole run and are reported by STATS and at the end.
//
// Which packets count where:
//   rx       every packet that got past the interface and range checks of PACKET
//   tx       counted on the outgoing interface when a packet is forwarded
//   local    the packet was for the router (one of its addresses, or broadcast)
//   bad      the packet's checksum was wrong
//   dropped  denied, TTL exceeded, no route, too big, no neighbour

import {
  BAD_ARG,
  BAD_IF,
  BROADCAST,
  CommandError,
  EXISTS,
  IF_DOWN,
  INTERFACES,
  MAX_MTU,
  MIN_MTU,
} from "./codes.ts";

/** What happened to the packets of one interface. */
export class Counters {
  rx = 0; // packets received on the interface
  tx = 0; // packets forwarded out of it
  local = 0; // received and delivered to the router itself
  bad = 0; // received with a wrong checksum
  dropped = 0; // received and dropped for any other reason

  /** The counters in the order STATS and the final report use. */
  words(): number[] {
    return [this.rx, this.tx, this.local, this.bad, this.dropped];
  }
}

/** One port of the router. */
export class Interface {
  number: number;
  addr = 0;
  mtu = 0;
  up = false;
  counters = new Counters();

  constructor(number: number) {
    this.number = number;
  }

  /** Address 0 is refused by IFUP, so a non-zero address means IFUP succeeded. */
  configured(): boolean {
    return this.addr !== 0;
  }
}

/** The four interfaces, indexed by their number. */
export class Interfaces {
  ports: Interface[] = [];

  constructor() {
    for (let n = 1; n <= INTERFACES; n++) this.ports[n] = new Interface(n);
  }

  /** The interface `number`; BAD_IF if there is none. */
  check(number: number): Interface {
    if (number < 1 || number > INTERFACES) throw new CommandError(BAD_IF);
    return this.ports[number];
  }

  /** The interface a packet arrives on: it must exist and be up. */
  receiving(number: number): Interface {
    const port = this.check(number);
    if (!port.up) throw new CommandError(IF_DOWN);
    return port;
  }

  isUp(number: number): boolean {
    return number >= 1 && number <= INTERFACES && this.ports[number].up;
  }

  mtu(number: number): number {
    return this.ports[number].mtu;
  }

  /** IFUP: set the address and MTU and bring the interface up. */
  configure(number: number, addr: number, mtu: number): void {
    const port = this.check(number);
    if (addr === 0 || addr === BROADCAST) throw new CommandError(BAD_ARG);
    if (mtu < MIN_MTU || mtu > MAX_MTU) throw new CommandError(BAD_ARG);
    for (let n = 1; n <= INTERFACES; n++) {
      if (n !== number && this.ports[n].addr === addr) throw new CommandError(EXISTS);
    }
    port.addr = addr;
    port.mtu = mtu;
    port.up = true;
  }

  /** IFDOWN: take an interface that is up down. */
  shut(number: number): void {
    const port = this.check(number);
    if (!port.up) throw new CommandError(IF_DOWN);
    port.up = false;
  }

  /**
   * Whether a packet for `dst` is for the router: broadcast, or the address of any interface
   * that is up, whichever interface the packet arrived on.
   */
  isLocal(dst: number): boolean {
    if (dst === BROADCAST) return true;
    return this.ports.some((p) => p.up && p.addr === dst);
  }

  stats(number: number): number[] {
    return this.check(number).counters.words();
  }

  /** The final report: number and counters of every configured interface. */
  report(): number[] {
    const out: number[] = [];
    for (let n = 1; n <= INTERFACES; n++) {
      const port = this.ports[n];
      if (port.configured()) {
        out.push(n);
        out.push(...port.counters.words());
      }
    }
    return out;
  }
}
