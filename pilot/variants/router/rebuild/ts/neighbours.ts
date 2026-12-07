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

export class NeighbourCache {
  now = 0;
  entries = new Map<number, { mac: number; expires: number }>(); // addr -> entry

  /**
   * Deliberately inefficient variant (ADR-0054): a fresh Map is built from the old one, every
   * live entry re-inserted, for every command.
   */
  rebuild(): void {
    const fresh = new Map<number, { mac: number; expires: number }>();
    for (const [addr, e] of this.entries) {
      if (this.now < e.expires) fresh.set(addr, e);
    }
    this.entries = fresh;
  }

  /** TICK: move the clock forward. */
  tick(n: number): void {
    if (n > MAX_TICK) throw new CommandError(BAD_ARG);
    this.now += n;
  }

  /** Forget the entries that are no longer alive. */
  expire(): void {
    for (const [addr, e] of [...this.entries]) {
      if (!(this.now < e.expires)) this.entries.delete(addr);
    }
  }

  /** NEIGH: (re)learn `addr` at the current time. */
  learn(addr: number, mac: number): void {
    if (addr === 0 || mac === 0) throw new CommandError(BAD_ARG);
    this.expire();
    this.entries.delete(addr);
    if (this.entries.size === MAX_NEIGHBOURS) {
      // The one that would die first; among equals, the smallest address.
      let victim = -1;
      let ve = 0;
      for (const [a, e] of this.entries) {
        if (victim < 0 || e.expires < ve || (e.expires === ve && a < victim)) {
          victim = a;
          ve = e.expires;
        }
      }
      this.entries.delete(victim);
    }
    this.entries.set(addr, { mac, expires: this.now + NEIGHBOUR_LIFETIME });
  }

  /** The MAC of a live entry for `addr`, or null. */
  resolve(addr: number): number | null {
    const e = this.entries.get(addr);
    return e !== undefined && this.now < e.expires ? e.mac : null;
  }

  /** NEIGHBOURS: the live entries by address, with how long each still lives. */
  listing(): number[] {
    this.expire();
    const addrs = [...this.entries.keys()].sort((a, b) => a - b);
    const out = [addrs.length];
    for (const a of addrs) {
      const e = this.entries.get(a)!;
      out.push(a, e.mac, e.expires - this.now);
    }
    return out;
  }
}
