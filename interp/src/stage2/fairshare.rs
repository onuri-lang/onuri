//! Stage-2 build task `fairshare` (ADR-0055, shape A; `bench/stage2/shape-a/DESIGN.md`): one
//! outgoing link shared by flows of data in weighted turns, four classes served in order,
//! commands stamped with `u32` ticks and flow sizes of up to 2^40 - 1 units. The references
//! are packages of at least 6 files (`pilot/reference/fairshare/`); the naive and
//! half-measure variants are in `pilot/variants/fairshare/`.
//!
//! This is the grader's model, a port of the design's `design/fairshare_full.py`. One command
//! interpreter; the forms differ only in how the link runs from one command tick to the next
//! ([`Form`]). [`expected`] uses [`Form::Whole`], the only one that ends on the heavy cases;
//! the tests check it against the tick-by-tick form on the small cases.
//!
//! **The shape rule** (DESIGN.md, "Scale"): every case is `small`, `short-span large` or
//! `heavy` ([`shape`]), and a heavy case takes at least 10^9 turns before its last command's
//! tick, counted here exactly. [`within`] asserts it on every case.

use std::collections::VecDeque;

use crate::bench::Task;
use crate::pilot::Lcg;

use super::Mutation;

pub static TASK: Task = Task {
    name: "fairshare",
    text: include_str!("../../../pilot/tasks/fairshare.md"),
    cases,
    expected,
    trace: None,
    no_heap: false,
    contract: None,
};

/// The most input words a case has (the text's limit), and the most output words.
pub const MAX_INPUT: usize = 256;
const MAX_OUTPUT: usize = 256;
/// The most flows a case may open (error 7 past it).
const MAX_FLOWS: usize = 32;
const NONE: u32 = u32::MAX;
/// A tick no command reaches: the final run-on.
const END: u64 = u64::MAX;

/// How the link runs between two command ticks.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Form {
    /// One tick at a time (the text transcribed: `naive`).
    Tick,
    /// One turn at a time, a turn's units at once (`half`).
    Turn,
    /// Turn by turn up to the last command, whole passes in the final run-on (`drain`).
    Drain,
    /// Whole passes through the serving line at once (the efficient form).
    Whole,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum State {
    Waiting,
    Finished,
    Cancelled,
}

#[derive(Clone, Debug)]
struct Flow {
    class: usize,
    weight: u64,
    left: u64,
    sent: u64,
    state: State,
    finish: u64,
}

/// What a run of the model counts, besides its outputs.
#[derive(Clone, Debug, Default)]
pub struct Counts {
    /// Turns taken (a pass applied at once counts one turn per flow in the line).
    pub turns: u64,
    /// Turns taken up to the tick of the last command that has one.
    pub turns_before_last: u64,
    /// Passes applied at once, turns kept across a class switch, held at the end.
    pub wholes: u64,
    pub kept: u64,
    pub held_at_end: bool,
    /// The statuses of the commands, in order.
    pub statuses: Vec<u32>,
    /// The sizes of the flows opened.
    pub sizes: Vec<u64>,
}

struct Link {
    form: Form,
    now: u64,
    held: bool,
    lines: [VecDeque<usize>; 4],
    /// The flow holding each class's turn, with its budget left.
    holder: [Option<(usize, u64)>; 4],
    flows: Vec<Flow>,
    ids: Vec<u32>,
    counts: Counts,
}

impl Link {
    fn serving(&self) -> Option<usize> {
        (0..4).find(|&c| self.holder[c].is_some() || !self.lines[c].is_empty())
    }

