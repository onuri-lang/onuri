//! Chooses the chip actions (MOVE and ERASE) needed before a write.
//!
//! The search erases pages one at a time. Before erasing a page it copies the records of that
//! page that must survive (a subset, tried smallest first) into writable slots elsewhere, then
//! checks the rules. Iterative deepening on the number of actions makes the first plan found a
//! shortest one.
use crate::chip::{holds, pick_address, wear_ok, writable_addresses, Chip, Rec};
use crate::store::Store;
use std::collections::HashSet;

/// ('M', src, dst) or ('E', p)
#[derive(Clone, Copy, Debug)]
pub enum Action {
    M(u32, u32),
    E(u32),
}

type State = (Vec<Option<Rec>>, Vec<u32>, u32);

/// Ensure a writable slot exists; apply and return the actions used.
pub fn make_room(chip: &mut Chip, store: &Store) -> Vec<Action> {
    if !writable_addresses(&chip.slots, chip.p, chip.s).is_empty() {
        return Vec::new();
    }
    let actions = plan_room(&chip.slots, &chip.erases, chip.p, chip.s, chip.w, chip.m, store);
    let actions = match actions {
        None => panic!("no plan within the action limit"),
        Some(a) => a,
    };
    chip.apply(&actions);
    actions
}

pub fn plan_room(slots: &[Option<Rec>], erases: &[u32], p: u32, s: u32, w: u32, m: u32, store: &Store) -> Option<Vec<Action>> {
    let required = store.required_pairs();
    for budget in 0..m + 1 {
        let mut seen: HashSet<State> = HashSet::new();
        let found = search(slots, erases, budget, p, s, w, store, &required, &mut seen);
        if found.is_some() {
            return found;
        }
    }
    None
}

/// itertools.combinations(n items, size) as index lists, in Python's order.
fn combinations(n: usize, size: usize) -> Vec<Vec<usize>> {
    let mut out = Vec::new();
    if size > n {
        return out;
    }
    let mut idx: Vec<usize> = (0..size).collect();
    out.push(idx.clone());
    loop {
        let mut i = size;
        let mut found = false;
        while i > 0 {
            i -= 1;
            if idx[i] != i + n - size {
                found = true;
                break;
            }
        }
        if !found {
            return out;
        }
        idx[i] += 1;
        for j in i + 1..size {
            idx[j] = idx[j - 1] + 1;
        }
        out.push(idx.clone());
    }
}

#[allow(clippy::too_many_arguments)]
fn search(
    slots: &[Option<Rec>],
    erases: &[u32],
    budget: u32,
    p_: u32,
    s: u32,
    w: u32,
    store: &Store,
    required: &HashSet<(u32, u32)>,
    seen: &mut HashSet<State>,
) -> Option<Vec<Action>> {
    if !writable_addresses(slots, p_, s).is_empty() {
        return Some(Vec::new());
    }
    if budget == 0 {
        return None;
    }
    let state: State = (slots.to_vec(), erases.to_vec(), budget);
    if seen.contains(&state) {
        return None;
    }
    seen.insert(state);
    let mut order: Vec<u32> = (0..p_).collect();
    order.sort_by_key(|&q| (erases[q as usize], q));
    for p in order {
        let mut new_erases = erases.to_vec();
        new_erases[p as usize] += 1;
        if !wear_ok(&new_erases, w) {
            continue;
        }
        let mut recs: Vec<(u32, Rec)> = Vec::new();
        let mut distinct: HashSet<Rec> = HashSet::new();
        for j in 0..s {
            let addr = p * s + j;
            let rec = match slots[addr as usize] {
                None => continue,
                Some(r) => r,
            };
            if distinct.contains(&rec) {
                continue;
            }
            distinct.insert(rec);
            recs.push((addr, rec));
        }
        for size in 0..recs.len() + 1 {
            if size as u32 + 1 > budget {
                break;
            }
            for keep in combinations(recs.len(), size) {
                let mut s2 = slots.to_vec();
                let mut moves = Vec::new();
                let mut ok = true;
                for &k in &keep {
                    let (src, rec) = recs[k];
                    let dst = pick_address(&s2, p_, s, Some(p));
                    let dst = match dst {
                        None => {
                            ok = false;
                            break;
                        }
                        Some(d) => d,
                    };
                    s2[dst as usize] = Some(rec);
                    moves.push(Action::M(src, dst));
                }
                if !ok {
                    continue;
                }
                for j in 0..s {
                    s2[(p * s + j) as usize] = None;
                }
                if !holds(&s2, &new_erases, w, store, required) {
                    continue;
                }
                let rest = search(&s2, &new_erases, budget - size as u32 - 1, p_, s, w, store, required, seen);
                if let Some(rest) = rest {
                    let mut out = moves;
                    out.push(Action::E(p));
                    out.extend(rest);
                    return Some(out);
                }
            }
        }
    }
    None
}
