// planner.py: choosing what to do on the chip: depth-first search with failure memo.
//
// The Abort exception is the Err of solve's Result. Python's time.process_time() (CPU time) is
// std::time::Instant (wall time since the planner was made) with the same limits.
// random.Random (MT19937, random(), shuffle) is ported at the end of this file.
use crate::chip::{py_max, py_min, Canon, Chip, Counts, Pages};
use crate::model::{Info, Phase, DELETE, VALUE};
use crate::reader::Cmd;
use crate::writer::NONE;
use std::collections::{HashMap, HashSet};
use std::time::Instant;

pub struct Abort;

// An action option: ("E", p, np_, nc) or ("M", a, q, r).
#[derive(Clone)]
pub enum Opt {
    E(usize, Pages, Counts),
    M(i64, usize, i64),
}

// An entry of `order`: ("F", (np_, res)) or ("A", opt).
enum Ord_ {
    F(Pages, Vec<Option<i64>>),
    A(Opt),
}

pub struct Planner {
    pub nodes: i64,
    pub node_limit: i64,
    pub rng: Option<Rng>,
    pub deadline: f64,
    pub chip: Chip,
    pub m: i64,
    pub cmds: Vec<Cmd>,
    pub pre: Vec<Phase>,
    pub post: Vec<Phase>,
    pub info: Vec<Info>,
    pub n: usize,
    pub fail: HashMap<(usize, Canon), Vec<(i64, i64)>>,
    pub out: Vec<Option<Vec<Option<i64>>>>,
    pub acts: Vec<Vec<i64>>,
    pub limit: i64,
    pub base: Vec<i64>,
    pub words: i64,
    clock0: Instant,
}

impl Planner {
    pub fn new(chip: Chip, m: i64, cmds: Vec<Cmd>, pre: Vec<Phase>, post: Vec<Phase>, info: Vec<Info>) -> Planner {
        let n = cmds.len();
        Planner {
            nodes: 0,
            node_limit: 1i64 << 60,
            rng: None,
            deadline: 1e18,
            chip,
            m,
            cmds,
            pre,
            post,
            info,
            n,
            fail: HashMap::new(),
            out: vec![None; n],
            acts: Vec::new(),
            limit: 256,
            base: vec![0; n + 1],
            words: 0,
            clock0: Instant::now(),
        }
    }

    // time.process_time()
    pub fn clock(&self) -> f64 {
        self.clock0.elapsed().as_secs_f64()
    }

    // ---- helpers -------------------------------------------------------
    // Records that must survive: required value records and useful delete records,
    // mapped to their copy counts.
    fn needed(&self, pages: &Pages, phase: &Phase) -> (HashSet<i64>, HashMap<i64, i64>) {
        let chip = &self.chip;
        let rkey = &chip.rkey;
        let rkind = &chip.rkind;
        let mut cnt: HashMap<i64, i64> = HashMap::new();
        let mut maxrec: HashMap<i64, i64> = HashMap::new();
        let mut haveval: HashSet<i64> = HashSet::new();
        for pg in pages {
            for &r in pg {
                *cnt.entry(r).or_insert(0) += 1;
                let k = rkey[&r];
                if r > *maxrec.get(&k).unwrap_or(&-1) {
                    maxrec.insert(k, r);
                }
                if rkind[&r] == VALUE {
                    haveval.insert(k);
                }
            }
        }
        let mut need: HashSet<i64> = HashSet::new();
        for &r in cnt.keys() {
            if phase.req.contains(&r) {
                need.insert(r);
            } else if rkind[&r] == DELETE && maxrec[&rkey[&r]] == r && haveval.contains(&rkey[&r]) {
                need.insert(r);
            }
        }
        (need, cnt)
    }