    /// Runs every tick below `until`.
    fn run(&mut self, until: u64, whole: bool, tick: bool) {
        while self.now < until {
            if self.held {
                self.now = until;
                return;
            }
            let Some(c) = self.serving() else {
                self.now = until;
                return;
            };
            if (c + 1..4).any(|h| self.holder[h].is_some()) {
                self.counts.kept += 1;
            }
            if self.holder[c].is_none() {
                if whole {
                    self.whole(c, until);
                    if self.now >= until {
                        return;
                    }
                }
                let f = self.lines[c].pop_front().unwrap();
                self.holder[c] = Some((f, self.flows[f].weight));
                self.counts.turns += 1;
            }
            let (f, budget) = self.holder[c].unwrap();
            let s = if tick {
                1
            } else {
                budget.min(self.flows[f].left).min(until - self.now)
            };
            let fl = &mut self.flows[f];
            fl.left -= s;
            fl.sent += s;
            self.now += s;
            if fl.left == 0 {
                fl.state = State::Finished;
                fl.finish = self.now;
                self.holder[c] = None;
            } else if budget == s {
                self.holder[c] = None;
                self.lines[c].push_back(f);
            } else {
                self.holder[c] = Some((f, budget - s));
            }
        }
    }

    /// At a turn boundary of class `c`: applies every whole pass through its line in which no
    /// flow finishes and that ends by `until`.
    fn whole(&mut self, c: usize, until: u64) {
        let line = &self.lines[c];
        let total: u64 = line.iter().map(|&f| self.flows[f].weight).sum();
        let mut k = line
            .iter()
            .map(|&f| (self.flows[f].left - 1) / self.flows[f].weight)
            .min()
            .unwrap();
        if until != END {
            k = k.min((until - self.now) / total);
        }
        if k == 0 {
            return;
        }
        for &f in line {
            let fl = &mut self.flows[f];
            fl.left -= k * fl.weight;
            fl.sent += k * fl.weight;
        }
        self.now += k * total;
        self.counts.turns += k * line.len() as u64;
        self.counts.wholes += 1;
    }

    fn advance(&mut self, until: u64, last: bool) {
        match self.form {
            Form::Tick => self.run(until, false, true),
            Form::Turn => self.run(until, false, false),
            Form::Drain => self.run(until, last, false),
            Form::Whole => self.run(until, true, false),
        }
    }

    fn find(&self, id: u32) -> Option<usize> {
        self.ids.iter().position(|&i| i == id)
    }
}

/// The words of each opcode's command, the opcode and tick included.
fn length(op: u32) -> Option<usize> {
    match op {
        1 => Some(7),
        2 | 6 => Some(3),
        3 => Some(4),
        4 | 5 => Some(2),
        _ => None,
    }
}

fn wide(v: u64) -> [u32; 2] {
    [(v >> 32) as u32, v as u32]
}

/// Runs the script `input` with the link in form `form`: the outputs and the counts.
pub fn play(input: &[u32], form: Form) -> (Vec<u32>, Counts) {
    let mut l = Link {
        form,
        now: 0,
        held: false,
        lines: Default::default(),
        holder: [None; 4],
        flows: Vec::new(),
        ids: Vec::new(),
        counts: Counts::default(),
    };
    let mut out = Vec::new();
    let (mut i, mut prev) = (0, 0u32);
    while i < input.len() {
        let op = input[i];
        let Some(n) = length(op).filter(|&n| i + n <= input.len()) else {
            out.push(1);
            l.counts.statuses.push(1);
            break;
        };
        let a = &input[i..i + n];
        i += n;
        let t = a[1];
        let mark = out.len();
        if t < prev {
            out.push(2);
            l.counts.statuses.push(2);
            continue;
        }
        prev = t;
        l.advance(t as u64, false);
        l.counts.turns_before_last = l.counts.turns;
        match op {
            1 => {
                let (id, class, w, hi, lo) = (a[2], a[3], a[4], a[5], a[6]);
                if id == 0 || l.find(id).is_some() {
                    out.push(3);
                } else if class > 3 {
                    out.push(4);
                } else if w == 0 || w > 65535 {
                    out.push(5);
                } else if (hi == 0 && lo == 0) || hi > 255 {
                    out.push(6);
                } else if l.flows.len() >= MAX_FLOWS {
                    out.push(7);
                } else {
                    let size = (hi as u64) << 32 | lo as u64;
                    l.flows.push(Flow {
                        class: class as usize,
                        weight: w as u64,
                        left: size,
                        sent: 0,
                        state: State::Waiting,
                        finish: 0,
                    });
                    l.ids.push(id);
                    l.lines[class as usize].push_back(l.flows.len() - 1);
                    l.counts.sizes.push(size);
                    out.push(0);
                }
            }
            2 | 3 | 6 => match l.find(a[2]) {
                None => out.push(8),
                Some(f) if op == 6 => {
                    let fl = &l.flows[f];
                    let state = match fl.state {
                        State::Waiting => 0,
                        State::Finished => 1,
                        State::Cancelled => 2,
                    };
                    out.extend([0, state]);
                    out.extend(wide(fl.sent));
                    out.extend(wide(fl.finish));
                }
                Some(f) if l.flows[f].state != State::Waiting => out.push(9),
                Some(f) if op == 2 => {
                    let c = l.flows[f].class;
                    if l.holder[c].is_some_and(|(h, _)| h == f) {
                        l.holder[c] = None;
                    } else {
                        l.lines[c].retain(|&g| g != f);
                    }
                    l.flows[f].state = State::Cancelled;
                    out.push(0);
                    out.extend(wide(l.flows[f].sent));
                }
                Some(f) => {
                    let w = a[3];
                    if w == 0 || w > 65535 {
                        out.push(5);
                    } else {
                        l.flows[f].weight = w as u64;
                        out.push(0);
                    }
                }
            },
            4 | 5 => {
                if l.held == (op == 4) {
                    out.push(10);
                } else {
                    l.held = op == 4;
                    out.push(0);
                }
            }
            _ => unreachable!(),
        }
        l.counts.statuses.push(out[mark]);
    }
    l.advance(END, true);
    l.counts.held_at_end = l.held;
    for f in &l.flows {
        if f.state == State::Finished {
            out.extend(wide(f.finish));
        } else {
            out.extend([NONE, NONE]);
        }
    }
    (out, l.counts)
}

