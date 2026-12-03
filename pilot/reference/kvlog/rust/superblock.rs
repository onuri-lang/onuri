//! The two superblock slots of segment 0.

use crate::crc::{crc32, get_u16, get_u32, put_u16, put_u32};
use crate::device::Device;
use crate::error::Io;

const MAGIC: [u8; 4] = [0x4B, 0x56, 0x4C, 0x47];
const VERSION: u8 = 2;
const SLOT_SIZE: usize = 16;
/// Byte offsets of the two slots.
const SLOTS: [usize; 2] = [0, 256];
pub const MAX_CAPACITY: u32 = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Superblock {
    pub capacity: u32,
    pub generation: u32,
}

impl Superblock {
    /// The slot a superblock of this generation goes to.
    fn slot(&self) -> usize {
        SLOTS[(self.generation.wrapping_sub(1) % 2) as usize]
    }

    fn encode(&self, segments: usize) -> [u8; SLOT_SIZE] {
        let mut buf = [0u8; SLOT_SIZE];
        buf[..4].copy_from_slice(&MAGIC);
        buf[4] = VERSION;
        buf[5] = segments as u8;
        put_u16(&mut buf, 6, self.capacity as u16);
        put_u32(&mut buf, 8, self.generation);
        let crc = crc32(&buf[..12]);
        put_u32(&mut buf, 12, crc);
        buf
    }

    /// Writes this superblock to its slot.
    pub fn write(&self, dev: &mut Device) -> Io<()> {
        let bytes = self.encode(dev.segments());
        dev.write(self.slot(), &bytes)
    }

    fn read(slot: &[u8], segments: usize) -> Option<Superblock> {
        if slot[..4] != MAGIC || slot[4] != VERSION || slot[5] as usize != segments {
            return None;
        }
        let capacity = get_u16(slot, 6) as u32;
        if capacity == 0 || capacity > MAX_CAPACITY {
            return None;
        }
        if crc32(&slot[..12]) != get_u32(slot, 12) {
            return None;
        }
        Some(Superblock {
            capacity,
            generation: get_u32(slot, 8),
        })
    }

    /// The valid slot with the higher generation (slot 0 on a tie), if any.
    pub fn find(dev: &Device) -> Option<Superblock> {
        let n = dev.segments();
        let first = Superblock::read(dev.read(SLOTS[0], SLOT_SIZE), n);
        let second = Superblock::read(dev.read(SLOTS[1], SLOT_SIZE), n);
        match (first, second) {
            (Some(a), Some(b)) => Some(if b.generation > a.generation { b } else { a }),
            (a, b) => a.or(b),
        }
    }
}
