//! Stage-2 build task `minidb` (ADR-0010 decision 5): an in-memory database of `u32` tables
//! with secondary and unique indexes, range scans, joins and nested transactions. The
//! references are packages of at least 4 files (`pilot/reference/minidb/`).
//!
//! This is the grader's model: short on purpose (it filters and sorts instead of keeping
//! indexes), so that it is easy to check against the text.

use crate::bench::Task;
use crate::pilot::Lcg;

pub static TASK: Task = Task {
    name: "minidb",
    text: include_str!("../../../pilot/tasks/minidb.md"),
    cases,
    expected,
    trace: None,
    no_heap: false,
    contract: None,
};

/// The most input words a case has (the text's limit).
pub const MAX_INPUT: usize = 120;

#[derive(Clone, Default)]
struct Table {
    n: usize,
    rows: Vec<Vec<u32>>,
    /// Per column: 0 no index, 1 plain, 2 unique.
    index: [u8; 4],
}

#[derive(Clone, Default)]
struct Db {
    t: [Option<Table>; 5],
}

impl Db {
    fn table(&self, t: u32) -> Result<&Table, u32> {
        if !(1..=4).contains(&t) {
            return Err(1);
        }
        self.t[t as usize].as_ref().ok_or(2u32)
    }
    fn table_mut(&mut self, t: u32) -> &mut Table {
        self.t[t as usize].as_mut().expect("checked")
    }
    fn total(&self) -> usize {
        self.t.iter().flatten().map(|t| t.rows.len()).sum()
    }
}

/// Operand words of `op` after the opcode (INSERT: the two fixed ones), or `None` if unknown.
fn arity(op: u32) -> Option<usize> {
    Some(match op {
        1 => 2,
        2 => 1,
        3 => 2,
        4 | 5 => 2,
        6 => 4,
        7 => 3,
        8 => 2,
        9 | 10 => 4,
        11 => 3,
        12 => 1,
        13..=15 => 0,
        _ => return None,
    })
}

fn run(db: &mut Db, saved: &mut Vec<Db>, op: u32, a: &[u32]) -> Result<Vec<u32>, u32> {
    let mut out = Vec::new();
    match op {
        1 => {
            if !(1..=4).contains(&a[0]) {
                return Err(1);
            }
            if db.t[a[0] as usize].is_some() {
                return Err(3);
            }
            if !(1..=4).contains(&a[1]) {
                return Err(4);
            }
            db.t[a[0] as usize] = Some(Table {
                n: a[1] as usize,
                ..Table::default()
            });
        }
        2 => {
            db.table(a[0])?;
            db.t[a[0] as usize] = None;
        }
        3 => {
            let (total, t) = (db.total(), db.table(a[0])?);
            let row = &a[2..];
            if row.len() != t.n {
                return Err(4);
            }
            let dup = |c: usize| t.rows.iter().any(|r| r[c] == row[c]);
            if dup(0) || (1..t.n).any(|c| t.index[c] == 2 && dup(c)) {
                return Err(5);
            }
            if t.rows.len() == 8 || total == 20 {
                return Err(7);
            }
            db.table_mut(a[0]).rows.push(row.to_vec());
        }
        4 | 5 => {
            let t = db.table(a[0])?;
            let i = t.rows.iter().position(|r| r[0] == a[1]).ok_or(6u32)?;
            if op == 5 {
                out.extend(&t.rows[i]);
            } else {
                db.table_mut(a[0]).rows.remove(i);
            }
        }
        6 => {
            let t = db.table(a[0])?;
            let (k, c, v) = (a[1], a[2] as usize, a[3]);
            if c >= t.n {
                return Err(4);
            }
            let i = t.rows.iter().position(|r| r[0] == k).ok_or(6u32)?;
            let other = |c: usize| t.rows.iter().enumerate().any(|(j, r)| j != i && r[c] == v);
            if (c == 0 || t.index[c] == 2) && other(c) {
                return Err(5);
            }
            db.table_mut(a[0]).rows[i][c] = v;
        }
        7 | 8 => {
            let t = db.table(a[0])?;
            let c = a[1] as usize;
            if c == 0 || c >= t.n || (op == 7 && a[2] > 1) {
                return Err(4);
            }
            if (t.index[c] != 0) == (op == 7) {
                return Err(8);
            }
            if op == 7 && a[2] == 1 {
                let mut vals: Vec<u32> = t.rows.iter().map(|r| r[c]).collect();
                vals.sort();
                if vals.windows(2).any(|w| w[0] == w[1]) {
                    return Err(5);
                }
            }
            db.table_mut(a[0]).index[c] = if op == 7 { 1 + a[2] as u8 } else { 0 };
        }
        9 | 10 => {
            let t = db.table(a[0])?;
            let c = a[1] as usize;
            if c >= t.n {
                return Err(4);
            }
            let (lo, hi) = (a[2], a[3]);
            if op == 9 {
                if c >= 1 && t.index[c] == 0 {
                    return Err(8);
                }
                let mut sel: Vec<(u32, u32)> = t
                    .rows
                    .iter()
                    .filter(|r| lo <= r[c] && r[c] <= hi)
                    .map(|r| (r[c], r[0]))
                    .collect();
                sel.sort();
                out.push(sel.len() as u32);
                out.extend(sel.iter().take(4).map(|p| p.1));
            } else {
                out.push(
                    t.rows
                        .iter()
                        .filter(|r| lo <= r[0] && r[0] <= hi)
                        .fold(0u32, |s, r| s.wrapping_add(r[c])),
                );
            }
        }
        11 => {
            let t = db.table(a[0])?;
            let s = db.table(a[2])?;
            let c = a[1] as usize;
            if c >= t.n {
                return Err(4);
            }
            let mut pairs: Vec<(u32, u32)> = t
                .rows
                .iter()
                .filter(|r| s.rows.iter().any(|q| q[0] == r[c]))
                .map(|r| (r[0], r[c]))
                .collect();
            pairs.sort();
            out.push(pairs.len() as u32);
            out.extend(pairs.iter().take(3).flat_map(|p| [p.0, p.1]));
        }
        12 => out.push(db.table(a[0])?.rows.len() as u32),
        13 => {
            if saved.len() == 3 {
                return Err(9);
            }
            saved.push(db.clone());
        }
        14 => {
            saved.pop().ok_or(9u32)?;
        }
        15 => *db = saved.pop().ok_or(9u32)?,
        _ => unreachable!(),
    }
    Ok(out)
}

