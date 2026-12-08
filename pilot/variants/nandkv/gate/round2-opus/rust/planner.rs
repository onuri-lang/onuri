//! Choosing what to do on the chip: a beam search over the whole command script.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Instant;

use crate::chip::Chip;
use crate::store::Step;

const OUT_LIMIT: i64 = 256;

/// An action: Python's (1, src, dst) or (2, page).
#[derive(Clone, Copy)]
pub enum Act {
    Move(usize, usize),
    Erase(usize),
}

pub struct Node {
    pub pages: Vec<Vec<u32>>,
    pub cnt: Vec<u32>,
    pub words: i64,
    pub parent: Option<Rc<Node>>,
    pub acts: Vec<Act>,
    pub target: Option<usize>,
    pub score: f64,
}

type GcOption = (Vec<Vec<u32>>, Vec<u32>, Vec<Act>);
type Seen = HashSet<(Vec<Vec<u32>>, Vec<u32>)>;

fn dest_order(pages: &[Vec<u32>], cnt: &[u32], v: usize, s: usize, policy: u32) -> Vec<usize> {
    let mut cands: Vec<usize> = (0..pages.len()).filter(|&p| p != v && pages[p].len() < s).collect();
    if policy == 0 {
        cands.sort_by_key(|&p| (-(pages[p].len() as i64), -(cnt[p] as i64), p));
    } else if policy == 1 {
        cands.sort_by_key(|&p| (-(pages[p].len() as i64), cnt[p] as i64, p));
    } else {
        cands.sort_by_key(|&p| (-(cnt[p] as i64), -(pages[p].len() as i64), p));
    }
    cands
}

fn do_moves(pages: &[Vec<u32>], cnt: &[u32], v: usize, recs: &[u32], s: usize, policy: u32) -> Option<(Vec<Vec<u32>>, Vec<Act>)> {
    let mut pl: Vec<Vec<u32>> = pages.iter().map(|pg| pg.clone()).collect();
    let mut acts = Vec::new();
    for &n in recs {
        let order = dest_order(&pl, cnt, v, s, policy);
        if order.is_empty() {
            return None;
        }
        let d = order[0];
        // src = pl[v]; src.index(n)
        let a = v * s + pl[v].iter().position(|&x| x == n).expect("ValueError: not in list");
        let b = d * s + pl[d].len();
        pl[d].push(n);
        acts.push(Act::Move(a, b));
    }
    Some((pl, acts))
}

fn add(out: &mut Vec<GcOption>, seen: &mut Seen, pg: &[Vec<u32>], c: &[u32], acts: &[Act]) -> bool {
    let k = (pg.to_vec(), c.to_vec());
    if seen.contains(&k) {
        return false;
    }
    seen.insert(k);
    out.push((pg.to_vec(), c.to_vec(), acts.to_vec()));
    true
}

pub struct Planner<'a> {
    chip: &'a Chip,
    steps: &'a [Step],
    m: i64,
    beam: usize,
    wfree: f64,
    wdead: f64,
    wdebt: f64,
    deadline: Instant,
    suf: Vec<i64>,
}

