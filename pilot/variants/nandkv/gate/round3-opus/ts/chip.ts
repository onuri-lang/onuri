// chip.py: the simulated chip: pages as tuples of record numbers (filled from slot 0).
// A tuple of pages is a fresh array of fresh arrays each time Python builds a new tuple; page
// arrays are never changed in place.
import { DELETE } from "./model.ts";
import type { Phase } from "./model.ts";

export type Pages = number[][];
export type Counts = number[];
export type Tok = number[]; // a 4-tuple
export type Canon = [number, Tok[]][];

// Python's min()/max() of an empty sequence raise ValueError.
export function pyMin(v: number[]): number {
  if (v.length === 0) throw new Error("ValueError: min() arg is an empty sequence");
  let m = v[0];
  for (const x of v) if (x < m) m = x;
  return m;
}

export function pyMax(v: number[]): number {
  if (v.length === 0) throw new Error("ValueError: max() arg is an empty sequence");
  let m = v[0];
  for (const x of v) if (x > m) m = x;
  return m;
}

// Python's comparison of tuples of numbers: lexicographic, a prefix first.
export function cmpSeq(a: number[], b: number[]): number {
  const n = Math.min(a.length, b.length);
  for (let i = 0; i < n; i++) if (a[i] !== b[i]) return a[i] < b[i] ? -1 : 1;
  return a.length - b.length;
}

function cmpToks(a: Tok[], b: Tok[]): number {
  const n = Math.min(a.length, b.length);
  for (let i = 0; i < n; i++) {
    const c = cmpSeq(a[i], b[i]);
    if (c !== 0) return c;
  }
  return a.length - b.length;
}

// d[k] with Python's KeyError.
export function getk(m: Map<number, number>, k: number): number {
  const v = m.get(k);
  if (v === undefined) throw new Error("KeyError: " + k);
  return v;
}

export class Chip {
  P: number;
  S: number;
  W: number;
  rkey: Map<number, number>;
  rkind: Map<number, number>;
  liveUntil: Map<number, number> = new Map();

  constructor(P: number, S: number, W: number, rkey: Map<number, number>, rkind: Map<number, number>) {
    this.P = P;
    this.S = S;
    this.W = W;
    this.rkey = rkey;
    this.rkind = rkind;
  }

  valid(pages: Pages, phase: Phase): boolean {
    const rkey = this.rkey;
    const maxrec = new Map<number, number>();
    const present = new Set<number>();
    for (const pg of pages) {
      for (const r of pg) {
        present.add(r);
        const k = getk(rkey, r);
        const m = maxrec.get(k);
        if (r > (m === undefined ? -1 : m)) maxrec.set(k, r);
      }
    }
    for (const r of phase.req) if (!present.has(r)) return false;
    const instore = phase.instore;
    const rkind = this.rkind;
    for (const [k, m] of maxrec) {
      const v = instore.get(k);
      if (v !== undefined) {
        if (m !== v) return false;
      } else if (getk(rkind, m) !== DELETE) {
        return false;
      }
    }
    return true;
  }

  wearOk(counts: Counts): boolean {
    return pyMax(counts) - pyMin(counts) <= this.W;
  }

  erase(pages: Pages, counts: Counts, p: number): [Pages, Counts] {
    const np_ = pages.slice();
    np_[p] = [];
    const nc = counts.slice();
    nc[p] += 1;
    return [np_, nc];
  }

  write(pages: Pages, p: number, r: number): Pages {
    const np_ = pages.slice();
    np_[p] = pages[p].concat([r]);
    return np_;
  }

  find(pages: Pages, r: number): number | null {
    const S = this.S;
    for (let p = 0; p < pages.length; p++) {
      const pg = pages[p];
      for (let j = 0; j < pg.length; j++) if (pg[j] === r) return p * S + j;
    }
    return null;
  }

  setLife(liveUntil: Map<number, number>): void {
    this.liveUntil = liveUntil; // record -> last command index needing it
  }

  canon(pages: Pages, counts: Counts, c: number): Canon {
    const rkey = this.rkey;
    const rkind = this.rkind;
    const lu = this.liveUntil;
    const bykey = new Map<number, Set<number>>();
    for (const pg of pages) {
      for (const r of pg) {
        const k = getk(rkey, r);
        const s = bykey.get(k);
        if (s === undefined) bykey.set(k, new Set([r]));
        else s.add(r);
      }
    }
    const tok = new Map<number, Tok>();
    for (const [k, s] of bykey) {
      let run = 0;
      let prev: number | null = null;
      const sorted = Array.from(s).sort((a, b) => a - b);
      for (const r of sorted) {
        const l = lu.get(r);
        if ((l === undefined ? -1 : l) >= c) {
          tok.set(r, [0, r, 0, 0]);
          prev = null;
        } else {
          const kd = getk(rkind, r);
          if (kd !== prev) {
            run += 1;
            prev = kd;
          }
          tok.set(r, [1, k, kd, run]);
        }
      }
    }
    const mn = pyMin(counts);
    const res: Canon = [];
    for (let i = 0; i < Math.min(counts.length, pages.length); i++) {
      const t = pages[i].map((r) => tok.get(r) as Tok);
      t.sort(cmpSeq);
      res.push([counts[i] - mn, t]);
    }
    res.sort((a, b) => (a[0] !== b[0] ? (a[0] < b[0] ? -1 : 1) : cmpToks(a[1], b[1])));
    return res;
  }
}
