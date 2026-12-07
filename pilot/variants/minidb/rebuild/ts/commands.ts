// One function per command: checks in the text's order, then the change or the query.

import {
  BAD_ARG,
  BAD_TABLE,
  DbError,
  DUPLICATE,
  EXISTS,
  FULL,
  INDEX,
  NO_ROW,
} from "./errors.ts";
import { Database, ROWS_PER_TABLE, ROWS_TOTAL, Table } from "./tables.ts";
import { Transactions } from "./txn.ts";

function create(db: Database, t: number, n: number): number[] {
  if (t < 1 || t > 4) throw new DbError(BAD_TABLE);
  if (db.tables.has(t)) throw new DbError(EXISTS);
  if (n < 1 || n > 4) throw new DbError(BAD_ARG);
  db.tables.set(t, new Table(n));
  return [];
}

function drop(db: Database, t: number): number[] {
  db.table(t);
  db.tables.delete(t);
  return [];
}

function insert(db: Database, t: number, row: number[]): number[] {
  const tab = db.table(t);
  if (row.length !== tab.ncols) throw new DbError(BAD_ARG);
  if (tab.rows.has(row[0])) throw new DbError(DUPLICATE);
  for (const [c, ix] of tab.indexes) {
    if (ix.unique && ix.holds(row[c])) throw new DbError(DUPLICATE);
  }
  if (tab.rows.size === ROWS_PER_TABLE || db.totalRows() === ROWS_TOTAL) {
    throw new DbError(FULL);
  }
  tab.insert(row);
  return [];
}

function find(tab: Table, key: number): number[] {
  const row = tab.rows.get(key);
  if (!row) throw new DbError(NO_ROW);
  return row;
}

function del(db: Database, t: number, k: number): number[] {
  const tab = db.table(t);
  find(tab, k);
  tab.delete(k);
  return [];
}

function get(db: Database, t: number, k: number): number[] {
  return find(db.table(t), k).slice();
}

function setValue(db: Database, t: number, k: number, c: number, v: number): number[] {
  const tab = db.table(t);
  if (c >= tab.ncols) throw new DbError(BAD_ARG);
  find(tab, k);
  if (c === 0 && v !== k && tab.rows.has(v)) throw new DbError(DUPLICATE);
  const ix = tab.indexes.get(c);
  if (ix && ix.unique && ix.holds(v, k)) throw new DbError(DUPLICATE);
  tab.set(k, c, v);
  return [];
}

function index(db: Database, t: number, c: number, u: number): number[] {
  const tab = db.table(t);
  if (c === 0 || c >= tab.ncols || u > 1) throw new DbError(BAD_ARG);
  if (tab.indexes.has(c)) throw new DbError(INDEX);
  if (u === 1 && !tab.columnUnique(c)) throw new DbError(DUPLICATE);
  tab.buildIndex(c, u === 1);
  return [];
}

function unindex(db: Database, t: number, c: number): number[] {
  const tab = db.table(t);
  if (c === 0 || c >= tab.ncols) throw new DbError(BAD_ARG);
  if (!tab.indexes.has(c)) throw new DbError(INDEX);
  tab.indexes.delete(c);
  return [];
}

function scan(db: Database, t: number, c: number, lo: number, hi: number): number[] {
  const tab = db.table(t);
  if (c >= tab.ncols) throw new DbError(BAD_ARG);
  let keys: number[];
  if (c === 0) {
    keys = [...tab.rows.keys()].filter((k) => lo <= k && k <= hi).sort((a, b) => a - b);
  } else {
    const ix = tab.indexes.get(c);
    if (!ix) throw new DbError(INDEX);
    keys = ix.between(lo, hi).map((e) => e[1]);
  }
  return [keys.length, ...keys.slice(0, 4)];
}

function total(db: Database, t: number, c: number, lo: number, hi: number): number[] {
  const tab = db.table(t);
  if (c >= tab.ncols) throw new DbError(BAD_ARG);
  let s = 0;
  for (const [k, row] of tab.rows) if (lo <= k && k <= hi) s = (s + row[c]) % 2 ** 32;
  return [s];
}

function join(db: Database, t: number, c: number, s: number): number[] {
  const left = db.table(t);
  const right = db.table(s);
  if (c >= left.ncols) throw new DbError(BAD_ARG);
  const pairs: [number, number][] = [];
  for (const [k, row] of left.rows) if (right.rows.has(row[c])) pairs.push([k, row[c]]);
  pairs.sort((a, b) => a[0] - b[0]);
  const out = [pairs.length];
  for (const [k, other] of pairs.slice(0, 3)) out.push(k, other);
  return out;
}

/** Run one command; its results, or a thrown DbError. */
export function run(db: Database, tx: Transactions, op: number, a: number[]): number[] {
  // Deliberately inefficient variant (ADR-0054): the table map is rebuilt from the old one (every entry re-inserted) for every command.
  for (const tab of db.tables.values()) {
    const fresh = new Map<number, number[]>();
    for (const [key, row] of tab.rows) fresh.set(key, row);
    tab.rows = fresh;
  }
  switch (op) {
    case 1:
      return create(db, a[0], a[1]);
    case 2:
      return drop(db, a[0]);
    case 3:
      return insert(db, a[0], a.slice(2));
    case 4:
      return del(db, a[0], a[1]);
    case 5:
      return get(db, a[0], a[1]);
    case 6:
      return setValue(db, a[0], a[1], a[2], a[3]);
    case 7:
      return index(db, a[0], a[1], a[2]);
    case 8:
      return unindex(db, a[0], a[1]);
    case 9:
      return scan(db, a[0], a[1], a[2], a[3]);
    case 10:
      return total(db, a[0], a[1], a[2], a[3]);
    case 11:
      return join(db, a[0], a[1], a[2]);
    case 12:
      return [db.table(a[0]).rows.size];
    case 13:
      tx.begin(db);
      return [];
    case 14:
      tx.commit();
      return [];
    default:
      tx.rollback(db);
      return [];
  }
}
