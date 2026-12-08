//! Stage-2 build task `kvlog` (ADR-0010 decision 5, hardened by ADR-0020): a log-structured
//! key-value store on a simulated flash device. Records with an exact byte layout and CRC-32
//! go into 512-byte segments; a superblock in two slots carries the format version and a
//! generation; batches are atomic within one segment; compaction copies live records and must
//! keep a deletion as long as an older record of its key survives elsewhere; a write budget
//! makes the store crash part-way through any write, and recovery rebuilds the store from the
//! image alone. The references are packages of at least 6 files (`pilot/reference/kvlog/`).
//!
//! This is the grader's model: short on purpose. It keeps the device as bytes and derives
//! everything it can from them (free segments, the records of a segment, which records are
//! counted) by scanning, so that it is easy to check against the text.

use std::collections::BTreeMap;

use crate::bench::Task;
use crate::pilot::Lcg;

pub static TASK: Task = Task {
    name: "kvlog",
    text: include_str!("../../../pilot/tasks/kvlog.md"),
    cases,
    expected,
    trace: None,
    no_heap: false,
    contract: None,
};

/// The most input words a case has (the text's limit).
pub const MAX_INPUT: usize = 250;
/// The most output words a case may give (the runtimes' limit is 256).
const MAX_OUTPUT: usize = 250;

const SEG: usize = 512;
const HDR: usize = 12;
const MAX_LEN: u32 = 32;

pub const BAD_OPCODE: u32 = 1;
pub const TRUNCATED: u32 = 2;
pub const BAD_ARG: u32 = 3;
pub const NO_DEVICE: u32 = 4;
pub const DOWN: u32 = 5;
pub const NOT_FOUND: u32 = 6;
pub const FULL: u32 = 7;
pub const NOSPACE: u32 = 8;
pub const CRASHED: u32 = 9;
pub const CORRUPT: u32 = 10;
pub const UP: u32 = 11;

const PUT: u8 = 1;
const DEL: u8 = 2;
const COMMIT: u8 = 3;

/// CRC-32 (IEEE, reflected, as in zlib), bit by bit.
pub fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in data {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 {
                (c >> 1) ^ 0xEDB8_8320
            } else {
                c >> 1
            };
        }
    }
    !c
}