pub fn expected(input: &[u32]) -> Vec<u32> {
    play(input, Form::Whole).0
}

/// The three shapes of the design's case rule.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Shape {
    Small,
    ShortSpanLarge,
    Heavy,
}

const SMALL: u64 = 1_000_000;
const LARGE: u64 = 1 << 39;
/// The fewest turns a heavy case takes before its last command's tick.
pub const HEAVY_TURNS: u64 = 1_000_000_000;

/// The commands of `input` that are read whole: (opcode, the words).
fn commands(input: &[u32]) -> Vec<&[u32]> {
    let mut v = Vec::new();
    let mut i = 0;
    while let Some(n) = input.get(i).and_then(|&op| length(op)) {
        if i + n > input.len() {
            break;
        }
        v.push(&input[i..i + n]);
        i += n;
    }
    v
}

/// The shape of case `input`, or `None` if it has none of the three (DESIGN.md, "Scale").
pub fn shape(input: &[u32]) -> Option<Shape> {
    let cmds = commands(input);
    let max_tick = cmds.iter().map(|c| c[1] as u64).max().unwrap_or(0);
    let counts = play(input, Form::Whole).1;
    let sizes = &counts.sizes;
    if max_tick <= SMALL && sizes.iter().all(|&s| s <= SMALL) {
        return Some(Shape::Small);
    }
    if max_tick <= SMALL {
        let units: u64 = sizes.iter().sum();
        return (units <= SMALL || units >= LARGE).then_some(Shape::ShortSpanLarge);
    }
    let weights_ok = cmds.iter().all(|c| match c[0] {
        1 => (1..=3).contains(&c[4]),
        3 => (1..=3).contains(&c[3]),
        _ => true,
    });
    let heavy = sizes.iter().all(|&s| (LARGE..1 << 40).contains(&s))
        && weights_ok
        && !cmds.iter().any(|c| c[0] == 4 || c[0] == 5)
        && counts.turns_before_last >= HEAVY_TURNS;
    heavy.then_some(Shape::Heavy)
}

/// Whether `c` is within the text's limits and has one of the three shapes.
pub fn within(c: &[u32]) -> bool {
    c.len() <= MAX_INPUT && expected(c).len() <= MAX_OUTPUT && shape(c).is_some()
}

