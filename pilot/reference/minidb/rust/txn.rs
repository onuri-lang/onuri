//! Nested transactions: a copy of the whole database at each BEGIN.

use crate::error::{Error, Result};
use crate::table::Database;

pub const MAX_DEPTH: usize = 3;

pub struct Transactions {
    saved: Vec<Database>,
}

impl Transactions {
    pub fn new() -> Transactions {
        Transactions { saved: Vec::new() }
    }

    pub fn depth(&self) -> usize {
        self.saved.len()
    }

    pub fn begin(&mut self, db: &Database) -> Result<()> {
        if self.saved.len() == MAX_DEPTH {
            return Err(Error::Txn);
        }
        self.saved.push(db.clone());
        Ok(())
    }

    /// Keeps the changes: they now belong to the enclosing transaction, if any.
    pub fn commit(&mut self) -> Result<()> {
        match self.saved.pop() {
            Some(_) => Ok(()),
            None => Err(Error::Txn),
        }
    }

    pub fn rollback(&mut self, db: &mut Database) -> Result<()> {
        match self.saved.pop() {
            Some(old) => {
                *db = old;
                Ok(())
            }
            None => Err(Error::Txn),
        }
    }

    /// Rolls back every open transaction, innermost first; how many there were.
    pub fn rollback_all(&mut self, db: &mut Database) -> u32 {
        let n = self.saved.len() as u32;
        while self.rollback(db).is_ok() {}
        n
    }
}

impl Default for Transactions {
    fn default() -> Transactions {
        Transactions::new()
    }
}
