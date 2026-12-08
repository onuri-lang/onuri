//! Stage-1 task `ledger`: nested transactions over a bounded undo log (ordered error checks,
//! rollback, fixed capacity).

use crate::bench::{Task, any_u32, build};
use crate::pilot::Lcg;

pub static TASK: Task = Task {
    name: "ledger",
    text: include_str!("../../../pilot/tasks/ledger.md"),
    cases,
    expected,
    trace: None,
    no_heap: false,
    contract: None,
};

const CAP: u64 = 1_000_000;
const LOG: usize = 16;

/// The number of arguments of each opcode (index = opcode), or `None` if it is unknown.
fn arity(op: u32) -> Option<usize> {
    [
        None,
        Some(1),
        Some(2),
        Some(2),
        Some(3),
        Some(1),
        Some(0),
        Some(0),
        Some(0),
        Some(1),
        Some(1),
        Some(0),
    ]
    .get(op as usize)
    .copied()
    .flatten()
}

fn cases(hidden: bool) -> Vec<Vec<u32>> {
    build(
        "ledger",
        hidden,
        [
            vec![1, 0, 2, 0, 100, 9, 0],
            vec![1, 1, 6, 2, 1, 50, 8, 9, 1, 3, 1, 5],
        ],
        || {
            let mut full = vec![6];
            full.extend((0..8).flat_map(|a| [1, a]));
            full.extend((0..8).flat_map(|a| [2, a, 10 * a + 1]));
            full.extend([
                2, 0, 1, 3, 0, 999, 2, 0, 1_000_000, 5, 0, 11, 4, 0, 1, 1, 10, 1, 7, 11, 2, 0, 1,
                11,
            ]);
            vec![
                vec![],
                full,
                vec![6, 6, 6, 6, 6, 11, 7, 7, 7, 7, 7, 8, 11],
                vec![
                    1, 0, 2, 0, 100, 6, 2, 0, 50, 6, 3, 0, 30, 7, 9, 0, 11, 8, 9, 0, 11,
                ],
                vec![
                    1, 2, 2, 2, 7, 6, 3, 2, 7, 5, 2, 1, 3, 2, 3, 9, 4, 3, 2, 0, 11, 8, 9, 2, 9, 3,
                ],
                vec![
                    1, 0, 1, 1, 2, 0, 40, 4, 0, 0, 5, 4, 2, 1, 5, 4, 0, 9, 5, 4, 0, 1, 41, 4, 0, 1,
                    40, 2, 1, 999_990, 4, 1, 0, 11, 9, 0, 9, 1,
                ],
                vec![
                    1,
                    7,
                    2,
                    7,
                    1_000_000,
                    2,
                    7,
                    1,
                    2,
                    7,
                    u32::MAX,
                    3,
                    7,
                    u32::MAX,
                    9,
                    7,
                    1,
                    8,
                    1,
                    7,
                    5,
                    7,
                    9,
                    8,
                ],
                vec![1, 0, 12, 2, 0, 5],
                vec![1, 0, 4, 0, 1],
                vec![6, 1, 5, 2, 5, 10, 11],
                vec![
                    1, 0, 1, 1, 1, 2, 2, 0, 100, 2, 1, 50, 2, 2, 20, 6, 10, 30, 11, 10, 0, 8, 10,
                    50, 9, 0, 9, 1, 9, 2,
                ],
                {
                    // A fee that needs more log entries than are free.
                    let mut v = vec![];
                    v.extend((0..8).flat_map(|a| [1, a, 2, a, 5]));
                    v.extend([6, 6]);
                    v.extend((0..5).flat_map(|a| [3, a, 1]));
                    v.extend([7, 10, 2, 11, 10, 4, 11, 7, 10, 4, 11]);
                    v
                },
                {
                    // A full log: TRANSFER checks the recipient's cap (3) before log room (5).
                    let mut v = vec![1, 0, 1, 1, 2, 1, 1_000_000, 2, 0, 5, 6];
                    v.extend((0..16).flat_map(|_| [3, 0, 0]));
                    v.extend([4, 0, 1, 5]);
                    v
                },
                // A zero amount that succeeds still changes the account (one log entry).
                vec![1, 0, 6, 2, 0, 0, 11],
                vec![
                    1, 3, 2, 3, 10, 6, 2, 3, 1, 2, 3, 2, 6, 3, 3, 4, 5, 3, 3, 3, 9, 5, 3, 1, 3, 2,
                    3, 6, 8, 11, 8, 9, 3, 7,
                ],
            ]
        },
        random_ops,
    )
}