    fn action_options(&self, pages: &Pages, counts: &Counts, phase: &Phase, _free: i64) -> Vec<Opt> {
        let chip = &self.chip;
        let s = chip.s;
        let np = chip.p as usize;
        let (need, cnt) = self.needed(pages, phase);
        let mn = py_min(counts);
        let w = chip.w;
        // per page: number of sole-copy needed records
        let mut cost: Vec<i64> = Vec::new();
        for p in 0..np {
            let mut c = 0i64;
            for r in &pages[p] {
                if need.contains(r) && cnt[r] == 1 {
                    c += 1;
                }
            }
            cost.push(c);
        }
        let mut erases: Vec<(Vec<i64>, Opt)> = Vec::new();
        for p in 0..np {
            let pg = &pages[p];
            if pg.is_empty() && counts[p] != mn {
                continue;
            }
            let mut nc = counts.clone();
            nc[p] += 1;
            if py_max(&nc) - py_min(&nc) > w {
                continue;
            }
            let mut np_ = pages.clone();
            np_[p] = Vec::new();
            if !chip.valid(&np_, phase) {
                continue;
            }
            let garbage = pg.len() as i64;
            // priority: reclaim more garbage, lower erase count
            erases.push((vec![if garbage != 0 { 0 } else { 1 }, -garbage, counts[p]], Opt::E(p, np_, nc)));
        }
        let mut moves: Vec<(Vec<i64>, Opt)> = Vec::new();
        let targets: Vec<usize> = (0..np).filter(|&q| (pages[q].len() as i64) < s).collect();
        for p in 0..np {
            let pg = &pages[p];
            if cost[p] == 0 {
                continue;
            }
            let garbage = pg.len() as i64 - cost[p];
            // can p be erased by wear afterwards?
            let mut nc = counts.clone();
            nc[p] += 1;
            let wear_bad = py_max(&nc) - py_min(&nc) > w;
            for (j, &r) in pg.iter().enumerate() {
                if need.contains(&r) && cnt[&r] == 1 {
                    for &q in &targets {
                        if q == p {
                            continue;
                        }
                        let prio = vec![
                            if wear_bad { 2 } else { 0 },
                            cost[p],
                            -garbage - (s - pg.len() as i64) * 0,
                            counts[p],
                            -(pages[q].len() as i64),
                            counts[q],
                        ];
                        moves.push((prio, Opt::M(p as i64 * s + j as i64, q, r)));
                    }
                }
            }
        }
        let mut opts = erases;
        opts.extend(moves);
        opts.sort_by(|a, b| a.0.cmp(&b.0)); // stable, lexicographic as Python's tuples
        opts.into_iter().map(|o| o.1).collect()
    }

    fn jitter(&mut self, opts: &Vec<Opt>) -> Vec<Opt> {
        let r = self.rng.as_mut().unwrap();
        let mut opts = opts.clone();
        let n = opts.len();
        for i in 0..n - 1 {
            if r.random() < 0.25 {
                let j = std::cmp::min(n - 1, i + 1 + (r.random() * 3.0) as usize);
                opts.swap(i, j);
            }
        }
        opts
    }

    fn finish_targets(&self, pages: &Pages, counts: &Counts) -> Vec<usize> {
        let s = self.chip.s;
        let mut t: Vec<usize> = (0..self.chip.p as usize).filter(|&q| (pages[q].len() as i64) < s).collect();
        t.sort_by_key(|&q| (-(pages[q].len() as i64), counts[q]));
        t
    }

    pub fn setup_budget(&mut self, nw: i64) {
        self.limit = std::cmp::min(256, (nw - 4) * (3 * self.m + 2));
        let mut b = vec![0i64; self.n + 1];
        for i in (0..self.n).rev() {
            let op = self.info[i].op;
            b[i] = b[i + 1] + if op == 4 || op == 5 { 1 } else { 2 };
        }
        self.base = b;
    }

