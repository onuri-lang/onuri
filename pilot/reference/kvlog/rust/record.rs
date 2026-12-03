//! Byte layout of segment headers and records.

use crate::crc::{crc32, get_u16, get_u32, put_u16, put_u32};
use crate::device::{ERASED, SEG_SIZE};

/// Size of a log segment's header; records start here.
pub const HEADER_SIZE: usize = 12;
/// Largest value length of a PUT.
pub const MAX_VALUE: u32 = 32;
/// Size of a record without a value (DEL, COMMIT, empty PUT).
pub const BARE_SIZE: usize = 16;

const SEG_MAGIC: [u8; 2] = [0x53, 0x47];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Put,
    Del,
    Commit,
}

impl Kind {
    pub fn from_byte(b: u8) -> Option<Kind> {
        match b {
            1 => Some(Kind::Put),
            2 => Some(Kind::Del),
            3 => Some(Kind::Commit),
            _ => None,
        }
    }

    pub fn byte(self) -> u8 {
        match self {
            Kind::Put => 1,
            Kind::Del => 2,
            Kind::Commit => 3,
        }
    }

    /// PUT and DEL records change a key; COMMIT records only close a batch.
    pub fn is_change(self) -> bool {
        self != Kind::Commit
    }
}

/// The fields of a record (its value bytes live on the device).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fields {
    pub kind: Kind,
    pub len: u8,
    pub batch: u16,
    pub key: u32,
    pub seq: u32,
}

/// Bytes a record with a value of `len` bytes takes.
pub fn record_size(len: usize) -> usize {
    12 + 4 * ((len + 3) / 4) + 4
}

/// The bytes of a record whose value repeats the bytes of `w`.
pub fn encode(fields: &Fields, w: u32) -> Vec<u8> {
    let len = fields.len as usize;
    let size = record_size(len);
    let mut buf = vec![0u8; size];
    buf[0] = fields.kind.byte();
    buf[1] = fields.len;
    put_u16(&mut buf, 2, fields.batch);
    put_u32(&mut buf, 4, fields.key);
    put_u32(&mut buf, 8, fields.seq);
    let pattern = w.to_le_bytes();
    for i in 0..len {
        buf[12 + i] = pattern[i % 4];
    }
    seal(&mut buf);
    buf
}

/// Writes the CRC of everything before the last 4 bytes into them.
fn seal(buf: &mut [u8]) {
    let body = buf.len() - 4;
    let crc = crc32(&buf[..body]);
    put_u32(buf, body, crc);
}

/// Turns the raw bytes of a record into its compaction copy: batch number 0, new CRC.
pub fn unbatched_copy(raw: &[u8]) -> Vec<u8> {
    let mut copy = raw.to_vec();
    put_u16(&mut copy, 2, 0);
    seal(&mut copy);
    copy
}

/// What a recovery scan finds at one position of a segment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Found {
    /// Every byte to the segment's end is erased.
    Clean,
    /// The bytes there are not a valid record.
    Torn,
    /// A valid record of this size.
    Record(Fields, usize),
}

/// Reads the record at `pos` of the segment bytes `seg`.
pub fn scan_at(seg: &[u8], pos: usize) -> Found {
    if seg[pos..].iter().all(|&b| b == ERASED) {
        return Found::Clean;
    }
    let kind = match Kind::from_byte(seg[pos]) {
        Some(kind) => kind,
        None => return Found::Torn,
    };
    if pos + 1 >= SEG_SIZE {
        return Found::Torn;
    }
    let len = seg[pos + 1];
    let len_ok = if kind == Kind::Put { len as u32 <= MAX_VALUE } else { len == 0 };
    if !len_ok {
        return Found::Torn;
    }
    let size = record_size(len as usize);
    if pos + size > SEG_SIZE {
        return Found::Torn;
    }
    let body = pos + size - 4;
    if crc32(&seg[pos..body]) != get_u32(seg, body) {
        return Found::Torn;
    }
    let fields = Fields {
        kind,
        len,
        batch: get_u16(seg, pos + 2),
        key: get_u32(seg, pos + 4),
        seq: get_u32(seg, pos + 8),
    };
    Found::Record(fields, size)
}

/// The header of log segment `num` with segment sequence `seq`.
pub fn encode_header(num: usize, seq: u32) -> [u8; HEADER_SIZE] {
    let mut buf = [0u8; HEADER_SIZE];
    buf[..2].copy_from_slice(&SEG_MAGIC);
    put_u16(&mut buf, 2, num as u16);
    put_u32(&mut buf, 4, seq);
    let crc = crc32(&buf[..8]);
    put_u32(&mut buf, 8, crc);
    buf
}

/// The segment sequence of a valid header of segment `num`, or `None`.
pub fn read_header(seg: &[u8], num: usize) -> Option<u32> {
    if seg[..2] != SEG_MAGIC {
        return None;
    }
    if get_u16(seg, 2) as usize != num {
        return None;
    }
    if crc32(&seg[..8]) != get_u32(seg, 8) {
        return None;
    }
    Some(get_u32(seg, 4))
}
