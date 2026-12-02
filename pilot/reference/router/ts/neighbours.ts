// The neighbour cache: which link address ("MAC") answers for an address.
//
// Entries live for NEIGHBOUR_LIFETIME ticks from the moment they are learned. The clock only
// moves with TICK. At most MAX_NEIGHBOURS entries are alive at once; learning one more evicts
// the entry that would die first.
//
// An entry learned at time t is alive while the clock is below t + NEIGHBOUR_LIFETIME. Dead
// entries are dropped lazily (before a NEIGH or a listing) and are never returned by
// resolve(), so their presence in the list in between does not matter.

import {
  BAD_ARG,
  CommandError,
  MAX_NEIGHBOURS,
  MAX_TICK,
  NEIGHBOUR_LIFETIME,
} from "./codes.ts";

export class Entry {
  addr: number;
  mac: number;
  expires: number;

  constructor(addr: number, mac: number, expires: number) {
    this.addr = addr;
    this.mac = mac;
    this.expires = expires;
  }
}

export class NeighbourCache {
  now = 0;
  entries: Entry[] = [];

  /** TICK: move the clock forward. */
  tick(n: number): void {
    if (n > MAX_TICK) throw new CommandError(BAD_ARG);
    this.now += n;
  }

  /** Forget the entries that are no longer alive. */
  expire(): void {
    this.entries = this.entries.filter((e) => this.now < e.expires);
  }

  /** NEIGH: (re)learn `addr` at the current time. */
  learn(addr: number, mac: number): void {
    if (addr === 0 || mac === 0) throw new CommandError(BAD_ARG);
    this.expire();
    this.entries = this.entries.filter((e) => e.addr !== addr);
    if (this.entries.length === MAX_NEIGHBOURS) {
      // The one that would die first; among equals, the smallest address.
      let victim = 0;
      for (let i = 1; i < this.entries.length; i++) {
        const e = this.entries[i];
        const v = this.entries[victim];
        if (e.expires < v.expires || (e.expires === v.expires && e.addr < v.addr)) victim = i;
      }
      this.entries.splice(victim, 1);
    }
    this.entries.push(new Entry(addr, mac, this.now + NEIGHBOUR_LIFETIME));
  }

  /** The MAC of a live entry for `addr`, or null. */
  resolve(addr: number): number | null {
    for (const e of this.entries) {
      if (e.addr === addr && this.now < e.expires) return e.mac;
    }
    return null;
  }

  /** NEIGHBOURS: the live entries by address, with how long each still lives. */
  listing(): number[] {
    this.expire();
    const sorted = this.entries.slice().sort((a, b) => a.addr - b.addr);
    const out = [sorted.length];
    for (const e of sorted) out.push(e.addr, e.mac, e.expires - this.now);
    return out;
  }
}
