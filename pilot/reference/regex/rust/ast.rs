//! The pattern tree, and byte sets (classes, `.`, class escapes, literals).

use std::ops::Range;

/// A set of bytes, one bit per byte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ByteSet {
    bits: [u64; 4],
}

impl ByteSet {
    pub fn empty() -> ByteSet {
        ByteSet { bits: [0; 4] }
    }

    pub fn all() -> ByteSet {
        ByteSet { bits: [!0; 4] }
    }

    pub fn single(b: u8) -> ByteSet {
        let mut s = ByteSet::empty();
        s.add(b);
        s
    }

    pub fn range(lo: u8, hi: u8) -> ByteSet {
        let mut s = ByteSet::empty();
        for b in lo..=hi {
            s.add(b);
        }
        s
    }

    pub fn add(&mut self, b: u8) {
        self.bits[(b >> 6) as usize] |= 1 << (b & 63);
    }

    pub fn contains(&self, b: u8) -> bool {
        self.bits[(b >> 6) as usize] & (1 << (b & 63)) != 0
    }

    pub fn union(&mut self, other: &ByteSet) {
        for (a, b) in self.bits.iter_mut().zip(other.bits) {
            *a |= b;
        }
    }

    pub fn negated(&self) -> ByteSet {
        ByteSet {
            bits: self.bits.map(|w| !w),
        }
    }

    pub fn digits() -> ByteSet {
        ByteSet::range(b'0', b'9')
    }

    pub fn word() -> ByteSet {
        let mut s = ByteSet::digits();
        s.union(&ByteSet::range(b'A', b'Z'));
        s.union(&ByteSet::range(b'a', b'z'));
        s.add(b'_');
        s
    }

    pub fn space() -> ByteSet {
        let mut s = ByteSet::range(9, 13);
        s.add(b' ');
        s
    }

    /// `\d \D \w \W \s \S`, if `e` names one.
    pub fn escape(e: u8) -> Option<ByteSet> {
        let base = match e.to_ascii_lowercase() {
            b'd' => ByteSet::digits(),
            b'w' => ByteSet::word(),
            b's' => ByteSet::space(),
            _ => return None,
        };
        Some(if e.is_ascii_uppercase() {
            base.negated()
        } else {
            base
        })
    }
}

/// `\n \t \r`: the byte, if `e` names one.
pub fn control(e: u8) -> Option<u8> {
    match e {
        b'n' => Some(b'\n'),
        b't' => Some(b'\t'),
        b'r' => Some(b'\r'),
        _ => None,
    }
}

pub fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Assertion {
    Start,
    End,
    Boundary,
    NotBoundary,
}

#[derive(Debug, Clone)]
pub enum Node {
    /// One byte from the set.
    Bytes(ByteSet),
    Assert(Assertion),
    Backref(usize),
    /// A capture group (its number), or a group that does not capture (`None`).
    Group(Option<usize>, Box<Node>),
    Concat(Vec<Node>),
    Alt(Vec<Node>),
    Repeat(Box<Repeat>),
}

#[derive(Debug, Clone)]
pub struct Repeat {
    pub body: Node,
    pub min: u32,
    /// `None`: no maximum.
    pub max: Option<u32>,
    pub greedy: bool,
    /// The capture groups inside `body`, unset when an iteration begins.
    pub groups: Range<usize>,
}
