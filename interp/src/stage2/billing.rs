//! Stage-2 maintenance task `billing` (ADR-0010 decision 5): metered billing over accounts,
//! rate plans with tiers, usage records, invoices and refunds. The change request adds
//! mid-period plan changes with proration and credits carried to the next invoice. The starting
//! program is in `pilot/maintenance/billing/`, the changed references in
//! `pilot/reference/billing/`.
//!
//! This is the grader's model: one function for both behaviours, `new` choosing the changed
//! one. It keeps plain lists and recomputes everything, so that it is easy to check against
//! the text.

use crate::bench::Task;
use crate::pilot::Lcg;

pub static TASK: Task = Task {
    name: "billing",
    text: include_str!("../../../pilot/tasks/billing.md"),
    cases,
    expected,
    trace: None,
    no_heap: false,
    contract: None,
};

/// The starting program's behaviour: the same text and cases, the old expected outputs.
pub static START: Task = Task {
    name: "billing.start",
    text: include_str!("../../../pilot/tasks/billing.md"),
    cases,
    expected: expected_start,
    trace: None,
    no_heap: false,
    contract: None,
};

/// The most input words a case has (the text's limit).
pub const MAX_INPUT: usize = 200;

#[derive(Clone, Copy)]
struct Plan {
    daily: u32,
    b1: u32,
    b2: u32,
    rate: [u32; 3],
}

impl Plan {
    /// The units of `u` that fall in each tier.
    fn split(&self, u: u32) -> [u32; 3] {
        let (m1, m2) = (u.min(self.b1), u.min(self.b2));
        [m1, m2 - m1, u - m2]
    }
    /// The usage charge of `u` units in milli-cents, per tier.
    fn tier_mc(&self, u: u32) -> [u32; 3] {
        let s = self.split(u);
        [0, 1, 2].map(|i| s[i] * self.rate[i])
    }
    /// The usage charge in cents, each tier's line rounded half up (the old rule, and PRICE).
    fn usage_cents(&self, u: u32) -> u32 {
        self.tier_mc(u).iter().map(|m| (m + 500) / 1000).sum()
    }
}

/// A part of the current period on one plan, from day `from` to the next part's day (or 30).
#[derive(Clone, Copy)]
struct Seg {
    plan: u32,
    from: u32,
    units: u32,
}

struct Account {
    open: bool,
    /// Never empty: one part unless the plan changed during the period.
    segs: Vec<Seg>,
    last: u32,
    records: u32,
    credit: u32,
}

impl Account {
    fn plan(&self) -> u32 {
        self.segs.last().unwrap().plan
    }
    fn units(&self) -> u32 {
        self.segs.iter().map(|s| s.units).sum()
    }
    fn new_period(&mut self) {
        let plan = self.plan();
        self.segs = vec![Seg {
            plan,
            from: 0,
            units: 0,
        }];
        self.last = 0;
        self.records = 0;
    }
}

struct Invoice {
    account: u32,
    total: u32,
    refunded: u32,
    /// Credit used when it was issued (always 0 in the old behaviour).
    applied: u32,
}

#[derive(Default)]
struct State {
    plans: [Option<Plan>; 5],
    accounts: [Option<Account>; 9],
    invoices: Vec<Invoice>,
}