    // ---- search ---------------------------------------------------------
    pub fn solve(&mut self, c: usize, used: i64, pages: &Pages, counts: &Counts) -> Result<bool, Abort> {
        if c == self.n {
            return Ok(true);
        }
        self.nodes += 1;
        if self.nodes > self.node_limit {
            return Err(Abort);
        }
        if (self.nodes & 1023) == 0 && self.clock() > self.deadline {
            return Err(Abort);
        }
        let words = self.words;
        if words + self.base[c] > self.limit {
            return Ok(false);
        }
        let key = (c, self.chip.canon(pages, counts, c as i64));
        // Python never changes a fail list in place: a copy of the one found now.
        let fl: Option<Vec<(i64, i64)>> = self.fail.get(&key).cloned();
        if let Some(ref l) = fl {
            for &(fu, fw) in l {
                if used >= fu && words >= fw {
                    return Ok(false);
                }
            }
        }
        let op = self.info[c].op;
        let num = self.info[c].num;
        let exists = self.info[c].exists;
        let want = self.info[c].want;
        let s = self.chip.s;
        let free: i64 = pages.iter().map(|pg| s - pg.len() as i64).sum();

        let mut finishes: Vec<(Pages, Vec<Option<i64>>)> = Vec::new();
        if op == 1 || (op == 2 && exists) {
            for q in self.finish_targets(pages, counts) {
                let np_ = self.chip.write(pages, q, num);
                if self.chip.valid(&np_, &self.post[c]) {
                    // res is a number: [res] below
                    finishes.push((np_, vec![Some(q as i64 * s + pages[q].len() as i64)]));
                }
            }
        } else {
            let res: Vec<Option<i64>>;
            if op == 2 {
                res = vec![Some(NONE)];
            } else if op == 3 || op == 6 {
                res = vec![match want {
                    None => Some(NONE),
                    Some(w) => self.chip.find(pages, w),
                }];
            } else {
                res = vec![];
            }
            if self.chip.valid(pages, &self.post[c]) {
                finishes.push((pages.clone(), res));
            }
        }
        let free_after = free - if op == 1 || (op == 2 && exists) { 1 } else { 0 };
        let mut lazy = free_after >= s + 1;
        let mut acts_opts: Option<Vec<Opt>> = None;
        if used < self.m {
            acts_opts = Some(self.action_options(pages, counts, &self.pre[c], free));
        }
        if self.rng.is_some() {
            if let Some(ref a) = acts_opts {
                if !a.is_empty() {
                    acts_opts = Some(self.jitter(a));
                }
            }
            if finishes.len() > 1 && self.rng.as_mut().unwrap().random() < 0.3 {
                self.rng.as_mut().unwrap().shuffle(&mut finishes);
            }
            if self.rng.as_mut().unwrap().random() < 0.15 {
                lazy = !lazy;
            }
        }
        let mut order: Vec<Ord_> = Vec::new();
        let acts_list: Vec<Opt> = acts_opts.unwrap_or_default();
        if lazy {
            for (np_, res) in finishes {
                order.push(Ord_::F(np_, res));
            }
            for a in acts_list {
                order.push(Ord_::A(a));
            }
        } else {
            for a in acts_list {
                order.push(Ord_::A(a));
            }
            for (np_, res) in finishes {
                order.push(Ord_::F(np_, res));
            }
        }

        for o in order {
            match o {
                Ord_::F(np_, res) => {
                    let mut words_: Vec<Option<i64>> = vec![Some(self.acts.len() as i64)];
                    for a in &self.acts {
                        for &x in a {
                            words_.push(Some(x));
                        }
                    }
                    words_.extend(res.iter().cloned());
                    self.out[c] = Some(words_);
                    let saved = std::mem::take(&mut self.acts);
                    self.words = words + 1 + res.len() as i64;
                    if self.solve(c + 1, 0, &np_, counts)? {
                        return Ok(true);
                    }
                    self.words = words;
                    self.acts = saved;
                }
                Ord_::A(Opt::E(p, np_, nc)) => {
                    self.acts.push(vec![2, p as i64]);
                    self.words = words + 2;
                    if self.solve(c, used + 1, &np_, &nc)? {
                        return Ok(true);
                    }
                    self.words = words;
                    self.acts.pop();
                }
                Ord_::A(Opt::M(a, q, r)) => {
                    let np_ = self.chip.write(pages, q, r);
                    let b = q as i64 * s + pages[q].len() as i64;
                    if self.chip.valid(&np_, &self.pre[c]) {
                        self.acts.push(vec![1, a, b]);
                        self.words = words + 3;
                        if self.solve(c, used + 1, &np_, counts)? {
                            return Ok(true);
                        }
                        self.words = words;
                        self.acts.pop();
                    }
                }
            }
        }
        let mut nl: Vec<(i64, i64)> = Vec::new();
        if let Some(l) = fl {
            for (fu, fw) in l {
                if !(fu >= used && fw >= words) {
                    nl.push((fu, fw));
                }
            }
        }
        nl.push((used, words));
        self.fail.insert(key, nl);
        Ok(false)
    }
}

