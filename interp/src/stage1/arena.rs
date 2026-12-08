//! Stage-1 task `arena`: a fixed-capacity allocator with generational handles, compaction and
//! resizing, without the heap.

use crate::bench::{Task, any_u32, build};
use crate::pilot::Lcg;

pub static TASK: Task = Task {
    name: "arena",
    text: include_str!("../../../pilot/tasks/arena.md"),
    cases,
    expected: arena,
    trace: None,
    no_heap: true,
    contract: None,
};

const CELLS: usize = 64;
const SLOTS: usize = 16;

/// Number of arguments of each operation (index = opcode), or `None` for an unknown opcode.
fn arity(op: u32) -> Option<usize> {
    match op {
        1 | 2 | 8 => Some(1),
        3 => Some(3),
        4 | 7 => Some(2),
        5 | 6 => Some(0),
        _ => None,
    }
}

fn cases(hidden: bool) -> Vec<Vec<u32>> {
    build(
        "arena",
        hidden,
        [
            vec![1, 3, 1, 2, 3, 0, 1, 7, 2, 0, 6, 1, 1, 4, 16, 0, 4, 0, 1],
            vec![1, 4, 3, 0, 3, 9, 7, 0, 6, 8, 0, 4, 0, 5],
        ],
        || {
            let mut fill: Vec<u32> = (0..16).flat_map(|_| [1, 4]).collect();
            fill.extend([
                1,
                1,
                6,
                2,
                3,
                2,
                9,
                6,
                1,
                5,
                5,
                6,
                1,
                8,
                4,
                16 * 2 + 9,
                0,
                4,
                3,
                0,
            ]);
            vec![
                vec![],
                // Stale handles after the slot is reused; bad sizes; offsets at the size.
                vec![
                    1, 2, 2, 0, 1, 3, 4, 0, 0, 4, 16, 0, 3, 16, 2, 7, 3, 16, 3, 1, 1, 0, 1, 65, 1,
                    64, 2, 16, 2, 16, 1, 64, 8, 32, 6, 2, 999, 4, 33, 0,
                ],
                // Sixteen slots, then out of slots, out of space, compaction.
                fill,
                // Resize: shrink, grow in place, move with contents, fail, bad size.
                vec![
                    1, 4, 1, 4, 1, 4, 3, 1, 0, 11, 3, 1, 3, 13, 7, 1, 2, 6, 7, 0, 8, 7, 0, 0, 3, 0,
                    1, 5, 7, 1, 10, 4, 1, 0, 4, 1, 3, 4, 1, 9, 8, 1, 6, 7, 1, 60, 7, 2, 50, 6,
                ],
                // Values that wrap the sum; read after compaction moved the block.
                vec![
                    1, 5, 1, 3, 3, 1, 0, 4294967295, 3, 1, 2, 4294967295, 3, 1, 1, 7, 2, 0, 5, 8,
                    1, 4, 1, 2, 6, 1, 60, 7, 1, 1,
                ],
                // Unknown opcode stops the program.
                vec![1, 8, 6, 0, 1, 2, 6],
                // A missing argument stops it too.
                vec![1, 8, 3, 0, 2],
                vec![5, 6, 2, 0, 3, 0, 0, 0, 4, 1, 0, 8, 2, 7, 3, 0],
                // A RESIZE that moves counts the block's own cells as taken (new start 5, not 0).
                vec![1, 2, 1, 2, 1, 1, 2, 0, 7, 1, 3],
                // Growing in place zeroes the new cells, even ones that held an old value.
                vec![1, 4, 3, 0, 3, 9, 7, 0, 3, 7, 0, 4, 4, 0, 3],
                // COMPACT goes in start-address order, not slot order (the RESIZE gives 0).
                vec![1, 2, 1, 2, 2, 0, 1, 3, 5, 7, 1, 2],
            ]
        },
        seeded,
    )
}

