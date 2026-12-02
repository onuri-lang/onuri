// Tables and the database: rows by key, indexes kept up to date, capacity.

import { BAD_TABLE, DbError, NO_TABLE } from "./errors.ts";
import { Index } from "./index.ts";

export const ROWS_PER_TABLE = 8;
export const ROWS_TOTAL = 20;

export class Table {
  ncols: number;
  rows = new Map<number, number[]>();
  indexes = new Map<number, Index>();

  constructor(ncols: number) {
    this.ncols = ncols;
  }

  clone(): Table {
    const t = new Table(this.ncols);
    for (const [k, row] of this.rows) t.rows.set(k, row.slice());
    for (const [c, ix] of this.indexes) t.indexes.set(c, ix.clone());
    return t;
  }

  insert(row: number[]): void {
    this.rows.set(row[0], row.slice());
    for (const [c, ix] of this.indexes) ix.add(row[c], row[0]);
  }

  delete(key: number): void {
    const row = this.rows.get(key)!;
    this.rows.delete(key);
    for (const [c, ix] of this.indexes) ix.remove(row[c], key);
  }

  set(key: number, c: number, v: number): void {
    const row = this.rows.get(key)!;
    if (c === 0) {
      // A new key: every index entry of the row moves.
      this.delete(key);
      row[0] = v;
      this.insert(row);
      return;
    }
    const ix = this.indexes.get(c);
    if (ix) {
      ix.remove(row[c], key);
      ix.add(v, key);
    }
    row[c] = v;
  }

  columnUnique(c: number): boolean {
    const seen = new Set<number>();
    for (const row of this.rows.values()) {
      if (seen.has(row[c])) return false;
      seen.add(row[c]);
    }
    return true;
  }

  buildIndex(c: number, unique: boolean): void {
    const ix = new Index(unique);
    for (const [k, row] of this.rows) ix.add(row[c], k);
    this.indexes.set(c, ix);
  }

  checksum(): number {
    let s = 0;
    for (const row of this.rows.values()) for (const v of row) s = (s + v) % 2 ** 32;
    return s;
  }
}

export class Database {
  tables = new Map<number, Table>();

  table(t: number): Table {
    if (t < 1 || t > 4) throw new DbError(BAD_TABLE);
    const tab = this.tables.get(t);
    if (!tab) throw new DbError(NO_TABLE);
    return tab;
  }

  totalRows(): number {
    let n = 0;
    for (const tab of this.tables.values()) n += tab.rows.size;
    return n;
  }

  snapshot(): Map<number, Table> {
    const copy = new Map<number, Table>();
    for (const [t, tab] of this.tables) copy.set(t, tab.clone());
    return copy;
  }
}
