// chip.py: the simulated chip: pages as tuples of record numbers (filled from slot 0).
// A tuple of pages is a fresh Vec<Vec<i64>> each time Python builds a new tuple.
use crate::model::{Phase, DELETE};
use std::collections::{HashMap, HashSet};

pub type Pages = Vec<Vec<i64>>;
pub type Counts = Vec<i64>;
pub type Tok = (i64, i64, i64, i64);
pub type Canon = Vec<(i64, Vec<Tok>)>;

// Python's min()/max() of an empty sequence raise ValueError: here a panic.
pub fn py_min(v: &[i64]) -> i64 {
    *v.iter().min().expect("ValueError: min() arg is an empty sequence")
}

pub fn py_max(v: &[i64]) -> i64 {
    *v.iter().max().expect("ValueError: max() arg is an empty sequence")
}

pub struct Chip {
    pub p: i64,
    pub s: i64,
    pub w: i64,
    pub rkey: HashMap<i64, i64>,
    pub rkind: HashMap<i64, i64>,
    pub live_until: HashMap<i64, i64>,
}

impl Chip {
    pub fn new(p: i64, s: i64, w: i64, rkey: HashMap<i64, i64>, rkind: HashMap<i64, i64>) -> Chip {
        Chip { p, s, w, rkey, rkind, live_until: HashMap::new() }
    }

    pub fn valid(&self, pages: &Pages, phase: &Phase) -> bool {
        let rkey = &self.rkey;
        let mut maxrec: HashMap<i64, i64> = HashMap::new();
        let mut present: HashSet<i64> = HashSet::new();
        for pg in pages {
            for &r in pg {
                present.insert(r);
                let k = rkey[&r];
                if r > *maxrec.get(&k).unwrap_or(&-1) {
                    maxrec.insert(k, r);
                }
            }
        }
        for r in phase.req.iter() {
            if !present.contains(r) {
                return false;
            }
        }
        let instore = &phase.instore;
        let rkind = &self.rkind;
        for (k, &m) in maxrec.iter() {
            match instore.get(k) {
                Some(&v) => {
                    if m != v {
                        return false;
                    }
                }
                None => {
                    if rkind[&m] != DELETE {
                        return false;
                    }
                }
            }
        }
        true
    }

    pub fn wear_ok(&self, counts: &Counts) -> bool {
        py_max(counts) - py_min(counts) <= self.w
    }

    pub fn erase(&self, pages: &Pages, counts: &Counts, p: usize) -> (Pages, Counts) {
        let mut np_ = pages.clone();
        np_[p] = Vec::new();
        let mut nc = counts.clone();
        nc[p] += 1;
        (np_, nc)
    }

    pub fn write(&self, pages: &Pages, p: usize, r: i64) -> Pages {
        let mut np_ = pages.clone();
        np_[p].push(r);
        np_
    }

    pub fn find(&self, pages: &Pages, r: i64) -> Option<i64> {
        let s = self.s;
        for (p, pg) in pages.iter().enumerate() {
            for (j, &x) in pg.iter().enumerate() {
                if x == r {
                    return Some(p as i64 * s + j as i64);
                }
            }
        }
        None
    }

    pub fn set_life(&mut self, live_until: HashMap<i64, i64>) {
        self.live_until = live_until; // record -> last command index needing it
    }

    pub fn canon(&self, pages: &Pages, counts: &Counts, c: i64) -> Canon {
        let rkey = &self.rkey;
        let rkind = &self.rkind;
        let lu = &self.live_until;
        let mut bykey: HashMap<i64, HashSet<i64>> = HashMap::new();
        for pg in pages {
            for &r in pg {
                let k = rkey[&r];
                bykey.entry(k).or_insert_with(HashSet::new).insert(r);
            }
        }
        let mut tok: HashMap<i64, Tok> = HashMap::new();
        for (&k, s) in bykey.iter() {
            let mut run = 0i64;
            let mut prev: Option<i64> = None;
            let mut sorted_s: Vec<i64> = s.iter().cloned().collect();
            sorted_s.sort();
            for r in sorted_s {
                if *lu.get(&r).unwrap_or(&-1) >= c {
                    tok.insert(r, (0, r, 0, 0));
                    prev = None;
                } else {
                    let kd = rkind[&r];
                    if Some(kd) != prev {
                        run += 1;
                        prev = Some(kd);
                    }
                    tok.insert(r, (1, k, kd, run));
                }
            }
        }
        let mn = py_min(counts);
        let mut res: Canon = Vec::new();
        for (ct, pg) in counts.iter().zip(pages.iter()) {
            let mut t: Vec<Tok> = pg.iter().map(|r| tok[r]).collect();
            t.sort();
            res.push((ct - mn, t));
        }
        res.sort();
        res
    }
}
