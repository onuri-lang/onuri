//! Symbol resolution: which definition each reference uses, and the symbol errors.

use std::collections::{BTreeSet, HashMap};

use crate::directive::SectionKind;
use crate::error::LinkError;
use crate::object::{Definition, Object, Table};

/// Where a resolved symbol lives: (object, section, offset).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Target {
    pub object: usize,
    pub section: SectionKind,
    pub offset: u32,
}

/// The definition a reference to `symbol` from object `from` uses: the object's own (local
/// or global), else a global of another object.
pub fn resolve(table: &Table, objects: usize, from: usize, symbol: u32) -> Option<Target> {
    let target = |d: &Definition| Target {
        object: d.object,
        section: d.section,
        offset: d.offset,
    };
    if let Some(d) = table.get(&(from as u32 * 32 + symbol)) {
        return Some(target(d));
    }
    (0..objects).find_map(|i| {
        table
            .get(&(i as u32 * 32 + symbol))
            .filter(|d| d.global)
            .map(target)
    })
}

/// Symbols defined twice in one object, or global in two objects.
fn duplicates(table: &Table) -> BTreeSet<u32> {
    let mut out = BTreeSet::new();
    let mut globals: HashMap<u32, u32> = HashMap::new();
    for d in table.values() {
        if d.count > 1 {
            out.insert(d.symbol);
        }
        if d.global {
            *globals.entry(d.symbol).or_insert(0) += 1;
        }
    }
    out.extend(globals.into_iter().filter(|&(_, n)| n > 1).map(|(s, _)| s));
    out
}

/// Symbols that some reference cannot resolve.
fn undefined(objects: &[Object], table: &Table) -> BTreeSet<u32> {
    let mut out = BTreeSet::new();
    for (i, o) in objects.iter().enumerate() {
        for s in o.references() {
            if resolve(table, objects.len(), i, s).is_none() {
                out.insert(s);
            }
        }
    }
    out
}

/// The symbol errors in the order of the task text: duplicates, then undefined symbols, each
/// symbol once, in increasing order.
pub fn check(objects: &[Object], table: &Table) -> Vec<LinkError> {
    let mut errors: Vec<LinkError> = duplicates(table)
        .into_iter()
        .map(LinkError::Duplicate)
        .collect();
    errors.extend(undefined(objects, table).into_iter().map(LinkError::Undefined));
    errors
}
