//! The read-only commands: GET, SCAN, SUM, JOIN, COUNT.

use crate::error::{Error, Result};
use crate::table::{Database, Table};

/// Error 4 unless `c` is a column of `tab`.
pub fn column(tab: &Table, c: u32) -> Result<usize> {
    if (c as usize) < tab.ncols {
        Ok(c as usize)
    } else {
        Err(Error::BadArg)
    }
}

pub fn get(db: &Database, t: u32, k: u32) -> Result<Vec<u32>> {
    let tab = db.table(t)?;
    Ok(tab.row(k)?.clone())
}

pub fn count(db: &Database, t: u32) -> Result<Vec<u32>> {
    Ok(vec![db.table(t)?.len() as u32])
}

/// The count, then up to 4 keys in order of (value in column `c`, key).
pub fn scan(db: &Database, t: u32, c: u32, lo: u32, hi: u32) -> Result<Vec<u32>> {
    let tab = db.table(t)?;
    let c = column(tab, c)?;
    let keys: Vec<u32> = if c == 0 {
        let mut keys: Vec<u32> = tab
            .rows()
            .map(|r| r[0])
            .filter(|k| lo <= *k && *k <= hi)
            .collect();
        keys.sort_unstable();
        keys
    } else {
        match tab.index(c) {
            Some(ix) => ix.keys_between(lo, hi),
            None => return Err(Error::Index),
        }
    };
    let mut out = vec![keys.len() as u32];
    out.extend(keys.iter().take(4));
    Ok(out)
}

/// The sum of column `c` over the rows whose key is from `lo` to `hi`, modulo 2^32.
pub fn sum(db: &Database, t: u32, c: u32, lo: u32, hi: u32) -> Result<Vec<u32>> {
    let tab = db.table(t)?;
    let c = column(tab, c)?;
    let s = tab
        .rows()
        .filter(|r| lo <= r[0] && r[0] <= hi)
        .fold(0u32, |s, r| s.wrapping_add(r[c]));
    Ok(vec![s])
}

/// The number of pairs, then up to 3 pairs (key of the row of `t`, key of the row of `s`).
pub fn join(db: &Database, t: u32, c: u32, s: u32) -> Result<Vec<u32>> {
    let left = db.table(t)?;
    let right = db.table(s)?;
    let c = column(left, c)?;
    let mut pairs: Vec<(u32, u32)> = left
        .rows()
        .filter(|r| right.has_key(r[c]))
        .map(|r| (r[0], r[c]))
        .collect();
    pairs.sort_unstable();
    let mut out = vec![pairs.len() as u32];
    for (k, other) in pairs.iter().take(3) {
        out.push(*k);
        out.push(*other);
    }
    Ok(out)
}
