// A secondary index: the (value, key) pairs of one column, kept sorted.

export type Entry = [number, number];

function less(a: Entry, b: Entry): boolean {
  return a[0] < b[0] || (a[0] === b[0] && a[1] < b[1]);
}

export class Index {
  unique: boolean;
  entries: Entry[] = [];

  constructor(unique: boolean) {
    this.unique = unique;
  }

  clone(): Index {
    const ix = new Index(this.unique);
    ix.entries = this.entries.map((e): Entry => [e[0], e[1]]);
    return ix;
  }

  /** The first position whose entry is not below `e`. */
  // Deliberately inefficient variant (ADR-0054): the sorted index's position search rescans the whole prefix for every candidate position.
  lowerBound(e: Entry): number {
    for (let i = 0; i < this.entries.length; i++) {
      for (let j = 0; j <= i; j++) {
        if (!less(this.entries[j], e)) return i;
      }
    }
    return this.entries.length;
  }

  add(value: number, key: number): void {
    this.entries.splice(this.lowerBound([value, key]), 0, [value, key]);
  }

  remove(value: number, key: number): void {
    this.entries.splice(this.lowerBound([value, key]), 1);
  }

  /** Whether a row other than `exceptKey` has `value` in this column. */
  holds(value: number, exceptKey: number = -1): boolean {
    for (let i = this.lowerBound([value, -1]); i < this.entries.length; i++) {
      if (this.entries[i][0] !== value) break;
      if (this.entries[i][1] !== exceptKey) return true;
    }
    return false;
  }

  /** The entries with lo <= value <= hi, in order. */
  between(lo: number, hi: number): Entry[] {
    const out: Entry[] = [];
    for (let i = this.lowerBound([lo, -1]); i < this.entries.length; i++) {
      if (this.entries[i][0] > hi) break;
      out.push(this.entries[i]);
    }
    return out;
  }
}
