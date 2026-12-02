//! Symbol resolution: which definition each reference uses, and the symbol errors.

use std::collections::BTreeSet;

use crate::directive::{MAX_SYMBOL, SectionKind};
use crate::error::LinkError;
use crate::object::Object;

/// Where a resolved symbol lives: (object, section, offset).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Target {
    pub object: usize,
    pub section: SectionKind,
    pub offset: u32,
}

/// The definition a reference to `symbol` from object `from` uses: the object's own (local
/// or global), else a global of another object.
pub fn resolve(objects: &[Object], from: usize, symbol: u32) -> Option<Target> {
    if let Some(d) = objects[from].find(symbol, false) {
        return Some(Target {
            object: from,
            section: d.section,
            offset: d.offset,
        });
    }
    objects.iter().enumerate().find_map(|(i, o)| {
        o.find(symbol, true).map(|d| Target {
            object: i,
            section: d.section,
            offset: d.offset,
        })
    })
}

/// Symbols defined twice in one object, or global in two objects.
fn duplicates(objects: &[Object]) -> BTreeSet<u32> {
    let mut out = BTreeSet::new();
    for s in 0..=MAX_SYMBOL {
        let twice_in_one = objects.iter().any(|o| o.count(s) > 1);
        let globals = objects.iter().filter(|o| o.find(s, true).is_some()).count();
        if twice_in_one || globals > 1 {
            out.insert(s);
        }
    }
    out
}

/// Symbols that some reference cannot resolve.
fn undefined(objects: &[Object]) -> BTreeSet<u32> {
    let mut out = BTreeSet::new();
    for (i, o) in objects.iter().enumerate() {
        for s in o.references() {
            if resolve(objects, i, s).is_none() {
                out.insert(s);
            }
        }
    }
    out
}

/// The symbol errors in the order of the task text: duplicates, then undefined symbols, each
/// symbol once, in increasing order.
pub fn check(objects: &[Object]) -> Vec<LinkError> {
    let mut errors: Vec<LinkError> = duplicates(objects)
        .into_iter()
        .map(LinkError::Duplicate)
        .collect();
    errors.extend(undefined(objects).into_iter().map(LinkError::Undefined));
    errors
}
