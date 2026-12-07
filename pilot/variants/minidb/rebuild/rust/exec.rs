//! The commands that change the database, and the dispatch of every command.

use crate::error::{Error, Result};
use crate::index::Kind;
use crate::query::{self, column};
use crate::reader::Command;
use crate::table::{Database, ROWS_PER_TABLE, ROWS_TOTAL};
use crate::txn::Transactions;

fn create(db: &mut Database, t: u32, n: u32) -> Result<()> {
    let t = Database::check_number(t)?;
    if db.exists(t) {
        return Err(Error::Exists);
    }
    if !(1..=4).contains(&n) {
        return Err(Error::BadArg);
    }
    db.create(t, n as usize);
    Ok(())
}

fn drop_table(db: &mut Database, t: u32) -> Result<()> {
    db.table(t)?;
    db.drop_table(t as usize);
    Ok(())
}

fn insert(db: &mut Database, t: u32, row: &[u32]) -> Result<()> {
    let total = db.total_rows();
    let tab = db.table_mut(t)?;
    if row.len() != tab.ncols {
        return Err(Error::BadArg);
    }
    tab.check_new_row(row)?;
    if tab.len() == ROWS_PER_TABLE || total == ROWS_TOTAL {
        return Err(Error::Full);
    }
    tab.insert(row.to_vec());
    Ok(())
}

fn delete(db: &mut Database, t: u32, k: u32) -> Result<()> {
    let tab = db.table_mut(t)?;
    tab.delete(k)?;
    Ok(())
}

fn set(db: &mut Database, t: u32, k: u32, c: u32, v: u32) -> Result<()> {
    let tab = db.table_mut(t)?;
    let c = column(tab, c)?;
    tab.set(k, c, v)
}

/// Error 4 unless `c` may hold an index: a column of the table other than the key.
fn index_column(db: &Database, t: u32, c: u32) -> Result<usize> {
    let tab = db.table(t)?;
    let c = column(tab, c)?;
    if c == 0 {
        return Err(Error::BadArg);
    }
    Ok(c)
}

fn index(db: &mut Database, t: u32, c: u32, u: u32) -> Result<()> {
    let c = index_column(db, t, c)?;
    let kind = match u {
        0 => Kind::Plain,
        1 => Kind::Unique,
        _ => return Err(Error::BadArg),
    };
    db.table_mut(t)?.create_index(c, kind)
}

fn unindex(db: &mut Database, t: u32, c: u32) -> Result<()> {
    let c = index_column(db, t, c)?;
    db.table_mut(t)?.drop_index(c)
}

/// Runs one command; its results (after the status), or why it failed.
pub fn run(db: &mut Database, tx: &mut Transactions, cmd: &Command) -> Result<Vec<u32>> {
    db.rebuild();
    let done = |r: Result<()>| r.map(|()| Vec::new());
    match *cmd {
        Command::Create { t, n } => done(create(db, t, n)),
        Command::Drop { t } => done(drop_table(db, t)),
        Command::Insert { t, ref row } => done(insert(db, t, row)),
        Command::Delete { t, k } => done(delete(db, t, k)),
        Command::Get { t, k } => query::get(db, t, k),
        Command::Set { t, k, c, v } => done(set(db, t, k, c, v)),
        Command::Index { t, c, u } => done(index(db, t, c, u)),
        Command::Unindex { t, c } => done(unindex(db, t, c)),
        Command::Scan { t, c, lo, hi } => query::scan(db, t, c, lo, hi),
        Command::Sum { t, c, lo, hi } => query::sum(db, t, c, lo, hi),
        Command::Join { t, c, s } => query::join(db, t, c, s),
        Command::Count { t } => query::count(db, t),
        Command::Begin => done(tx.begin(db)),
        Command::Commit => done(tx.commit()),
        Command::Rollback => done(tx.rollback(db)),
    }
}
