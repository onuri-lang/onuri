//! The store: segments in use, the active segment, the index of entries and the counters.

use std::collections::{BTreeMap, HashMap};

use crate::device::{Device, SEG_SIZE};
use crate::error::Io;
use crate::record::{self, encode_header, Fields, Kind};
use crate::segment::{Rec, Segment};

/// Where a record lies: segment number and index in that segment's records.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Loc {
    pub seg: usize,
    pub idx: usize,
}

pub struct Counters {
    pub next_rec: u32,
    pub next_seg: u32,
    pub next_batch: u16,
    pub generation: u32,
    pub compactions: u32,
}

impl Counters {
    pub fn fresh(generation: u32) -> Counters {
        Counters {
            next_rec: 1,
            next_seg: 1,
            next_batch: 1,
            generation,
            compactions: 0,
        }
    }
}

/// The batch number after `b` (after 65535 comes 1).
pub fn batch_after(b: u16) -> u16 {
    if b == u16::MAX {
        1
    } else {
        b + 1
    }
}

pub struct Store {
    pub segments: usize,
    pub capacity: u32,
    pub counters: Counters,
    /// Indexed by segment number; entry 0 (the superblock) is never in use.
    pub segs: Vec<Segment>,
    pub active: Option<usize>,
    /// Each known key's latest record.
    pub entries: BTreeMap<u32, Loc>,
    /// Counted PUT and DEL records per key, over every segment in use.
    totals: HashMap<u32, u32>,
    pub live_keys: u32,
    pub tombstones: u32,
}

impl Store {
    pub fn new(segments: usize, capacity: u32, counters: Counters) -> Store {
        Store {
            segments,
            capacity,
            counters,
            segs: (0..segments).map(|_| Segment::default()).collect(),
            active: None,
            entries: BTreeMap::new(),
            totals: HashMap::new(),
            live_keys: 0,
            tombstones: 0,
        }
    }

    pub fn rec(&self, loc: Loc) -> &Rec {
        &self.segs[loc.seg].recs[loc.idx]
    }

    /// The entry record of `key`, if the key is known.
    pub fn entry(&self, key: u32) -> Option<&Rec> {
        self.entries.get(&key).map(|&loc| self.rec(loc))
    }

    pub fn is_live(&self, key: u32) -> bool {
        matches!(self.entry(key), Some(rec) if rec.kind == Kind::Put)
    }

    /// Log segments 1 to n-1.
    pub fn log_segments(&self) -> std::ops::Range<usize> {
        1..self.segments
    }

    pub fn free_segments(&self) -> usize {
        self.log_segments().filter(|&s| !self.segs[s].in_use).count()
    }

    /// Bytes left in the active segment after its write pointer (0 with none active).
    pub fn space_in_active(&self) -> usize {
        self.active.map_or(0, |s| self.segs[s].room(SEG_SIZE))
    }

    /// Whether user records of `total` bytes fit (never taking the last free segment).
    pub fn fits(&self, total: usize) -> bool {
        self.space_in_active() >= total || self.free_segments() >= 2
    }

    pub fn is_sealed(&self, seg: usize) -> bool {
        self.segs[seg].in_use && self.active != Some(seg)
    }

    /// Opens the free segment with the lowest number as the new active segment.
    pub fn open_segment(&mut self, dev: &mut Device) -> Io<usize> {
        let seg = self
            .log_segments()
            .find(|&s| !self.segs[s].in_use)
            .expect("opening a segment with none free");
        let seq = self.counters.next_seg;
        dev.write(seg * SEG_SIZE, &encode_header(seg, seq))?;
        self.counters.next_seg = seq.wrapping_add(1);
        self.segs[seg].start(seq);
        self.active = Some(seg);
        Ok(seg)
    }

    /// Takes the next record sequence.
    pub fn take_seq(&mut self) -> u32 {
        let seq = self.counters.next_rec;
        self.counters.next_rec = seq.wrapping_add(1);
        seq
    }

    /// Takes the next batch number.
    pub fn take_batch(&mut self) -> u16 {
        let b = self.counters.next_batch;
        self.counters.next_batch = batch_after(b);
        b
    }

