//! The key-value store: current versions and live snapshots (store.py).

use std::collections::HashMap;

pub struct Store {
    /// key -> number of the PUT that set its value
    pub current: HashMap<u64, u64>,
    /// snapshot id -> {key: version}
    pub snapshots: HashMap<u64, HashMap<u64, u64>>,
    pub next_id: u64,
}

impl Store {
    pub fn new() -> Store {
        Store { current: HashMap::new(), snapshots: HashMap::new(), next_id: 1 }
    }

    pub fn put(&mut self, key: u64, num: u64) {
        self.current.insert(key, num);
    }

    pub fn delete(&mut self, key: u64) {
        self.current.remove(&key);
    }

    pub fn take_snapshot(&mut self) {
        self.snapshots.insert(self.next_id, self.current.clone());
        self.next_id += 1;
    }

    pub fn free(&mut self, sid: u64) {
        self.snapshots.remove(&sid);
    }

    /// True if the value record (key, num) is the current version or a live snapshot's.
    pub fn value_needed(&self, key: u64, num: u64) -> bool {
        if self.current.get(&key) == Some(&num) {
            return true;
        }
        for snap in self.snapshots.values() {
            if snap.get(&key) == Some(&num) {
                return true;
            }
        }
        false
    }
}
