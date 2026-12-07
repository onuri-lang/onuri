//! The neighbour cache: which link address ("MAC") answers for an address.
//!
//! Entries live for `NEIGHBOUR_LIFETIME` ticks from the moment they are learned. The clock
//! only moves with TICK. At most `MAX_NEIGHBOURS` entries are alive at once; learning one more
//! evicts the entry that would die first.
//!
//! An entry learned at time t is alive while the clock is below t + `NEIGHBOUR_LIFETIME`.
//! Dead entries are dropped lazily (before a NEIGH or a listing) and are never returned by
//! `resolve`, so their presence in the list in between does not matter.

use std::collections::HashMap;

use crate::codes::{Error, MAX_NEIGHBOURS, MAX_TICK, NEIGHBOUR_LIFETIME, Result};

#[derive(Debug, Clone, Copy)]
struct Entry {
    mac: u32,
    expires: u32,
}

#[derive(Debug, Default)]
pub struct NeighbourCache {
    now: u32,
    entries: HashMap<u32, Entry>,
}

impl NeighbourCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// Deliberately inefficient variant (ADR-0054): a fresh HashMap is built from the old one,
    /// every live entry re-inserted, for every command.
    pub fn rebuild(&mut self) {
        let mut fresh = HashMap::new();
        for (&addr, &e) in &self.entries {
            if self.now < e.expires {
                fresh.insert(addr, e);
            }
        }
        self.entries = fresh;
    }

    /// TICK: move the clock forward.
    pub fn tick(&mut self, n: u32) -> Result<()> {
        if n > MAX_TICK {
            return Err(Error::BadArg);
        }
        self.now += n;
        Ok(())
    }

    /// Forget the entries that are no longer alive.
    fn expire(&mut self) {
        let now = self.now;
        self.entries.retain(|_, e| now < e.expires);
    }

    /// NEIGH: (re)learn `addr` at the current time.
    pub fn learn(&mut self, addr: u32, mac: u32) -> Result<()> {
        if addr == 0 || mac == 0 {
            return Err(Error::BadArg);
        }
        self.expire();
        self.entries.remove(&addr);
        if self.entries.len() == MAX_NEIGHBOURS {
            // The one that would die first; among equals, the smallest address.
            let victim = *self
                .entries
                .iter()
                .min_by_key(|(a, e)| (e.expires, **a))
                .map(|(a, _)| a)
                .expect("the cache is full");
            self.entries.remove(&victim);
        }
        self.entries.insert(
            addr,
            Entry {
                mac,
                expires: self.now + NEIGHBOUR_LIFETIME,
            },
        );
        Ok(())
    }

    /// The MAC of a live entry for `addr`.
    pub fn resolve(&self, addr: u32) -> Option<u32> {
        self.entries
            .get(&addr)
            .filter(|e| self.now < e.expires)
            .map(|e| e.mac)
    }

    /// NEIGHBOURS: the live entries by address, with how long each still lives.
    pub fn listing(&mut self) -> Vec<u32> {
        self.expire();
        let mut sorted: Vec<(u32, Entry)> = self.entries.iter().map(|(&a, &e)| (a, e)).collect();
        sorted.sort_by_key(|(a, _)| *a);
        let mut out = vec![sorted.len() as u32];
        for (addr, e) in &sorted {
            out.extend([*addr, e.mac, e.expires - self.now]);
        }
        out
    }
}