/// Heavy cases: the efficient references take well under a second on them, so they run
/// everywhere; the naive forms never end on them.
pub fn heavy(_c: &[u32]) -> bool {
    false
}

fn open(t: u32, id: u32, class: u32, w: u32, size: u64) -> [u32; 7] {
    [1, t, id, class, w, (size >> 32) as u32, size as u32]
}

fn visible() -> Vec<Vec<u32>> {
    vec![
        // Two flows of class 0 in weighted turns (2 and 1 units), a third one in class 1
        // that sends only while class 0 is empty; a QUERY in between.
        [
            &open(0, 1, 0, 2, 5)[..],
            &open(0, 2, 0, 1, 3),
            &open(1, 3, 1, 1, 2),
            &[6, 4, 2],
        ]
        .concat(),
        // A turn kept across a class switch: flow 1 (class 1, weight 3) holds its turn when
        // flow 2 of class 0 opens, and goes on with its budget once 2 has finished. WEIGHT
        // changes only later turns; CANCEL gives the units sent; HOLD stops the link.
        [
            &open(0, 1, 1, 3, 6)[..],
            &open(0, 7, 1, 1, 4),
            &open(2, 2, 0, 1, 2),
            &[3, 4, 1, 1],
            &[4, 6],
            &[2, 6, 7],
            &[5, 9],
        ]
        .concat(),
        // Errors in order, a tick below the last one, and a stop on an unknown opcode.
        [
            &open(5, 4, 2, 1, 3)[..],
            &open(5, 4, 0, 1, 3),
            &open(6, 5, 4, 1, 3),
            &[6, 3, 4],
            &[2, 7, 9],
            &[5, 7],
            &[6, 8, 4],
            &[9, 9],
        ]
        .concat(),
    ]
}

