//! Runs each command: its checks in the listed order, then its effect.

use crate::batch;
use crate::device::{Device, SEG_SIZE};
use crate::error::{success, Crashed, Io, Status};
use crate::gen;
use crate::ops;
use crate::reader::{BatchInput, Command};
use crate::record::MAX_VALUE;
use crate::recover::{recover, Outcome};
use crate::store::{Counters, Store};
use crate::superblock::{Superblock, MAX_CAPACITY};

const MIN_SEGMENTS: u32 = 4;
const MAX_SEGMENTS: u32 = 64;
const MAX_DUMP_WORDS: u32 = 16;
const MAX_GEN_COUNT: u32 = 5000;
const MAX_GEN_KEYS: u32 = 65536;

fn capacity_ok(cap: u32) -> bool {
    (1..=MAX_CAPACITY).contains(&cap)
}

/// Returns the given status from the command when the condition holds.
macro_rules! check {
    ($cond:expr, $status:expr) => {
        if $cond {
            return Ok($status.alone());
        }
    };
}

/// Binds the device and the store, or returns NO_DEVICE / DOWN.
macro_rules! need_up {
    ($self:ident, $dev:ident, $store:ident) => {
        let $dev = match $self.dev.as_mut() {
            Some(dev) => dev,
            None => return Ok(Status::NoDevice.alone()),
        };
        let $store = match $self.store.as_mut() {
            Some(store) => store,
            None => return Ok(Status::Down.alone()),
        };
    };
}

/// The device (once formatted) and the store (while up).
pub struct Machine {
    dev: Option<Device>,
    store: Option<Store>,
}

impl Machine {
    pub fn new() -> Machine {
        Machine { dev: None, store: None }
    }

    /// The words one command outputs. A crash takes the store down.
    pub fn run(&mut self, cmd: &Command) -> Vec<u32> {
        match self.dispatch(cmd) {
            Ok(words) => words,
            Err(Crashed) => {
                self.store = None;
                Status::Crashed.alone()
            }
        }
    }

    fn dispatch(&mut self, cmd: &Command) -> Io<Vec<u32>> {
        match *cmd {
            Command::Format { n, cap } => self.format(n, cap),
            Command::Put { key, len, w } => {
                check!(len > MAX_VALUE, Status::BadArg);
                need_up!(self, dev, store);
                ops::put(dev, store, key, len, w)
            }
            Command::Del { key } => {
                need_up!(self, dev, store);
                ops::del(dev, store, key)
            }
            Command::Get { key } => {
                need_up!(self, dev, store);
                Ok(ops::get(dev, store, key))
            }
            Command::Batch(ref input) => self.batch(input),
            Command::Scan { lo, hi } => {
                check!(lo > hi, Status::BadArg);
                need_up!(self, dev, store);
                let _ = dev;
                Ok(ops::scan(store, lo, hi))
            }
            Command::Compact => {
                need_up!(self, dev, store);
                let victim = match store.victim() {
                    Some(victim) => {
                        store.compact(dev, victim)?;
                        victim as u32
                    }
                    None => 0,
                };
                Ok(success(&[victim]))
            }
            Command::Config { cap } => self.config(cap),
            Command::Crash { b } => {
                check!(b == 0, Status::BadArg);
                match self.dev.as_mut() {
                    Some(dev) => dev.set_budget(b),
                    None => return Ok(Status::NoDevice.alone()),
                }
                Ok(success(&[]))
            }
            Command::Recover => self.recover(),
            Command::Poke { a, v } => self.poke(a, v),
            Command::Dump { a, k } => self.dump(a, k),
            Command::Stat => self.stat(),
            Command::Gen { seed, count, keys } => {
                check!(!(1..=MAX_GEN_COUNT).contains(&count), Status::BadArg);
                check!(!(1..=MAX_GEN_KEYS).contains(&keys), Status::BadArg);
                need_up!(self, dev, store);
                gen::run(dev, store, seed, count, keys)
            }
        }
    }