fn le32(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

fn le16(b: &[u8], at: usize) -> u32 {
    b[at] as u32 | (b[at + 1] as u32) << 8
}

/// A record read from a segment.
#[derive(Clone, Copy, Debug)]
struct Rec {
    off: usize,
    ty: u8,
    batch: u32,
    key: u32,
    seq: u32,
    size: usize,
}

fn rec_size(len: u32) -> usize {
    HDR + (len as usize).div_ceil(4) * 4 + 4
}

/// The bytes of a record.
fn record(ty: u8, len: u32, batch: u32, key: u32, seq: u32, w: u32) -> Vec<u8> {
    let mut b = vec![ty, len as u8, batch as u8, (batch >> 8) as u8];
    b.extend(key.to_le_bytes());
    b.extend(seq.to_le_bytes());
    for i in 0..len as usize {
        b.push(w.to_le_bytes()[i % 4]);
    }
    while !b.len().is_multiple_of(4) {
        b.push(0);
    }
    let c = crc32(&b);
    b.extend(c.to_le_bytes());
    b
}

/// The write budget ran out: the store is down.
struct Crash;

struct Dev {
    bytes: Vec<u8>,
    n: usize,
    budget: Option<u64>,
}

impl Dev {
    fn spend(&mut self) -> Result<(), Crash> {
        match self.budget {
            Some(0) => Err(Crash),
            Some(k) => {
                self.budget = Some(k - 1);
                Ok(())
            }
            None => Ok(()),
        }
    }

    fn write(&mut self, at: usize, data: &[u8]) -> Result<(), Crash> {
        for (i, &b) in data.iter().enumerate() {
            self.spend()?;
            self.bytes[at + i] = b;
        }
        Ok(())
    }

    fn erase(&mut self, s: usize) -> Result<(), Crash> {
        self.spend()?;
        self.bytes[s * SEG..(s + 1) * SEG].fill(0xFF);
        Ok(())
    }

    fn seg(&self, s: usize) -> &[u8] {
        &self.bytes[s * SEG..(s + 1) * SEG]
    }

    /// The segment sequence of log segment `s` if its header is valid.
    fn header(&self, s: usize) -> Option<u32> {
        let b = self.seg(s);
        let ok =
            b[0] == 0x53 && b[1] == 0x47 && le16(b, 2) == s as u32 && crc32(&b[..8]) == le32(b, 8);
        ok.then(|| le32(b, 4))
    }

    fn free(&self) -> Vec<usize> {
        (1..self.n).filter(|&s| self.header(s).is_none()).collect()
    }

    /// The records of segment `s` with a valid CRC, in order, where the scan stopped, and
    /// whether it stopped at a clean end (the rest erased).
    fn scan(&self, s: usize) -> (Vec<Rec>, usize, bool) {
        let b = self.seg(s);
        let mut p = HDR;
        let mut out = vec![];
        loop {
            if b[p..].iter().all(|&x| x == 0xFF) {
                return (out, p, true);
            }
            let (ty, len) = (b[p], b[p + 1] as u32);
            let size = rec_size(len);
            let ok = (PUT..=COMMIT).contains(&ty)
                && len <= MAX_LEN
                && (ty == PUT || len == 0)
                && p + size <= SEG
                && crc32(&b[p..p + size - 4]) == le32(b, p + size - 4);
            if !ok {
                return (out, p, false);
            }
            out.push(Rec {
                off: p,
                ty,
                batch: le16(b, p + 2),
                key: le32(b, p + 4),
                seq: le32(b, p + 8),
                size,
            });
            p += size;
        }
    }

    /// The counted PUT and DEL records of segment `s`, and the ones dropped (in a batch with no
    /// matching COMMIT after them).
    fn counted(&self, s: usize) -> (Vec<Rec>, usize) {
        let recs = self.scan(s).0;
        let mut kept = vec![];
        let mut dropped = 0;
        for (i, r) in recs.iter().enumerate() {
            if r.ty == COMMIT {
                continue;
            }
            let ok = r.batch == 0
                || recs.iter().enumerate().skip(i + 1).any(|(j, c)| {
                    c.ty == COMMIT
                        && c.batch == r.batch
                        && recs[..j]
                            .iter()
                            .filter(|q| q.ty != COMMIT && q.batch == r.batch)
                            .count() as u32
                            == c.key
                });
            if ok {
                kept.push(*r);
            } else {
                dropped += 1;
            }
        }
        (kept, dropped)
    }

    fn value(&self, s: usize, off: usize) -> (u32, Vec<u32>) {
        let b = self.seg(s);
        let len = b[off + 1] as usize;
        let mut words = vec![];
        for i in (0..len).step_by(4) {
            let mut w = 0u32;
            for j in 0..4.min(len - i) {
                w |= (b[off + HDR + i + j] as u32) << (8 * j);
            }
            words.push(w);
        }
        (len as u32, words)
    }
}

#[derive(Clone, Copy, Debug)]
struct Entry {
    seg: usize,
    off: usize,
    del: bool,
}

struct Mem {
    cap: u32,
    generation: u32,
    active: Option<usize>,
    wp: usize,
    next_seq: u32,
    next_segseq: u32,
    next_batch: u32,
    compactions: u32,
    index: BTreeMap<u32, Entry>,
}

impl Mem {
    fn live_keys(&self) -> u32 {
        self.index.values().filter(|e| !e.del).count() as u32
    }
    fn is_live(&self, k: u32) -> bool {
        self.index.get(&k).is_some_and(|e| !e.del)
    }
}

/// The superblock slot `slot`'s generation and capacity, if it is valid for a device of `n`
/// segments.
fn superblock(dev: &Dev, slot: usize) -> Option<(u32, u32)> {
    let b = &dev.bytes[slot * 256..slot * 256 + 16];
    let cap = le16(b, 6);
    let ok = b[..4] == [0x4B, 0x56, 0x4C, 0x47]
        && b[4] == 2
        && b[5] as usize == dev.n
        && (1..=4096).contains(&cap)
        && crc32(&b[..12]) == le32(b, 12);
    ok.then(|| (le32(b, 8), cap))
}

fn write_superblock(dev: &mut Dev, generation: u32, cap: u32) -> Result<(), Crash> {
    let mut b = vec![
        0x4B,
        0x56,
        0x4C,
        0x47,
        2,
        dev.n as u8,
        cap as u8,
        (cap >> 8) as u8,
    ];
    b.extend(generation.to_le_bytes());
    let c = crc32(&b);
    b.extend(c.to_le_bytes());
    dev.write(((generation as usize - 1) % 2) * 256, &b)
}

fn open(dev: &mut Dev, m: &mut Mem) -> Result<(), Crash> {
    let s = dev.free()[0];
    let mut h = vec![0x53, 0x47, s as u8, (s >> 8) as u8];
    h.extend(m.next_segseq.to_le_bytes());
    let c = crc32(&h);
    h.extend(c.to_le_bytes());
    dev.write(s * SEG, &h)?;
    m.next_segseq += 1;
    m.active = Some(s);
    m.wp = HDR;
    Ok(())
}

fn append(dev: &mut Dev, m: &mut Mem, bytes: &[u8]) -> Result<(usize, usize), Crash> {
    if m.active.is_none() || SEG - m.wp < bytes.len() {
        open(dev, m)?;
    }
    let (s, off) = (m.active.unwrap(), m.wp);
    dev.write(s * SEG + off, bytes)?;
    m.wp += bytes.len();
    Ok((s, off))
}

/// For each key, the log segments in use that hold a counted PUT or DEL record of it.
fn holders(dev: &Dev) -> BTreeMap<u32, Vec<usize>> {
    let mut h: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
    for t in (1..dev.n).filter(|&t| dev.header(t).is_some()) {
        for r in dev.counted(t).0 {
            h.entry(r.key).or_default().push(t);
        }
    }
    h
}

/// Whether record `r` of segment `s` is live: its key's entry, and for a DEL, some other
/// segment in use holds a counted record of the key.
fn live(h: &BTreeMap<u32, Vec<usize>>, m: &Mem, s: usize, r: &Rec) -> bool {
    match m.index.get(&r.key) {
        Some(e) if e.seg == s && e.off == r.off => !e.del || h[&r.key].iter().any(|&t| t != s),
        _ => false,
    }
}

/// The segment compaction would take, if any. A candidate with no live bytes copies nothing,
/// so it can always be compacted, even with no active segment and no free one.
fn victim(dev: &Dev, m: &Mem) -> Option<usize> {
    let free = dev.free().len();
    let h = holders(dev);
    let mut cands = vec![];
    for s in 1..dev.n {
        let Some(sq) = dev.header(s) else { continue };
        if Some(s) == m.active {
            continue;
        }
        let recs = dev.scan(s).0;
        let (counted, _) = dev.counted(s);
        let live_recs: Vec<&Rec> = counted.iter().filter(|r| live(&h, m, s, r)).collect();
        if live_recs.len() == recs.len() {
            continue;
        }
        let bytes: usize = live_recs.iter().map(|r| r.size).sum();
        cands.push((bytes, sq, s));
    }
    cands.sort();
    cands
        .into_iter()
        .find(|&(bytes, _, _)| {
            bytes == 0 || (m.active.is_some() && bytes <= SEG - m.wp) || free >= 1
        })
        .map(|(_, _, s)| s)
}

fn compact(dev: &mut Dev, m: &mut Mem, v: usize) -> Result<(), Crash> {
    let (counted, _) = dev.counted(v);
    let h = holders(dev);
    let keep: Vec<Rec> = counted
        .iter()
        .filter(|r| live(&h, m, v, r))
        .copied()
        .collect();
    let gone: Vec<u32> = counted
        .iter()
        .filter(|r| r.ty == DEL && !live(&h, m, v, r))
        .filter(|r| {
            m.index
                .get(&r.key)
                .is_some_and(|e| e.seg == v && e.off == r.off)
        })
        .map(|r| r.key)
        .collect();
    for r in keep {
        // The same record with batch 0, so a new CRC.
        let mut bytes = dev.seg(v)[r.off..r.off + r.size - 4].to_vec();
        bytes[2] = 0;
        bytes[3] = 0;
        let c = crc32(&bytes);
        bytes.extend(c.to_le_bytes());
        let (s, off) = append(dev, m, &bytes)?;
        m.index.insert(
            r.key,
            Entry {
                seg: s,
                off,
                del: r.ty == DEL,
            },
        );
    }
    dev.erase(v)?;
    for k in gone {
        m.index.remove(&k);
    }
    m.compactions += 1;
    Ok(())
}

/// Compaction before a write: while fewer than 2 segments are free and a victim exists.
fn gc(dev: &mut Dev, m: &mut Mem) -> Result<(), Crash> {
    while dev.free().len() < 2 {
        match victim(dev, m) {
            Some(v) => compact(dev, m, v)?,
            None => break,
        }
    }
    Ok(())
}

fn fits(dev: &Dev, m: &Mem, size: usize) -> bool {
    (m.active.is_some() && SEG - m.wp >= size) || dev.free().len() >= 2
}

fn recover(dev: &mut Dev) -> Result<Result<(Mem, [u32; 4]), u32>, Crash> {
    let sb = match (superblock(dev, 0), superblock(dev, 1)) {
        (Some(a), Some(b)) => {
            if b.0 > a.0 {
                b
            } else {
                a
            }
        }
        (Some(a), None) => a,
        (None, Some(b)) => b,
        (None, None) => return Ok(Err(CORRUPT)),
    };
    let mut erased = 0;
    for s in 1..dev.n {
        if dev.header(s).is_none() && dev.seg(s).iter().any(|&x| x != 0xFF) {
            dev.erase(s)?;
            erased += 1;
        }
    }
    let mut m = Mem {
        cap: sb.1,
        generation: sb.0,
        active: None,
        wp: 0,
        next_seq: 1,
        next_segseq: 1,
        next_batch: 1,
        compactions: 0,
        index: BTreeMap::new(),
    };
    let (mut segs, mut records, mut dropped) = (0, 0, 0);
    let mut newest: Option<(u32, usize)> = None;
    let mut best: BTreeMap<u32, (u32, u32, Entry)> = BTreeMap::new();
    for s in 1..dev.n {
        let Some(sq) = dev.header(s) else { continue };
        segs += 1;
        m.next_segseq = m.next_segseq.max(sq + 1);
        if newest.is_none_or(|(q, _)| sq > q) {
            newest = Some((sq, s));
        }
        for r in dev.scan(s).0 {
            m.next_seq = m.next_seq.max(r.seq + 1);
            m.next_batch = m.next_batch.max(r.batch + 1);
        }
        let (kept, d) = dev.counted(s);
        records += kept.len() as u32;
        dropped += d as u32;
        for r in kept {
            let e = Entry {
                seg: s,
                off: r.off,
                del: r.ty == DEL,
            };
            if best
                .get(&r.key)
                .is_none_or(|&(q, qs, _)| (r.seq, sq) > (q, qs))
            {
                best.insert(r.key, (r.seq, sq, e));
            }
        }
    }
    if m.next_batch > 65535 {
        m.next_batch = 1;
    }
    m.index = best.into_iter().map(|(k, (_, _, e))| (k, e)).collect();
    if let Some((_, s)) = newest {
        let (_, end, clean) = dev.scan(s);
        if clean {
            m.active = Some(s);
            m.wp = end;
        }
    }
    Ok(Ok((m, [segs, records, dropped, erased])))
}

struct Kv {
    dev: Option<Dev>,
    mem: Option<Mem>,
}

/// One read command: its opcode and operands (for BATCH, `m` then the sub-op words).
enum Cmd {
    Stop(u32),
    Op(u32, Vec<u32>),
}

fn arity(op: u32) -> Option<usize> {
    Some(match op {
        1 => 2,
        2 => 3,
        3 | 4 => 1,
        5 => 0,
        6 => 2,
        7 => 0,
        8 | 9 => 1,
        10 => 0,
        11 | 12 => 2,
        13 => 0,
        14 => 3,
        _ => return None,
    })
}

fn read(input: &[u32], pos: &mut usize) -> Cmd {
    let op = input[*pos];
    *pos += 1;
    let Some(k) = arity(op) else {
        return Cmd::Stop(BAD_OPCODE);
    };
    let take = |pos: &mut usize, k: usize| -> Option<Vec<u32>> {
        let v = input.get(*pos..*pos + k)?.to_vec();
        *pos += k;
        Some(v)
    };
    if op != 5 {
        return match take(pos, k) {
            Some(v) => Cmd::Op(op, v),
            None => Cmd::Stop(TRUNCATED),
        };
    }
    let Some(m) = take(pos, 1) else {
        return Cmd::Stop(TRUNCATED);
    };
    let mut v = m.clone();
    if !(1..=8).contains(&m[0]) {
        return Cmd::Op(5, v);
    }
    for _ in 0..m[0] {
        let Some(t) = take(pos, 1) else {
            return Cmd::Stop(TRUNCATED);
        };
        v.push(t[0]);
        let more = match t[0] {
            2 => 3,
            3 => 1,
            _ => return Cmd::Op(5, v),
        };
        let Some(w) = take(pos, more) else {
            return Cmd::Stop(TRUNCATED);
        };
        v.extend(w);
    }
    Cmd::Op(5, v)
}

/// A BATCH's sub-ops: (type, key, len, w).
fn subops(v: &[u32]) -> Vec<(u32, u32, u32, u32)> {
    let mut out = vec![];
    let mut i = 1;
    while i < v.len() {
        match v[i] {
            2 => {
                out.push((2, v[i + 1], v[i + 2], v[i + 3]));
                i += 4;
            }
            3 => {
                out.push((3, v[i + 1], 0, 0));
                i += 2;
            }
            t => {
                out.push((t, 0, 0, 0));
                i += 1;
            }
        }
    }
    out
}

impl Kv {
    /// Status 4 or 5 unless the store is up.
    fn up(&self) -> Result<(), u32> {
        match (&self.dev, &self.mem) {
            (None, _) => Err(NO_DEVICE),
            (Some(_), None) => Err(DOWN),
            _ => Ok(()),
        }
    }

    /// Run a write; on a crash the store goes down and the budget is disarmed.
    fn guard<T>(
        &mut self,
        f: impl FnOnce(&mut Dev, &mut Mem) -> Result<T, Crash>,
    ) -> Result<T, u32> {
        let (dev, mem) = (self.dev.as_mut().unwrap(), self.mem.as_mut().unwrap());
        match f(dev, mem) {
            Ok(t) => Ok(t),
            Err(Crash) => {
                dev.budget = None;
                self.mem = None;
                Err(CRASHED)
            }
        }
    }

    fn put(&mut self, key: u32, len: u32, w: u32) -> Result<Vec<u32>, u32> {
        if len > MAX_LEN {
            return Err(BAD_ARG);
        }
        self.up()?;
        let m = self.mem.as_ref().unwrap();
        // `>=`, not `==`: after recovery reads an older superblock (a newer slot damaged), the
        // capacity can be below the live keys.
        if !m.is_live(key) && m.live_keys() >= m.cap {
            return Err(FULL);
        }
        self.write(vec![(PUT, key, len, w)], false)
    }

    fn del(&mut self, key: u32) -> Result<Vec<u32>, u32> {
        self.up()?;
        if !self.mem.as_ref().unwrap().is_live(key) {
            return Err(NOT_FOUND);
        }
        self.write(vec![(DEL, key, 0, 0)], false)
    }

    /// GC, the space check, then the records (and a COMMIT for a batch).
    fn write(&mut self, recs: Vec<(u8, u32, u32, u32)>, batch: bool) -> Result<Vec<u32>, u32> {
        let size: usize =
            recs.iter().map(|r| rec_size(r.2)).sum::<usize>() + if batch { rec_size(0) } else { 0 };
        let ok = self.guard(|dev, m| {
            gc(dev, m)?;
            if !fits(dev, m, size) {
                return Ok(false);
            }
            if m.active.is_none() || SEG - m.wp < size {
                open(dev, m)?;
            }
            let b = if batch { m.next_batch } else { 0 };
            for &(ty, key, len, w) in &recs {
                let seq = m.next_seq;
                m.next_seq += 1;
                let (s, off) = append(dev, m, &record(ty, len, b, key, seq, w))?;
                m.index.insert(
                    key,
                    Entry {
                        seg: s,
                        off,
                        del: ty == DEL,
                    },
                );
            }
            if batch {
                let seq = m.next_seq;
                m.next_seq += 1;
                append(dev, m, &record(COMMIT, 0, b, recs.len() as u32, seq, 0))?;
                m.next_batch = if b == 65535 { 1 } else { b + 1 };
            }
            Ok(true)
        })?;
        if ok { Ok(vec![]) } else { Err(NOSPACE) }
    }

    fn batch(&mut self, v: &[u32]) -> Result<Vec<u32>, (u32, Option<u32>)> {
        if !(1..=8).contains(&v[0]) {
            return Err((BAD_ARG, Some(0)));
        }
        let ops = subops(v);
        for (i, &(t, _, len, _)) in ops.iter().enumerate() {
            if !(2..=3).contains(&t) || len > MAX_LEN {
                return Err((BAD_ARG, Some(i as u32 + 1)));
            }
        }
        self.up().map_err(|e| (e, None))?;
        let m = self.mem.as_ref().unwrap();
        let mut live: Vec<u32> = m.index.iter().filter(|e| !e.1.del).map(|e| *e.0).collect();
        for (i, &(t, key, _, _)) in ops.iter().enumerate() {
            let has = live.contains(&key);
            if t == 3 {
                if !has {
                    return Err((NOT_FOUND, Some(i as u32 + 1)));
                }
                live.retain(|&k| k != key);
            } else if !has {
                if live.len() as u32 >= m.cap {
                    return Err((FULL, Some(i as u32 + 1)));
                }
                live.push(key);
            }
        }
        let recs = ops
            .iter()
            .map(|&(t, key, len, w)| (if t == 2 { PUT } else { DEL }, key, len, w))
            .collect();
        self.write(recs, true).map_err(|e| (e, None))
    }

    fn get(&self, key: u32) -> Result<Vec<u32>, u32> {
        self.up()?;
        let m = self.mem.as_ref().unwrap();
        match m.index.get(&key) {
            Some(e) if !e.del => {
                let (len, words) = self.dev.as_ref().unwrap().value(e.seg, e.off);
                let mut out = vec![len];
                out.extend(words);
                Ok(out)
            }
            _ => Err(NOT_FOUND),
        }
    }

    fn scan(&self, lo: u32, hi: u32) -> Result<Vec<u32>, u32> {
        if lo > hi {
            return Err(BAD_ARG);
        }
        self.up()?;
        let m = self.mem.as_ref().unwrap();
        let keys: Vec<(u32, Entry)> = m
            .index
            .range(lo..=hi)
            .filter(|e| !e.1.del)
            .map(|(k, e)| (*k, *e))
            .collect();
        let mut out = vec![keys.len() as u32];
        for (k, e) in keys.iter().take(8) {
            out.push(*k);
            out.push(self.dev.as_ref().unwrap().value(e.seg, e.off).0);
        }
        Ok(out)
    }

    fn compact_cmd(&mut self) -> Result<Vec<u32>, u32> {
        self.up()?;
        self.guard(|dev, m| match victim(dev, m) {
            Some(v) => {
                compact(dev, m, v)?;
                Ok(vec![v as u32])
            }
            None => Ok(vec![0]),
        })
    }

    fn config(&mut self, cap: u32) -> Result<Vec<u32>, u32> {
        if !(1..=4096).contains(&cap) {
            return Err(BAD_ARG);
        }
        self.up()?;
        if cap < self.mem.as_ref().unwrap().live_keys() {
            return Err(FULL);
        }
        self.guard(|dev, m| {
            write_superblock(dev, m.generation + 1, cap)?;
            m.generation += 1;
            m.cap = cap;
            Ok(vec![])
        })
    }

    fn format(&mut self, n: u32, cap: u32) -> Result<Vec<u32>, u32> {
        if !(4..=64).contains(&n) || !(1..=4096).contains(&cap) {
            return Err(BAD_ARG);
        }
        let budget = self.dev.as_ref().and_then(|d| d.budget);
        self.dev = Some(Dev {
            bytes: vec![0xFF; n as usize * SEG],
            n: n as usize,
            budget,
        });
        self.mem = Some(Mem {
            cap,
            generation: 1,
            active: None,
            wp: 0,
            next_seq: 1,
            next_segseq: 1,
            next_batch: 1,
            compactions: 0,
            index: BTreeMap::new(),
        });
        self.guard(|dev, m| {
            write_superblock(dev, 1, cap)?;
            open(dev, m)?;
            Ok(vec![])
        })
    }

    fn recover_cmd(&mut self) -> Result<Vec<u32>, u32> {
        let Some(dev) = self.dev.as_mut() else {
            return Err(NO_DEVICE);
        };
        self.mem = None;
        match recover(dev) {
            Err(Crash) => {
                dev.budget = None;
                Err(CRASHED)
            }
            Ok(Err(e)) => Err(e),
            Ok(Ok((m, out))) => {
                self.mem = Some(m);
                Ok(out.to_vec())
            }
        }
    }

    fn stat(&self) -> Result<Vec<u32>, u32> {
        self.up()?;
        let (dev, m) = (self.dev.as_ref().unwrap(), self.mem.as_ref().unwrap());
        Ok(vec![
            m.live_keys(),
            m.index.len() as u32 - m.live_keys(),
            dev.free().len() as u32,
            m.active.map_or(0, |s| s as u32),
            if m.active.is_some() { m.wp as u32 } else { 0 },
            m.next_seq,
            m.next_segseq,
            m.generation,
            m.compactions,
            crc32(&dev.bytes),
        ])
    }

    fn generate(&mut self, seed: u32, count: u32, keys: u32) -> Result<Vec<u32>, u32> {
        if !(1..=5000).contains(&count) || !(1..=65536).contains(&keys) {
            return Err(BAD_ARG);
        }
        self.up()?;
        let mut x = if seed == 0 { 1 } else { seed };
        let mut next = || {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x
        };
        let (mut ok, mut h) = (0u32, 2_166_136_261u32);
        for _ in 0..count {
            let r = next();
            let key = next() % keys;
            let res = match r % 16 {
                0..=6 => {
                    let len = next() % 33;
                    let w = next();
                    self.put(key, len, w)
                }
                7..=8 => self.del(key),
                9..=14 => self.get(key),
                _ => {
                    let hi = key + next() % 256;
                    self.scan(key, hi)
                }
            };
            let words = match res {
                Err(CRASHED) => return Err(CRASHED),
                Err(e) => vec![e],
                Ok(v) => {
                    ok += 1;
                    let mut w = vec![0];
                    w.extend(v);
                    w
                }
            };
            for v in words {
                h = (h ^ v).wrapping_mul(16_777_619);
            }
        }
        Ok(vec![ok, h])
    }

    fn run(&mut self, op: u32, a: &[u32]) -> Vec<u32> {
        let r = match op {
            1 => self.format(a[0], a[1]),
            2 => self.put(a[0], a[1], a[2]),
            3 => self.del(a[0]),
            4 => self.get(a[0]),
            5 => {
                return match self.batch(a) {
                    Ok(_) => vec![0],
                    Err((e, Some(i))) => vec![e, i],
                    Err((e, None)) => vec![e],
                };
            }
            6 => self.scan(a[0], a[1]),
            7 => self.compact_cmd(),
            8 => self.config(a[0]),
            9 => match &mut self.dev {
                _ if a[0] == 0 => Err(BAD_ARG),
                None => Err(NO_DEVICE),
                Some(d) => {
                    d.budget = Some(a[0] as u64);
                    Ok(vec![])
                }
            },
            10 => self.recover_cmd(),
            11 => match &mut self.dev {
                None => Err(NO_DEVICE),
                Some(d) if a[1] > 255 || a[0] as usize >= d.bytes.len() => Err(BAD_ARG),
                Some(_) if self.mem.is_some() => Err(UP),
                Some(d) => {
                    d.bytes[a[0] as usize] = a[1] as u8;
                    Ok(vec![])
                }
            },
            12 => match &self.dev {
                None => Err(NO_DEVICE),
                Some(d)
                    if !a[0].is_multiple_of(4)
                        || !(1..=16).contains(&a[1])
                        || a[0] as u64 + 4 * a[1] as u64 > d.bytes.len() as u64 =>
                {
                    Err(BAD_ARG)
                }
                Some(d) => Ok((0..a[1] as usize)
                    .map(|i| le32(&d.bytes, a[0] as usize + 4 * i))
                    .collect()),
            },
            13 => self.stat(),
            _ => self.generate(a[0], a[1], a[2]),
        };
        match r {
            Ok(v) => {
                let mut out = vec![0];
                out.extend(v);
                out
            }
            Err(e) => vec![e],
        }
    }
}

/// The outputs, and the status of every command (for the tests).
fn play(input: &[u32]) -> (Vec<u32>, Vec<u32>) {
    let mut kv = Kv {
        dev: None,
        mem: None,
    };
    let (mut out, mut st) = (vec![], vec![]);
    let mut pos = 0;
    while pos < input.len() {
        match read(input, &mut pos) {
            Cmd::Stop(e) => {
                out.push(e);
                st.push(e);
                break;
            }
            Cmd::Op(op, a) => {
                let o = kv.run(op, &a);
                st.push(o[0]);
                out.extend(o);
            }
        }
    }
    (out, st)
}

pub fn expected(input: &[u32]) -> Vec<u32> {
    play(input).0
}

/// The status of every command of a case.
pub fn statuses(input: &[u32]) -> Vec<u32> {
    play(input).1
}

/// Whether a case runs more than 2,000 generated commands in all (the large runs of `scale`):
/// the tests leave these to the heavy run (`STAGE2_HEAVY=1`); grading always runs them.
pub fn heavy(input: &[u32]) -> bool {
    let (mut pos, mut generated) = (0, 0u64);
    while pos < input.len() {
        match read(input, &mut pos) {
            Cmd::Stop(_) => break,
            Cmd::Op(14, a) => generated += a[1] as u64,
            Cmd::Op(..) => {}
        }
    }
    generated > 2000
}

/// Whether a case is within the text's limits.
pub fn within(c: &[u32]) -> bool {
    c.len() <= MAX_INPUT
}

const W: u32 = 0x1122_3344;

/// The visible cases: the text's examples.
fn visible() -> Vec<Vec<u32>> {
    vec![
        // The layout: a PUT and a DEL, the superblock, segment 1's header and both records.
        vec![
            1, 4, 8, 2, 7, 6, W, 4, 7, 2, 9, 1, 0xAB, 3, 9, 4, 9, 12, 0, 4, 12, 512, 16, 13,
        ],
        // A crash in the middle of a record: the torn record is dropped, the store recovers
        // the rest; DUMP and STAT work as before.
        vec![
            1, 4, 8, 2, 1, 4, 5, 9, 10, 2, 2, 8, 9, 4, 1, 10, 4, 1, 4, 2, 12, 532, 6, 13, 2, 3, 4,
            6, 13,
        ],
        // Compaction: overwrites of one key fill segment 1 and open segment 2; the next write
        // command finds one free segment and compacts segment 1, which holds nothing live.
        // A batch, a PUT refused at capacity, more overwrites and a second compaction.
        kvl_visible3(),
    ]
}

fn kvl_visible3() -> Vec<u32> {
    let mut v = vec![1, 4, 3];
    for i in 0..11 {
        v.extend([2, 1, 32, i]);
    }
    v.extend([2, 2, 4, 7, 3, 2, 13]);
    v.extend([5, 2, 2, 3, 32, 9, 2, 4, 32, 9, 2, 5, 0, 0]);
    for i in 0..10 {
        v.extend([2, 1, 32, 100 + i]);
    }
    v.extend([13, 4, 4, 6, 0, 9]);
    v
}

/// Hand-written cases: every status of every command in its check order, and the rules first
/// tries tend to miss.
fn edge() -> Vec<Vec<u32>> {
    let mut v = vec![
        vec![],
        vec![0],
        vec![15, 1, 4, 8],
        vec![4294967295],
        // Truncated commands, and commands before FORMAT.
        vec![1, 4],
        vec![2, 1, 2],
        vec![
            4, 1, 13, 7, 3, 1, 6, 1, 2, 8, 9, 9, 9, 10, 11, 0, 0, 12, 0, 1, 14, 1, 1, 1, 2, 9, 1,
            1, 5, 1, 3, 1,
        ],
        // FORMAT checks, then a stop that leaves the store as it is.
        vec![
            1, 3, 8, 1, 65, 8, 1, 4, 0, 1, 4, 4097, 1, 64, 4096, 13, 12, 32256, 16, 99,
        ],
        // PUT checks in order: 3 before 4/5, FULL only for a new key, a tombstoned key is new.
        vec![
            2, 1, 33, 0, 1, 4, 2, 2, 1, 4, 1, 2, 2, 4, 2, 2, 3, 4, 3, 2, 1, 32, 9, 2, 1, 33, 9, 3,
            1, 2, 3, 0, 0, 2, 1, 0, 0, 4, 1, 4, 3, 13,
        ],
        // DEL and GET of missing keys, of a deleted key; GET of lengths 0, 1, 5, 32.
        vec![
            1, 4, 8, 3, 5, 4, 5, 2, 5, 0, 7, 4, 5, 2, 6, 1, 0xA1B2C3D4, 4, 6, 2, 7, 5, 0x01020304,
            4, 7, 2, 8, 32, 0xFFFFFFFF, 4, 8, 3, 5, 3, 5, 4, 5, 13,
        ],
        // SCAN: lo > hi, an empty range, more than 8 keys, deleted keys left out.
        vec![
            6, 5, 4, 6, 1, 1, 1, 4, 16, 6, 9, 3, 2, 3, 0, 0, 2, 1, 1, 0, 2, 9, 2, 0, 2, 4, 3, 0, 2,
            7, 4, 0, 2, 8, 5, 0, 2, 5, 6, 0, 2, 6, 7, 0, 2, 2, 8, 0, 2, 0, 9, 0, 3, 4, 6, 0,
            4294967295, 6, 1, 1, 6, 10, 20,
        ],
        // BATCH reading and checks: m = 0 and 9 (index 0), a bad sub-op type ends the command,
        // a long value, then the store's checks, then NOT_FOUND / FULL by sub-op in order.
        vec![
            5, 0, 5, 9, 5, 2, 2, 1, 1, 1, 7, 5, 1, 2, 1, 33, 0, 5, 1, 3, 1, 1, 4, 2, 5, 2, 3, 1, 2,
            1, 1, 1, 5, 3, 2, 1, 1, 1, 3, 1, 2, 3, 0, 0, 5, 2, 2, 3, 0, 0, 3, 3, 5, 3, 2, 3, 0, 0,
            2, 4, 0, 0, 2, 1, 4, 4, 13,
        ],
        // A batch that deletes then re-puts a key at capacity; a later sub-op wins.
        vec![
            1, 4, 2, 2, 1, 1, 1, 2, 2, 1, 2, 5, 3, 3, 1, 2, 3, 4, 7, 2, 3, 8, 9, 4, 3, 4, 1, 4, 2,
            5, 2, 2, 2, 1, 0, 2, 2, 2, 5, 4, 2, 13, 10, 4, 2, 4, 3,
        ],
        // CONFIG: checks; the superblock alternates slots and recovery takes the newer.
        vec![
            8, 1, 1, 4, 8, 8, 0, 8, 4097, 2, 1, 0, 0, 2, 2, 0, 0, 8, 1, 8, 2, 8, 3, 8, 5, 12, 0, 4,
            12, 256, 4, 10, 13, 2, 3, 0, 0, 2, 4, 0, 0, 13,
        ],
        // CRASH checks; a crash during the superblock write: recovery takes the old slot.
        vec![
            9, 5, 1, 4, 8, 9, 0, 2, 1, 1, 1, 9, 7, 8, 6, 4, 1, 13, 10, 13, 4, 1, 12, 256, 4,
        ],
        // A crash in FORMAT's superblock: no valid superblock, CORRUPT, the store stays down.
        vec![
            9, 1, 1, 4, 8, 9, 3, 1, 4, 8, 10, 13, 2, 1, 1, 1, 1, 4, 8, 13,
        ],
        // A torn segment header: recovery erases the segment and counts it.
        vec![
            1, 4, 1, 9, 1, 2, 1, 32, 0, 2, 2, 0, 0, 9, 20, 2, 3, 32, 0, 12, 512, 4, 10, 13, 2, 1,
            0, 0, 13,
        ],
        // A crash in the middle of a batch: the committed records only.
        vec![
            1, 4, 8, 2, 1, 4, 1, 9, 40, 5, 3, 2, 2, 4, 2, 2, 3, 4, 3, 3, 1, 10, 4, 1, 4, 2, 13, 5,
            1, 2, 9, 4, 9, 10, 4, 9,
        ],
        // A batch torn exactly before its COMMIT: clean end, the records are dropped, the
        // segment stays active after them; the next batch number is still new.
        vec![
            1, 4, 8, 9, 32, 5, 2, 2, 1, 0, 0, 2, 2, 0, 0, 10, 13, 5, 1, 2, 3, 4, 5, 10, 4, 3, 12,
            524, 8,
        ],
        // POKE: checks; a flipped value byte breaks the CRC and ends that segment's log there
        // (the later records are lost too); a flipped byte in erased space seals the segment.
        vec![
            11, 0, 0, 1, 4, 8, 11, 0, 0, 9, 1000, 2, 1, 4, 1, 2, 2, 4, 2, 2, 3, 4, 3, 9, 1, 2, 4,
            0, 0, 11, 2048, 0, 11, 0, 256, 11, 545, 0, 11, 700, 1, 10, 4, 1, 4, 2, 4, 3, 13, 2, 5,
            0, 0, 13,
        ],
        // DUMP checks.
        vec![
            12, 0, 1, 1, 4, 4, 12, 2, 1, 12, 0, 0, 12, 0, 17, 12, 2040, 2, 12, 2044, 1,
        ],
        // STAT, COMPACT and GEN checks.
        vec![
            13, 7, 14, 1, 1, 1, 1, 4, 4, 7, 14, 1, 0, 1, 14, 1, 5001, 1, 14, 1, 1, 0, 14, 1, 1,
            65537, 14, 0, 50, 65536, 13,
        ],
        // NOSPACE: 4 segments, one value key filling the device, then deletes free it.
        nospace(),
        // A deletion must survive compaction while an older record of its key is elsewhere.
        tombstone(),
        // A crash after compaction copied records but before it erased the victim: both
        // copies have the same sequence; the copy in the newer segment wins.
        mid_gc_crash(144),
        mid_gc_crash(100),
        mid_gc_crash(145),
        // A crash during recovery's erase; recovery runs again.
        vec![
            1, 4, 8, 2, 1, 1, 1, 9, 13, 2, 2, 32, 0, 2, 3, 32, 0, 2, 4, 32, 0, 2, 5, 32, 0, 2, 6,
            32, 0, 2, 7, 32, 0, 2, 8, 32, 0, 2, 9, 32, 0, 2, 10, 32, 0, 2, 11, 32, 0, 13,
        ],
        // RECOVER while up remounts; a second remount is the same.
        vec![
            1, 5, 16, 2, 3, 4, 3, 3, 3, 2, 9, 2, 1, 10, 13, 10, 13, 4, 9, 4, 3,
        ],
        // GEN on a small device with a small capacity: FULL and NOSPACE inside; then GEN after
        // a crash budget that runs out inside it.
        vec![
            1, 4, 6, 14, 7, 400, 9, 13, 6, 0, 100, 9, 300, 14, 3, 500, 40, 13, 10, 13,
        ],
    ];
    // Recovery and the next sequence numbers after compaction removed old records.
    v.push(vec![
        1, 6, 16, 14, 11, 1500, 30, 13, 7, 7, 7, 13, 10, 13, 14, 12, 200, 30, 13,
    ]);
    v.extend(more_edges());
    v
}

fn nospace() -> Vec<u32> {
    let mut v = vec![1, 4, 64];
    for k in 0..23 {
        v.extend([2, k, 32, k]);
    }
    v.extend([13, 3, 0, 3, 1, 2, 30, 32, 0, 3, 2, 2, 30, 32, 0, 13, 7, 13]);
    v
}

fn tombstone() -> Vec<u32> {
    // Key 5 is written in segment 1 (filled to its end), deleted in segment 2; segment 2 is
    // compacted first (fewest live bytes) while segment 1 still holds key 5's PUT, so the DEL
    // is copied. Compacting segment 1 next leaves the DEL needed by nothing; compacting the
    // segment that holds it then drops it. GET 5 must stay NOT_FOUND across both recoveries.
    let mut v = vec![1, 5, 64, 2, 5, 32, 1];
    for k in 10..19 {
        v.extend([2, k, 32, k]);
    }
    v.extend([2, 19, 0, 0, 3, 5]);
    for _ in 0..9 {
        v.extend([2, 30, 32, 7]);
    }
    v.extend([2, 31, 32, 0, 2, 32, 32, 0]);
    v.extend([13, 7, 13, 4, 5, 10, 4, 5, 13, 7, 7, 13, 4, 5, 10, 13, 4, 5]);
    v
}

/// Segment 1 holds 10 records of which 3 are live; segment 2 is active. The next PUT
/// compacts segment 1 (3 copies of 48 bytes, then the erase) under a crash budget of `b`.
fn mid_gc_crash(b: u32) -> Vec<u32> {
    let mut v = vec![1, 4, 64];
    for k in 0..10 {
        v.extend([2, k % 3, 32, k]);
    }
    v.extend([2, 3, 32, 3, 9, b, 2, 4, 32, 4]);
    v.extend([10, 4, 0, 4, 1, 4, 2, 13, 7, 13, 10, 13]);
    v
}

/// A COMMIT whose count does not match its batch (forged with POKE, with a correct CRC): the
/// batch's records are dropped. Batch 1 holds PUT 1 and PUT 2 at 524 and 540; its COMMIT is
/// at 556 (key field at 560, CRC at 568).
fn forged_commit(count: u32, crc: [u32; 4]) -> Vec<u32> {
    let mut v = vec![1, 4, 8, 5, 2, 2, 1, 0, 0, 2, 2, 0, 0, 9, 1, 2, 3, 0, 0];
    v.extend([11, 560, count]);
    for (i, b) in crc.iter().enumerate() {
        v.extend([11, 568 + i as u32, *b]);
    }
    v.extend([10, 4, 1, 4, 2, 13]);
    v
}

/// Compaction copies live records of a batch: the copies carry batch number 0 (and a new CRC).
fn batch_copy(dump: bool) -> Vec<u32> {
    let mut v = vec![1, 4, 8, 5, 2, 2, 1, 32, 11, 2, 2, 32, 22];
    for i in 0..8 {
        v.extend([2, 3, 32, i]);
    }
    v.extend([2, 3, 32, 9, 2, 4, 0, 0]);
    if dump {
        v.extend([12, 1084, 4, 13]);
    } else {
        v.extend([13, 10, 4, 1, 13]);
    }
    v
}

fn more_edges() -> Vec<Vec<u32>> {
    let mut nospace5 = vec![1, 5, 64];
    for k in 0..31 {
        nospace5.extend([2, k, 32, k]);
    }
    nospace5.extend([5, 2, 2, 40, 0, 0, 3, 0, 13]);
    vec![
        forged_commit(3, [172, 215, 179, 127]),
        forged_commit(1, [209, 208, 150, 61]),
        batch_copy(false),
        batch_copy(true),
        nospace5,
        // PUT's length check comes before NO_DEVICE and DOWN; CONFIG may equal the live keys.
        vec![
            1, 4, 8, 2, 1, 0, 0, 2, 2, 0, 0, 8, 2, 8, 1, 9, 1, 2, 3, 0, 0, 2, 1, 33, 0, 3, 9, 10,
            2, 1, 33, 0, 8, 2, 13,
        ],
        lost_config(),
        zero_live_victim(false),
        zero_live_victim(true),
    ]
}

/// A victim with no live bytes while no segment is active and none is free: it can always be
/// compacted. Segment 1 holds 10 overwrites of key 1 (all dead), segment 2 its live copy; a
/// crash in CONFIG brings the store down, POKEs forge a valid header (sequence 9) on segment 3
/// and a bad record after it. Recovery: 3 segments in use, the newest (3) ends torn, so none is
/// active. Then a PUT compacts segment 1 (nothing to copy) and is NOSPACE with 1 segment free;
/// or COMPACT outputs 1.
fn zero_live_victim(compact_cmd: bool) -> Vec<u32> {
    let mut v = vec![1, 4, 8];
    for i in 0..11 {
        v.extend([2, 1, 32, i]);
    }
    v.extend([9, 1, 8, 8]);
    let mut h = vec![0x53, 0x47, 3, 0, 9, 0, 0, 0];
    let c = crc32(&h);
    h.extend(c.to_le_bytes());
    for (i, b) in h.iter().enumerate() {
        v.extend([11, 1536 + i as u32, *b as u32]);
    }
    v.extend([11, 1548, 0, 10, 13]);
    if compact_cmd {
        v.extend([7, 13, 7, 2, 3, 4, 7, 13]);
    } else {
        v.extend([2, 2, 4, 7, 13, 4, 1]);
    }
    v
}

/// A lost CONFIG: capacity 2, CONFIG 4 (generation 2, slot 1), 4 live keys; then slot 1 is
/// damaged while the store is down, and recovery reads generation 1: capacity 2 below 4 live
/// keys. PUT of a live key works; a new key is FULL (the live keys are the capacity or more),
/// also in a BATCH, also after a DEL in the same batch; CONFIG below the live keys is FULL. Two
/// DELs later a new key fits again, and a third is FULL at exactly the capacity.
fn lost_config() -> Vec<u32> {
    let mut v = vec![1, 4, 2, 8, 4];
    for k in 1..=4 {
        v.extend([2, k, 0, 0]);
    }
    v.extend([9, 1, 2, 9, 0, 0, 11, 256, 0, 10, 13, 2, 1, 4, 7, 2, 5, 0, 0]);
    v.extend([5, 1, 2, 6, 0, 0, 5, 2, 3, 1, 2, 7, 0, 0, 8, 3]);
    v.extend([
        3, 1, 3, 2, 3, 3, 2, 5, 0, 0, 2, 6, 0, 0, 8, 4, 2, 6, 0, 0, 13,
    ]);
    v
}

/// A random command stream, mostly commands that succeed, whose outputs fit.
fn seeded(rng: &mut Lcg) -> Vec<u32> {
    loop {
        let v = attempt(rng);
        if expected(&v).len() <= MAX_OUTPUT {
            return v;
        }
    }
}

fn attempt(rng: &mut Lcg) -> Vec<u32> {
    let n = 4 + rng.next(5);
    let cap = 4 + rng.next(12);
    let mut v = vec![1, n, cap];
    let keys = 3 + rng.next(14);
    let limit = 120 + rng.next(120) as usize;
    loop {
        let key = rng.next(keys);
        let st = statuses(&v);
        let down = matches!(st.last(), Some(&CRASHED) | Some(&DOWN) | Some(&CORRUPT));
        let ev: Vec<u32> = if down {
            match rng.next(6) {
                0 => vec![11, rng.next(n * 512), rng.next(256)],
                1 => vec![12, 512 * (1 + rng.next(n - 1)), 1 + rng.next(4)],
                2 => vec![4, key],
                _ => vec![10],
            }
        } else {
            match rng.next(100) {
                0..=34 => vec![2, key, rng.next(33), rng.next(u32::MAX)],
                35..=44 => vec![3, key],
                45..=59 => vec![4, key],
                60..=64 => vec![6, key, key + rng.next(8)],
                65..=72 => {
                    let m = 1 + rng.next(4);
                    let mut b = vec![5, m];
                    for _ in 0..m {
                        if rng.next(3) == 0 {
                            b.extend([3, rng.next(keys)]);
                        } else {
                            b.extend([2, rng.next(keys), rng.next(33), rng.next(1000)]);
                        }
                    }
                    b
                }
                73..=76 => vec![7],
                77..=80 => vec![13],
                81..=82 => vec![8, 2 + rng.next(14)],
                83..=87 => vec![9, 1 + rng.next(150)],
                88..=91 => vec![14, rng.next(1000), 1 + rng.next(300), keys],
                92..=94 => vec![12, 4 * rng.next(n * 128 - 4), 1 + rng.next(4)],
                _ => vec![10],
            }
        };
        if v.len() + ev.len() > limit {
            match rng.next(6) {
                0 => v.extend(&ev[..ev.len() - 1]),
                1 => v.push(15 + rng.next(50)),
                _ => {}
            }
            return v;
        }
        v.extend(ev);
    }
}

/// Large runs: thousands of generated commands, many compactions, then a crash late in a
/// GEN and recovery.
fn scale() -> Vec<Vec<u32>> {
    vec![
        vec![
            1, 64, 4096, 14, 77, 5000, 500, 13, 14, 78, 5000, 700, 13, 10, 13,
        ],
        vec![
            1, 16, 300, 14, 5, 5000, 200, 13, 9, 9000, 14, 6, 5000, 200, 10, 13, 14, 7, 5000, 200,
            13,
        ],
    ]
}

/// The visible cases, then (if `hidden`) the edge cases, 16 seeded ones and the large runs.
pub fn cases(hidden: bool) -> Vec<Vec<u32>> {
    let mut out = visible();
    if hidden {
        out.extend(edge());
        let mut rng = Lcg(0x4B56_4C47);
        out.extend((0..16).map(|_| seeded(&mut rng)));
        out.extend(scale());
    }
    out
}

use super::Mutation;

pub const MUTATIONS: &[Mutation] = &[
    Mutation {
        lang: "A",
        file: "store.onu",
        from: "return st.x.cnt[slot] > here;",
        to: "return false;",
        why: "compaction drops every tombstone, even while an older record of its key survives",
    },
    Mutation {
        lang: "A",
        file: "compact.onu",
        from: "st.g.seq[s] < st.g.seq[best]",
        to: "st.g.seq[s] > st.g.seq[best]",
        why: "among equal live bytes the newest segment is the victim, not the oldest",
    },
    Mutation {
        lang: "A",
        file: "recover.onu",
        from: "} else if seq == cur_seq && st.g.seq[s] > st.g.seq[st.x.seg[slot]] {",
        to: "} else if false {",
        why: "on a sequence tie in recovery the first record found wins, not the copy in the newer segment",
    },
    Mutation {
        lang: "A",
        file: "recover.onu",
        from: "if top != segs::NONE && clean[top] {",
        to: "if top != segs::NONE {",
        why: "a segment whose log ends torn stays active",
    },
    Mutation {
        lang: "A",
        file: "device.onu",
        from: "if d.budget >= n {",
        to: "if d.budget > n {",
        why: "a write that uses up the budget exactly crashes (off by one)",
    },
    Mutation {
        lang: "A",
        file: "compact.onu",
        from: "if st.g.live_bytes[s] < st.g.live_bytes[best] {",
        to: "if st.g.seq[s] < st.g.seq[best] {",
        why: "the victim is the oldest segment, not the one with the fewest live bytes",
    },
    Mutation {
        lang: "rust",
        file: "recover.rs",
        from: "(f.seq, log.seq) > (seq, seg_seq)",
        to: "f.seq > seq",
        why: "on a sequence tie in recovery the first record found wins, not the copy in the newer segment",
    },
    Mutation {
        lang: "rust",
        file: "compact.rs",
        from: "ranks.sort();",
        to: "ranks.sort_by_key(|r| (r.seq, r.live_bytes));",
        why: "the victim is the oldest segment, not the one with the fewest live bytes",
    },
    Mutation {
        lang: "rust",
        file: "recover.rs",
        from: "Some(log) if log.clean => Some(log.seg),",
        to: "Some(log) => Some(log.seg),",
        why: "a segment whose log ends torn stays active",
    },
    Mutation {
        lang: "rust",
        file: "store.rs",
        from: "total > self.segs[loc.seg].holds(key)",
        to: "total > total",
        why: "compaction drops every tombstone, even while an older record of its key survives",
    },
    Mutation {
        lang: "rust",
        file: "batch.rs",
        from: "Kind::Commit, ops.len() as u32",
        to: "Kind::Commit, ops.len() as u32 + 1",
        why: "the COMMIT's count includes the COMMIT itself",
    },
    Mutation {
        lang: "rust",
        file: "recover.rs",
        from: "read_header(bytes, seg).is_none() && !dev.is_erased(seg)",
        to: "read_header(bytes, seg).is_none()",
        why: "recovery also erases free segments that are already erased",
    },
    Mutation {
        lang: "python",
        file: "compaction.py",
        from: "if r.kind == PUT or store.elsewhere(r.key, seg.num):",
        to: "if r.kind == PUT:",
        why: "compaction drops every tombstone, even while an older record of its key survives",
    },
    Mutation {
        lang: "python",
        file: "compaction.py",
        from: "k = (live_bytes, seg.seq)",
        to: "k = (seg.seq, live_bytes)",
        why: "the victim is the oldest segment, not the one with the fewest live bytes",
    },
    Mutation {
        lang: "python",
        file: "recovery.py",
        from: "if cur is None or k > cur[0]:",
        to: "if cur is None or k[0] > cur[0][0]:",
        why: "on a sequence tie in recovery the first record found wins, not the copy in the newer segment",
    },
    Mutation {
        lang: "python",
        file: "recovery.py",
        from: "if top is not None and top[2] is not None:",
        to: "if top is not None:",
        why: "a segment whose log ends torn stays active",
    },
    Mutation {
        lang: "python",
        file: "commands.py",
        from: "h = ((h ^ v) * 16777619) & 0xFFFFFFFF",
        to: "h = ((h ^ v) * 16777619) & 0xFFFFFFFFFF",
        why: "the GEN hash does not wrap at 2^32",
    },
    Mutation {
        lang: "python",
        file: "compaction.py",
        from: "    store.dev.erase(seg.num)\n    for r in dead_dels:\n        store.remove_entry(r.key)\n",
        to: "    store.dev.erase(seg.num)\n",
        why: "the entries of dead tombstones are kept after compaction",
    },
    Mutation {
        lang: "ts",
        file: "compact.ts",
        from: "if (rec.type === PUT) return true;",
        to: "return rec.type === PUT;",
        why: "compaction drops every tombstone, even while an older record of its key survives",
    },
    Mutation {
        lang: "ts",
        file: "compact.ts",
        from: "a.liveBytes - b.liveBytes || a.seq - b.seq",
        to: "a.seq - b.seq",
        why: "the victim is the oldest segment, not the one with the fewest live bytes",
    },
    Mutation {
        lang: "ts",
        file: "recover.ts",
        from: "(r.seq === e.rec.seq && seg.seq > st.segs[e.seg].seq)",
        to: "false",
        why: "on a sequence tie in recovery the first record found wins, not the copy in the newer segment",
    },
    Mutation {
        lang: "ts",
        file: "recover.ts",
        from: "if (r === null) break;",
        to: "if (r === null) { end = pos; break; }",
        why: "a torn log is taken as a clean end, so the torn segment stays active",
    },
    Mutation {
        lang: "ts",
        file: "commands.ts",
        from: "h = Math.imul(h ^ v, 16777619) >>> 0;",
        to: "h = Math.imul(h ^ v, 16777619);",
        why: "the GEN hash is a signed 32-bit number (a missing `>>> 0`)",
    },
    Mutation {
        lang: "ts",
        file: "commands.ts",
        from: "x = (x ^ (x >>> 17)) >>> 0;",
        to: "x = (x ^ (x >> 17)) >>> 0;",
        why: "the xorshift draw shifts right with sign",
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc_check_value() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    #[ignore = "prints every case and its outputs"]
    fn dump() {
        for (k, c) in cases(true).iter().enumerate() {
            let t = std::time::Instant::now();
            let (o, st) = play(c);
            println!(
                "case {k} ({} in, {} out, {:?}): {:?}\n  -> {:?}\n  statuses {:?}",
                c.len(),
                o.len(),
                t.elapsed(),
                c,
                o,
                st
            );
        }
    }
}