impl State {
    fn plan(&self, p: u32) -> Result<Plan, u32> {
        if !(1..=4).contains(&p) {
            return Err(1);
        }
        self.plans[p as usize].ok_or(4)
    }
    /// Errors 2, 5, 6 for account `a`.
    fn account(&self, a: u32) -> Result<&Account, u32> {
        if !(1..=8).contains(&a) {
            return Err(2);
        }
        let acc = self.accounts[a as usize].as_ref().ok_or(5u32)?;
        if !acc.open {
            return Err(6);
        }
        Ok(acc)
    }
    fn account_mut(&mut self, a: u32) -> &mut Account {
        self.accounts[a as usize].as_mut().unwrap()
    }
    fn invoice(&self, i: u32) -> Result<&Invoice, u32> {
        if i == 0 || i as usize > self.invoices.len() {
            return Err(12);
        }
        Ok(&self.invoices[i as usize - 1])
    }
    /// What the current period of `a` costs, in cents, before credit.
    fn amount(&self, acc: &Account, new: bool) -> u32 {
        if !new || acc.segs.len() == 1 {
            let p = self.plans[acc.plan() as usize].unwrap();
            return p.daily * 30 + p.usage_cents(acc.units());
        }
        let mut mc = 0;
        for (k, s) in acc.segs.iter().enumerate() {
            let p = self.plans[s.plan as usize].unwrap();
            let to = acc.segs.get(k + 1).map_or(30, |n| n.from);
            mc += p.daily * (to - s.from) * 1000 + p.tier_mc(s.units).iter().sum::<u32>();
        }
        (mc + 500) / 1000
    }
    /// Records a refund (cash or credit note) of `amt` on invoice `i`; when it empties the
    /// invoice, the credit the invoice used goes back to its account (new behaviour).
    fn refund(&mut self, i: u32, amt: u32, new: bool) {
        let inv = &mut self.invoices[i as usize - 1];
        inv.refunded += amt;
        if new && inv.refunded == inv.total {
            let (a, back) = (inv.account, inv.applied);
            self.accounts[a as usize].as_mut().unwrap().credit += back;
        }
    }
}

/// Operand words of each opcode; `None` if the opcode is unknown.
fn arity(op: u32, new: bool) -> Option<usize> {
    Some(match op {
        1 => 7,
        2 => 2,
        3 => 1,
        4 => 3,
        5 | 6 => 1,
        7 => 2,
        8 | 9 => 1,
        10 => 2,
        11 => 1,
        12 if new => 3,
        13 if new => 2,
        _ => return None,
    })
}