/// Hand-written cases, one or more for each rule of the text.
fn edge() -> Vec<Vec<u32>> {
    let big = (1u64 << 40) - 1;
    vec![
        // The empty script.
        vec![],
        // A truncated command, then nothing after it runs.
        [&open(0, 1, 0, 1, 2)[..], &[6, 1]].concat(),
        // An opcode of 0 first.
        vec![0, 0, 1, 1, 0, 1, 0, 0, 1],
        // Every OPEN error in its order: 3 (id 0 and a used id), 4, 5 (0 and 65,536), 6 (0,
        // and a high word of 256), then a good one.
        [
            &open(0, 0, 0, 1, 1)[..],
            &open(0, 1, 0, 1, 1),
            &open(0, 1, 9, 0, 0),
            &open(0, 2, 4, 0, 0),
            &open(0, 2, 3, 0, 0),
            &open(0, 2, 3, 65536, 5),
            &open(0, 2, 3, 65535, 0),
            &[1, 0, 2, 3, 1, 256, 0],
            &open(0, 2, 3, 65535, 1 << 39),
        ]
        .concat(),
        // The checks of one OPEN in order: a bad weight before a bad size, a bad class before
        // both, a used id before all three.
        [
            &[1, 1, 7, 1, 0, 0, 0][..],
            &[1, 1, 7, 0, 70000, 300, 0],
            &[1, 2, 7, 5, 0, 0, 0],
            &open(3, 7, 1, 1, 1),
            &[1, 4, 7, 9, 0, 0, 0],
            &[1, 4, 8, 2, 65536, 256, 1],
        ]
        .concat(),
        // 33 OPENs: the 33rd fails with error 7, also after a cancel (the count is of opens).
        {
            let mut v: Vec<u32> = (1..=32).flat_map(|k| open(k, k, k % 4, 1, 2)).collect();
            v.extend([2, 40, 32]);
            v.extend(open(40, 33, 0, 1, 1));
            v
        },
        // 32 flows that all finish, then one more OPEN: error 7 still (every flow opened
        // counts), and a QUERY of a finished flow.
        {
            let mut v: Vec<u32> = (1..=32)
                .flat_map(|k| open(2 * k, 100 + k, 3, 2, 1))
                .collect();
            v.extend(open(500, 1, 0, 1, 1));
            v.extend([6, 500, 132]);
            v
        },
        // Error 2 counts commands that failed with 3-10 but not one that failed with 2.
        [
            &open(10, 1, 0, 1, 50)[..],
            &[5, 20],
            &[6, 15, 1],
            &[6, 19, 1],
            &[6, 20, 1],
            &[2, 20, 3],
            &[6, 20, 1],
        ]
        .concat(),
        // WEIGHT: 8 before 9 before 5; on the flow holding its turn (later turns only).
        [
            &open(0, 1, 0, 5, 20)[..],
            &open(0, 2, 0, 2, 20),
            &[3, 2, 9, 0],
            &[3, 2, 1, 0],
            &[3, 2, 1, 70000],
            &[3, 2, 1, 1],
            &[6, 9, 1],
            &[6, 9, 2],
            &[2, 30, 2],
            &[3, 31, 2, 7],
            &[3, 31, 2, 0],
        ]
        .concat(),
        // CANCEL of the flow holding its turn: the next one in the line takes the turn.
        [
            &open(0, 1, 2, 4, 9)[..],
            &open(0, 2, 2, 3, 9),
            &[2, 2, 1],
            &[2, 2, 1],
            &[6, 4, 2],
            &[6, 4, 1],
            &[6, 30, 2],
            &[2, 31, 2],
        ]
        .concat(),
        // A turn kept across a class switch, twice, with the budget kept.
        [
            &open(0, 1, 3, 4, 10)[..],
            &open(1, 2, 2, 3, 6),
            &open(2, 3, 1, 2, 3),
            &open(3, 4, 0, 1, 2),
            &[6, 5, 1],
            &[6, 5, 2],
            &[6, 5, 3],
            &[6, 5, 4],
        ]
        .concat(),
        // HOLD and RELEASE errors; a link held at the end: its flows never finish.
        [
            &[5, 0][..],
            &open(1, 1, 0, 1, 5),
            &[4, 3],
            &[4, 4],
            &[6, 9, 1],
            &[5, 10],
            &[5, 10],
            &[4, 12],
        ]
        .concat(),
        // Several commands in one tick, a QUERY before and after the tick sends anything,
        // and a flow that finishes exactly at a command's tick.
        [
            &open(3, 1, 0, 1, 2)[..],
            &[6, 3, 1],
            &[6, 5, 1],
            &open(5, 2, 0, 2, 1),
            &[6, 5, 2],
            &[6, 6, 2],
            &[2, 6, 2],
        ]
        .concat(),
        // Idle stretches between flows.
        [
            &open(1000, 1, 1, 1, 3)[..],
            &open(900_000, 2, 0, 9, 1),
            &[6, 1_000_000, 1],
            &[6, 1_000_000, 2],
        ]
        .concat(),
        // Sizes of 2^40 - 1 with mixed weights: finish ticks far above 2^32 - 1.
        [
            &open(0, 1, 0, 65535, big)[..],
            &open(0, 2, 0, 1, big),
            &open(7, 3, 0, 300, 1 << 39),
            &open(9, 4, 1, 2, 5),
            &[6, 1_000_000, 1],
            &[3, 1_000_000, 2, 65535],
        ]
        .concat(),
        // A large flow cancelled after many units, and one held then released.
        [
            &open(0, 1, 0, 7, big)[..],
            &open(0, 2, 0, 3, 1 << 39),
            &[4, 100],
            &[5, 999_000],
            &[2, 1_000_000, 1],
            &[6, 1_000_000, 2],
        ]
        .concat(),
    ]
}

