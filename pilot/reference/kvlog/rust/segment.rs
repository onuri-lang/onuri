//! Per-segment bookkeeping: the records a log segment holds and their liveness.

use std::collections::HashMap;

use crate::record::{Kind, HEADER_SIZE};

/// One record held by a segment.
#[derive(Clone, Copy, Debug)]
pub struct Rec {
    /// Byte offset in the segment.
    pub off: usize,
    pub size: usize,
    pub kind: Kind,
    pub len: u8,
    pub key: u32,
    pub seq: u32,
    /// Whether recovery counted it (every record written while up is).
    pub counted: bool,
    /// Whether it is live (only meaningful once the segment is sealed).
    pub live: bool,
}

impl Rec {
    /// A counted PUT or DEL: the records that keep tombstones of their key alive elsewhere.
    pub fn is_counted_change(&self) -> bool {
        self.counted && self.kind.is_change()
    }
}

#[derive(Default)]
pub struct Segment {
    pub in_use: bool,
    pub seq: u32,
    /// Where the log ends: the write pointer of the active segment.
    pub end: usize,
    pub recs: Vec<Rec>,
    /// Sizes of the live records added up.
    pub live_bytes: usize,
    /// Number of dead records.
    pub dead: usize,
    /// Counted PUT and DEL records held, per key.
    keys: HashMap<u32, u32>,
}

impl Segment {
    /// Marks the segment in use with segment sequence `seq` and an empty log.
    pub fn start(&mut self, seq: u32) {
        self.clear();
        self.in_use = true;
        self.seq = seq;
        self.end = HEADER_SIZE;
    }

    /// Forgets everything: the segment is free.
    pub fn clear(&mut self) {
        *self = Segment::default();
    }

    /// Adds a record (dead until marked live) and returns its index.
    pub fn add(&mut self, rec: Rec) -> usize {
        let rec = Rec { live: false, ..rec };
        if rec.is_counted_change() {
            *self.keys.entry(rec.key).or_insert(0) += 1;
        }
        self.dead += 1;
        self.recs.push(rec);
        self.recs.len() - 1
    }

    /// Sets the liveness of record `idx`, keeping the totals right.
    pub fn set_live(&mut self, idx: usize, live: bool) {
        let rec = &mut self.recs[idx];
        if rec.live == live {
            return;
        }
        rec.live = live;
        if live {
            self.live_bytes += rec.size;
            self.dead -= 1;
        } else {
            self.live_bytes -= rec.size;
            self.dead += 1;
        }
    }

    /// Counted PUT and DEL records of `key` here.
    pub fn holds(&self, key: u32) -> u32 {
        self.keys.get(&key).copied().unwrap_or(0)
    }

    /// Bytes left after the write pointer.
    pub fn room(&self, seg_size: usize) -> usize {
        seg_size.saturating_sub(self.end)
    }

    /// Live records in their order in the segment.
    pub fn live_records(&self) -> Vec<Rec> {
        self.recs.iter().filter(|r| r.live).copied().collect()
    }
}