fn run(s: &mut State, op: u32, x: &[u32], new: bool) -> Result<Vec<u32>, u32> {
    let mut out = Vec::new();
    match op {
        // PLAN p daily b1 b2 r1 r2 r3
        1 => {
            let p = x[0];
            if !(1..=4).contains(&p) {
                return Err(1);
            }
            let used =
                s.accounts.iter().flatten().any(|a| {
                    a.open && (a.plan() == p || (new && a.segs.iter().any(|g| g.plan == p)))
                });
            if used {
                return Err(10);
            }
            if x[1] > 10000 || x[2] > x[3] || x[4..7].iter().any(|&r| r > 10000) {
                return Err(7);
            }
            s.plans[p as usize] = Some(Plan {
                daily: x[1],
                b1: x[2],
                b2: x[3],
                rate: [x[4], x[5], x[6]],
            });
        }
        // OPEN a p
        2 => {
            let a = x[0];
            if !(1..=8).contains(&a) {
                return Err(2);
            }
            if s.accounts[a as usize].is_some() {
                return Err(3);
            }
            s.plan(x[1])?;
            s.accounts[a as usize] = Some(Account {
                open: true,
                segs: vec![Seg {
                    plan: x[1],
                    from: 0,
                    units: 0,
                }],
                last: 0,
                records: 0,
                credit: 0,
            });
        }
        // CLOSE a
        3 => {
            if s.account(x[0])?.records > 0 {
                return Err(11);
            }
            s.account_mut(x[0]).open = false;
        }
        // USE a day units
        4 => {
            let acc = s.account(x[0])?;
            let (day, units) = (x[1], x[2]);
            if units == 0 || units > 1000 {
                return Err(7);
            }
            if day >= 30 || day < acc.last {
                return Err(8);
            }
            if acc.records == 12 {
                return Err(9);
            }
            let acc = s.account_mut(x[0]);
            acc.last = day;
            acc.records += 1;
            acc.segs.last_mut().unwrap().units += units;
            out.push(acc.units());
        }
        // QUOTE a
        5 => {
            let acc = s.account(x[0])?;
            let t = s.amount(acc, new);
            out.push(t - t.min(acc.credit));
        }
        // BILL a
        6 => {
            let acc = s.account(x[0])?;
            if s.invoices.len() == 24 {
                return Err(9);
            }
            let t = s.amount(acc, new);
            let applied = t.min(acc.credit);
            let acc = s.account_mut(x[0]);
            acc.credit -= applied;
            acc.new_period();
            s.invoices.push(Invoice {
                account: x[0],
                total: t - applied,
                refunded: 0,
                applied,
            });
            out.extend([s.invoices.len() as u32, t - applied]);
        }
        // REFUND i amount, CREDIT i amount
        7 | 13 => {
            let inv = s.invoice(x[0])?;
            if op == 13 && !s.accounts[inv.account as usize].as_ref().unwrap().open {
                return Err(6);
            }
            if x[1] == 0 {
                return Err(7);
            }
            if x[1] > inv.total - inv.refunded {
                return Err(13);
            }
            let a = inv.account;
            if op == 13 {
                s.account_mut(a).credit += x[1];
            }
            s.refund(x[0], x[1], new);
            let inv = &s.invoices[x[0] as usize - 1];
            if op == 7 {
                out.push(inv.total - inv.refunded);
            } else {
                out.push(s.accounts[a as usize].as_ref().unwrap().credit);
            }
        }
        // INVOICE i
        8 => {
            let inv = s.invoice(x[0])?;
            out.extend([inv.account, inv.total, inv.refunded]);
        }
        // ACCOUNT a
        9 => {
            let acc = s.account(x[0])?;
            let mine = s.invoices.iter().filter(|i| i.account == x[0]);
            out.extend([
                acc.plan(),
                acc.records,
                acc.units(),
                mine.clone().count() as u32,
                mine.map(|i| i.total).sum(),
            ]);
        }
        // PRICE p units
        10 => {
            let p = s.plan(x[0])?;
            if x[1] > 12000 {
                return Err(7);
            }
            out.push(p.usage_cents(x[1]));
        }
        // STATEMENT a
        11 => {
            s.account(x[0])?;
            let mine: Vec<(usize, &Invoice)> = s
                .invoices
                .iter()
                .enumerate()
                .filter(|(_, i)| i.account == x[0])
                .collect();
            out.push(mine.len() as u32);
            for (k, i) in mine.iter().rev().take(3) {
                out.extend([*k as u32 + 1, i.total - i.refunded]);
            }
        }
        // CHANGE a p day
        12 => {
            let acc = s.account(x[0])?;
            s.plan(x[1])?;
            if x[1] == acc.plan() {
                return Err(7);
            }
            if x[2] >= 30 || x[2] < acc.last {
                return Err(8);
            }
            if acc.records == 12 {
                return Err(9);
            }
            let acc = s.account_mut(x[0]);
            acc.last = x[2];
            acc.records += 1;
            acc.segs.push(Seg {
                plan: x[1],
                from: x[2],
                units: 0,
            });
        }
        _ => unreachable!(),
    }
    Ok(out)
}

fn behaviour(input: &[u32], new: bool) -> Vec<u32> {
    let (mut s, mut out) = (State::default(), Vec::new());
    let mut pos = 0;
    while pos < input.len() {
        let Some(n) = arity(input[pos], new) else {
            out.push(15);
            break;
        };
        if pos + 1 + n > input.len() {
            out.push(14);
            break;
        }
        match run(&mut s, input[pos], &input[pos + 1..pos + 1 + n], new) {
            Ok(r) => {
                out.push(0);
                out.extend(r);
            }
            Err(e) => out.push(e),
        }
        pos += 1 + n;
    }
    out.push(s.invoices.len() as u32);
    for (a, acc) in s.accounts.iter().enumerate() {
        if let Some(acc) = acc {
            let mine = s.invoices.iter().filter(|i| i.account == a as u32);
            out.extend([
                a as u32,
                acc.open as u32,
                acc.plan(),
                mine.clone().count() as u32,
                mine.clone().map(|i| i.total).sum(),
                mine.map(|i| i.refunded).sum(),
            ]);
        }
    }
    out
}

