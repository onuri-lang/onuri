//! nandkv: a key-value store with snapshots on a simulated flash chip (main.py, ported).

mod chip;
mod commands;
mod output;
mod planner;
mod store;

use chip::{Chip, DELETE, NO_SLOT, VALUE};
use commands::parse_commands;
use output::Output;
use planner::Planner;
use store::Store;

/// Free slots kept in reserve when spare actions allow it.
const TARGET_FREE: u64 = 2;

/// Run one command; return its result word, or None for SNAP and FREE (and for a lookup
/// that finds no slot).
fn execute(num: u64, op: u64, args: &[u64], chip: &mut Chip, store: &mut Store, planner: &Planner) -> Option<u64> {
    if op == 1 {
        let key = args[0];
        let page = planner.reserve_slot(chip, store);
        let addr = chip.place(page, (VALUE, key, num));
        store.put(key, num);
        return Some(addr);
    }
    if op == 2 {
        let key = args[0];
        if !store.current.contains_key(&key) {
            return Some(NO_SLOT);
        }
        let page = planner.reserve_slot(chip, store);
        let addr = chip.place(page, (DELETE, key, num));
        store.delete(key);
        return Some(addr);
    }
    if op == 3 {
        let key = args[0];
        if !store.current.contains_key(&key) {
            return Some(NO_SLOT);
        }
        return chip.find((VALUE, key, store.current[&key]));
    }
    if op == 4 {
        store.take_snapshot();
        return None;
    }
    if op == 5 {
        store.free(args[0]);
        return None;
    }
    // op == 6: READ s key
    let (sid, key) = (args[0], args[1]);
    // A missing snapshot id raises KeyError in Python.
    let snap = store.snapshots.get(&sid).unwrap();
    if !snap.contains_key(&key) {
        return Some(NO_SLOT);
    }
    chip.find((VALUE, key, snap[&key]))
}

fn main() {
    let n = host::input_len();
    let words: Vec<u64> = (0..n).map(|i| host::input(i) as u64).collect();
    let (pages, slots, wear_gap, max_actions) = (words[0], words[1], words[2], words[3]);
    let mut chip = Chip::new(pages, slots, wear_gap, max_actions);
    let mut store = Store::new();
    let planner = Planner::new(TARGET_FREE);
    let mut out = Output::new();
    for (num, op, args) in parse_commands(&words[4..]) {
        chip.begin_command();
        planner.make_room(&mut chip, &store);
        let result = execute(num, op, &args, &mut chip, &mut store, &planner);
        out.add(&chip.actions, result);
    }
    for &w in &out.words {
        host::output(u32::try_from(w).unwrap());
    }
}
