//! The simulated flash chip: pages are lists of record numbers, filled from slot 0.

use std::collections::{HashMap, HashSet};

pub struct Chip {
    pub p: usize,
    pub s: usize,
    pub w: i64,
    pub rec_key: HashMap<u32, u32>,
    pub rec_val: HashMap<u32, bool>,
}

impl Chip {
    pub fn new(p: u32, s: u32, w: u32, rec_key: HashMap<u32, u32>, rec_val: HashMap<u32, bool>) -> Chip {
        Chip { p: p as usize, s: s as usize, w: w as i64, rec_key, rec_val }
    }

    pub fn valid(&self, pages: &[Vec<u32>], need: &HashSet<u32>, dele: &HashSet<u32>) -> bool {
        let mut present: HashSet<u32> = HashSet::new();
        for pg in pages {
            present.extend(pg.iter().copied());
        }
        for n in need {
            if !present.contains(n) {
                return false;
            }
        }
        if !dele.is_empty() {
            let rk = &self.rec_key;
            let mut best: HashMap<u32, u32> = HashMap::new();
            for &n in &present {
                let k = rk[&n];
                if dele.contains(&k) && *best.get(&k).unwrap_or(&0) < n {
                    best.insert(k, n);
                }
            }
            let rv = &self.rec_val;
            for n in best.values() {
                if rv[n] {
                    return false;
                }
            }
        }
        true
    }

    pub fn wear_ok_erase(&self, cnt: &[u32], v: usize) -> bool {
        let mut c: Vec<i64> = cnt.iter().map(|&x| x as i64).collect();
        c[v] += 1;
        c.iter().max().unwrap() - c.iter().min().unwrap() <= self.w
    }

    /// Records on page v that must be copied elsewhere before v can be erased.
    pub fn must_move(&self, pages: &[Vec<u32>], v: usize, need: &HashSet<u32>, dele: &HashSet<u32>) -> Option<Vec<u32>> {
        let on_v: HashSet<u32> = pages[v].iter().copied().collect();
        let mut off: HashSet<u32> = HashSet::new();
        for (p, pg) in pages.iter().enumerate() {
            if p != v {
                off.extend(pg.iter().copied());
            }
        }
        let mut moves: Vec<u32> = on_v.iter().copied().filter(|n| need.contains(n) && !off.contains(n)).collect();
        if !dele.is_empty() {
            let rk = &self.rec_key;
            let rv = &self.rec_val;
            let keys: HashSet<u32> = on_v.iter().map(|n| rk[n]).filter(|k| dele.contains(k)).collect();
            if !keys.is_empty() {
                let mut remain = off.clone();
                remain.extend(moves.iter().copied());
                for &k in &keys {
                    let mut mv = 0;
                    let mut md = 0;
                    for &n in &remain {
                        if rk[&n] == k {
                            if rv[&n] {
                                if n > mv {
                                    mv = n;
                                }
                            } else if n > md {
                                md = n;
                            }
                        }
                    }
                    if mv != 0 && md < mv {
                        let cand: Vec<u32> = on_v.iter().copied().filter(|n| rk[n] == k && !rv[n] && *n > mv).collect();
                        if cand.is_empty() {
                            return None;
                        }
                        moves.push(*cand.iter().max().unwrap());
                    }
                }
            }
        }
        moves.sort();
        Some(moves)
    }
}

pub fn find_slot(pages: &[Vec<u32>], s: usize, num: u32) -> Option<usize> {
    for (p, pg) in pages.iter().enumerate() {
        for (j, &n) in pg.iter().enumerate() {
            if n == num {
                return Some(p * s + j);
            }
        }
    }
    None
}
