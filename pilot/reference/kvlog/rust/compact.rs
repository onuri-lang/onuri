//! Compaction: choosing a victim, copying its live records and erasing it.

use crate::device::{Device, SEG_SIZE};
use crate::error::Io;
use crate::record::{unbatched_copy, Fields};
use crate::store::Store;

/// A candidate's place in the victim order: fewest live bytes, then lowest sequence.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Rank {
    live_bytes: usize,
    seq: u32,
    seg: usize,
}

impl Store {
    /// Sealed segments with at least one dead record, in victim order.
    fn candidates(&self) -> Vec<Rank> {
        let mut ranks: Vec<Rank> = self
            .log_segments()
            .filter(|&s| self.is_sealed(s) && self.segs[s].dead > 0)
            .map(|s| Rank {
                live_bytes: self.segs[s].live_bytes,
                seq: self.segs[s].seq,
                seg: s,
            })
            .collect();
        ranks.sort();
        ranks
    }

    /// The first candidate the store can compact: its live bytes fit in the active
    /// segment after the write pointer, or a log segment is free.
    pub fn victim(&self) -> Option<usize> {
        let space = self.space_in_active();
        let any_free = self.free_segments() > 0;
        self.candidates()
            .into_iter()
            .find(|rank| rank.live_bytes <= space || any_free)
            .map(|rank| rank.seg)
    }

    /// Compacts segment `victim`: copies its live records, erases it, counts a compaction.
    pub fn compact(&mut self, dev: &mut Device, victim: usize) -> Io<()> {
        for rec in self.segs[victim].live_records() {
            let start = victim * SEG_SIZE + rec.off;
            let copy = unbatched_copy(dev.read(start, rec.size));
            let fields = Fields {
                kind: rec.kind,
                len: rec.len,
                batch: 0,
                key: rec.key,
                seq: rec.seq,
            };
            let loc = self.append(dev, &copy, &fields)?;
            self.point_entry(rec.key, loc);
        }
        dev.erase(victim)?;
        self.release_segment(victim);
        self.counters.compactions += 1;
        Ok(())
    }

    /// Before user records: compacts while fewer than 2 log segments are free and there is
    /// a victim.
    pub fn compact_for_write(&mut self, dev: &mut Device) -> Io<()> {
        while self.free_segments() < 2 {
            match self.victim() {
                Some(victim) => self.compact(dev, victim)?,
                None => break,
            }
        }
        Ok(())
    }
}