fn random_ops(rng: &mut Lcg) -> Vec<u32> {
    let mut v = Vec::new();
    for _ in 0..1 + rng.next(4) {
        v.extend([1, rng.next(8)]);
    }
    let len = 20 + rng.next(70) as usize;
    let acct = |rng: &mut Lcg| {
        if rng.next(12) == 0 {
            8 + rng.next(3)
        } else {
            rng.next(8)
        }
    };
    let amount = |rng: &mut Lcg| match rng.next(10) {
        0 => any_u32(rng),
        1 => rng.next(1_000_001),
        _ => rng.next(300),
    };
    while v.len() < len {
        let op = match rng.next(40) {
            0 => 12,
            1..=3 => 1,
            4..=9 => 2,
            10..=13 => 3,
            14..=18 => 4,
            19..=20 => 5,
            21..=25 => 6,
            26..=28 => 7,
            29..=31 => 8,
            32..=35 => 9,
            36..=37 => 10,
            _ => 11,
        };
        v.push(op);
        match op {
            1 | 5 | 9 => v.push(acct(rng)),
            2 | 3 => v.extend([acct(rng), amount(rng)]),
            4 => v.extend([acct(rng), acct(rng), amount(rng)]),
            10 => v.push(rng.next(150)),
            _ => {}
        }
    }
    if rng.next(4) == 0 {
        v.truncate(len - 1);
    }
    v
}

struct Bank {
    open: [bool; 8],
    bal: [u64; 8],
    /// (account, was open, old balance)
    log: Vec<(usize, bool, u64)>,
    /// Log length at each open transaction's BEGIN.
    marks: Vec<usize>,
}

impl Bank {
    fn valid(&self, a: u32) -> bool {
        a < 8 && self.open[a as usize]
    }

    fn room(&self, need: usize) -> bool {
        self.marks.is_empty() || self.log.len() + need <= LOG
    }

    fn change(&mut self, a: usize, open: bool, bal: u64) {
        if !self.marks.is_empty() {
            self.log.push((a, self.open[a], self.bal[a]));
        }
        self.open[a] = open;
        self.bal[a] = bal;
    }

    fn rollback(&mut self) {
        let mark = self.marks.pop().unwrap();
        while self.log.len() > mark {
            let (a, open, bal) = self.log.pop().unwrap();
            self.open[a] = open;
            self.bal[a] = bal;
        }
    }