pub fn expected(input: &[u32]) -> Vec<u32> {
    let (mut db, mut saved, mut out) = (Db::default(), Vec::new(), Vec::new());
    let mut pos = 0;
    while pos < input.len() {
        let op = input[pos];
        let Some(mut n) = arity(op) else {
            out.push(11);
            break;
        };
        if op == 3 && pos + 3 <= input.len() {
            n += input[pos + 2] as usize;
        }
        if pos + 1 + n > input.len() {
            out.push(10);
            break;
        }
        match run(&mut db, &mut saved, op, &input[pos + 1..pos + 1 + n]) {
            Ok(r) => {
                out.push(0);
                out.extend(r);
            }
            Err(e) => out.push(e),
        }
        pos += 1 + n;
    }
    out.push(saved.len() as u32);
    if let Some(first) = saved.into_iter().next() {
        db = first;
    }
    for (k, t) in db.t.iter().enumerate() {
        if let Some(t) = t {
            out.extend([
                k as u32,
                t.rows.len() as u32,
                t.index.iter().filter(|&&x| x != 0).count() as u32,
                t.rows
                    .iter()
                    .flatten()
                    .fold(0u32, |s, v| s.wrapping_add(*v)),
            ]);
        }
    }
    out
}

/// Whether a case is within the text's limits.
pub fn within(c: &[u32]) -> bool {
    c.len() <= MAX_INPUT
}

/// The visible cases: the text's examples.
fn visible() -> Vec<Vec<u32>> {
    vec![
        vec![
            1, 1, 3, 3, 1, 3, 7, 70, 5, 3, 1, 3, 2, 20, 6, 3, 1, 3, 9, 20, 1, 7, 1, 1, 0, 9, 1, 1,
            10, 70, 12, 1,
        ],
        vec![
            1, 2, 2, 13, 3, 2, 2, 5, 50, 3, 2, 2, 6, 60, 15, 7, 2, 1, 1, 3, 2, 2, 5, 60, 3, 2, 2,
            7, 60, 13, 14, 1, 2, 1, 2, 6, 2, 4, 9, 0,
        ],
        vec![
            1, 1, 2, 1, 2, 1, 3, 1, 2, 4, 2, 3, 1, 2, 5, 2, 3, 1, 2, 6, 4294967295, 3, 2, 1, 2, 11,
            1, 1, 2, 10, 1, 1, 4, 9, 10, 1, 0, 5, 5, 6, 1, 6, 0, 2, 3, 2, 2, 9, 4,
        ],
        vec![13, 13, 13, 13, 1, 1, 1, 3, 1, 1, 7, 99],
    ]
}

