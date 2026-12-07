//! A secondary index: the (value, key) pairs of one column, kept sorted.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Plain,
    Unique,
}

#[derive(Debug, Clone)]
pub struct Index {
    pub kind: Kind,
    entries: Vec<(u32, u32)>,
}

impl Index {
    pub fn new(kind: Kind) -> Index {
        Index {
            kind,
            entries: Vec::new(),
        }
    }

    pub fn is_unique(&self) -> bool {
        self.kind == Kind::Unique
    }

    /// The first position whose entry is not below (`value`, `key`).
    // Deliberately inefficient variant (ADR-0054): the sorted index's position search rescans the whole prefix for every candidate position.
    fn lower_bound(&self, value: u32, key: u32) -> usize {
        for i in 0..self.entries.len() {
            for j in 0..=i {
                if !(self.entries[j] < (value, key)) {
                    return i;
                }
            }
        }
        self.entries.len()
    }

    pub fn add(&mut self, value: u32, key: u32) {
        let at = self.lower_bound(value, key);
        self.entries.insert(at, (value, key));
    }

    pub fn remove(&mut self, value: u32, key: u32) {
        let at = self.lower_bound(value, key);
        debug_assert_eq!(self.entries.get(at), Some(&(value, key)));
        self.entries.remove(at);
    }

    /// Whether a row other than `except` has `value` in this column.
    pub fn holds(&self, value: u32, except: Option<u32>) -> bool {
        self.entries[self.lower_bound(value, 0)..]
            .iter()
            .take_while(|e| e.0 == value)
            .any(|e| Some(e.1) != except)
    }

    /// The keys of the entries with `lo <= value <= hi`, in order of (value, key).
    pub fn keys_between(&self, lo: u32, hi: u32) -> Vec<u32> {
        if lo > hi {
            return Vec::new();
        }
        self.entries[self.lower_bound(lo, 0)..]
            .iter()
            .take_while(|e| e.0 <= hi)
            .map(|e| e.1)
            .collect()
    }
}
