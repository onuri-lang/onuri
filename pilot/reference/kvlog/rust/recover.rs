//! Recovery: rebuilding the store from the device's bytes alone.

use std::collections::{HashMap, HashSet};

use crate::device::{Device, SEG_SIZE};
use crate::error::Io;
use crate::record::{read_header, scan_at, Fields, Found, Kind, HEADER_SIZE};
use crate::segment::Rec;
use crate::store::{batch_after, Counters, Loc, Store};
use crate::superblock::Superblock;

/// The four words `RECOVER` outputs.
#[derive(Clone, Copy, Debug, Default)]
pub struct Report {
    pub in_use: u32,
    pub counted: u32,
    pub dropped: u32,
    pub erased: u32,
}

impl Report {
    pub fn words(&self) -> [u32; 4] {
        [self.in_use, self.counted, self.dropped, self.erased]
    }
}

pub enum Outcome {
    /// No valid superblock.
    Corrupt,
    Recovered(Store, Report),
}

/// One valid record found by the scan.
struct Found1 {
    fields: Fields,
    off: usize,
    size: usize,
}

/// The log of one segment in use, as the scan read it.
struct Log {
    seg: usize,
    seq: u32,
    records: Vec<Found1>,
    end: usize,
    clean: bool,
}

/// Step 3: reads records from byte 12 until the log ends cleanly or torn.
fn scan_segment(bytes: &[u8], seg: usize, seq: u32) -> Log {
    let mut records = Vec::new();
    let mut pos = HEADER_SIZE;
    let clean = loop {
        if pos >= SEG_SIZE {
            break true;
        }
        match scan_at(bytes, pos) {
            Found::Clean => break true,
            Found::Torn => break false,
            Found::Record(fields, size) => {
                records.push(Found1 { fields, off: pos, size });
                pos += size;
            }
        }
    };
    Log {
        seg,
        seq,
        records,
        end: pos,
        clean,
    }
}

/// Step 4: which records of a log are counted. A batched record is counted when a later
/// COMMIT of its batch number holds the number of that batch's PUT and DEL records before it.
fn counted_flags(records: &[Found1]) -> Vec<bool> {
    let mut seen: HashMap<u16, u32> = HashMap::new();
    let mut good_commit = vec![false; records.len()];
    for (i, found) in records.iter().enumerate() {
        let f = &found.fields;
        if f.kind.is_change() {
            if f.batch != 0 {
                *seen.entry(f.batch).or_insert(0) += 1;
            }
        } else {
            good_commit[i] = seen.get(&f.batch).copied().unwrap_or(0) == f.key;
        }
    }
    let mut committed_later: HashSet<u16> = HashSet::new();
    let mut flags = vec![false; records.len()];
    for i in (0..records.len()).rev() {
        let f = &records[i].fields;
        if f.kind == Kind::Commit {
            if good_commit[i] {
                committed_later.insert(f.batch);
            }
        } else {
            flags[i] = f.batch == 0 || committed_later.contains(&f.batch);
        }
    }
    flags
}

/// Rebuilds the store from `dev`. Erases in step 2 may crash.
pub fn recover(dev: &mut Device) -> Io<Outcome> {
    let sb = match Superblock::find(dev) {
        Some(sb) => sb,
        None => return Ok(Outcome::Corrupt),
    };
    let n = dev.segments();
    let mut report = Report::default();

    // Step 2: erase log segments with an invalid header and some programmed byte.
    for seg in 1..n {
        let bytes = dev.segment(seg);
        if read_header(bytes, seg).is_none() && !dev.is_erased(seg) {
            dev.erase(seg)?;
            report.erased += 1;
        }
    }

    // Step 3: scan every segment in use.
    let logs: Vec<Log> = (1..n)
        .filter_map(|seg| {
            let bytes = dev.segment(seg);
            read_header(bytes, seg).map(|seq| scan_segment(bytes, seg, seq))
        })
        .collect();
    report.in_use = logs.len() as u32;

    let mut store = Store::new(n, sb.capacity, Counters::fresh(sb.generation));
    let mut max_rec = 0u32;
    let mut max_seg = 0u32;
    let mut max_batch = 0u16;
    // Step 5 candidates: key -> (record sequence, segment sequence, location).
    let mut best: HashMap<u32, (u32, u32, Loc)> = HashMap::new();

    for log in &logs {
        store.segs[log.seg].start(log.seq);
        store.segs[log.seg].end = log.end;
        max_seg = max_seg.max(log.seq);
        let flags = counted_flags(&log.records);
        for (found, &counted) in log.records.iter().zip(&flags) {
            let f = found.fields;
            max_rec = max_rec.max(f.seq);
            max_batch = max_batch.max(f.batch);
            let rec = Rec {
                off: found.off,
                size: found.size,
                kind: f.kind,
                len: f.len,
                key: f.key,
                seq: f.seq,
                counted,
                live: false,
            };
            let loc = store.add_record(log.seg, rec);
            if !f.kind.is_change() {
                continue;
            }
            if !counted {
                report.dropped += 1;
                continue;
            }
            report.counted += 1;
            let better = match best.get(&f.key) {
                None => true,
                Some(&(seq, seg_seq, _)) => (f.seq, log.seq) > (seq, seg_seq),
            };
            if better {
                best.insert(f.key, (f.seq, log.seq, loc));
            }
        }
    }

    // Step 5: entries.
    for (key, (_, _, loc)) in best {
        store.point_entry(key, loc);
    }
    let keys: Vec<u32> = store.entries.keys().copied().collect();
    for key in keys {
        store.refresh(key);
    }

    // Step 6: counters.
    store.counters.next_rec = max_rec.wrapping_add(1);
    store.counters.next_seg = max_seg.wrapping_add(1);
    store.counters.next_batch = batch_after(max_batch);

    // Step 7: the active segment.
    let newest = logs.iter().fold(None::<&Log>, |acc, log| match acc {
        Some(best) if best.seq >= log.seq => Some(best),
        _ => Some(log),
    });
    store.active = match newest {
        Some(log) if log.clean => Some(log.seg),
        _ => None,
    };
    Ok(Outcome::Recovered(store, report))
}
