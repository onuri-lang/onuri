//! minidb: reads commands, runs them, then rolls back open transactions and reports.

mod error;
mod exec;
mod index;
mod query;
mod reader;
mod table;
mod txn;

use reader::Reader;
use table::Database;
use txn::Transactions;

fn main() {
    let mut db = Database::new();
    let mut tx = Transactions::new();
    let mut reader = Reader::new();
    while !reader.done() {
        let cmd = match reader.command() {
            Ok(cmd) => cmd,
            Err(stop) => {
                host::output(stop.code());
                break;
            }
        };
        match exec::run(&mut db, &mut tx, &cmd) {
            Ok(results) => {
                host::output(0);
                for v in results {
                    host::output(v);
                }
            }
            Err(e) => host::output(e.code()),
        }
    }
    host::output(tx.rollback_all(&mut db));
    for (t, tab) in db.each() {
        host::output(t);
        host::output(tab.len() as u32);
        host::output(tab.index_count());
        host::output(tab.checksum());
    }
}
