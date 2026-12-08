//! Stage-1 task `slru`: a segmented LRU cache of open files (probation and protected segments),
//! with fixed capacities, resizing, invalidation and flushing; closes checked in order, no heap.

use std::collections::VecDeque;

use crate::bench::{Task, Trace, build};
use crate::pilot::Lcg;

pub static TASK: Task = Task {
    name: "slru",
    text: include_str!("../../../pilot/tasks/slru.md"),
    cases,
    expected,
    trace: Some(trace),
    no_heap: true,
    contract: None,
};

fn cases(hidden: bool) -> Vec<Vec<u32>> {
    build(
        "slru",
        hidden,
        [
            vec![1, 1, 5, 5, 7, 5, 7],
            vec![2, 1, 1, 2, 3, 201, 102, 200, 4],
        ],
        || {
            vec![
                // No requests.
                vec![4, 4],
                // Capacity 1 and 1: every new file evicts, promotions demote.
                vec![1, 1, 1, 2, 2, 1, 1, 3, 3, 2, 1, 201],
                // Fill both segments, hit everything, then flush and reuse.
                vec![
                    4, 4, 0, 1, 2, 3, 0, 1, 2, 3, 4, 5, 6, 7, 4, 5, 6, 7, 201, 8, 0, 201, 200, 201,
                    0, 0, 200,
                ],
                // Invalidate in both segments and of an uncached file.
                vec![2, 2, 10, 11, 10, 12, 13, 110, 111, 199, 112, 12, 13, 201],
                // Shrink and grow both segments.
                vec![
                    3, 3, 1, 2, 3, 1, 2, 3, 4, 5, 6, 301, 201, 401, 201, 404, 304, 4, 5, 6, 1, 2,
                    3, 403, 201, 302, 201,
                ],
                // Shrinking protected overflows probation (demoted files evict older ones).
                vec![
                    2, 4, 1, 2, 3, 4, 1, 2, 3, 4, 5, 6, 401, 201, 1, 5, 6, 2, 402, 201,
                ],
                // The same file over and over, file 0 and file 99.
                vec![1, 2, 0, 0, 0, 99, 99, 0, 99, 100, 199, 0, 99],
            ]
        },
        seeded,
    )
}

fn seeded(rng: &mut Lcg) -> Vec<u32> {
    let mut v = vec![1 + rng.next(4), 1 + rng.next(4)];
    let pool = 3 + rng.next(8);
    for _ in 0..20 + rng.next(51) {
        let r = match rng.next(100) {
            0..=74 => {
                if rng.next(10) == 0 {
                    rng.next(100)
                } else {
                    rng.next(pool)
                }
            }
            75..=82 => 100 + rng.next(pool),
            83..=85 => 200,
            86..=89 => 201,
            90..=94 => 301 + rng.next(4),
            _ => 401 + rng.next(4),
        };
        v.push(r);
    }
    v
}

/// One segment: (file id, handle) pairs, least recently used first.
type Segment = VecDeque<u32>;

struct Cache {
    p: usize,
    q: usize,
    prob: Segment,
    prot: Segment,
    t: Trace,
    evictions: u32,
}

impl Cache {
    fn evict_probation(&mut self) {
        let id = self.prob.pop_front().unwrap();
        self.t.push(("close", id));
        self.evictions += 1;
    }
    /// Moves the protected LRU file to the probation MRU; evicts if probation overflows.
    fn demote(&mut self) -> u32 {
        let id = self.prot.pop_front().unwrap();
        self.prob.push_back(id);
        if self.prob.len() > self.p {
            self.evict_probation();
            return 1;
        }
        0
    }
    fn close_all(&mut self) -> u32 {
        let mut n = 0;
        while let Some(id) = self.prob.pop_front().or_else(|| self.prot.pop_front()) {
            self.t.push(("close", id));
            n += 1;
        }
        n
    }
}

fn trace(input: &[u32]) -> Trace {
    let mut c = Cache {
        p: input[0] as usize,
        q: input[1] as usize,
        prob: VecDeque::new(),
        prot: VecDeque::new(),
        t: Vec::new(),
        evictions: 0,
    };
    let (mut hits, mut misses) = (0, 0);
    for &r in &input[2..] {
        if r < 100 {
            if let Some(i) = c.prot.iter().position(|&x| x == r) {
                c.prot.remove(i);
                c.prot.push_back(r);
                hits += 1;
            } else if let Some(i) = c.prob.iter().position(|&x| x == r) {
                c.prob.remove(i);
                if c.prot.len() == c.q {
                    c.demote();
                }
                c.prot.push_back(r);
                hits += 1;
            } else {
                if c.prob.len() == c.p {
                    c.evict_probation();
                }
                c.prob.push_back(r);
                misses += 1;
            }
            c.t.push(("out", r * 3 + 1));
        } else if r < 200 {
            let id = r - 100;
            let found = if let Some(i) = c.prob.iter().position(|&x| x == id) {
                c.prob.remove(i);
                true
            } else if let Some(i) = c.prot.iter().position(|&x| x == id) {
                c.prot.remove(i);
                true
            } else {
                false
            };
            if found {
                c.t.push(("close", id));
            }
            c.t.push(("out", found as u32));
        } else if r == 200 {
            let n = c.close_all();
            c.t.push(("out", n));
        } else if r == 201 {
            c.t.push(("out", c.prob.len() as u32));
            c.t.push(("out", c.prot.len() as u32));
        } else if r < 400 {
            c.p = (r - 300) as usize;
            let mut n = 0;
            while c.prob.len() > c.p {
                c.evict_probation();
                n += 1;
            }
            c.t.push(("out", n));
        } else {
            c.q = (r - 400) as usize;
            let mut n = 0;
            while c.prot.len() > c.q {
                n += c.demote();
            }
            c.t.push(("out", n));
        }
    }
    c.close_all();
    for v in [hits, misses, c.evictions] {
        c.t.push(("out", v));
    }
    c.t
}

fn expected(input: &[u32]) -> Vec<u32> {
    trace(input)
        .into_iter()
        .filter(|e| e.0 == "out")
        .map(|e| e.1)
        .collect()
}

/// Whether a case is within the limits the task text states (and the runtimes' 256-entry
/// trace).
pub fn within(c: &[u32]) -> bool {
    c.len() >= 2
        && c.len() <= 72
        && (1..=4).contains(&c[0])
        && (1..=4).contains(&c[1])
        && c[2..]
            .iter()
            .all(|&r| r <= 201 || (301..=304).contains(&r) || (401..=404).contains(&r))
        && trace(c).len() <= 256
}

/// Plausible mistakes in the Onuri reference (`from`, `to`); each must fail the grader.
pub const MUTATIONS: &[(&str, &str)] = &[
    // A hit in probation stays in probation (plain LRU instead of segmented).
    (
        "promote(c, i);",
        "remove_probation(c, i);\n        push_probation(c, id, h);",
    ),
    // Evicting the most recently used probation file instead of the least.
    (
        "let victim = 0u32; // LRU",
        "let victim = c.prob_n - 1; // LRU",
    ),
    // Flush closes protected before probation.
    (
        "n += close_all_of_probation(c);\n    n += close_all_of_protected(c);",
        "n += close_all_of_protected(c);\n    n += close_all_of_probation(c);",
    ),
    // Promotion into a full protected segment without demoting its LRU file.
    ("if c.prot_n == c.q {", "if c.prot_n > c.q {"),
    // Counting invalidations as evictions.
    (
        "remove_probation(c, i);\n        return true;",
        "remove_probation(c, i);\n        c.evictions += 1;\n        return true;",
    ),
];
