// The simulated flash chip: slots, erase counts, and the rules it must keep.
//
// A record is a tuple (kind, key, value, number); kind is VALUE or DELETE. Slots hold null
// (empty) or a record. Pages fill from slot 0 upward, so a page's fill count is the number of
// its occupied slots.
import type { Store } from "./store.ts";

export const VALUE = 0;
export const DELETE = 1;
export const NONE_ADDR = 4294967295;

export type Rec = [number, number, number | null, number];
export type Slot = Rec | null;
// ['M', src, dst] or ['E', p]
export type Action = ["M", number, number] | ["E", number];

// Python tuple equality/hash of a record, as a string.
export function recKey(r: Rec): string {
  return r[0] + "," + r[1] + "," + (r[2] === null ? "N" : r[2]) + "," + r[3];
}

export function pageFill(slots: Slot[], S: number, p: number): number {
  const base = p * S;
  let count = 0;
  for (let j = 0; j < S; j++) {
    if (slots[base + j] !== null) count += 1;
  }
  return count;
}

export function writableAddresses(slots: Slot[], P: number, S: number): number[] {
  const result: number[] = [];
  for (let p = 0; p < P; p++) {
    const f = pageFill(slots, S, p);
    if (f < S) result.push(p * S + f);
  }
  return result;
}

// Writable slot in the page with the most records (packs writes), lowest page on ties.
export function pickAddress(slots: Slot[], P: number, S: number, exclude: number | null = null): number | null {
  let best: number | null = null;
  let bestFill = -1;
  for (let p = 0; p < P; p++) {
    if (p === exclude) continue;
    const f = pageFill(slots, S, p);
    if (f < S && f > bestFill) {
      best = p * S + f;
      bestFill = f;
    }
  }
  return best;
}

export function wearOk(erases: number[], W: number): boolean {
  return Math.max(...erases) - Math.min(...erases) <= W;
}

// Check rules 1-3 for the chip state against the store before the command.
export function holds(slots: Slot[], erases: number[], W: number, store: Store, required: Set<string>): boolean {
  if (!wearOk(erases, W)) return false;
  const best: Map<number, Rec> = new Map();
  for (const rec of slots) {
    if (rec === null) continue;
    const key = rec[1];
    const cur = best.get(key);
    if (cur === undefined || rec[3] > cur[3]) best.set(key, rec);
  }
  for (const key of store.named) {
    const top = best.get(key);
    const entry = store.current.get(key);
    if (entry !== undefined) {
      if (top === undefined || top[0] !== VALUE || top[3] !== entry[1]) return false;
    } else if (top !== undefined && top[0] === VALUE) {
      return false;
    }
  }
  if (required.size > 0) {
    const present: Set<string> = new Set();
    for (const rec of slots) {
      if (rec !== null && rec[0] === VALUE) present.add(rec[1] + "," + rec[3]);
    }
    for (const pair of required) {
      if (!present.has(pair)) return false;
    }
  }
  return true;
}

export class Chip {
  P: number;
  S: number;
  W: number;
  M: number;
  slots: Slot[];
  erases: number[];

  constructor(P: number, S: number, W: number, M: number) {
    this.P = P;
    this.S = S;
    this.W = W;
    this.M = M;
    this.slots = new Array(P * S).fill(null);
    this.erases = new Array(P).fill(0);
  }

  checkWritable(addr: number): void {
    const p = Math.floor(addr / this.S);
    if (!writableAddresses(this.slots, this.P, this.S).includes(addr)) {
      throw new Error("slot " + addr + " is not writable (page " + p + ")");
    }
  }

  move(src: number, dst: number): void {
    if (this.slots[src] === null) throw new Error("move from empty slot");
    this.checkWritable(dst);
    this.slots[dst] = this.slots[src];
  }

  erase(p: number): void {
    const base = p * this.S;
    for (let j = 0; j < this.S; j++) this.slots[base + j] = null;
    this.erases[p] += 1;
  }

  write(addr: number, record: Rec): void {
    this.checkWritable(addr);
    this.slots[addr] = record;
  }

  apply(actions: Action[]): void {
    for (const act of actions) {
      if (act[0] === "M") this.move(act[1], act[2] as number);
      else this.erase(act[1]);
    }
  }

  pickWriteAddress(): number | null {
    return pickAddress(this.slots, this.P, this.S);
  }

  find(kind: number, key: number, num: number): number {
    for (let addr = 0; addr < this.slots.length; addr++) {
      const rec = this.slots[addr];
      if (rec !== null && rec[0] === kind && rec[1] === key && rec[3] === num) return addr;
    }
    return NONE_ADDR;
  }
}
