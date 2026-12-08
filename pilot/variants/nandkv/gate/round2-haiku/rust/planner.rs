//! Choosing chip actions: making room by copying live records and erasing pages (planner.py).

use crate::chip::{Chip, Rec, DELETE, VALUE};
use crate::store::Store;
use std::collections::HashSet;

pub struct Planner {
    pub target_free: u64,
}

impl Planner {
    pub fn new(target_free: u64) -> Planner {
        Planner { target_free }
    }

    /// Records that must be copied off `page` before it is erased.
    pub fn victim_moves(&self, chip: &Chip, store: &Store, page: u64) -> Vec<Rec> {
        let mut outside_values: HashSet<(u64, u64)> = HashSet::new();
        let mut outside_deletes: HashSet<(u64, u64)> = HashSet::new();
        for q in 0..chip.pages {
            if q == page {
                continue;
            }
            for j in 0..chip.fill[q as usize] {
                let (kind, key, num) = chip.records[q as usize][j as usize].unwrap();
                if kind == VALUE {
                    outside_values.insert((key, num));
                } else {
                    outside_deletes.insert((key, num));
                }
            }
        }
        let own: Vec<Rec> = (0..chip.fill[page as usize])
            .map(|j| chip.records[page as usize][j as usize].unwrap())
            .collect();
        let mut moves: Vec<Rec> = Vec::new();
        let mut copied: HashSet<Rec> = HashSet::new();
        for &rec in &own {
            let (kind, key, num) = rec;
            if kind != VALUE || copied.contains(&rec) || outside_values.contains(&(key, num)) {
                continue;
            }
            if store.value_needed(key, num) {
                moves.push(rec);
                copied.insert(rec);
                outside_values.insert((key, num));
            }
        }
        for &rec in &own {
            let (kind, key, num) = rec;
            if kind != DELETE || copied.contains(&rec) {
                continue;
            }
            if store.current.contains_key(&key) || outside_deletes.contains(&(key, num)) {
                continue;
            }
            // A delete record shadows older value records; keep it while one survives.
            if outside_values.iter().any(|&(k, n)| k == key && n < num) {
                moves.push(rec);
                copied.insert(rec);
                outside_deletes.insert((key, num));
            }
        }
        moves
    }

    pub fn choose(&self, chip: &Chip, store: &Store, budget: i64, need_gain: bool) -> Option<(u64, Vec<Rec>)> {
        let mut best: Option<((i64, i64, u64, u64), u64, Vec<Rec>)> = None;
        for p in 0..chip.pages {
            if chip.fill[p as usize] == 0 || !chip.wear_ok_after_erase(p) {
                continue;
            }
            let moves = self.victim_moves(chip, store, p);
            if moves.len() as i64 + 1 > budget || moves.len() as u64 > chip.free_total(Some(p)) {
                continue;
            }
            let gain = chip.fill[p as usize] as i64 - moves.len() as i64;
            if need_gain && gain <= 0 {
                continue;
            }
            let key = (-gain, moves.len() as i64, chip.erases[p as usize], p);
            let better = match &best {
                None => true,
                Some(b) => key < b.0,
            };
            if better {
                best = Some((key, p, moves));
            }
        }
        match best {
            None => None,
            Some(b) => Some((b.1, b.2)),
        }
    }

    pub fn collect(&self, chip: &mut Chip, page: u64, moves: Vec<Rec>) {
        for rec in moves {
            let idx = chip.records[page as usize].iter().position(|r| *r == Some(rec)).unwrap() as u64;
            let src = page * chip.slots + idx;
            // Python passes None on (and then fails in place) if no page is writable.
            let dst = chip.writable_page(Some(page)).unwrap();
            chip.move_rec(src, dst);
        }
        chip.erase(page);
    }

    /// Spare actions of this command are used to keep some free slots and wear balanced.
    pub fn make_room(&self, chip: &mut Chip, store: &Store) {
        while chip.free_total(None) < self.target_free {
            let budget = chip.max_actions as i64 - chip.actions.len() as i64;
            let choice = self.choose(chip, store, budget, true);
            match choice {
                None => break,
                Some((p, m)) => self.collect(chip, p, m),
            }
        }
        // Wear at its limit: erase the least-worn pages now, while spare actions allow it.
        while chip.wear_gap_now() >= chip.wear_gap {
            let budget = chip.max_actions as i64 - chip.actions.len() as i64;
            let choice = self.choose(chip, store, budget, false);
            match choice {
                None => break,
                Some((p, m)) => self.collect(chip, p, m),
            }
        }
    }

    /// Return a page whose next slot can be written, erasing pages if needed.
    pub fn reserve_slot(&self, chip: &mut Chip, store: &Store) -> u64 {
        while chip.writable_page(None).is_none() {
            let budget = chip.max_actions as i64 - chip.actions.len() as i64;
            let mut choice = self.choose(chip, store, budget, false);
            if choice.is_none() {
                choice = self.choose(chip, store, 1_000_000_000, false);
            }
            match choice {
                None => panic!("no room on the chip"),
                Some((p, m)) => self.collect(chip, p, m),
            }
        }
        chip.writable_page(None).unwrap()
    }
}