/// The changed program's outputs.
pub fn expected(input: &[u32]) -> Vec<u32> {
    behaviour(input, true)
}

/// The starting program's outputs.
pub fn expected_start(input: &[u32]) -> Vec<u32> {
    behaviour(input, false)
}

/// Whether a case is within the text's limits.
pub fn within(c: &[u32]) -> bool {
    c.len() <= MAX_INPUT
}

/// Plan 1 and plan 2 of the examples: `PLAN p daily b1 b2 r1 r2 r3`.
const PLAN1: [u32; 8] = [1, 1, 100, 50, 1000, 1250, 750, 125];
const PLAN2: [u32; 8] = [1, 2, 50, 200, 2000, 900, 450, 225];

fn with_plans(rest: &[u32]) -> Vec<u32> {
    [&PLAN1[..], &PLAN2[..], rest].concat()
}

/// The visible cases: the text's examples. The first shows the change, the second is a
/// regression case.
fn visible() -> Vec<Vec<u32>> {
    vec![
        // A change to plan 2 on day 10: the period is prorated and rounded once.
        with_plans(&[
            2, 1, 1, 4, 1, 3, 150, 12, 1, 2, 10, 4, 1, 12, 210, 5, 1, 6, 1, 9, 1,
        ]),
        // The old behaviour: per-line rounding, a refund, a statement, a price.
        with_plans(&[
            2, 2, 1, 4, 2, 0, 101, 4, 2, 5, 3, 5, 2, 6, 2, 7, 1, 500, 4, 2, 2, 7, 6, 2, 11, 2, 10,
            1, 1010,
        ]),
        // Credits: a credit note, carried into the next invoice, back after a refund empties it.
        vec![
            1, 1, 10, 0, 0, 0, 0, 0, 2, 1, 1, 6, 1, 13, 1, 200, 6, 1, 8, 2, 7, 2, 100, 5, 1, 6, 1,
            8, 2,
        ],
        // Errors, then an unknown opcode stops the program.
        with_plans(&[
            2, 9, 1, 2, 1, 3, 2, 1, 1, 2, 2, 5, 1, 1, 0, 0, 0, 0, 0, 0, 4, 1, 30, 5, 4, 1, 3, 0, 4,
            1, 3, 5, 4, 1, 2, 5, 3, 1, 7, 1, 5, 99, 9, 1,
        ]),
    ]
}