fn seeded(rng: &mut Lcg) -> Vec<u32> {
    let mut v = Vec::new();
    // Handles are placeholders here; most are replaced by real ones below.
    let handle = |rng: &mut Lcg| rng.next(48);
    let ops = 10 + rng.next(31);
    for _ in 0..ops {
        let size = |rng: &mut Lcg| match rng.next(20) {
            0 => 0,
            1 => 65,
            2..=4 => 13 + rng.next(30),
            _ => 1 + rng.next(10),
        };
        let mut op = match rng.next(100) {
            0..=24 => vec![1, size(rng)],
            25..=36 => vec![2, handle(rng)],
            37..=56 => vec![3, handle(rng), rng.next(8), any_u32(rng)],
            57..=70 => vec![4, handle(rng), rng.next(8)],
            71..=75 => vec![5],
            76..=82 => vec![6],
            83..=92 => vec![7, handle(rng), size(rng)],
            _ => vec![8, handle(rng)],
        };
        if v.len() + op.len() > 160 {
            break;
        }
        v.append(&mut op);
    }
    // Replace most placeholders by handles that a run of the reference gave out earlier.
    let real = issued(&v);
    let mut i = 0;
    while i < v.len() {
        let n = arity(v[i]).unwrap();
        if v[i] != 1 && v[i] != 5 && v[i] != 6 && !real.is_empty() && rng.next(8) != 0 {
            // Use a handle issued before this op.
            let before: Vec<u32> = real.iter().filter(|r| r.0 < i).map(|r| r.1).collect();
            if !before.is_empty() {
                v[i + 1] = before[rng.next(before.len() as u32) as usize];
            }
        }
        i += 1 + n;
    }
    if rng.next(6) == 0 && v.len() < 158 {
        v.extend([3, 0]);
    }
    v
}

/// (input position, handle) of every successful ALLOC in a run.
fn issued(input: &[u32]) -> Vec<(usize, u32)> {
    let mut a = Arena::new();
    let mut out = Vec::new();
    let mut i = 0;
    while i < input.len() {
        let Some(n) = arity(input[i]) else { break };
        if i + n >= input.len() {
            break;
        }
        if input[i] == 1
            && let Ok(h) = a.alloc(input[i + 1])
        {
            out.push((i, h));
        }
        a.step(&input[i..=i + n]);
        i += 1 + n;
    }
    out
}

struct Arena {
    cells: [u32; CELLS],
    used: [bool; SLOTS],
    start: [usize; SLOTS],
    size: [usize; SLOTS],
    generation: [u32; SLOTS],
}

impl Arena {
    fn new() -> Self {
        Arena {
            cells: [0; CELLS],
            used: [false; SLOTS],
            start: [0; SLOTS],
            size: [0; SLOTS],
            generation: [0; SLOTS],
        }
    }

    /// Which cells belong to a live block, ignoring slot `skip`.
    fn taken(&self, skip: Option<usize>) -> [bool; CELLS] {
        let mut t = [false; CELLS];
        for s in 0..SLOTS {
            if self.used[s] && Some(s) != skip {
                t[self.start[s]..self.start[s] + self.size[s]].fill(true);
            }
        }
        t
    }

    fn first_fit(t: &[bool; CELLS], n: usize) -> Option<usize> {
        (0..=CELLS - n).find(|&a| t[a..a + n].iter().all(|x| !x))
    }

    fn slot(&self, h: u32) -> Result<usize, u32> {
        let s = (h % 16) as usize;
        if self.used[s] && self.generation[s] == h / 16 {
            Ok(s)
        } else {
            Err(3)
        }
    }

    fn alloc(&mut self, n: u32) -> Result<u32, u32> {
        if !(1..=64).contains(&n) {
            return Err(5);
        }
        let s = (0..SLOTS).find(|&s| !self.used[s]).ok_or(1u32)?;
        let a = Self::first_fit(&self.taken(None), n as usize).ok_or(2u32)?;
        self.cells[a..a + n as usize].fill(0);
        (self.used[s], self.start[s], self.size[s]) = (true, a, n as usize);
        Ok(s as u32 + 16 * self.generation[s])
    }

    fn resize(&mut self, h: u32, n: u32) -> Result<u32, u32> {
        let s = self.slot(h)?;
        if !(1..=64).contains(&n) {
            return Err(5);
        }
        let (a, old, n) = (self.start[s], self.size[s], n as usize);
        let t = self.taken(Some(s));
        if n <= old {
            self.size[s] = n;
        } else if a + n <= CELLS && t[a + old..a + n].iter().all(|x| !x) {
            self.cells[a + old..a + n].fill(0);
            self.size[s] = n;
        } else {
            let t = self.taken(None);
            let to = Self::first_fit(&t, n).ok_or(2u32)?;
            for k in 0..n {
                self.cells[to + k] = if k < old { self.cells[a + k] } else { 0 };
            }
            (self.start[s], self.size[s]) = (to, n);
        }
        Ok(self.start[s] as u32)
    }

