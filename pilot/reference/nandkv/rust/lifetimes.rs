//! What the whole script tells in advance: how long each record stays needed, and which
//! commands write a record.

use std::collections::HashSet;

use crate::command::Command;
use crate::store::Store;

/// A death that never comes: the record is needed to the end of the script.
pub const INF: u32 = 1_000_000_000;

#[derive(Debug, Clone)]
pub struct Lifetimes {
    /// `death[n]`: the last command after which record `n` is still needed (`INF`: to the end).
    death: Vec<u32>,
    /// `writes[c]`: command `c` writes a record (a PUT, or a DEL of a key named before).
    writes: Vec<bool>,
}

impl Lifetimes {
    pub fn new(commands: &[Command]) -> Self {
        let last = commands.len() as u32;
        let mut death = vec![INF; commands.len() + 1];
        let mut writes = vec![false; commands.len() + 1];

        // Value records: replay the store and mark every version still held after each command.
        let mut store = Store::default();
        let mut named = HashSet::new();
        for (index, &command) in commands.iter().enumerate() {
            let number = index as u32 + 1;
            match command {
                Command::Put { key } => {
                    writes[number as usize] = true;
                    named.insert(key);
                }
                Command::Del { key } => {
                    writes[number as usize] = named.contains(&key);
                    named.insert(key);
                }
                _ => {}
            }
            store.apply(number, command);
            for version in store.versions() {
                death[version as usize] = number;
            }
        }
        for d in death.iter_mut() {
            if *d == last {
                *d = INF;
            }
        }

        // Delete records: needed until the key's next PUT.
        for (index, &command) in commands.iter().enumerate() {
            if let Command::Del { key } = command {
                let next_put = commands[index + 1..]
                    .iter()
                    .position(|&later| later == Command::Put { key });
                death[index + 1] = next_put.map_or(INF, |offset| (index + 2 + offset) as u32);
            }
        }
        Lifetimes { death, writes }
    }

    /// The last command after which record `number` is still needed.
    pub fn death(&self, number: u32) -> u32 {
        self.death.get(number as usize).copied().unwrap_or(INF)
    }

    /// How many of the `count` commands from `number` on write a record.
    pub fn writes_from(&self, number: u32, count: u32) -> usize {
        (number..number + count)
            .filter(|&c| self.writes.get(c as usize).copied().unwrap_or(false))
            .count()
    }
}
