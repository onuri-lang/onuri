// The simulated flash chip: pages are arrays of record numbers, filled from slot 0.

// Python's max() / min(): raise on an empty sequence.
export function maxOf(xs: number[]): number {
  if (xs.length === 0) throw new Error("ValueError: max() arg is an empty sequence");
  let m = xs[0];
  for (const x of xs) if (x > m) m = x;
  return m;
}

export function minOf(xs: number[]): number {
  if (xs.length === 0) throw new Error("ValueError: min() arg is an empty sequence");
  let m = xs[0];
  for (const x of xs) if (x < m) m = x;
  return m;
}

export class Chip {
  P: number;
  S: number;
  W: number;
  rec_key: Map<number, number>;
  rec_val: Map<number, boolean>;

  constructor(P: number, S: number, W: number, rec_key: Map<number, number>, rec_val: Map<number, boolean>) {
    this.P = P;
    this.S = S;
    this.W = W;
    this.rec_key = rec_key;
    this.rec_val = rec_val;
  }

  valid(pages: number[][], need: Set<number>, dele: Set<number>): boolean {
    const present = new Set<number>();
    for (const pg of pages) for (const n of pg) present.add(n);
    for (const n of need) {
      if (!present.has(n)) return false;
    }
    if (dele.size > 0) {
      const rk = this.rec_key;
      const best = new Map<number, number>();
      for (const n of present) {
        const k = rk.get(n)!;
        if (dele.has(k) && (best.get(k) ?? 0) < n) best.set(k, n);
      }
      const rv = this.rec_val;
      for (const n of best.values()) {
        if (rv.get(n)) return false;
      }
    }
    return true;
  }

  wear_ok_erase(cnt: number[], v: number): boolean {
    const c = cnt.slice();
    c[v] += 1;
    return maxOf(c) - minOf(c) <= this.W;
  }

  // Records on page v that must be copied elsewhere before v can be erased.
  must_move(pages: number[][], v: number, need: Set<number>, dele: Set<number>): number[] | null {
    const on_v = new Set<number>(pages[v]);
    const off = new Set<number>();
    pages.forEach((pg, p) => {
      if (p !== v) for (const n of pg) off.add(n);
    });
    const moves: number[] = [];
    for (const n of on_v) if (need.has(n) && !off.has(n)) moves.push(n);
    if (dele.size > 0) {
      const rk = this.rec_key;
      const rv = this.rec_val;
      const keys = new Set<number>();
      for (const n of on_v) if (dele.has(rk.get(n)!)) keys.add(rk.get(n)!);
      if (keys.size > 0) {
        const remain = new Set<number>(off);
        for (const n of moves) remain.add(n);
        for (const k of keys) {
          let mv = 0;
          let md = 0;
          for (const n of remain) {
            if (rk.get(n) === k) {
              if (rv.get(n)) {
                if (n > mv) mv = n;
              } else if (n > md) md = n;
            }
          }
          if (mv && md < mv) {
            const cand: number[] = [];
            for (const n of on_v) if (rk.get(n) === k && !rv.get(n) && n > mv) cand.push(n);
            if (cand.length === 0) return null;
            moves.push(maxOf(cand));
          }
        }
      }
    }
    moves.sort((a, b) => a - b);
    return moves;
  }
}

export function find_slot(pages: number[][], S: number, num: number): number | null {
  for (let p = 0; p < pages.length; p++) {
    const pg = pages[p];
    for (let j = 0; j < pg.length; j++) {
      if (pg[j] === num) return p * S + j;
    }
  }
  return null;
}