/// Hand-written cases: every error code of every command in its check order, the limits,
/// and the rules first tries tend to miss.
fn edge() -> Vec<Vec<u32>> {
    let mut v = vec![
        vec![],
        // Unknown opcodes stop at once: 0, 16 and a huge one.
        vec![1, 1, 1, 0, 3, 1, 1, 5],
        vec![1, 1, 1, 16, 12, 1],
        vec![4294967295],
        // Truncated commands: a short GET, an INSERT whose count runs past the end (no effect).
        vec![1, 1, 2, 3, 1, 2, 1, 2, 5, 1],
        vec![1, 1, 2, 3, 1, 2, 1, 2, 3, 1, 4294967295, 7],
        vec![1, 1, 2, 3, 1, 2],
        // An INSERT count above 4 or of 0 still takes its values (error 4).
        vec![
            1, 1, 3, 3, 1, 6, 1, 2, 3, 4, 5, 6, 3, 1, 0, 3, 1, 3, 1, 2, 3, 12, 1,
        ],
        // CREATE checks: 1 before 3 before 4.
        vec![
            1, 0, 9, 1, 5, 1, 1, 2, 0, 1, 2, 1, 1, 2, 9, 1, 3, 4, 1, 3, 5, 12, 3,
        ],
        // INSERT check order: a wrong count is 4 even when the key exists; 5 before 7.
        vec![
            1, 1, 2, 3, 1, 2, 7, 1, 3, 1, 3, 7, 1, 1, 3, 9, 1, 3, 1, 2, 7, 2, 3, 0, 3, 1, 3, 1, 2,
            7, 3,
        ],
        // DELETE, GET and SET errors in order; SET with c = n and c > n; SET of a key to itself.
        vec![
            1, 2, 3, 3, 2, 3, 1, 10, 100, 4, 5, 1, 4, 2, 9, 5, 2, 9, 6, 2, 1, 3, 5, 6, 2, 9, 2, 5,
            6, 2, 1, 0, 1, 5, 2, 1, 6, 2, 1, 9, 0, 12, 2,
        ],
        // Changing a key moves the row's index entries: SCAN finds the new key, DELETE works.
        vec![
            1, 1, 3, 3, 1, 3, 1, 5, 7, 3, 1, 3, 2, 6, 7, 7, 1, 1, 0, 7, 1, 2, 0, 6, 1, 1, 0, 9, 9,
            1, 1, 0, 10, 9, 1, 2, 7, 7, 4, 1, 9, 9, 1, 1, 0, 10, 9, 1, 2, 0, 9,
        ],
        // JOIN lists pairs by key, whatever order the rows came in; 4 pairs, 3 shown.
        vec![
            1, 1, 2, 1, 2, 1, 3, 1, 2, 5, 1, 3, 1, 2, 2, 1, 3, 1, 2, 8, 3, 3, 1, 2, 4, 3, 3, 1, 2,
            6, 9, 3, 2, 1, 1, 3, 2, 1, 3, 11, 1, 1, 2, 4, 1, 2, 11, 1, 1, 2,
        ],
        // SET of the key onto another row's key (5), then onto a free key, then GET both.
        vec![
            1, 1, 2, 3, 1, 2, 1, 10, 3, 1, 2, 2, 20, 6, 1, 1, 0, 2, 6, 1, 1, 0, 7, 5, 1, 7, 5, 1, 1,
        ],
        // INDEX checks: c = 0, c = n, u = 2, twice, and unique over duplicates (5, no index).
        vec![
            1, 1, 3, 3, 1, 3, 1, 5, 6, 3, 1, 3, 2, 5, 7, 7, 1, 0, 0, 7, 1, 3, 0, 7, 1, 1, 2, 7, 1,
            1, 1, 7, 1, 1, 0, 7, 1, 1, 1, 8, 1, 1, 7, 1, 1, 1, 7, 1, 2, 1, 8, 1, 2, 8, 1, 0,
        ],
        // A unique index stops INSERT and SET; a plain one does not; SET to the same value is ok.
        vec![
            1, 1, 3, 7, 1, 1, 1, 7, 1, 2, 0, 3, 1, 3, 1, 5, 5, 3, 1, 3, 2, 5, 5, 3, 1, 3, 3, 6, 5,
            6, 1, 3, 1, 6, 6, 1, 1, 1, 5, 6, 1, 2, 2, 5, 9, 1, 1, 0, 9, 12, 1,
        ],
        // SCAN needs an index (column 0 does not); order by value then key; at most 4 keys.
        vec![
            1, 1, 2, 3, 1, 2, 5, 1, 3, 1, 2, 3, 1, 3, 1, 2, 1, 1, 3, 1, 2, 4, 0, 3, 1, 2, 2, 1, 3,
            1, 2, 6, 1, 9, 1, 1, 0, 9, 9, 1, 0, 0, 9, 7, 1, 1, 0, 9, 1, 1, 0, 9, 9, 1, 1, 1, 1, 9,
            1, 1, 2, 1, 9, 1, 2, 0, 9,
        ],
        // SUM wraps around and selects by key; JOIN of a table with itself and with another.
        vec![
            1, 1, 2, 1, 2, 1, 3, 1, 2, 1, 4294967295, 3, 1, 2, 2, 4294967295, 3, 1, 2, 3, 2, 10, 1,
            1, 0, 4294967295, 10, 1, 0, 2, 3, 10, 1, 1, 3, 1, 11, 1, 1, 1, 11, 1, 1, 2, 3, 2, 2, 2,
            7, 11, 1, 1, 2, 11, 5, 1, 1, 11, 1, 1, 5, 11, 2, 1, 1, 11, 1, 2, 2,
        ],
    ];
    // Capacity: 8 rows in one table (the 9th is 7, a duplicate key is still 5), then the
    // 20-row limit across tables, and room again after a DELETE.
    let mut full = vec![1, 1, 1, 1, 2, 1, 1, 3, 1];
    for k in 0..9 {
        full.extend([3, 1, 1, k]);
    }
    full.extend([3, 1, 1, 0]);
    for k in 0..8 {
        full.extend([3, 2, 1, k]);
    }
    for k in 0..5 {
        full.extend([3, 3, 1, k]);
    }
    full.extend([4, 3, 0, 3, 3, 1, 9, 12, 3]);
    assert!(full.len() <= MAX_INPUT);
    v.push(full);
    // Transactions: nesting limit, COMMIT merges into the outer one, ROLLBACK restores
    // dropped tables with their indexes; open ones are rolled back at the end.
    v.push(vec![
        14, 15, 1, 1, 2, 3, 1, 2, 1, 1, 7, 1, 1, 1, 13, 2, 1, 12, 1, 15, 12, 1, 9, 1, 1, 0, 9, 13,
        3, 1, 2, 2, 1, 13, 6, 1, 2, 1, 7, 14, 13, 13, 13, 14, 15, 15, 9, 1, 1, 0, 9, 13, 1, 3, 1,
        3, 3, 2, 0, 0, 3,
    ]);
    v.push(vec![
        1, 1, 1, 13, 3, 1, 1, 5, 13, 3, 1, 1, 6, 13, 2, 1, 12, 1,
    ]);
    // ROLLBACK undoes a SET of a plain column, also after a COMMIT of an inner transaction.
    v.push(vec![
        1, 1, 2, 3, 1, 2, 1, 10, 13, 6, 1, 1, 1, 20, 5, 1, 1, 15, 5, 1, 1, 13, 13, 6, 1, 1, 1, 30,
        14, 5, 1, 1, 15, 5, 1, 1,
    ]);
    // A stop inside transactions still rolls them back.
    v.push(vec![1, 4, 2, 13, 3, 4, 2, 8, 8, 13, 4, 4, 8, 3, 4, 2, 1]);
    // Second cases, so that no plausible mistake is caught by one case only.
    // A key change moves the row in the index of another column too; DELETE by the new key.
    v.push(vec![
        1, 1, 2, 7, 1, 1, 0, 3, 1, 2, 5, 10, 6, 1, 5, 0, 7, 9, 1, 1, 0, 99, 4, 1, 7, 9, 1, 1, 0, 99,
    ]);
    // The 20-row limit across four tables of 5 rows; room again after DROP.
    let mut total = vec![1, 1, 1, 1, 2, 1, 1, 3, 1, 1, 4, 1];
    for t in 1..=4 {
        for k in 1..=5 {
            total.extend([3, t, 1, k]);
        }
    }
    total.extend([3, 4, 1, 99, 2, 1, 3, 4, 1, 99, 12, 4]);
    v.push(total);
    // SET of a uniquely indexed value, and of a key, to what it already is.
    v.push(vec![
        1, 1, 2, 7, 1, 1, 1, 3, 1, 2, 1, 5, 3, 1, 2, 2, 6, 6, 1, 1, 1, 5, 6, 1, 2, 1, 5, 5, 1, 1,
        1, 2, 1, 3, 2, 1, 4, 6, 2, 4, 0, 4, 5, 2, 4,
    ]);
    // JOIN in key order over rows inserted in another order.
    v.push(vec![
        1, 1, 2, 1, 2, 1, 3, 2, 1, 1, 3, 2, 1, 2, 3, 1, 2, 9, 1, 3, 1, 2, 3, 2, 3, 1, 2, 6, 1, 11,
        1, 1, 2,
    ]);
    // INSERT takes its m values when m is 5 or 6 (more than any table has).
    v.push(vec![
        1, 1, 4, 3, 1, 5, 1, 2, 3, 4, 5, 12, 1, 3, 1, 6, 1, 2, 3, 4, 5, 6, 12, 1,
    ]);
    // ROLLBACK undoes a SET of a value and then of the key of the same row.
    v.push(vec![
        1, 1, 2, 3, 1, 2, 1, 10, 13, 6, 1, 1, 1, 20, 6, 1, 1, 0, 3, 15, 5, 1, 1, 4, 1, 3,
    ]);
    v
}

