// The simulated flash chip: pages, slots, erase counts and chip actions (chip.py).

export const VALUE = 0;
export const DELETE = 1;
export const NO_SLOT = 4294967295;

/** A record [kind, key, num]. */
export type Rec = [number, number, number];

export function recEq(a: Rec | null, b: Rec | null): boolean {
  if (a === null || b === null) return a === b;
  return a[0] === b[0] && a[1] === b[1] && a[2] === b[2];
}

function maxOf(xs: number[]): number {
  if (xs.length === 0) throw new Error("max() arg is an empty sequence");
  let m = xs[0];
  for (const x of xs) if (x > m) m = x;
  return m;
}

function minOf(xs: number[]): number {
  if (xs.length === 0) throw new Error("min() arg is an empty sequence");
  let m = xs[0];
  for (const x of xs) if (x < m) m = x;
  return m;
}

export class Chip {
  pages: number;
  slots: number;
  wearGap: number;
  maxActions: number;
  records: (Rec | null)[][];
  fill: number[];
  erases: number[];
  actions: number[][];

  constructor(pages: number, slots: number, wearGap: number, maxActions: number) {
    this.pages = pages;
    this.slots = slots;
    this.wearGap = wearGap;
    this.maxActions = maxActions;
    this.records = [];
    for (let p = 0; p < pages; p++) this.records.push(new Array(slots).fill(null));
    this.fill = new Array(pages).fill(0);
    this.erases = new Array(pages).fill(0);
    this.actions = [];
  }

  beginCommand(): void {
    this.actions = [];
  }

  /** A page whose next slot may be written; the fullest such page is preferred. */
  writablePage(exclude: number | null = null): number | null {
    let best: number | null = null;
    for (let p = 0; p < this.pages; p++) {
      if (p === exclude || this.fill[p] >= this.slots) continue;
      if (best === null || this.fill[p] > this.fill[best]) best = p;
    }
    return best;
  }

  freeTotal(exclude: number | null = null): number {
    let s = 0;
    for (let p = 0; p < this.pages; p++) if (p !== exclude) s += this.slots - this.fill[p];
    return s;
  }

  /** Write a record into the next slot of a page (a write, not a chip action). */
  place(page: number | null, record: Rec | null): number {
    // Python fails on fill[None]; so does this.
    if (page === null) throw new Error("place: page is None");
    const j = this.fill[page];
    this.records[page][j] = record;
    this.fill[page] += 1;
    return page * this.slots + j;
  }

  move(srcAddr: number, dstPage: number | null): number {
    const srcPage = Math.floor(srcAddr / this.slots);
    const srcJ = srcAddr % this.slots;
    const dst = this.place(dstPage, this.records[srcPage][srcJ]);
    this.actions.push([1, srcAddr, dst]);
    return dst;
  }

  erase(page: number): void {
    this.records[page] = new Array(this.slots).fill(null);
    this.fill[page] = 0;
    this.erases[page] += 1;
    this.actions.push([2, page]);
  }

  wearGapNow(): number {
    return maxOf(this.erases) - minOf(this.erases);
  }

  wearOkAfterErase(page: number): boolean {
    const counts = this.erases.slice();
    counts[page] += 1;
    return maxOf(counts) - minOf(counts) <= this.wearGap;
  }

  find(record: Rec): number | null {
    for (let p = 0; p < this.pages; p++) {
      for (let j = 0; j < this.fill[p]; j++) {
        if (recEq(this.records[p][j], record)) return p * this.slots + j;
      }
    }
    return null;
  }
}