/// A small case: sizes and ticks up to 10^6 (usually far less), every command and error.
fn small(rng: &mut Lcg) -> Vec<u32> {
    let mut v: Vec<u32> = Vec::new();
    let mut t = 0u32;
    if rng.next(40) == 0 {
        // Many OPENs: the 33rd and later fail with error 7.
        for k in 0..33 + rng.next(3) {
            t += rng.next(3);
            v.extend(open(
                t,
                1 + k,
                rng.next(4),
                1 + rng.next(3),
                1 + rng.next(20) as u64,
            ));
        }
        return v;
    }
    let ids: Vec<u32> = (0..6).map(|_| 1 + rng.next(6)).collect();
    let n = 1 + rng.next(14);
    for _ in 0..n {
        if rng.next(8) != 0 {
            t += rng.next(12);
        }
        let tt = if rng.next(30) == 0 && t > 0 { t - 1 } else { t };
        let id = if rng.next(20) != 0 {
            ids[rng.next(6) as usize]
        } else {
            0
        };
        let op = if rng.next(60) == 0 {
            7 + rng.next(3)
        } else {
            [1, 1, 1, 1, 2, 3, 4, 5, 6, 6, 6][rng.next(11) as usize]
        };
        match op {
            1 => {
                let class = if rng.next(20) != 0 { rng.next(4) } else { 4 };
                let w = if rng.next(25) != 0 {
                    1 + rng.next(4)
                } else {
                    0
                };
                let size = if rng.next(25) != 0 {
                    1 + rng.next(30)
                } else {
                    0
                };
                v.extend(open(tt, id, class, w, size as u64));
            }
            2 | 6 => v.extend([op, tt, id]),
            3 => v.extend([
                3,
                tt,
                id,
                if rng.next(20) != 0 {
                    1 + rng.next(4)
                } else {
                    70000
                },
            ]),
            4 | 5 => v.extend([op, tt]),
            _ => v.extend([op, tt]),
        }
    }
    if rng.next(25) == 0 && !v.is_empty() {
        v.pop();
    }
    v
}

/// A short-span large case: command ticks up to 10^6, sizes up to 2^40 - 1 (the opened total
/// at least 2^39), weights of any size, every class, HOLD and RELEASE.
fn short_span(rng: &mut Lcg) -> Vec<u32> {
    loop {
        let mut v: Vec<u32> = Vec::new();
        let mut t = 0u32;
        let flows = 2 + rng.next(10);
        for k in 1..=flows {
            t += rng.next(2000);
            let w = match rng.next(4) {
                0 => 1 + rng.next(3),
                1 => 1 + rng.next(100),
                2 => 1 + rng.next(65535),
                _ => 1 + rng.next(9),
            };
            let size = match rng.next(3) {
                0 => 1 + rng.next(50_000) as u64,
                _ => (1u64 << 39) + ((rng.next(1 << 20) as u64) << 19) + rng.next(1 << 19) as u64,
            };
            v.extend(open(t, k, rng.next(4), w, size));
        }
        for _ in 0..rng.next(12) {
            t += rng.next(100_000);
            if t > 1_000_000 {
                break;
            }
            let id = 1 + rng.next(flows + 1);
            match rng.next(6) {
                0 => v.extend([2, t, id]),
                1 => v.extend([3, t, id, 1 + rng.next(70000)]),
                2 => v.extend([4, t]),
                3 => v.extend([5, t]),
                _ => v.extend([6, t, id]),
            }
        }
        if shape(&v) == Some(Shape::ShortSpanLarge) && expected(&v).len() <= MAX_OUTPUT {
            return v;
        }
    }
}

/// A heavy case: 32 OPENs over the whole `u32` range, sizes 2^39 to 2^40 - 1, weights 1-3,
/// classes 0 and 1, then up to `extra` QUERY, WEIGHT and CANCEL commands; asserted to take at
/// least 10^9 turns before its last command's tick.
pub fn heavy_case(rng: &mut Lcg, extra: u32) -> Vec<u32> {
    loop {
        let mut cmds: Vec<(u32, Vec<u32>)> = Vec::new();
        for k in 1..=32 {
            let size = (1u64 << 39) + ((rng.next(1 << 20) as u64) << 19) + rng.next(1 << 19) as u64;
            cmds.push((
                rng.next(u32::MAX),
                open(0, k, rng.next(2), 1 + rng.next(3), size).to_vec(),
            ));
        }
        for _ in 0..extra {
            let id = 1 + rng.next(32);
            let body = match rng.next(3) {
                0 => vec![6, 0, id],
                1 => vec![3, 0, id, 1 + rng.next(3)],
                _ => vec![2, 0, id],
            };
            cmds.push((rng.next(u32::MAX), body));
        }
        cmds.sort_by_key(|c| c.0);
        let mut v = Vec::new();
        for (t, mut body) in cmds {
            body[1] = t;
            v.extend(body);
        }
        if v.len() <= MAX_INPUT && shape(&v) == Some(Shape::Heavy) {
            return v;
        }
    }
}