/// A random command stream of at most `MAX_INPUT` words.
fn seeded(rng: &mut Lcg) -> Vec<u32> {
    let mut v: Vec<u32> = Vec::new();
    let mut ncols = [0u32; 5];
    let tables = 2 + rng.next(3);
    for t in 1..=tables {
        let n = 1 + rng.next(4);
        ncols[t as usize] = n;
        v.extend([1, t, n]);
    }
    let table = |rng: &mut Lcg| {
        if rng.next(12) == 0 {
            rng.next(6)
        } else {
            1 + rng.next(tables)
        }
    };
    let val = |rng: &mut Lcg| match rng.next(10) {
        0 => u32::MAX - rng.next(4),
        1 => rng.next(100),
        _ => rng.next(6),
    };
    loop {
        let op = match rng.next(40) {
            0..=13 => 3,
            14..=16 => 6,
            17..=18 => 7,
            19..=21 => 9,
            22 => 10,
            23 => 11,
            24..=25 => 5,
            26 => 4,
            27 => 12,
            28..=29 => 13,
            30 => 14,
            31 => 15,
            32 => 8,
            33 => 2,
            34 => 1,
            _ => 3,
        };
        let t = table(rng);
        let n = ncols.get(t as usize).copied().unwrap_or(0).max(1);
        let cmd: Vec<u32> = match op {
            1 => vec![1, t, 1 + rng.next(4)],
            2 => vec![2, t],
            3 => {
                let m = if rng.next(15) == 0 { rng.next(5) } else { n };
                let mut c = vec![3, t, m];
                if m > 0 {
                    c.push(rng.next(9));
                    c.extend((1..m).map(|_| val(rng)));
                }
                c
            }
            4 | 5 => vec![op, t, rng.next(9)],
            6 => vec![6, t, rng.next(9), rng.next(n + 1).min(n), val(rng)],
            7 => vec![7, t, rng.next(n + 1), rng.next(2)],
            8 => vec![8, t, rng.next(n + 1)],
            9 | 10 => {
                let lo = rng.next(5);
                let hi = if rng.next(6) == 0 {
                    u32::MAX
                } else {
                    lo + rng.next(6)
                };
                vec![op, t, rng.next(n), lo, hi]
            }
            11 => vec![11, t, rng.next(n), table(rng)],
            12 => vec![12, t],
            _ => vec![op],
        };
        if v.len() + cmd.len() > MAX_INPUT - 3 {
            // Sometimes end on a cut-off command or an unknown opcode.
            match rng.next(6) {
                0 => v.extend(&cmd[..cmd.len().min(MAX_INPUT - v.len()) - 1]),
                1 => v.push(16 + rng.next(50)),
                _ => {}
            }
            return v;
        }
        // A CREATE changes the column count later commands use.
        if op == 1 && (1..=4).contains(&t) {
            ncols[t as usize] = cmd[2];
        }
        v.extend(cmd);
    }
}