    fn compact(&mut self) {
        let mut order: Vec<usize> = (0..SLOTS).filter(|&s| self.used[s]).collect();
        order.sort_by_key(|&s| self.start[s]);
        let mut next = 0;
        for s in order {
            self.cells
                .copy_within(self.start[s]..self.start[s] + self.size[s], next);
            self.start[s] = next;
            next += self.size[s];
        }
    }

    /// Used cells, free runs, largest free run.
    fn stats(&self) -> [u32; 3] {
        let t = self.taken(None);
        let used = t.iter().filter(|x| **x).count() as u32;
        let (mut runs, mut best, mut cur) = (0, 0, 0);
        for &x in &t {
            if x {
                cur = 0;
            } else {
                if cur == 0 {
                    runs += 1;
                }
                cur += 1;
                best = best.max(cur);
            }
        }
        [used, runs, best]
    }

    /// One complete operation `op` (opcode and its arguments); the numbers it outputs.
    fn step(&mut self, op: &[u32]) -> Vec<u32> {
        let r: Result<Vec<u32>, u32> = (|| match op[0] {
            1 => Ok(vec![self.alloc(op[1])?]),
            2 => {
                let s = self.slot(op[1])?;
                self.used[s] = false;
                self.generation[s] += 1;
                Ok(vec![])
            }
            3 | 4 => {
                let s = self.slot(op[1])?;
                let off = op[2] as usize;
                if off >= self.size[s] {
                    return Err(4);
                }
                let c = &mut self.cells[self.start[s] + off];
                if op[0] == 3 {
                    *c = op[3];
                    Ok(vec![])
                } else {
                    Ok(vec![*c])
                }
            }
            5 => {
                self.compact();
                Ok(vec![self.stats()[2]])
            }
            6 => Ok(self.stats().to_vec()),
            7 => Ok(vec![self.resize(op[1], op[2])?]),
            _ => {
                let s = self.slot(op[1])?;
                let b = &self.cells[self.start[s]..self.start[s] + self.size[s]];
                Ok(vec![b.iter().fold(0u32, |a, &x| a.wrapping_add(x))])
            }
        })();
        match r {
            Ok(v) => [vec![0], v].concat(),
            Err(e) => vec![e],
        }
    }
}

fn arena(input: &[u32]) -> Vec<u32> {
    let mut a = Arena::new();
    let mut out = Vec::new();
    let mut i = 0;
    while i < input.len() {
        let n = match arity(input[i]) {
            Some(n) if i + n < input.len() => n,
            _ => {
                out.push(9);
                return out;
            }
        };
        out.extend(a.step(&input[i..=i + n]));
        i += 1 + n;
    }
    let live = a.used.iter().filter(|u| **u).count() as u32;
    out.extend([live, a.stats()[0]]);
    out
}

/// Whether a case is within the limits the task text states.
pub fn within(c: &[u32]) -> bool {
    let mut ops = 0;
    let mut i = 0;
    while i < c.len() {
        ops += 1;
        match arity(c[i]) {
            Some(n) => i += 1 + n,
            None => break,
        }
    }
    c.len() <= 160 && ops <= 40
}

/// Plausible mistakes in the Onuri reference (`from`, `to`); each must fail the grader.
pub const MUTATIONS: &[(&str, &str)] = &[
    // The generation is not bumped on free: stale handles stay valid.
    ("ar.generation[s] = ar.generation[s] + 1;", ""),
    // Allocated cells are not zeroed.
    ("zero(&mut ar.cells, a, n);", ""),
    // An offset equal to the size is accepted.
    ("if off >= ar.size[s]", "if off > ar.size[s]"),
    // Growing in place without checking that the neighbouring cells are free.
    ("&& run_free(&taken, a + old, a + n)", ""),
    // Compaction copies the contents but forgets to move the block.
    ("ar.start[best] = next;", ""),
];
