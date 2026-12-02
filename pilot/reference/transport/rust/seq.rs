//! 8-bit sequence numbers: adding 1 to 255 gives 0, and distances are taken modulo 256.

/// A sequence number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Seq(u8);

impl Seq {
    /// The sequence number of an operand the caller checked to be at most 255.
    pub fn new(v: u32) -> Seq {
        debug_assert!(v <= 255);
        Seq(v as u8)
    }

    pub fn value(self) -> u32 {
        self.0 as u32
    }

    pub fn next(self) -> Seq {
        self.plus(1)
    }

    pub fn plus(self, n: u32) -> Seq {
        Seq(self.0.wrapping_add(n as u8))
    }

    /// `self` minus `earlier`, modulo 256: how far `self` is ahead of `earlier`.
    pub fn since(self, earlier: Seq) -> u32 {
        self.0.wrapping_sub(earlier.0) as u32
    }
}

/// The word a data segment is sent as.
pub fn data_word(s: Seq, byte: u32) -> u32 {
    s.value() * 256 + byte
}

/// The word a FIN is sent as.
pub fn fin_word(s: Seq) -> u32 {
    65536 + s.value()
}

/// The word a receiver's ack is sent as.
pub fn ack_word(s: Seq) -> u32 {
    131072 + s.value()
}