    /// FORMAT: a new device, superblock generation 1, segment 1 opened.
    fn format(&mut self, n: u32, cap: u32) -> Io<Vec<u32>> {
        check!(!(MIN_SEGMENTS..=MAX_SEGMENTS).contains(&n), Status::BadArg);
        check!(!capacity_ok(cap), Status::BadArg);
        let budget = self.dev.as_ref().and_then(Device::budget);
        let segments = n as usize;
        self.store = None;
        let dev = self.dev.insert(Device::new(segments, budget));
        let sb = Superblock { capacity: cap, generation: 1 };
        sb.write(dev)?;
        let mut store = Store::new(segments, cap, Counters::fresh(sb.generation));
        store.open_segment(dev)?;
        self.store = Some(store);
        Ok(success(&[]))
    }

    fn batch(&mut self, input: &BatchInput) -> Io<Vec<u32>> {
        let ops = match input {
            BatchInput::BadCount => return Ok(Status::BadArg.with(0)),
            BatchInput::Ops(ops) => ops,
        };
        if let Some(number) = batch::first_malformed(ops) {
            return Ok(Status::BadArg.with(number));
        }
        need_up!(self, dev, store);
        batch::run(dev, store, ops)
    }

    /// CONFIG: the superblock of the next generation with the new capacity.
    fn config(&mut self, cap: u32) -> Io<Vec<u32>> {
        check!(!capacity_ok(cap), Status::BadArg);
        need_up!(self, dev, store);
        check!(cap < store.live_keys, Status::Full);
        let sb = Superblock {
            capacity: cap,
            generation: store.counters.generation.wrapping_add(1),
        };
        sb.write(dev)?;
        store.capacity = cap;
        store.counters.generation = sb.generation;
        Ok(success(&[]))
    }

    /// RECOVER: rebuilds the store from the device, up or down.
    fn recover(&mut self) -> Io<Vec<u32>> {
        let dev = match self.dev.as_mut() {
            Some(dev) => dev,
            None => return Ok(Status::NoDevice.alone()),
        };
        self.store = None;
        match recover(dev)? {
            Outcome::Corrupt => Ok(Status::Corrupt.alone()),
            Outcome::Recovered(store, report) => {
                self.store = Some(store);
                Ok(success(&report.words()))
            }
        }
    }

    /// POKE: damages one byte while the store is down.
    fn poke(&mut self, a: u32, v: u32) -> Io<Vec<u32>> {
        let dev = match self.dev.as_mut() {
            Some(dev) => dev,
            None => return Ok(Status::NoDevice.alone()),
        };
        check!(v > 255 || a as usize >= dev.size(), Status::BadArg);
        check!(self.store.is_some(), Status::Up);
        dev.poke(a as usize, v as u8);
        Ok(success(&[]))
    }

    /// DUMP: `k` little-endian words of the device from byte `a`.
    fn dump(&self, a: u32, k: u32) -> Io<Vec<u32>> {
        let dev = match self.dev.as_ref() {
            Some(dev) => dev,
            None => return Ok(Status::NoDevice.alone()),
        };
        check!(a % 4 != 0, Status::BadArg);
        check!(!(1..=MAX_DUMP_WORDS).contains(&k), Status::BadArg);
        check!(a as u64 + 4 * k as u64 > dev.size() as u64, Status::BadArg);
        let words: Vec<u32> = (0..k as usize).map(|i| dev.word(a as usize + 4 * i)).collect();
        Ok(success(&words))
    }

    /// STAT: the ten counters of the store.
    fn stat(&mut self) -> Io<Vec<u32>> {
        need_up!(self, dev, store);
        let (active, pointer) = match store.active {
            Some(seg) => (seg as u32, store.segs[seg].end as u32),
            None => (0, 0),
        };
        debug_assert!(pointer as usize <= SEG_SIZE);
        let c = &store.counters;
        Ok(success(&[
            store.live_keys,
            store.tombstones,
            store.free_segments() as u32,
            active,
            pointer,
            c.next_rec,
            c.next_seg,
            c.generation,
            c.compactions,
            dev.checksum(),
        ]))
    }
}