    /// Appends the bytes of a record at the write pointer, opening a segment if needed.
    pub fn append(&mut self, dev: &mut Device, bytes: &[u8], fields: &Fields) -> Io<Loc> {
        let size = bytes.len();
        let seg = match self.active {
            Some(s) if self.segs[s].room(SEG_SIZE) >= size => s,
            _ => self.open_segment(dev)?,
        };
        let off = self.segs[seg].end;
        dev.write(seg * SEG_SIZE + off, bytes)?;
        self.segs[seg].end = off + size;
        let rec = Rec {
            off,
            size,
            kind: fields.kind,
            len: fields.len,
            key: fields.key,
            seq: fields.seq,
            counted: true,
            live: false,
        };
        Ok(self.add_record(seg, rec))
    }

    /// Writes a new record with the next record sequence.
    pub fn write_new(&mut self, dev: &mut Device, kind: Kind, key: u32, len: u8, w: u32, batch: u16) -> Io<Loc> {
        let fields = Fields {
            kind,
            len,
            batch,
            key,
            seq: self.take_seq(),
        };
        let bytes = record::encode(&fields, w);
        self.append(dev, &bytes, &fields)
    }

    /// Bookkeeping for a record now held by `seg`.
    pub fn add_record(&mut self, seg: usize, rec: Rec) -> Loc {
        if rec.is_counted_change() {
            *self.totals.entry(rec.key).or_insert(0) += 1;
        }
        let idx = self.segs[seg].add(rec);
        Loc { seg, idx }
    }

    fn count_entry(&mut self, kind: Kind, delta: i32) {
        let counter = if kind == Kind::Put { &mut self.live_keys } else { &mut self.tombstones };
        *counter = (*counter as i32 + delta) as u32;
    }

    /// Makes the record at `loc` the entry of `key`.
    pub fn point_entry(&mut self, key: u32, loc: Loc) {
        if let Some(old) = self.entries.insert(key, loc) {
            let kind = self.rec(old).kind;
            self.segs[old.seg].set_live(old.idx, false);
            self.count_entry(kind, -1);
        }
        let kind = self.rec(loc).kind;
        self.count_entry(kind, 1);
        self.refresh(key);
    }

    /// Recomputes the liveness of `key`'s entry record: a PUT is live, a DEL only while
    /// another segment in use holds a counted record of the key.
    pub fn refresh(&mut self, key: u32) {
        let loc = match self.entries.get(&key) {
            Some(&loc) => loc,
            None => return,
        };
        let rec = *self.rec(loc);
        let live = rec.kind == Kind::Put || {
            let total = self.totals.get(&key).copied().unwrap_or(0);
            total > self.segs[loc.seg].holds(key)
        };
        self.segs[loc.seg].set_live(loc.idx, live);
    }

    /// Bookkeeping after segment `seg` was erased: its records are gone, and the entries
    /// left pointing into it (dead DELs) are removed.
    pub fn release_segment(&mut self, seg: usize) {
        let recs = std::mem::take(&mut self.segs[seg].recs);
        for rec in recs.iter().filter(|r| r.is_counted_change()) {
            if let Some(total) = self.totals.get_mut(&rec.key) {
                *total -= 1;
                if *total == 0 {
                    self.totals.remove(&rec.key);
                }
            }
        }
        let mut keys: Vec<u32> = recs.iter().filter(|r| r.kind.is_change()).map(|r| r.key).collect();
        keys.sort_unstable();
        keys.dedup();
        for &key in &keys {
            if let Some(&loc) = self.entries.get(&key) {
                if loc.seg == seg {
                    let kind = recs[loc.idx].kind;
                    self.entries.remove(&key);
                    self.count_entry(kind, -1);
                }
            }
        }
        self.segs[seg].clear();
        if self.active == Some(seg) {
            self.active = None;
        }
        for &key in &keys {
            self.refresh(key);
        }
    }

    /// The value bytes of a PUT record.
    pub fn value(&self, dev: &Device, loc: Loc) -> Vec<u8> {
        let rec = self.rec(loc);
        let start = loc.seg * SEG_SIZE + rec.off + 12;
        dev.read(start, rec.len as usize).to_vec()
    }
}