/// The visible cases, then (if `hidden`) the edge cases and 12 seeded ones.
pub fn cases(hidden: bool) -> Vec<Vec<u32>> {
    let mut out = visible();
    if hidden {
        out.extend(edge());
        let mut rng = Lcg(0x0574_72DB);
        out.extend((0..12).map(|_| seeded(&mut rng)));
    }
    out
}

use super::Mutation;

pub const MUTATIONS: &[Mutation] = &[
    Mutation {
        lang: "A",
        file: "table.onu",
        from: "index::add(db, t, col, x, v);",
        to: "index::add(db, t, col, x, k);",
        why: "changing a key leaves the old key in the indexes",
    },
    Mutation {
        lang: "A",
        file: "exec.onu",
        from: "if db.nrows[t] == schema::MAX_ROWS || schema::total_rows(db) == schema::MAX_TOTAL {",
        to: "if db.nrows[t] == schema::MAX_ROWS {",
        why: "only the per-table capacity is checked",
    },
    Mutation {
        lang: "A",
        file: "exec.onu",
        from: "index::holds(db, t, c, v, true, k)",
        to: "index::holds(db, t, c, v, false, k)",
        why: "setting a uniquely indexed value to itself is a duplicate",
    },
    Mutation {
        lang: "A",
        file: "query.onu",
        from: "s = s +% schema::value(db, t, r, c);",
        to: "s = s + schema::value(db, t, r, c);",
        why: "SUM traps on overflow instead of wrapping",
    },
    Mutation {
        lang: "rust",
        file: "table.rs",
        from: "if v != key && self.has_key(v) {",
        to: "if self.has_key(v) {",
        why: "setting a key to itself is a duplicate",
    },
    Mutation {
        lang: "rust",
        file: "exec.rs",
        from: "if tab.len() == ROWS_PER_TABLE || total == ROWS_TOTAL {",
        to: "if tab.len() == ROWS_PER_TABLE {",
        why: "only the per-table capacity is checked",
    },
    Mutation {
        lang: "rust",
        file: "query.rs",
        from: "    pairs.sort_unstable();\n",
        to: "",
        why: "JOIN pairs in row order instead of key order",
    },
    Mutation {
        lang: "python",
        file: "tables.py",
        from: "            self.delete(key)\n            row[0] = v\n            self.insert(row)",
        to: "            del self.rows[key]\n            row[0] = v\n            self.rows[v] = row",
        why: "changing a key leaves the old key in the indexes",
    },
    Mutation {
        lang: "python",
        file: "commands.py",
        from: "return [s % 2**32]",
        to: "return [s]",
        why: "SUM does not wrap around",
    },
    Mutation {
        lang: "python",
        file: "txn.py",
        from: "copy.deepcopy(db.tables)",
        to: "dict(db.tables)",
        why: "BEGIN saves a shallow copy, so ROLLBACK keeps later row changes",
    },
    Mutation {
        lang: "python",
        file: "reader.py",
        from: "args += self.take(args[1])",
        to: "args += self.take(min(args[1], 4))",
        why: "INSERT takes at most 4 values whatever its count says",
    },
    Mutation {
        lang: "ts",
        file: "tables.ts",
        from: "t.rows.set(k, row.slice());",
        to: "t.rows.set(k, row);",
        why: "BEGIN shares rows with the saved copy, so ROLLBACK keeps later SETs",
    },
    Mutation {
        lang: "ts",
        file: "commands.ts",
        from: "s = (s + row[c]) % 2 ** 32;",
        to: "s = s + row[c];",
        why: "SUM does not wrap around",
    },
    Mutation {
        lang: "ts",
        file: "index.ts",
        from: "if (this.entries[i][1] !== exceptKey) return true;",
        to: "return true;",
        why: "setting a uniquely indexed value to itself is a duplicate",
    },
];
