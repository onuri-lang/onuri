//! The simulated flash chip: slots, erase counts, and the rules it must keep.
//!
//! A record is a tuple (kind, key, value, number); kind is VALUE or DELETE (a DELETE's value is
//! None). Slots hold None (empty) or a record. Pages fill from slot 0 upward, so a page's fill
//! count is the number of its occupied slots.
use crate::planner::Action;
use crate::store::Store;
use std::collections::{HashMap, HashSet};

pub const VALUE: u32 = 0;
pub const DELETE: u32 = 1;
pub const NONE_ADDR: u32 = 4294967295;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Rec {
    pub kind: u32,
    pub key: u32,
    pub value: Option<u32>,
    pub num: u32,
}

pub fn page_fill(slots: &[Option<Rec>], s: u32, p: u32) -> u32 {
    let base = p * s;
    let mut count = 0;
    for j in 0..s {
        if slots[(base + j) as usize].is_some() {
            count += 1;
        }
    }
    count
}

pub fn writable_addresses(slots: &[Option<Rec>], p_: u32, s: u32) -> Vec<u32> {
    let mut result = Vec::new();
    for p in 0..p_ {
        let f = page_fill(slots, s, p);
        if f < s {
            result.push(p * s + f);
        }
    }
    result
}

/// Writable slot in the page with the most records (packs writes), lowest page on ties.
pub fn pick_address(slots: &[Option<Rec>], p_: u32, s: u32, exclude: Option<u32>) -> Option<u32> {
    let mut best = None;
    let mut best_fill: i64 = -1;
    for p in 0..p_ {
        if Some(p) == exclude {
            continue;
        }
        let f = page_fill(slots, s, p);
        if f < s && (f as i64) > best_fill {
            best = Some(p * s + f);
            best_fill = f as i64;
        }
    }
    best
}

pub fn wear_ok(erases: &[u32], w: u32) -> bool {
    erases.iter().max().unwrap() - erases.iter().min().unwrap() <= w
}

/// Check rules 1-3 for the chip state against the store before the command.
pub fn holds(slots: &[Option<Rec>], erases: &[u32], w: u32, store: &Store, required: &HashSet<(u32, u32)>) -> bool {
    if !wear_ok(erases, w) {
        return false;
    }
    let mut best: HashMap<u32, Rec> = HashMap::new();
    for rec in slots {
        let rec = match rec {
            None => continue,
            Some(r) => *r,
        };
        let key = rec.key;
        let cur = best.get(&key);
        if cur.is_none() || rec.num > cur.unwrap().num {
            best.insert(key, rec);
        }
    }
    for key in store.named.iter() {
        let top = best.get(key);
        let entry = store.current.get(key);
        if let Some(entry) = entry {
            match top {
                None => return false,
                Some(t) => {
                    if t.kind != VALUE || t.num != entry.1 {
                        return false;
                    }
                }
            }
        } else if let Some(t) = top {
            if t.kind == VALUE {
                return false;
            }
        }
    }
    if !required.is_empty() {
        let mut present = HashSet::new();
        for rec in slots {
            if let Some(r) = rec {
                if r.kind == VALUE {
                    present.insert((r.key, r.num));
                }
            }
        }
        for pair in required.iter() {
            if !present.contains(pair) {
                return false;
            }
        }
    }
    true
}

pub struct Chip {
    pub p: u32,
    pub s: u32,
    pub w: u32,
    pub m: u32,
    pub slots: Vec<Option<Rec>>,
    pub erases: Vec<u32>,
}

impl Chip {
    pub fn new(p: u32, s: u32, w: u32, m: u32) -> Chip {
        Chip { p, s, w, m, slots: vec![None; (p * s) as usize], erases: vec![0; p as usize] }
    }

    fn check_writable(&self, addr: u32) {
        let p = addr / self.s;
        if !writable_addresses(&self.slots, self.p, self.s).contains(&addr) {
            panic!("slot {} is not writable (page {})", addr, p);
        }
    }

    pub fn do_move(&mut self, src: u32, dst: u32) {
        if self.slots[src as usize].is_none() {
            panic!("move from empty slot");
        }
        self.check_writable(dst);
        self.slots[dst as usize] = self.slots[src as usize];
    }

    pub fn erase(&mut self, p: u32) {
        let base = p * self.s;
        for j in 0..self.s {
            self.slots[(base + j) as usize] = None;
        }
        self.erases[p as usize] += 1;
    }

    pub fn write(&mut self, addr: u32, record: Rec) {
        self.check_writable(addr);
        self.slots[addr as usize] = Some(record);
    }

    pub fn apply(&mut self, actions: &[Action]) {
        for act in actions {
            match *act {
                Action::M(a, b) => self.do_move(a, b),
                Action::E(p) => self.erase(p),
            }
        }
    }

    pub fn pick_write_address(&self) -> Option<u32> {
        pick_address(&self.slots, self.p, self.s, None)
    }

    pub fn find(&self, kind: u32, key: u32, num: u32) -> u32 {
        for (addr, rec) in self.slots.iter().enumerate() {
            if let Some(r) = rec {
                if r.kind == kind && r.key == key && r.num == num {
                    return addr as u32;
                }
            }
        }
        NONE_ADDR
    }
}
