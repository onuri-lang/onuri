//! GEN: runs generated PUT, DEL, GET and SCAN commands and hashes their words.

use crate::device::Device;
use crate::error::{success, Io, Status};
use crate::ops;
use crate::store::Store;

const FNV_OFFSET: u32 = 2_166_136_261;
const FNV_PRIME: u32 = 16_777_619;

/// The xorshift generator of the task.
struct Draws {
    x: u32,
}

impl Draws {
    fn new(seed: u32) -> Draws {
        Draws { x: if seed == 0 { 1 } else { seed } }
    }

    fn next(&mut self) -> u32 {
        let mut x = self.x;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.x = x;
        x
    }
}

/// FNV-style hash over every word the generated commands output.
struct WordHash(u32);

impl WordHash {
    fn absorb(&mut self, words: &[u32]) {
        for &v in words {
            self.0 = (self.0 ^ v).wrapping_mul(FNV_PRIME);
        }
    }
}

/// One generated command.
enum Generated {
    Put { key: u32, len: u32, w: u32 },
    Del { key: u32 },
    Get { key: u32 },
    Scan { lo: u32, hi: u32 },
}

impl Generated {
    fn draw(draws: &mut Draws, keys: u32) -> Generated {
        let r = draws.next();
        let key = draws.next() % keys;
        match r % 16 {
            0..=6 => {
                let a = draws.next();
                let b = draws.next();
                Generated::Put { key, len: a % 33, w: b }
            }
            7 | 8 => Generated::Del { key },
            9..=14 => Generated::Get { key },
            _ => {
                let s = draws.next();
                Generated::Scan { lo: key, hi: key + s % 256 }
            }
        }
    }

    fn run(&self, dev: &mut Device, store: &mut Store) -> Io<Vec<u32>> {
        match *self {
            Generated::Put { key, len, w } => ops::put(dev, store, key, len, w),
            Generated::Del { key } => ops::del(dev, store, key),
            Generated::Get { key } => Ok(ops::get(dev, store, key)),
            Generated::Scan { lo, hi } => Ok(ops::scan(store, lo, hi)),
        }
    }
}

/// GEN after its checks: outputs the commands that succeeded and the hash, or crashes.
pub fn run(dev: &mut Device, store: &mut Store, seed: u32, count: u32, keys: u32) -> Io<Vec<u32>> {
    let mut draws = Draws::new(seed);
    let mut hash = WordHash(FNV_OFFSET);
    let mut succeeded = 0u32;
    for _ in 0..count {
        let cmd = Generated::draw(&mut draws, keys);
        let words = cmd.run(dev, store)?;
        if words[0] == Status::Ok.code() {
            succeeded += 1;
        }
        hash.absorb(&words);
    }
    Ok(success(&[succeeded, hash.0]))
}
