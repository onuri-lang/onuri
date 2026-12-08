//! A brute-force decider for `nandkv`, a port of the design's `nand_brute.py`, written apart
//! from the checker (`interp/src/stage2/nandkv/check.rs`) and sharing nothing with it: its own
//! decoding, the chip kept as per-page lists, the store kept as the full history of every key
//! (a version is recomputed from the history at every query, never cached), and every rule
//! re-derived by scanning all records after every action. `nandkv` has no certificate; the
//! output's choices are replayed.
//!
//! It trusts the input to be well formed (the fuzz feeds only such inputs) and never panics on
//! any output.

const NONE: u32 = u32::MAX;

pub fn valid(inp: &[u32], out: &[u32]) -> bool {
    let (p, s, w, m) = (
        inp[0] as usize,
        inp[1] as usize,
        inp[2] as u64,
        inp[3] as u64,
    );
    let mut ops: Vec<(u32, Vec<u32>)> = Vec::new();
    let mut i = 4;
    while i < inp.len() {
        let n = [0, 2, 1, 1, 0, 1, 2][inp[i] as usize];
        ops.push((inp[i], inp[i + 1..i + 1 + n].to_vec()));
        i += 1 + n;
    }
    if out.len() > 256 || out.len() as u64 > (inp.len() as u64 - 4) * (3 * m + 2) {
        return false;
    }
    let mut b = Brute {
        pages: vec![Vec::new(); p],
        erases: vec![0; p],
        hist: Vec::new(),
        snapshots: Vec::new(),
        w,
    };
    let mut q = out.iter().copied();
    run(&mut b, &ops, &mut q, p, s, m).unwrap_or(false) && q.next().is_none()
}

struct Brute {
    pages: Vec<Vec<u32>>,
    erases: Vec<u64>,
    /// (number, key, is_value) of every PUT and DEL so far.
    hist: Vec<(u32, u32, bool)>,
    /// [number of the SNAP command, live?]
    snapshots: Vec<(u32, bool)>,
    w: u64,
}

impl Brute {
    /// The key's version after commands 1..=upto (`None` if absent).
    fn version(&self, key: u32, upto: u32) -> Option<u32> {
        let mut v = None;
        for &(n, k, isv) in &self.hist {
            if n <= upto && k == key {
                v = if isv { Some(n) } else { None };
            }
        }
        v
    }

    fn kind(&self, n: u32) -> (u32, bool) {
        let &(_, k, isv) = self.hist.iter().find(|h| h.0 == n).unwrap();
        (k, isv)
    }

    fn ok(&self, upto: u32) -> bool {
        let all: Vec<u32> = self.pages.iter().flatten().copied().collect();
        let mut keys: Vec<u32> = self
            .hist
            .iter()
            .filter(|h| h.0 <= upto)
            .map(|h| h.1)
            .collect();
        keys.sort();
        keys.dedup();
        for key in keys {
            let top = all.iter().copied().filter(|&n| self.kind(n).0 == key).max();
            let cur = self.version(key, upto);
            if cur.is_some() && top != cur {
                return false;
            }
            if cur.is_none() && top.is_some_and(|t| self.kind(t).1) {
                return false;
            }
        }
        for &(snum, live) in &self.snapshots {
            if live {
                for &(n, key, _) in &self.hist {
                    if n < snum
                        && let Some(v) = self.version(key, snum)
                        && !all.contains(&v)
                    {
                        return false;
                    }
                }
            }
        }
        self.erases.iter().max().unwrap() - self.erases.iter().min().unwrap() <= self.w
    }

    fn put(&mut self, addr: u32, n: u32, p: usize, s: usize) -> bool {
        let addr = addr as usize;
        if addr >= p * s {
            return false;
        }
        let (pg, j) = (addr / s, addr % s);
        if self.pages[pg].len() != j {
            return false;
        }
        self.pages[pg].push(n);
        true
    }
}

/// `None` when the output ends early (Python's `IndexError`).
fn run(
    b: &mut Brute,
    ops: &[(u32, Vec<u32>)],
    q: &mut impl Iterator<Item = u32>,
    p: usize,
    s: usize,
    m: u64,
) -> Option<bool> {
    for (idx, (op, a)) in ops.iter().enumerate() {
        let num = idx as u32 + 1;
        let count = q.next()?;
        if count as u64 > m {
            return Some(false);
        }
        for _ in 0..count {
            match q.next()? {
                1 => {
                    let (src, dst) = (q.next()? as usize, q.next()?);
                    if src >= p * s {
                        return Some(false);
                    }
                    let (pg, j) = (src / s, src % s);
                    if j >= b.pages[pg].len() {
                        return Some(false);
                    }
                    let n = b.pages[pg][j];
                    if !b.put(dst, n, p, s) {
                        return Some(false);
                    }
                }
                2 => {
                    let pg = q.next()? as usize;
                    if pg >= p {
                        return Some(false);
                    }
                    b.pages[pg].clear();
                    b.erases[pg] += 1;
                }
                _ => return Some(false),
            }
            if !b.ok(num - 1) {
                return Some(false);
            }
        }
        match op {
            1 => {
                b.hist.push((num, a[0], true));
                let r = q.next()?;
                if !b.put(r, num, p, s) {
                    return Some(false);
                }
            }
            2 => {
                let r = q.next()?;
                b.hist.push((num, a[0], false));
                if r != NONE && !b.put(r, num, p, s) {
                    return Some(false);
                }
            }
            3 | 6 => {
                let want = if *op == 3 {
                    b.version(a[0], num - 1)
                } else {
                    b.version(a[1], b.snapshots[a[0] as usize - 1].0)
                };
                let r = q.next()?;
                match want {
                    None => {
                        if r != NONE {
                            return Some(false);
                        }
                    }
                    Some(v) => {
                        let r = r as usize;
                        if r >= p * s {
                            return Some(false);
                        }
                        let (pg, j) = (r / s, r % s);
                        if j >= b.pages[pg].len() || b.pages[pg][j] != v {
                            return Some(false);
                        }
                    }
                }
            }
            4 => b.snapshots.push((num, true)),
            5 => b.snapshots[a[0] as usize - 1].1 = false,
            _ => unreachable!(),
        }
        if !b.ok(num) {
            return Some(false);
        }
    }
    Some(true)
}