    /// Runs one operation; gives the error code or the extra outputs after the `0`.
    fn run(&mut self, op: u32, x: &[u32]) -> Result<Vec<u32>, u32> {
        let v = |i: usize| x[i] as u64;
        match op {
            1 => {
                let a = x[0];
                if a >= 8 || self.open[a as usize] {
                    return Err(1);
                }
                if !self.room(1) {
                    return Err(5);
                }
                self.change(a as usize, true, 0);
            }
            2 | 3 => {
                if !self.valid(x[0]) {
                    return Err(1);
                }
                let a = x[0] as usize;
                let b = if op == 2 {
                    if self.bal[a] + v(1) > CAP {
                        return Err(3);
                    }
                    self.bal[a] + v(1)
                } else {
                    if v(1) > self.bal[a] {
                        return Err(2);
                    }
                    self.bal[a] - v(1)
                };
                if !self.room(1) {
                    return Err(5);
                }
                self.change(a, true, b);
            }
            4 => {
                if !self.valid(x[0]) || !self.valid(x[1]) {
                    return Err(1);
                }
                let (a, b) = (x[0] as usize, x[1] as usize);
                if a == b {
                    return Err(7);
                }
                if v(2) > self.bal[a] {
                    return Err(2);
                }
                if self.bal[b] + v(2) > CAP {
                    return Err(3);
                }
                if !self.room(2) {
                    return Err(5);
                }
                self.change(a, true, self.bal[a] - v(2));
                self.change(b, true, self.bal[b] + v(2));
            }
            5 => {
                if !self.valid(x[0]) {
                    return Err(1);
                }
                if self.bal[x[0] as usize] != 0 {
                    return Err(6);
                }
                if !self.room(1) {
                    return Err(5);
                }
                self.change(x[0] as usize, false, 0);
            }
            6 => {
                if self.marks.len() == 4 {
                    return Err(4);
                }
                self.marks.push(self.log.len());
            }
            7 | 8 => {
                if self.marks.is_empty() {
                    return Err(4);
                }
                if op == 8 {
                    self.rollback();
                } else {
                    self.marks.pop();
                    if self.marks.is_empty() {
                        self.log.clear();
                    }
                }
            }
            9 => {
                if !self.valid(x[0]) {
                    return Err(1);
                }
                return Ok(vec![self.bal[x[0] as usize] as u32]);
            }
            10 => {
                let hit: Vec<usize> = (0..8)
                    .filter(|&a| self.open[a] && self.bal[a] >= v(0))
                    .collect();
                if !self.room(hit.len()) {
                    return Err(5);
                }
                for &a in &hit {
                    self.change(a, true, self.bal[a] - v(0));
                }
                return Ok(vec![hit.len() as u32]);
            }
            _ => {
                let total: u64 = (0..8).filter(|&a| self.open[a]).map(|a| self.bal[a]).sum();
                return Ok(vec![
                    total as u32,
                    self.marks.len() as u32,
                    if self.marks.is_empty() {
                        0
                    } else {
                        self.log.len() as u32
                    },
                ]);
            }
        }
        Ok(vec![])
    }
}

fn expected(input: &[u32]) -> Vec<u32> {
    let mut bank = Bank {
        open: [false; 8],
        bal: [0; 8],
        log: Vec::new(),
        marks: Vec::new(),
    };
    let mut out = Vec::new();
    let mut i = 0;
    while i < input.len() {
        let op = input[i];
        let Some(n) = arity(op).filter(|&n| i + n < input.len()) else {
            out.push(8);
            break;
        };
        match bank.run(op, &input[i + 1..i + 1 + n]) {
            Ok(extra) => {
                out.push(0);
                out.extend(extra);
            }
            Err(e) => out.push(e),
        }
        i += 1 + n;
    }
    while !bank.marks.is_empty() {
        bank.rollback();
    }
    let mut count = 0;
    for a in 0..8 {
        if bank.open[a] {
            out.extend([a as u32, bank.bal[a] as u32]);
            count += 1;
        }
    }
    out.push(count);
    out
}

/// Whether a case is within the limits the task text states.
pub fn within(c: &[u32]) -> bool {
    c.len() <= 120
}

/// Plausible mistakes in the Onuri reference (`from`, `to`); each must fail the grader.
pub const MUTATIONS: &[(&str, &str)] = &[
    // Undoing oldest first: an account changed twice gets the wrong balance back.
    ("let k = b.used - 1 - j;", "let k = b.mark[b.depth] + j;"),
    // Committing the outermost transaction without emptying the log.
    ("if b.depth == 0 { b.used = 0; }", ""),
    // The log check made before the funds check (wrong error code).
    (
        "if x > b.bal[a] { return Err(2); }\n    need(b, 1)?;",
        "need(b, 1)?;\n    if x > b.bal[a] { return Err(2); }",
    ),
    // The fee charging accounts with less than the fee.
    (
        "if b.open[a] && b.bal[a] >= x {",
        "if b.open[a] && b.bal[a] > x {",
    ),
];
