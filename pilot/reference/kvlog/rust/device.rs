//! The simulated flash device: bytes, segments and the write budget.

use crate::crc::{crc32, get_u32};
use crate::error::{Crashed, Io};

/// Bytes in one segment.
pub const SEG_SIZE: usize = 512;
/// The value of an erased byte.
pub const ERASED: u8 = 0xFF;

pub struct Device {
    bytes: Vec<u8>,
    segments: usize,
    /// Units left before a write or erase crashes; `None` when no budget is set.
    budget: Option<u32>,
}

impl Device {
    /// A new device of `segments` erased segments, keeping `budget`.
    pub fn new(segments: usize, budget: Option<u32>) -> Device {
        Device {
            bytes: vec![ERASED; segments * SEG_SIZE],
            segments,
            budget,
        }
    }

    pub fn segments(&self) -> usize {
        self.segments
    }

    pub fn size(&self) -> usize {
        self.bytes.len()
    }

    pub fn budget(&self) -> Option<u32> {
        self.budget
    }

    pub fn set_budget(&mut self, units: u32) {
        self.budget = Some(units);
    }

    /// Spends one unit, or crashes (and the budget is gone) when none is left.
    fn spend(&mut self) -> Io<()> {
        match self.budget {
            Some(0) => {
                self.budget = None;
                Err(Crashed)
            }
            Some(left) => {
                self.budget = Some(left - 1);
                Ok(())
            }
            None => Ok(()),
        }
    }

    /// Writes `data` at `addr`, one byte at a time in increasing address order.
    pub fn write(&mut self, addr: usize, data: &[u8]) -> Io<()> {
        for (i, &b) in data.iter().enumerate() {
            self.spend()?;
            self.bytes[addr + i] = b;
        }
        Ok(())
    }

    /// Sets the 512 bytes of segment `seg` to `0xFF`.
    pub fn erase(&mut self, seg: usize) -> Io<()> {
        self.spend()?;
        let start = seg * SEG_SIZE;
        self.bytes[start..start + SEG_SIZE].fill(ERASED);
        Ok(())
    }

    /// Damage: sets one byte without spending budget.
    pub fn poke(&mut self, addr: usize, value: u8) {
        self.bytes[addr] = value;
    }

    pub fn read(&self, addr: usize, len: usize) -> &[u8] {
        &self.bytes[addr..addr + len]
    }

    pub fn segment(&self, seg: usize) -> &[u8] {
        self.read(seg * SEG_SIZE, SEG_SIZE)
    }

    pub fn is_erased(&self, seg: usize) -> bool {
        self.segment(seg).iter().all(|&b| b == ERASED)
    }

    pub fn word(&self, addr: usize) -> u32 {
        get_u32(&self.bytes, addr)
    }

    pub fn checksum(&self) -> u32 {
        crc32(&self.bytes)
    }
}
