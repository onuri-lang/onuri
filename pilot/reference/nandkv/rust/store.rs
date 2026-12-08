//! The store's contents, its snapshots, and the records that commands write.

use std::collections::{BTreeMap, HashMap};

use crate::command::Command;

/// A version of a key: the number of the PUT that set its value.
pub type Version = u32;

/// The store and its live snapshots.
#[derive(Debug, Default, Clone)]
pub struct Store {
    current: HashMap<u32, Version>,
    snapshots: BTreeMap<u32, HashMap<u32, Version>>,
    taken: u32,
}

impl Store {
    /// Applies command `number` to the store (GET and READ change nothing).
    pub fn apply(&mut self, number: u32, command: Command) {
        match command {
            Command::Put { key } => {
                self.current.insert(key, number);
            }
            Command::Del { key } => {
                self.current.remove(&key);
            }
            Command::Snap => {
                self.taken += 1;
                self.snapshots.insert(self.taken, self.current.clone());
            }
            Command::Free { snap } => {
                self.snapshots.remove(&snap);
            }
            Command::Get { .. } | Command::Read { .. } => {}
        }
    }

    /// The key's version in the store.
    pub fn current(&self, key: u32) -> Option<Version> {
        self.current.get(&key).copied()
    }

    /// The key's version in snapshot `snap`.
    pub fn in_snapshot(&self, snap: u32, key: u32) -> Option<Version> {
        self.snapshots.get(&snap)?.get(&key).copied()
    }

    pub fn contains(&self, key: u32) -> bool {
        self.current.contains_key(&key)
    }

    /// Is `version` the key's version in the store or in some live snapshot?
    pub fn holds(&self, key: u32, version: Version) -> bool {
        self.current(key) == Some(version)
            || self
                .snapshots
                .values()
                .any(|snapshot| snapshot.get(&key) == Some(&version))
    }

    /// Every version in the store or in a live snapshot (with repeats).
    pub fn versions(&self) -> impl Iterator<Item = Version> + '_ {
        self.current
            .values()
            .chain(
                self.snapshots
                    .values()
                    .flat_map(|snapshot| snapshot.values()),
            )
            .copied()
    }
}

/// What a record says about its key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Value,
    Delete,
}

/// A record written by a PUT or a DEL; its number is the command's number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Record {
    pub key: u32,
    pub kind: Kind,
}

/// The records written so far, by number.
#[derive(Debug, Clone)]
pub struct Records {
    by_number: Vec<Option<Record>>,
}

impl Records {
    /// Room for the records of `commands` commands.
    pub fn new(commands: usize) -> Self {
        Records {
            by_number: vec![None; commands + 1],
        }
    }

    pub fn add(&mut self, number: u32, record: Record) {
        self.by_number[number as usize] = Some(record);
    }

    /// The record numbered `number`; every record on the chip has been added.
    pub fn get(&self, number: u32) -> Record {
        self.by_number[number as usize].expect("a record on the chip was written")
    }

    pub fn key(&self, number: u32) -> u32 {
        self.get(number).key
    }
}