/// Hand-written cases: the new rules, then the old rules the change must keep.
fn edge() -> Vec<Vec<u32>> {
    let mut v = vec![
        vec![],
        // CHANGE checks in order: 2, 5, 6, 1, 4, 7 (same plan), 8, then success on day 0.
        with_plans(&[
            2, 1, 1, 2, 2, 1, 3, 2, 12, 0, 2, 5, 12, 3, 2, 5, 12, 2, 1, 5, 12, 1, 5, 5, 12, 1, 3,
            5, 12, 1, 1, 5, 12, 1, 2, 30, 12, 1, 2, 0, 6, 1, 8, 1,
        ]),
        // A change is a record: CLOSE is pending, ACCOUNT counts it, a later USE may not go
        // back before its day, and 12 records fill the period.
        with_plans(&[
            2, 1, 1, 4, 1, 2, 5, 12, 1, 2, 9, 9, 1, 3, 1, 4, 1, 8, 5, 4, 1, 9, 5, 12, 1, 1, 9, 12,
            1, 2, 9, 4, 1, 9, 1, 4, 1, 10, 1, 4, 1, 11, 1, 4, 1, 12, 1, 12, 1, 1, 13, 4, 1, 14, 1,
            4, 1, 15, 1, 12, 1, 2, 16, 4, 1, 17, 1, 12, 1, 2, 14, 9, 1, 6, 1, 3, 1,
        ]),
        // Each part prices its units from the first tier of its own plan, and the invoice is
        // rounded once: 3 parts, back to plan 1.
        with_plans(&[
            2, 3, 1, 4, 3, 1, 150, 12, 3, 2, 5, 4, 3, 6, 250, 12, 3, 1, 20, 4, 3, 25, 150, 5, 3, 6,
            3, 8, 1,
        ]),
        // Two accounts: the one that changes plan is prorated, the other keeps per-line
        // rounding on the same usage.
        with_plans(&[
            2, 1, 1, 2, 2, 1, 4, 1, 0, 101, 4, 2, 0, 101, 4, 1, 1, 230, 4, 2, 1, 230, 12, 1, 2, 29,
            6, 1, 6, 2, 12, 2, 2, 0, 4, 2, 0, 230, 5, 2, 6, 2,
        ]),
        // A plan used earlier in the period is still in use: PLAN may not redefine it until
        // the invoice; after it, it may.
        with_plans(&[
            2, 1, 1, 4, 1, 1, 500, 12, 1, 2, 15, 1, 1, 1, 0, 0, 0, 0, 0, 1, 3, 7, 0, 0, 0, 0, 0,
            12, 1, 3, 20, 5, 1, 6, 1, 1, 1, 1, 0, 0, 0, 0, 0, 1, 2, 1, 0, 0, 0, 0, 0, 1, 3, 1, 0,
            0, 0, 0, 0,
        ]),
        // Credit larger than an invoice: the rest is carried to the next ones, and only the
        // account's own invoices use it.
        vec![
            1, 1, 10, 0, 0, 0, 0, 0, 2, 1, 1, 2, 2, 1, 6, 1, 6, 2, 7, 1, 1, 13, 1, 299, 6, 2, 5, 1,
            6, 1, 5, 1, 6, 1, 6, 1, 11, 1, 8, 3, 9, 1,
        ],
        // 550 of credit: one invoice of 300 is fully paid by it (and cannot be refunded),
        // the 250 left go to the next invoice.
        vec![
            1, 1, 10, 0, 0, 0, 0, 0, 2, 1, 1, 2, 2, 1, 6, 1, 6, 1, 6, 2, 13, 1, 300, 13, 2, 250, 6,
            2, 5, 1, 6, 1, 7, 5, 1, 5, 1, 6, 1, 11, 1, 8, 5, 9, 1,
        ],
        // CREDIT checks: 12, 6 (closed account), 7, 13; an invoice fully paid by credit
        // cannot be refunded.
        vec![
            1, 1, 10, 0, 0, 0, 0, 0, 2, 1, 1, 2, 2, 1, 6, 1, 6, 2, 13, 0, 5, 13, 3, 5, 13, 1, 0,
            13, 1, 301, 13, 1, 300, 3, 2, 13, 2, 0, 13, 2, 999, 6, 1, 7, 3, 1, 13, 3, 1, 8, 3, 5,
            1,
        ],
        // A refund that empties an invoice gives back its credit; a partial one does not; a
        // credit note that empties it gives back both.
        vec![
            1, 1, 10, 0, 0, 0, 0, 0, 2, 1, 1, 6, 1, 13, 1, 250, 6, 1, 7, 2, 40, 5, 1, 7, 2, 10, 5,
            1, 6, 1, 13, 3, 50, 5, 1, 6, 1, 8, 4, 11, 1,
        ],
        // Credit is applied after the prorated total is rounded.
        with_plans(&[
            2, 1, 1, 6, 1, 13, 1, 1001, 4, 1, 0, 3, 12, 1, 2, 3, 4, 1, 3, 3, 5, 1, 6, 1, 5, 1,
        ]),
        // Old rules: every error of OPEN, PLAN and PRICE in order; a closed account's number
        // stays taken and its plan is free again.
        vec![
            2, 1, 1, 2, 0, 1, 2, 9, 1, 1, 0, 1, 1, 1, 1, 1, 1, 1, 5, 1, 1, 1, 1, 1, 1, 1, 1, 10001,
            0, 0, 0, 0, 0, 1, 1, 0, 5, 4, 0, 0, 0, 1, 1, 0, 0, 0, 10001, 0, 0, 1, 1, 0, 0, 0, 0, 0,
            10001, 1, 1, 10000, 4, 4, 10000, 10000, 10000, 2, 1, 5, 2, 1, 2, 2, 1, 1, 2, 1, 1, 3,
            1, 2, 1, 1, 9, 1, 4, 1, 0, 5, 5, 1, 6, 1, 11, 1, 3, 1, 9, 2, 10, 0, 1, 10, 3, 1, 10, 1,
            12001, 10, 1, 12000, 1, 1, 0, 0, 0, 0, 0, 0, 8, 0, 8, 1,
        ],
        // Old rules: per-line rounding of every tier (2.5 + 0.5 is 4, not 3), base fee without
        // usage, BILL starts a new period on the same plan.
        with_plans(&[
            1, 3, 0, 2, 4, 1250, 250, 1200, 2, 3, 3, 4, 3, 0, 4, 5, 3, 10, 3, 4, 10, 3, 5, 6, 3, 2,
            1, 2, 5, 1, 4, 1, 0, 1, 4, 1, 0, 2, 4, 1, 29, 1997, 5, 1, 6, 1, 9, 1, 4, 1, 0, 3, 6, 1,
            10, 2, 2001, 10, 2, 1999, 10, 1, 1, 10, 1, 3,
        ]),
        // Old rules: USE checks 7 before 8 before 9, the 12-record limit, CLOSE and reopen.
        with_plans(&[
            2, 1, 1, 4, 1, 30, 0, 4, 1, 30, 1001, 4, 1, 30, 1000, 4, 1, 3, 1, 4, 1, 2, 1, 4, 1, 3,
            1, 4, 1, 3, 1, 4, 1, 3, 1, 4, 1, 3, 1, 4, 1, 3, 1, 4, 1, 3, 1, 4, 1, 3, 1, 4, 1, 3, 1,
            4, 1, 3, 1, 4, 1, 29, 1, 4, 1, 29, 1, 9, 1, 3, 1, 6, 1, 3, 1, 4, 1, 0, 1, 2, 1, 2, 9,
            1,
        ]),
        // Old rules: refunds until an invoice is empty, statements of the last 3 invoices.
        vec![
            1, 4, 7, 0, 0, 0, 0, 0, 2, 5, 4, 6, 5, 6, 5, 6, 5, 6, 5, 7, 2, 0, 7, 2, 211, 7, 2, 200,
            7, 2, 10, 7, 2, 1, 7, 5, 1, 7, 0, 1, 8, 2, 8, 5, 11, 5, 9, 5,
        ],
        // Old rules: a truncated command stops the program.
        with_plans(&[2, 1, 1, 4, 1, 3]),
        vec![4294967295],
    ];
    // Old rules: the 24-invoice limit.
    let mut full = vec![1, 1, 1, 0, 0, 0, 0, 0, 2, 1, 1, 2, 2, 1];
    for k in 0..25 {
        full.extend([6, 1 + k % 2]);
    }
    full.extend([11, 1, 8, 24]);
    v.push(full);
    // New rules: a change in a period of the 24-invoice run keeps its proration.
    let mut many = with_plans(&[2, 1, 1, 2, 2, 2]);
    for k in 0..10 {
        many.extend([
            12,
            1 + k % 2,
            2 - k % 2,
            3 * k,
            4,
            1 + k % 2,
            3 * k + 1,
            77 + k,
        ]);
        many.extend([6, 1 + k % 2]);
    }
    v.push(many);
    // Credit left over is carried over several invoices: 3700 of credit, then bills of 3000.
    v.push(with_plans(&[
        2, 1, 1, 4, 1, 0, 1000, 6, 1, 13, 1, 3700, 6, 1, 6, 1, 9, 1,
    ]));
    // A plan change is the 12th record; a second change finds the period full.
    let mut twelfth = with_plans(&[2, 2, 1]);
    for _ in 0..11 {
        twelfth.extend([4, 2, 0, 1]);
    }
    twelfth.extend([12, 2, 2, 0, 12, 2, 1, 1, 9, 2]);
    v.push(twelfth);
    for c in &v {
        assert!(c.len() <= MAX_INPUT);
    }
    v
}