// ---- random.Random (CPython's _randommodule.c and random.py) --------------

pub struct Rng {
    mt: [u32; 624],
    mti: usize,
}

impl Rng {
    fn init_genrand(&mut self, s: u32) {
        self.mt[0] = s;
        for i in 1..624usize {
            let x = self.mt[i - 1];
            self.mt[i] = 1812433253u32.wrapping_mul(x ^ (x >> 30)).wrapping_add(i as u32);
        }
        self.mti = 624;
    }

    // random.Random(seed) for 0 < seed < 2^32: init_by_array([seed]).
    pub fn new(seed: i64) -> Rng {
        assert!(seed >= 0 && seed < (1i64 << 32));
        let seed = seed as u32;
        let mut r = Rng { mt: [0u32; 624], mti: 625 };
        r.init_genrand(19650218);
        let mut i = 1usize;
        let mut j = 0u32;
        let klen = 1u32;
        let mut k = 624;
        while k > 0 {
            let x = r.mt[i - 1];
            r.mt[i] = (r.mt[i] ^ (x ^ (x >> 30)).wrapping_mul(1664525)).wrapping_add(seed).wrapping_add(j);
            i += 1;
            j += 1;
            if i >= 624 {
                r.mt[0] = r.mt[623];
                i = 1;
            }
            if j >= klen {
                j = 0;
            }
            k -= 1;
        }
        k = 623;
        while k > 0 {
            let x = r.mt[i - 1];
            r.mt[i] = (r.mt[i] ^ (x ^ (x >> 30)).wrapping_mul(1566083941)).wrapping_sub(i as u32);
            i += 1;
            if i >= 624 {
                r.mt[0] = r.mt[623];
                i = 1;
            }
            k -= 1;
        }
        r.mt[0] = 0x80000000;
        r
    }

    fn genrand_u32(&mut self) -> u32 {
        if self.mti >= 624 {
            let mag = |y: u32| if y & 1 != 0 { 0x9908b0dfu32 } else { 0 };
            for kk in 0..227 {
                let y = (self.mt[kk] & 0x80000000) | (self.mt[kk + 1] & 0x7fffffff);
                self.mt[kk] = self.mt[kk + 397] ^ (y >> 1) ^ mag(y);
            }
            for kk in 227..623 {
                let y = (self.mt[kk] & 0x80000000) | (self.mt[kk + 1] & 0x7fffffff);
                self.mt[kk] = self.mt[kk - 227] ^ (y >> 1) ^ mag(y);
            }
            let y = (self.mt[623] & 0x80000000) | (self.mt[0] & 0x7fffffff);
            self.mt[623] = self.mt[396] ^ (y >> 1) ^ mag(y);
            self.mti = 0;
        }
        let mut y = self.mt[self.mti];
        self.mti += 1;
        y ^= y >> 11;
        y ^= (y << 7) & 0x9d2c5680;
        y ^= (y << 15) & 0xefc60000;
        y ^= y >> 18;
        y
    }

    // random(): (a * 67108864.0 + b) * (1.0 / 9007199254740992.0)
    pub fn random(&mut self) -> f64 {
        let a = self.genrand_u32() >> 5;
        let b = self.genrand_u32() >> 6;
        (a as f64 * 67108864.0 + b as f64) * (1.0 / 9007199254740992.0)
    }

    // getrandbits(k), 0 < k <= 32
    fn getrandbits(&mut self, k: u32) -> u32 {
        self.genrand_u32() >> (32 - k)
    }

    // _randbelow_with_getrandbits(n), n > 0
    fn randbelow(&mut self, n: usize) -> usize {
        let k = usize::BITS - n.leading_zeros();
        assert!(k <= 32);
        let mut x = self.getrandbits(k) as usize;
        while x >= n {
            x = self.getrandbits(k) as usize;
        }
        x
    }

    // shuffle(x): for i in reversed(range(1, len(x))): j = _randbelow(i + 1); swap
    pub fn shuffle<T>(&mut self, x: &mut Vec<T>) {
        let mut i = x.len();
        while i > 1 {
            i -= 1;
            let j = self.randbelow(i + 1);
            x.swap(i, j);
        }
    }
}
