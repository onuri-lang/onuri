// The flash chip: slots holding record numbers, and each page's erase count.

export const EMPTY = null;

export class Chip {
  readonly pages: number;
  readonly perPage: number;
  /** Record number held by each address, or null if the slot is empty. */
  readonly slots: (number | null)[];
  readonly erases: number[];

  constructor(pages: number, perPage: number) {
    this.pages = pages;
    this.perPage = perPage;
    this.slots = new Array(pages * perPage).fill(EMPTY);
    this.erases = new Array(pages).fill(0);
  }

  get size(): number {
    return this.slots.length;
  }

  pageOf(addr: number): number {
    return Math.floor(addr / this.perPage);
  }

  at(page: number, j: number): number | null {
    return this.slots[page * this.perPage + j];
  }

  /** Number of written slots of `page` (it fills from slot 0 up). */
  fill(page: number): number {
    let n = 0;
    while (n < this.perPage && this.slots[page * this.perPage + n] !== EMPTY) n++;
    return n;
  }

  write(addr: number, rec: number): void {
    this.slots[addr] = rec;
  }

  erase(page: number): void {
    for (let j = 0; j < this.perPage; j++) this.slots[page * this.perPage + j] = EMPTY;
    this.erases[page]++;
  }

  /** Counts an erase of an already empty page. */
  bumpErase(page: number): void {
    this.erases[page]++;
  }

  lowestErases(): number {
    return Math.min(...this.erases);
  }

  /** The wear gap if `page` were erased once more. */
  gapAfter(page: number): number {
    const e = this.erases.slice();
    e[page]++;
    return Math.max(...e) - Math.min(...e);
  }
}