/// A random command stream of at most `MAX_INPUT` words; with `changes`, it uses CHANGE and
/// CREDIT, otherwise it is a regression case.
fn seeded(rng: &mut Lcg, changes: bool) -> Vec<u32> {
    let mut v: Vec<u32> = Vec::new();
    let rate = |rng: &mut Lcg| match rng.next(5) {
        0 => 0,
        1 => 10000 - rng.next(3),
        _ => rng.next(2000),
    };
    for p in 1..=2 + rng.next(3) {
        let b1 = rng.next(300);
        v.extend([1, p, rng.next(200), b1, b1 + rng.next(800)]);
        for _ in 0..3 {
            v.push(rate(rng));
        }
    }
    let accounts = 2 + rng.next(3);
    for a in 1..=accounts {
        v.extend([2, a, 1 + rng.next(2)]);
    }
    let mut days = [0u32; 9];
    let acct = |rng: &mut Lcg| {
        if rng.next(15) == 0 {
            rng.next(10)
        } else {
            1 + rng.next(accounts)
        }
    };
    loop {
        let a = acct(rng);
        let day = |rng: &mut Lcg, days: &mut [u32; 9]| {
            let i = (a as usize).min(8);
            let d = if rng.next(10) == 0 {
                rng.next(32)
            } else {
                (days[i] + rng.next(4)).min(29)
            };
            days[i] = days[i].max(d.min(29));
            d
        };
        let cmd: Vec<u32> = match rng.next(40) {
            0..=11 => {
                let u = match rng.next(8) {
                    0 => 1001 - rng.next(3),
                    1 => 0,
                    _ => 1 + rng.next(400),
                };
                vec![4, a, day(rng, &mut days), u]
            }
            12..=17 if changes => vec![12, a, 1 + rng.next(4), day(rng, &mut days)],
            18..=22 => {
                days[(a as usize).min(8)] = 0;
                vec![6, a]
            }
            23..=24 => vec![5, a],
            25..=27 if changes => vec![13, rng.next(6), rng.next(400)],
            28..=30 => vec![7, rng.next(6), rng.next(400)],
            31 => vec![8, rng.next(6)],
            32 => vec![9, a],
            33 => vec![11, a],
            34 => vec![10, rng.next(5), rng.next(3000)],
            35 => vec![3, a],
            36 => {
                let b1 = rng.next(300);
                let mut c = vec![1, 1 + rng.next(4), rng.next(200), b1, b1 + rng.next(500)];
                c.extend((0..3).map(|_| rate(rng)));
                c
            }
            _ => vec![2, acct(rng), 1 + rng.next(4)],
        };
        if v.len() + cmd.len() > MAX_INPUT - 4 {
            match rng.next(5) {
                0 => v.extend(&cmd[..cmd.len() - 1]),
                1 => v.push(14 + rng.next(9)),
                _ => {}
            }
            return v;
        }
        v.extend(cmd);
    }
}

