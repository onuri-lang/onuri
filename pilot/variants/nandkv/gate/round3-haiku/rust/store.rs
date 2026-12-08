//! The key-value store and its snapshots.
//!
//! current maps key -> (value, version) where version is the number of the PUT that set the
//! value. snaps maps snapshot id -> a copy of current at its SNAP. named holds every key a PUT or
//! DEL has touched so far.
//! Python's dicts and sets become HashMap/HashSet: their iteration order is never observable
//! here (they are only looked up, or turned into sets).
use std::collections::{HashMap, HashSet};

pub struct Store {
    pub current: HashMap<u32, (u32, u32)>,
    pub named: HashSet<u32>,
    pub snaps: HashMap<u32, HashMap<u32, (u32, u32)>>,
    pub snap_count: u32,
}

impl Store {
    pub fn new() -> Store {
        Store { current: HashMap::new(), named: HashSet::new(), snaps: HashMap::new(), snap_count: 0 }
    }

    pub fn put(&mut self, key: u32, value: u32, num: u32) {
        self.named.insert(key);
        self.current.insert(key, (value, num));
    }

    pub fn delete(&mut self, key: u32) {
        self.named.insert(key);
        self.current.remove(&key);
    }

    pub fn snapshot(&mut self) {
        self.snap_count += 1;
        self.snaps.insert(self.snap_count, self.current.clone());
    }

    pub fn free(&mut self, s: u32) {
        // del self.snaps[s]: KeyError if absent
        self.snaps.remove(&s).expect("KeyError");
    }

    /// (key, version) pairs that must stay on the chip for live snapshots.
    pub fn required_pairs(&self) -> HashSet<(u32, u32)> {
        let mut pairs = HashSet::new();
        for snap in self.snaps.values() {
            for (key, entry) in snap.iter() {
                pairs.insert((*key, entry.1));
            }
        }
        pairs
    }
}