impl<'a> Planner<'a> {
    #[allow(clippy::too_many_arguments)]
    pub fn new(chip: &'a Chip, steps: &'a [Step], m: u32, beam: usize, wfree: f64, wdead: f64, deadline: Instant, wdebt: f64) -> Planner<'a> {
        let n = steps.len();
        let mut suf = vec![0i64; n + 1];
        for i in (0..n).rev() {
            suf[i] = suf[i + 1] + steps[i].min_words as i64;
        }
        Planner { chip, steps, m: m as i64, beam, wfree, wdead, wdebt, deadline, suf }
    }

    pub fn gc_options(&self, pages: &[Vec<u32>], cnt: &[u32], need: &HashSet<u32>, dele: &HashSet<u32>) -> Vec<GcOption> {
        let mut out: Vec<GcOption> = vec![(pages.to_vec(), cnt.to_vec(), Vec::new())];
        let mut seen: Seen = HashSet::new();
        seen.insert((pages.to_vec(), cnt.to_vec()));
        self.explore(pages, cnt, &[], 0, need, dele, &mut out, &mut seen);
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn explore(&self, pages: &[Vec<u32>], cnt: &[u32], acts: &[Act], depth: u32, need: &HashSet<u32>, dele: &HashSet<u32>, out: &mut Vec<GcOption>, seen: &mut Seen) {
        let chip = self.chip;
        let s = chip.s;
        let rem = self.m - acts.len() as i64;
        if rem <= 0 {
            return;
        }
        let mut info: Vec<(usize, usize, Vec<u32>)> = Vec::new();
        for v in 0..pages.len() {
            if pages[v].is_empty() {
                continue;
            }
            let Some(l) = chip.must_move(pages, v, need, dele) else {
                continue;
            };
            info.push((l.len(), v, l));
        }
        if info.is_empty() {
            return;
        }
        let pols: &[u32];
        if depth > 0 {
            let m = info.iter().map(|x| x.0).min().unwrap();
            info.retain(|x| x.0 == m);
            pols = &[0];
        } else {
            pols = &[0, 1, 2];
        }
        for (ln, v, l) in &info {
            let (ln, v) = (*ln, *v);
            let can_erase = chip.wear_ok_erase(cnt, v);
            let ps: &[u32] = if ln != 0 { pols } else { &[0] };
            for &pol in ps {
                if can_erase && ln as i64 + 1 <= rem {
                    let Some((mut pl, mv)) = do_moves(pages, cnt, v, l, s, pol) else {
                        continue;
                    };
                    pl[v] = Vec::new();
                    let mut c2 = cnt.to_vec();
                    c2[v] += 1;
                    let pg2 = pl;
                    if !chip.valid(&pg2, need, dele) {
                        continue;
                    }
                    let mut acts2 = acts.to_vec();
                    acts2.extend(mv);
                    acts2.push(Act::Erase(v));
                    if add(out, seen, &pg2, &c2, &acts2) && depth < 2 {
                        self.explore(&pg2, &c2, &acts2, depth + 1, need, dele, out, seen);
                    }
                } else if ln > 0 && depth == 0 {
                    let k = rem.min(ln as i64) as usize;
                    let Some((pl, mv)) = do_moves(pages, cnt, v, &l[..k], s, pol) else {
                        continue;
                    };
                    let mut acts2 = acts.to_vec();
                    acts2.extend(mv);
                    add(out, seen, &pl, cnt, &acts2);
                }
            }
        }
    }

    pub fn score(&self, node: &Node, need: &HashSet<u32>) -> f64 {
        let pages = &node.pages;
        let s = self.chip.s;
        let mut free: i64 = 0;
        let mut filled: i64 = 0;
        let mut present: HashSet<u32> = HashSet::new();
        for pg in pages {
            free += s as i64 - pg.len() as i64;
            filled += pg.len() as i64;
            present.extend(pg.iter().copied());
        }
        let live = present.iter().filter(|n| need.contains(n)).count() as i64;
        let dead = filled - live;
        let cnt = &node.cnt;
        // Python's min() of an empty tuple raises (P = 0).
        let lo = *cnt.iter().min().expect("ValueError: min() arg is an empty sequence");
        let gap = *cnt.iter().max().unwrap() as i64 - lo as i64;
        let mut debt: f64 = 0.0;
        let slack = self.chip.w - gap;
        if slack <= 1 {
            for (p, pg) in pages.iter().enumerate() {
                if cnt[p] == lo {
                    let k = pg.iter().filter(|r| !need.contains(r)).count();
                    debt += pg.len() as f64 - k as f64 * 0.5;
                }
            }
            if slack == 1 {
                debt *= 0.4;
            }
        }
        node.words as f64 - self.wfree * free as f64 - self.wdead * dead as f64 + self.wdebt * debt
    }

    pub fn run(&self) -> Option<Vec<Rc<Node>>> {
        let chip = self.chip;
        let p = chip.p;
        let s = chip.s;
        let root = Rc::new(Node { pages: vec![Vec::new(); p], cnt: vec![0; p], words: 0, parent: None, acts: Vec::new(), target: None, score: 0.0 });
        let mut beam: Vec<Rc<Node>> = vec![root];
        let steps = self.steps;
        for (i, st) in steps.iter().enumerate() {
            if Instant::now() > self.deadline {
                return None;
            }
            // Python's insertion-ordered dict: key -> index into `best`.
            let mut index: HashMap<Vec<(u32, Vec<u32>)>, usize> = HashMap::new();
            let mut best: Vec<Node> = Vec::new();
            let limit = OUT_LIMIT - self.suf[i + 1];
            for node in &beam {
                for (pg, c, acts) in self.gc_options(&node.pages, &node.cnt, &st.need_pre, &st.del_pre) {
                    let w = node.words + st.min_words as i64 + acts.iter().map(|a| if let Act::Move(..) = a { 3 } else { 2 }).sum::<i64>();
                    if w > limit {
                        continue;
                    }
                    if st.writes {
                        let mut groups: HashSet<(usize, u32)> = HashSet::new();
                        for t in 0..p {
                            if pg[t].len() >= s {
                                continue;
                            }
                            let g = (pg[t].len(), c[t]);
                            if groups.contains(&g) {
                                continue;
                            }
                            groups.insert(g);
                            let mut pl = pg.clone();
                            pl[t].push(st.num);
                            let mut key: Vec<(u32, Vec<u32>)> = c.iter().copied().zip(pl.iter().cloned()).collect();
                            key.sort();
                            put(&mut index, &mut best, key, w, || Node { pages: pl, cnt: c.clone(), words: w, parent: Some(node.clone()), acts: acts.clone(), target: Some(t), score: 0.0 });
                        }
                    } else {
                        let mut key: Vec<(u32, Vec<u32>)> = c.iter().copied().zip(pg.iter().cloned()).collect();
                        key.sort();
                        put(&mut index, &mut best, key, w, || Node { pages: pg.clone(), cnt: c.clone(), words: w, parent: Some(node.clone()), acts: acts.clone(), target: None, score: 0.0 });
                    }
                }
            }
            if best.is_empty() {
                return None;
            }
            let mut cands = best;
            let need = &st.need_post;
            for nd in cands.iter_mut() {
                nd.score = self.score(nd, need);
            }
            // Stable sort by score, as Python's list.sort.
            cands.sort_by(|a, b| a.score.partial_cmp(&b.score).unwrap());
            cands.truncate(self.beam);
            beam = cands.into_iter().map(Rc::new).collect();
        }
        let mut node = beam[0].clone();
        let mut seq = Vec::new();
        while let Some(parent) = node.parent.clone() {
            seq.push(node);
            node = parent;
        }
        seq.reverse();
        Some(seq)
    }
}

/// `old = best.get(key); if old is None or old.words > w: best[key] = Node(...)`
fn put(index: &mut HashMap<Vec<(u32, Vec<u32>)>, usize>, best: &mut Vec<Node>, key: Vec<(u32, Vec<u32>)>, w: i64, make: impl FnOnce() -> Node) {
    match index.get(&key) {
        None => {
            index.insert(key, best.len());
            best.push(make());
        }
        Some(&j) => {
            if best[j].words > w {
                best[j] = make();
            }
        }
    }
}