/// The visible cases, then (if `hidden`) the edge cases and 14 seeded ones (every third one
/// without the new commands).
pub fn cases(hidden: bool) -> Vec<Vec<u32>> {
    let mut out = visible();
    if hidden {
        out.extend(edge());
        let mut rng = Lcg(0xB111_1A6E);
        out.extend((0..14).map(|k| seeded(&mut rng, k % 3 != 0)));
    }
    out
}

use super::Mutation;

pub const MUTATIONS: &[Mutation] = &[
    Mutation {
        lang: "A",
        file: "invoices.onu",
        from: "        mc += plans::line(ps, p, n, t);",
        to: "        mc += plans::round_cents(plans::line(ps, p, n, t)) * 1000;",
        why: "a prorated period rounds each tier line, as the old code does",
    },
    Mutation {
        lang: "A",
        file: "refunds.onu",
        from: "        return lg.credit_used[i];",
        to: "        return 0;",
        why: "the credit an emptied invoice used is lost",
    },
    Mutation {
        lang: "A",
        file: "accounts.onu",
        from: "    return ac.plan[a] == p || usage::touches_plan(us, a, p);",
        to: "    return ac.plan[a] == p;",
        why: "a plan an earlier part of the period is on may be redefined",
    },
    Mutation {
        lang: "A",
        file: "commands.onu",
        from: "    put(o, amount - min(b.accounts.credit[a], amount));",
        to: "    put(o, amount);",
        why: "QUOTE ignores the credit BILL will use",
    },
    Mutation {
        lang: "rust",
        file: "invoices.rs",
        from: "        millicents += plan.lines(part.units).iter().sum::<u32>();",
        to: "        millicents += plan.usage_charge(part.units) * 1000;",
        why: "a prorated period rounds each tier line, as the old code does",
    },
    Mutation {
        lang: "rust",
        file: "invoices.rs",
        from: "    if account.period.has_changes() {\n        return prorated_amount(&account.period, plans);\n    }\n",
        to: "    return prorated_amount(&account.period, plans);\n",
        why: "every period is rounded once, so unchanged accounts lose per-line rounding",
    },
    Mutation {
        lang: "rust",
        file: "commands.rs",
        from: "    acc.credit -= used;",
        to: "    acc.credit = 0;",
        why: "credit left over after an invoice is not carried to the next one",
    },
    Mutation {
        lang: "rust",
        file: "refunds.rs",
        from: "    if inv.refunded == inv.total {",
        to: "    if amount > 0 {",
        why: "every refund gives back the invoice's credit, not only one that empties it",
    },
    Mutation {
        lang: "python",
        file: "invoices.py",
        from: "        millicents += sum(plan.lines(part.units))",
        to: "        millicents += plan.usage_charge(part.units) * 1000",
        why: "a prorated period rounds each tier line, as the old code does",
    },
    Mutation {
        lang: "python",
        file: "invoices.py",
        from: "    if account.period.has_changes():\n        return prorated_amount(account.period, plans)\n",
        to: "    return prorated_amount(account.period, plans)\n",
        why: "every period is rounded once, so unchanged accounts lose per-line rounding",
    },
    Mutation {
        lang: "python",
        file: "refunds.py",
        from: "        accounts.lookup(inv.account).credit += inv.credit_used",
        to: "        pass",
        why: "the credit an emptied invoice used is lost",
    },
    Mutation {
        lang: "python",
        file: "accounts.py",
        from: "return self.plan == p or any(part.plan == p for part in self.period.parts())",
        to: "return self.plan == p",
        why: "a plan an earlier part of the period is on may be redefined",
    },
    Mutation {
        lang: "ts",
        file: "invoices.ts",
        from: "    for (const line of plan.lines(part.units)) millicents += line;",
        to: "    millicents += plan.usageCharge(part.units) * 1000;",
        why: "a prorated period rounds each tier line, as the old code does",
    },
    Mutation {
        lang: "ts",
        file: "refunds.ts",
        from: "  if (inv.refunded === inv.total) accounts.lookup(inv.account).credit += inv.creditUsed;",
        to: "",
        why: "the credit an emptied invoice used is lost",
    },
    Mutation {
        lang: "ts",
        file: "commands.ts",
        from: "  acc.period.checkRoom();\n  acc.changePlan(day, p);",
        to: "  acc.changePlan(day, p);",
        why: "a plan change does not count toward the 12 records of a period",
    },
    Mutation {
        lang: "ts",
        file: "usage.ts",
        from: "      else parts[parts.length - 1].units += r.units;",
        to: "      else parts[0].units += r.units;",
        why: "all the period's units are priced on the plan it started on",
    },
];