pub fn cases(hidden: bool) -> Vec<Vec<u32>> {
    let mut out = visible();
    if hidden {
        out.extend(edge());
        let mut rng = Lcg(0xFA1E_5A2E);
        out.extend((0..40).map(|_| small(&mut rng)));
        out.extend((0..24).map(|_| short_span(&mut rng)));
        for _ in 0..4 {
            let extra = 4 + rng.next(5);
            out.push(heavy_case(&mut rng, extra));
        }
    }
    out
}

/// A seeded case of any shape, for the differential fuzzing (`print_fuzz_cases` in `interp/tests/stage2_fairshare.rs`).
pub fn fuzz_case(seed: u64) -> Vec<u32> {
    let mut rng = Lcg(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xF00D);
    match seed % 20 {
        0 => {
            let extra = rng.next(9);
            heavy_case(&mut rng, extra)
        }
        1..=6 => short_span(&mut rng),
        _ => small(&mut rng),
    }
}

pub const MUTATIONS: &[Mutation] = &[
    // Onuri.
    Mutation {
        lang: "A",
        file: "commands.onu",
        from: "    let f = find_active(n, id)?;\n    let w = errors::weight(w0)?;",
        to: "    let w = errors::weight(w0)?;\n    let f = find_active(n, id)?;",
        why: "WEIGHT checks the weight (5) before the flow (8, 9)",
    },
    Mutation {
        lang: "A",
        file: "classes.onu",
        from: "    if n.holder[c] == f {\n        n.holder[c] = state::NOBODY;\n        return;\n    }\n",
        to: "",
        why: "CANCEL looks for the flow only in its class's line, not holding the turn",
    },
    Mutation {
        lang: "A",
        file: "commands.onu",
        from: "    let w = errors::weight(w0)?;\n    let size = errors::size(hi, lo)?;",
        to: "    let size = errors::size(hi, lo)?;\n    let w = errors::weight(w0)?;",
        why: "OPEN checks the size (6) before the weight (5)",
    },
    Mutation {
        lang: "A",
        file: "flows.onu",
        from: "Fate::Finished(n.now)",
        to: "Fate::Finished(n.now - 1)",
        why: "a flow finishes at the tick of its last unit, not the one after",
    },
    // Rust.
    Mutation {
        lang: "rust",
        file: "commands.rs",
        from: "let f = self.find_active(id)?;\n        check_weight(weight)?;",
        to: "check_weight(weight)?;\n        let f = self.find_active(id)?;",
        why: "WEIGHT checks the weight (5) before the flow (8, 9)",
    },
    Mutation {
        lang: "rust",
        file: "class.rs",
        from: "if self.turn.is_some_and(|t| t.flow == flow) {",
        to: "if false {",
        why: "CANCEL looks for the flow only in its class's line, not holding the turn",
    },
    Mutation {
        lang: "rust",
        file: "flow.rs",
        from: "self.flows.len() >= MAX_FLOWS",
        to: "self.flows.iter().filter(|f| f.active()).count() >= MAX_FLOWS",
        why: "error 7 counts the flows still waiting, not every flow opened",
    },
    Mutation {
        lang: "rust",
        file: "link.rs",
        from: "if flow.send(n, self.now) {",
        to: "if flow.send(n, self.now - 1) {",
        why: "a flow finishes at the tick of its last unit, not the one after",
    },
    // Python.
    Mutation {
        lang: "python",
        file: "commands.py",
        from: "        if f.state != WAITING:\n            raise E.Failed(E.NOT_ACTIVE)\n        if weight == 0 or weight > MAX_WEIGHT:\n            raise E.Failed(E.BAD_WEIGHT)\n",
        to: "        if weight == 0 or weight > MAX_WEIGHT:\n            raise E.Failed(E.BAD_WEIGHT)\n        if f.state != WAITING:\n            raise E.Failed(E.NOT_ACTIVE)\n",
        why: "WEIGHT checks the weight (5) before the flow's state (9)",
    },
    Mutation {
        lang: "python",
        file: "classes.py",
        from: "if self.holder is f:\n            self.holder = None\n        else:\n            self.line.remove(f)",
        to: "if f in self.line:\n            self.line.remove(f)",
        why: "CANCEL looks for the flow only in its class's line, not holding the turn",
    },
    Mutation {
        lang: "python",
        file: "flows.py",
        from: "return len(self.all) >= MAX_FLOWS",
        to: "return sum(f.state == WAITING for f in self.all) >= MAX_FLOWS",
        why: "error 7 counts the flows still waiting, not every flow opened",
    },
    Mutation {
        lang: "python",
        file: "link.py",
        from: "f.finish = self.now",
        to: "f.finish = self.now - 1",
        why: "a flow finishes at the tick of its last unit, not the one after",
    },
    // TypeScript.
    Mutation {
        lang: "ts",
        file: "commands.ts",
        from: "    if (f.state !== WAITING) throw new E.Failed(E.NOT_ACTIVE);\n    if (weight === 0 || weight > MAX_WEIGHT) throw new E.Failed(E.BAD_WEIGHT);\n    f.weight",
        to: "    if (weight === 0 || weight > MAX_WEIGHT) throw new E.Failed(E.BAD_WEIGHT);\n    if (f.state !== WAITING) throw new E.Failed(E.NOT_ACTIVE);\n    f.weight",
        why: "WEIGHT checks the weight (5) before the flow's state (9)",
    },
    Mutation {
        lang: "ts",
        file: "classes.ts",
        from: "if (this.holder === f) this.holder = null;\n    else this.line.splice(this.line.indexOf(f), 1);",
        to: "const i = this.line.indexOf(f);\n    if (i >= 0) this.line.splice(i, 1);",
        why: "CANCEL looks for the flow only in its class's line, not holding the turn",
    },
    Mutation {
        lang: "ts",
        file: "flows.ts",
        from: "return this.all.length >= MAX_FLOWS;",
        to: "return this.all.filter((f) => f.state === WAITING).length >= MAX_FLOWS;",
        why: "error 7 counts the flows still waiting, not every flow opened",
    },
    Mutation {
        lang: "ts",
        file: "link.ts",
        from: "f.finish = this.now;",
        to: "f.finish = this.now - 1;",
        why: "a flow finishes at the tick of its last unit, not the one after",
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    /// The efficient form agrees with the tick-by-tick form on every case that is not heavy
    /// (the small and short-span cases with small totals), and with the turn-by-turn and
    /// `drain` forms on every case whose turns are few.
    #[test]
    fn the_forms_agree() {
        let mut n = 0;
        for c in cases(true).into_iter().chain((0..3000).map(fuzz_case)) {
            let (want, counts) = play(&c, Form::Whole);
            match shape(&c) {
                Some(Shape::Small) => {
                    n += 1;
                    assert_eq!(play(&c, Form::Tick).0, want, "{c:?}");
                    assert_eq!(play(&c, Form::Turn).0, want, "{c:?}");
                    assert_eq!(play(&c, Form::Drain).0, want, "{c:?}");
                }
                Some(Shape::ShortSpanLarge) => {
                    // `drain` steps turn by turn only up to the last command.
                    if counts.turns_before_last < 5_000_000 {
                        assert_eq!(play(&c, Form::Drain).0, want, "{c:?}");
                    }
                }
                Some(Shape::Heavy) => assert!(counts.turns_before_last >= HEAVY_TURNS),
                None => panic!("a case without a shape: {c:?}"),
            }
        }
        assert!(n > 2000);
    }

    #[test]
    fn every_case_is_within_the_rules() {
        let cs = cases(true);
        assert!(cs.iter().all(|c| within(c)));
        let heavy = cs.iter().filter(|c| shape(c) == Some(Shape::Heavy)).count();
        assert!(heavy >= 2);
    }
}
