// minidb: reads commands, runs them, then rolls back open transactions and reports.

import { run } from "./commands.ts";
import { DbError, Stop } from "./errors.ts";
import { Reader } from "./reader.ts";
import { Database } from "./tables.ts";
import { Transactions } from "./txn.ts";

function main(): void {
  const db = new Database();
  const tx = new Transactions();
  const reader = new Reader();
  while (!reader.done()) {
    let op: number;
    let args: number[];
    try {
      [op, args] = reader.command();
    } catch (e) {
      if (!(e instanceof Stop)) throw e;
      host.output(e.code);
      break;
    }
    let results: number[];
    try {
      results = run(db, tx, op, args);
    } catch (e) {
      if (!(e instanceof DbError)) throw e;
      host.output(e.code);
      continue;
    }
    host.output(0);
    for (const v of results) host.output(v);
  }
  host.output(tx.rollbackAll(db));
  for (const t of [...db.tables.keys()].sort((a, b) => a - b)) {
    const tab = db.tables.get(t)!;
    host.output(t);
    host.output(tab.rows.size);
    host.output(tab.indexes.size);
    host.output(tab.checksum());
  }
}

main();
