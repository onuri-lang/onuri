// Nested transactions: a copy of the whole database at each BEGIN.

import { DbError, TXN } from "./errors.ts";
import { Database, Table } from "./tables.ts";

const MAX_DEPTH = 3;

export class Transactions {
  saved: Map<number, Table>[] = [];

  begin(db: Database): void {
    if (this.saved.length === MAX_DEPTH) throw new DbError(TXN);
    this.saved.push(db.snapshot());
  }

  commit(): void {
    if (this.saved.length === 0) throw new DbError(TXN);
    this.saved.pop();
  }

  rollback(db: Database): void {
    if (this.saved.length === 0) throw new DbError(TXN);
    db.tables = this.saved.pop()!;
  }

  rollbackAll(db: Database): number {
    const n = this.saved.length;
    while (this.saved.length > 0) this.rollback(db);
    return n;
  }
}
