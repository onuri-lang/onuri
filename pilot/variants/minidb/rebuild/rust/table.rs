//! Tables and the database: rows by key, indexes kept up to date, capacity.

use crate::error::{Error, Result};
use crate::index::{Index, Kind};
use std::collections::HashMap;

pub const ROWS_PER_TABLE: usize = 8;
pub const ROWS_TOTAL: usize = 20;
pub const TABLES: u32 = 4;

#[derive(Debug, Clone)]
pub struct Table {
    pub ncols: usize,
    /// Rows in no particular order; column 0 is the key.
    rows: HashMap<u32, Vec<u32>>,
    /// Per column: its index, if any (never on column 0).
    indexes: [Option<Index>; 4],
}

impl Table {
    pub fn new(ncols: usize) -> Table {
        Table {
            ncols,
            rows: HashMap::new(),
            indexes: [None, None, None, None],
        }
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn rows(&self) -> impl Iterator<Item = &Vec<u32>> {
        self.rows.values()
    }

    /// Deliberately inefficient variant (ADR-0054): the table map is rebuilt from the old one
    /// (every entry re-inserted) for every command.
    pub fn rebuild(&mut self) {
        let mut fresh = HashMap::new();
        for (k, row) in self.rows.drain() {
            fresh.insert(k, row);
        }
        self.rows = fresh;
    }

    pub fn row(&self, key: u32) -> Result<&Vec<u32>> {
        self.rows.get(&key).ok_or(Error::NoRow)
    }

    pub fn has_key(&self, key: u32) -> bool {
        self.rows.contains_key(&key)
    }

    pub fn index(&self, c: usize) -> Option<&Index> {
        self.indexes[c].as_ref()
    }

    pub fn index_count(&self) -> u32 {
        self.indexes.iter().filter(|i| i.is_some()).count() as u32
    }

    /// Whether `row` may join the table: no repeated key, no repeated value in a unique index.
    pub fn check_new_row(&self, row: &[u32]) -> Result<()> {
        if self.has_key(row[0]) {
            return Err(Error::Duplicate);
        }
        for (c, ix) in self.indexes.iter().enumerate() {
            if let Some(ix) = ix {
                if ix.is_unique() && ix.holds(row[c], None) {
                    return Err(Error::Duplicate);
                }
            }
        }
        Ok(())
    }

    pub fn insert(&mut self, row: Vec<u32>) {
        for (c, ix) in self.indexes.iter_mut().enumerate() {
            if let Some(ix) = ix {
                ix.add(row[c], row[0]);
            }
        }
        self.rows.insert(row[0], row);
    }

    pub fn delete(&mut self, key: u32) -> Result<Vec<u32>> {
        let row = self.rows.remove(&key).ok_or(Error::NoRow)?;
        for (c, ix) in self.indexes.iter_mut().enumerate() {
            if let Some(ix) = ix {
                ix.remove(row[c], key);
            }
        }
        Ok(row)
    }

    /// Sets column `c` of the row with key `key` to `v`, after the duplicate checks.
    pub fn set(&mut self, key: u32, c: usize, v: u32) -> Result<()> {
        if !self.rows.contains_key(&key) {
            return Err(Error::NoRow);
        }
        if c == 0 {
            if v != key && self.has_key(v) {
                return Err(Error::Duplicate);
            }
            // A new key: every index entry of the row moves.
            let mut row = self.delete(key)?;
            row[0] = v;
            self.insert(row);
            return Ok(());
        }
        if let Some(ix) = &self.indexes[c] {
            if ix.is_unique() && ix.holds(v, Some(key)) {
                return Err(Error::Duplicate);
            }
        }
        let old = self.rows[&key][c];
        if let Some(ix) = &mut self.indexes[c] {
            ix.remove(old, key);
            ix.add(v, key);
        }
        self.rows.get_mut(&key).unwrap()[c] = v;
        Ok(())
    }

    pub fn create_index(&mut self, c: usize, kind: Kind) -> Result<()> {
        if self.indexes[c].is_some() {
            return Err(Error::Index);
        }
        let mut ix = Index::new(kind);
        for row in self.rows.values() {
            if kind == Kind::Unique && ix.holds(row[c], None) {
                return Err(Error::Duplicate);
            }
            ix.add(row[c], row[0]);
        }
        self.indexes[c] = Some(ix);
        Ok(())
    }

    pub fn drop_index(&mut self, c: usize) -> Result<()> {
        match self.indexes[c].take() {
            Some(_) => Ok(()),
            None => Err(Error::Index),
        }
    }

    /// The sum of every value of every row, modulo 2^32.
    pub fn checksum(&self) -> u32 {
        self.rows
            .values()
            .flatten()
            .fold(0u32, |s, v| s.wrapping_add(*v))
    }
}

#[derive(Debug, Clone)]
pub struct Database {
    /// Indexed by table number; slot 0 is never used.
    tables: [Option<Table>; 5],
}

impl Database {
    pub fn new() -> Database {
        Database {
            tables: [None, None, None, None, None],
        }
    }

    /// Error 1 unless `t` is a table number.
    pub fn check_number(t: u32) -> Result<usize> {
        if (1..=TABLES).contains(&t) {
            Ok(t as usize)
        } else {
            Err(Error::BadTable)
        }
    }

    pub fn exists(&self, t: usize) -> bool {
        self.tables[t].is_some()
    }

    pub fn rebuild(&mut self) {
        for tab in self.tables.iter_mut().flatten() {
            tab.rebuild();
        }
    }

    pub fn table(&self, t: u32) -> Result<&Table> {
        let t = Database::check_number(t)?;
        self.tables[t].as_ref().ok_or(Error::NoTable)
    }

    pub fn table_mut(&mut self, t: u32) -> Result<&mut Table> {
        let t = Database::check_number(t)?;
        self.tables[t].as_mut().ok_or(Error::NoTable)
    }

    pub fn create(&mut self, t: usize, ncols: usize) {
        self.tables[t] = Some(Table::new(ncols));
    }

    pub fn drop_table(&mut self, t: usize) {
        self.tables[t] = None;
    }

    pub fn total_rows(&self) -> usize {
        self.tables.iter().flatten().map(Table::len).sum()
    }

    /// The tables that exist, with their numbers, in order.
    pub fn each(&self) -> impl Iterator<Item = (u32, &Table)> {
        self.tables
            .iter()
            .enumerate()
            .filter_map(|(t, tab)| tab.as_ref().map(|tab| (t as u32, tab)))
    }
}

impl Default for Database {
    fn default() -> Database {
        Database::new()
    }
}
