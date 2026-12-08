//! Values of more than 32 bits (ticks, sizes and units), carried as two words.

/// A tick of the link. Finish ticks go far past `u32::MAX`.
pub type Tick = u64;

/// A count of units: a size, what is left of it, or what was sent.
pub type Units = u64;

/// The largest size a flow may have: a high word of at most 255.
pub const MAX_SIZE_HI: u32 = 255;

/// The value of the two words (`hi`, `lo`).
pub fn join(hi: u32, lo: u32) -> u64 {
    (hi as u64) << 32 | lo as u64
}

/// `v` as two words (hi, lo).
pub fn split(v: u64) -> [u32; 2] {
    [(v >> 32) as u32, v as u32]
}

/// What the report gives for a flow that never finishes.
pub const NEVER: [u32; 2] = [u32::MAX, u32::MAX];
