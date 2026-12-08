//! Stage-2 build task `sched` (ADR-0010 decision 5): a scheduler simulation on one CPU. Up to
//! 8 tasks with priorities run one at a time; they sleep, take mutexes with transitive
//! priority inheritance, wait on counting semaphores and share the CPU in time slices. A lock
//! that would close a cycle is refused and the cycle reported. Every scheduling event is one
//! log word. The references are packages of at least 4 files (`pilot/reference/sched/`).
//!
//! This is the grader's model: short on purpose (effective priorities are recomputed from
//! scratch, queues are found by scanning), so that it is easy to check against the text.

use crate::bench::Task;
use crate::pilot::Lcg;

pub static TASK: Task = Task {
    name: "sched",
    text: include_str!("../../../pilot/tasks/sched.md"),
    cases,
    expected,
    trace: None,
    no_heap: false,
    contract: None,
};

/// The most input words a case has (the text's limit).
pub const MAX_INPUT: usize = 150;
/// The most output words a case may give (the runtimes' limit is 256).
const MAX_OUTPUT: usize = 250;

/// Ticks a task runs before it gives the CPU to a ready task of equal priority.
const SLICE: u32 = 4;

const RUN: u32 = 100;
const WAKE: u32 = 200;
const BLOCK: u32 = 300;
const PRIO: u32 = 400;
const IDLE: u32 = 500;

#[derive(Clone, Copy, PartialEq, Default, Debug)]
enum St {
    #[default]
    Free,
    Ready,
    Running,
    Sleeping,
    /// Waits for mutex `m` (1-4).
    Mutex(usize),
    /// Waits for semaphore `s` (1-4).
    Sem(usize),
}

#[derive(Clone, Copy, Default)]
struct T {
    st: St,
    base: u32,
    /// The effective priority last logged.
    shown: u32,
    /// Place in the ready line (smaller goes first among equal priorities).
    place: u32,
    /// The tick a sleeping task wakes at.
    wake: u32,
    /// When it started waiting for a mutex or a semaphore (smaller goes first).
    since: u32,
}

#[derive(Clone)]
struct Sim {
    t: [T; 9],
    /// The running task, 0 if the CPU is idle.
    cur: usize,
    /// Ticks the running task has run since it last started running.
    used: u32,
    owner: [usize; 5],
    sem: [Option<u32>; 5],
    front: u32,
    back: u32,
    waits: u32,
    time: u32,
    /// Context switches (RUN words), priority changes (PRIO words), refused locks.
    switches: u32,
    changes: u32,
    deadlocks: u32,
    log: Vec<u32>,
}

impl Default for Sim {
    fn default() -> Self {
        Sim {
            t: [T::default(); 9],
            cur: 0,
            used: 0,
            owner: [0; 5],
            sem: [None; 5],
            front: 1_000_000,
            back: 1_000_000,
            waits: 0,
            time: 0,
            switches: 0,
            changes: 0,
            deadlocks: 0,
            log: Vec::new(),
        }
    }
}

impl Sim {
    /// The base priority, raised to that of every task waiting (directly or through a chain
    /// of owners) for a mutex the task holds.
    fn eff(&self, t: usize) -> u32 {
        let mut e = self.t[t].base;
        for m in 1..=4 {
            if self.owner[m] == t {
                for w in 1..=8 {
                    if self.t[w].st == St::Mutex(m) {
                        e = e.max(self.eff(w));
                    }
                }
            }
        }
        e
    }

    /// The task that goes first among those in state `st`, ordered by `key` (smaller first).
    fn first(&self, st: St, key: impl Fn(&T) -> u32) -> Option<usize> {
        (1..=8)
            .filter(|&w| self.t[w].st == st)
            .min_by_key(|&w| (u32::MAX - self.eff(w), key(&self.t[w])))
    }

    fn ready_first(&self) -> Option<usize> {
        self.first(St::Ready, |t| t.place)
    }

    fn put_back(&mut self, t: usize) {
        self.back += 1;
        self.t[t].st = St::Ready;
        self.t[t].place = self.back;
    }

    fn put_front(&mut self, t: usize) {
        self.front -= 1;
        self.t[t].st = St::Ready;
        self.t[t].place = self.front;
    }

    fn wait(&mut self, t: usize, st: St, x: usize) {
        self.waits += 1;
        self.t[t].st = st;
        self.t[t].since = self.waits;
        self.log.push(BLOCK + 10 * t as u32 + x as u32);
        self.cur = 0;
    }

    fn wake(&mut self, t: usize) {
        self.log.push(WAKE + t as u32);
        self.put_back(t);
    }

    /// Mutex `m` is let go by its owner: the first waiter takes it, or it becomes free.
    fn release(&mut self, m: usize) {
        match self.first(St::Mutex(m), |t| t.since) {
            Some(w) => {
                self.owner[m] = w;
                self.wake(w);
            }
            None => self.owner[m] = 0,
        }
    }

    fn start(&mut self, t: usize) {
        self.t[t].st = St::Running;
        self.cur = t;
        self.used = 0;
        self.switches += 1;
        self.log.push(RUN + t as u32);
    }

    /// The end of every step: log changed effective priorities, then decide who runs.
    fn settle(&mut self, busy: bool, tick: bool) {
        for t in 1..=8 {
            if self.t[t].st != St::Free {
                let e = self.eff(t);
                if e != self.t[t].shown {
                    self.t[t].shown = e;
                    self.changes += 1;
                    self.log.push(PRIO + 10 * t as u32 + e);
                }
            }
        }
        let Some(h) = self.ready_first() else {
            if busy && self.cur == 0 {
                self.log.push(IDLE);
            }
            return;
        };
        let r = self.cur;
        if r == 0 {
            self.start(h);
        } else if self.eff(h) > self.eff(r) {
            self.put_front(r);
            self.start(h);
        } else if tick && self.used >= SLICE && self.eff(h) == self.eff(r) {
            self.put_back(r);
            self.start(h);
        }
    }

    fn running(&self) -> Result<usize, u32> {
        if self.cur == 0 { Err(5) } else { Ok(self.cur) }
    }

    /// Runs one command; its results after the log, or its status.
    fn run(&mut self, op: u32, a: &[u32]) -> Result<Vec<u32>, (u32, Vec<u32>)> {
        let fail = |code| Err((code, vec![]));
        let busy = self.cur != 0;
        let task = |x: u32| {
            if (1..=8).contains(&x) {
                Ok(x as usize)
            } else {
                Err((1, vec![]))
            }
        };
        let one4 = |x: u32| {
            if (1..=4).contains(&x) {
                Ok(x as usize)
            } else {
                Err((4, vec![]))
            }
        };
        let running = |s: &Self| s.running().map_err(|e| (e, vec![]));
        match op {
            1 => {
                let t = task(a[0])?;
                if a[1] > 7 {
                    return fail(4);
                }
                if self.t[t].st != St::Free {
                    return fail(2);
                }
                self.t[t] = T {
                    base: a[1],
                    shown: a[1],
                    ..T::default()
                };
                self.put_back(t);
            }
            2 => {
                let r = running(self)?;
                self.cur = 0;
                self.put_back(r);
            }
            3 => {
                let r = running(self)?;
                if !(1..=50).contains(&a[0]) {
                    return fail(4);
                }
                self.t[r].st = St::Sleeping;
                self.t[r].wake = self.time + a[0];
                self.cur = 0;
            }
            4 => {
                if !(1..=50).contains(&a[0]) {
                    return fail(4);
                }
                for _ in 0..a[0] {
                    let busy = self.cur != 0;
                    self.time += 1;
                    if busy {
                        self.used += 1;
                    }
                    for t in 1..=8 {
                        if self.t[t].st == St::Sleeping && self.t[t].wake == self.time {
                            self.wake(t);
                        }
                    }
                    self.settle(busy, true);
                }
                return Ok(vec![]);
            }
            5 => {
                let r = running(self)?;
                let m = one4(a[0])?;
                if self.owner[m] == r {
                    return fail(8);
                }
                if self.owner[m] == 0 {
                    self.owner[m] = r;
                } else {
                    let mut cycle = vec![r as u32];
                    let mut x = self.owner[m];
                    loop {
                        if x == r {
                            self.deadlocks += 1;
                            return Err((11, [vec![cycle.len() as u32], cycle].concat()));
                        }
                        cycle.push(x as u32);
                        match self.t[x].st {
                            St::Mutex(m2) => x = self.owner[m2],
                            _ => break,
                        }
                    }
                    self.wait(r, St::Mutex(m), m);
                }
            }
            6 => {
                let r = running(self)?;
                let m = one4(a[0])?;
                if self.owner[m] != r {
                    return fail(9);
                }
                self.release(m);
            }
            7 => {
                if !(1..=4).contains(&a[0]) || a[1] > 15 {
                    return fail(4);
                }
                let s = a[0] as usize;
                if self.sem[s].is_some() {
                    return fail(7);
                }
                self.sem[s] = Some(a[1]);
            }
            8 => {
                let r = running(self)?;
                let s = one4(a[0])?;
                match self.sem[s] {
                    None => return fail(6),
                    Some(0) => self.wait(r, St::Sem(s), 4 + s),
                    Some(n) => self.sem[s] = Some(n - 1),
                }
            }
            9 => {
                let s = one4(a[0])?;
                let Some(n) = self.sem[s] else {
                    return fail(6);
                };
                match self.first(St::Sem(s), |t| t.since) {
                    Some(w) => self.wake(w),
                    None if n == 15 => return fail(10),
                    None => self.sem[s] = Some(n + 1),
                }
            }
            10 => {
                let r = running(self)?;
                self.t[r] = T::default();
                self.cur = 0;
                for m in 1..=4 {
                    if self.owner[m] == r {
                        self.release(m);
                    }
                }
            }
            11 => {
                let t = task(a[0])?;
                if a[1] > 7 {
                    return fail(4);
                }
                if self.t[t].st == St::Free {
                    return fail(3);
                }
                self.t[t].base = a[1];
            }
            _ => {
                let t = task(a[0])?;
                let x = self.t[t];
                let state = match x.st {
                    St::Free => 0,
                    St::Ready => 1,
                    St::Running => 2,
                    St::Sleeping => 3,
                    St::Mutex(_) => 4,
                    St::Sem(_) => 5,
                };
                let held = (1..=4)
                    .filter(|&m| x.st != St::Free && self.owner[m] == t)
                    .map(|m| 1 << (m - 1))
                    .sum();
                let e = if x.st == St::Free { 0 } else { self.eff(t) };
                return Ok(vec![state, x.base, e, held]);
            }
        }
        self.settle(busy, false);
        Ok(vec![])
    }

    /// The outputs of one command: status, then (status 0) the log and the results.
    fn command(&mut self, op: u32, a: &[u32]) -> Vec<u32> {
        self.log.clear();
        match self.run(op, a) {
            Ok(r) => {
                let mut out = vec![0, self.log.len() as u32];
                out.extend(&self.log);
                out.extend(r);
                out
            }
            Err((code, r)) => [vec![code], r].concat(),
        }
    }
}

/// Operand words of `op`, or `None` if unknown.
fn arity(op: u32) -> Option<usize> {
    Some(match op {
        2 | 10 => 0,
        3..=6 | 8 | 9 | 12 => 1,
        1 | 7 | 11 => 2,
        _ => return None,
    })
}

/// Runs a script: the outputs, and the status of every command in order.
fn play(input: &[u32]) -> (Vec<u32>, Vec<u32>) {
    let mut sim = Sim::default();
    let mut out = Vec::new();
    let mut statuses = Vec::new();
    let mut pos = 0;
    while pos < input.len() {
        let Some(n) = arity(input[pos]) else {
            out.push(13);
            statuses.push(13);
            break;
        };
        if pos + 1 + n > input.len() {
            out.push(12);
            statuses.push(12);
            break;
        }
        let o = sim.command(input[pos], &input[pos + 1..pos + 1 + n]);
        statuses.push(o[0]);
        out.extend(o);
        pos += 1 + n;
    }
    out.extend([sim.switches, sim.changes, sim.deadlocks, sim.time]);
    out.extend(sim.owner[1..].iter().map(|&o| o as u32));
    (out, statuses)
}

pub fn expected(input: &[u32]) -> Vec<u32> {
    play(input).0
}

/// The status of every command of a script, in order (for the tests).
pub fn statuses(input: &[u32]) -> Vec<u32> {
    play(input).1
}

/// Whether a case is within the text's limits.
pub fn within(c: &[u32]) -> bool {
    c.len() <= MAX_INPUT
}

/// The visible cases: the text's examples.
fn visible() -> Vec<Vec<u32>> {
    vec![
        // Priority inheritance: 1 (low) holds mutex 1, 3 (high) waits for it, so 1 runs at 6
        // ahead of 2 (middle) until it unlocks; then 3 takes the mutex and runs.
        vec![
            1, 1, 1, 5, 1, 1, 2, 4, 1, 3, 6, 5, 1, 12, 1, 6, 1, 12, 3, 6, 1, 10, 10, 10,
        ],
        // Equal priorities: a preempted task goes to the front of its line, a yielding one
        // to the back; sleeping and waking; time slices of 4 ticks.
        vec![1, 1, 2, 1, 2, 2, 1, 3, 2, 1, 4, 5, 3, 4, 2, 4, 9, 10, 4, 8],
        // A deadlock refused: 2 waits for mutex 1, which 1 holds, so 1 may not wait for
        // mutex 2, which 2 holds. A semaphore wakes the first of its waiters of equal
        // priority; a stop.
        vec![
            7, 1, 0, 1, 1, 3, 5, 1, 1, 2, 4, 5, 2, 5, 1, 5, 2, 6, 1, 8, 1, 1, 3, 4, 8, 1, 9, 1, 12,
            3, 99,
        ],
    ]
}

/// Hand-written cases: every status of every command in its check order, and the rules first
/// tries tend to miss.
fn edge() -> Vec<Vec<u32>> {
    vec![
        vec![],
        // Unknown opcodes stop at once; truncated commands stop too, before any check (a
        // SLEEP or LOCK with the CPU idle, a SPAWN of a bad task).
        vec![3],
        vec![5],
        vec![1, 9],
        vec![0, 1, 1, 1],
        vec![1, 1, 1, 13, 1, 2, 1],
        vec![4294967295],
        vec![1, 1],
        vec![1, 1, 2, 4],
        vec![1, 1, 2, 11, 1],
        // Errors in order: SPAWN (1 before 4 before 2), commands that need a running task.
        vec![
            1, 0, 9, 1, 9, 1, 1, 1, 8, 1, 1, 1, 1, 1, 2, 2, 3, 0, 5, 1, 6, 1, 8, 1, 10, 12, 0, 12,
            9, 12, 1,
        ],
        // No task runs: YIELD, SLEEP, LOCK, UNLOCK, DOWN, EXIT give 5 before checking operands.
        vec![2, 3, 0, 5, 0, 6, 9, 8, 9, 10, 4, 0, 4, 51, 4, 50],
        // LOCK / UNLOCK operands and ownership; SEM, DOWN and UP checks in order.
        vec![
            1, 4, 3, 5, 0, 5, 5, 5, 2, 5, 2, 6, 3, 6, 0, 6, 2, 7, 0, 1, 7, 5, 1, 7, 1, 16, 7, 1,
            15, 7, 1, 0, 9, 1, 9, 0, 9, 2, 8, 2, 8, 0, 12, 4,
        ],
        // UP at 15 with no waiter overflows; with a waiter it hands the unit over.
        vec![
            7, 2, 14, 9, 2, 9, 2, 1, 1, 0, 7, 3, 0, 8, 3, 9, 3, 9, 3, 9, 3, 12, 1,
        ],
        // PRIO checks; PRIO of a ready task can make it preempt; PRIO of the running one can
        // make it yield to the front-runner; STAT of a free task.
        vec![
            11, 0, 1, 11, 1, 8, 11, 1, 1, 1, 1, 2, 1, 2, 2, 11, 2, 5, 12, 1, 11, 2, 0, 12, 2, 12,
            5, 11, 1, 1, 12, 1,
        ],
        // Transitive inheritance: 3 waits for 2's mutex 2, 2 waits for 1's mutex 1; 1 runs at
        // 7. Released in another order (UNLOCK 1 hands it to 2, which then runs at 7 until it
        // lets 2 go).
        vec![
            1, 1, 1, 5, 1, 5, 3, 1, 2, 3, 5, 2, 5, 1, 1, 3, 7, 5, 2, 12, 1, 12, 2, 6, 1, 12, 1, 12,
            2, 6, 2, 12, 2, 12, 3, 6, 2, 10, 10, 10,
        ],
        // A chain of three: 1 runs at 5 because 2 waits for 1's mutex and 3 waits for 2's;
        // so 4 (prio 3) does not preempt it.
        vec![
            1, 1, 0, 5, 1, 1, 2, 1, 5, 2, 5, 1, 1, 3, 5, 5, 2, 12, 1, 1, 4, 3, 12, 4,
        ],
        // With the CPU idle, LOCK, UNLOCK and DOWN report 5 before a bad operand.
        vec![5, 7, 6, 0, 8, 9, 1, 1, 0, 10, 5, 9],
        // Inheritance undone in steps: 1 holds 1 and 2; 2 (prio 4) waits for 1, 3 (prio 6)
        // waits for 2; unlocking 2 drops 1 to 4, unlocking 1 drops it to its base.
        vec![
            1, 1, 0, 5, 1, 5, 2, 1, 2, 4, 5, 1, 1, 3, 6, 5, 2, 12, 1, 6, 2, 12, 1, 6, 1, 12, 1, 6,
            2, 10, 10, 10,
        ],
        // The waiter of highest priority gets the mutex; among equals the first to wait.
        vec![
            1, 1, 0, 5, 3, 1, 2, 2, 5, 3, 1, 3, 2, 5, 3, 1, 4, 5, 5, 3, 1, 5, 2, 5, 3, 6, 3, 10, 6,
            3, 10, 6, 3, 10, 6, 3, 10, 10,
        ],
        // Semaphore waiters by priority, then by arrival; DOWN with units left goes on.
        vec![
            7, 4, 2, 1, 1, 3, 8, 4, 8, 4, 8, 4, 1, 2, 1, 1, 3, 1, 1, 4, 5, 8, 4, 3, 1, 8, 4, 3, 1,
            8, 4, 3, 1, 9, 4, 9, 4, 9, 4, 4, 1, 9, 4, 4, 1, 12, 3, 12, 4,
        ],
        // A deadlock of three; a chain through a sleeping owner is no cycle; the refused task
        // keeps running.
        vec![
            1, 1, 3, 5, 1, 3, 1, 1, 2, 3, 5, 2, 5, 1, 1, 3, 3, 5, 3, 5, 2, 4, 2, 5, 3, 12, 3, 10,
            12, 3,
        ],
        vec![
            1, 1, 3, 5, 1, 3, 10, 1, 2, 5, 5, 1, 12, 2, 4, 10, 4, 1, 12, 1,
        ],
        // Another cycle of three: 4 asks for 6's mutex, 6 waits for 5's, 5 waits for 4's.
        vec![
            1, 4, 2, 5, 1, 1, 5, 3, 5, 2, 5, 1, 1, 6, 5, 5, 3, 5, 2, 5, 3,
        ],
        // Time slices: three tasks of equal priority rotate every 4 ticks; a task that is
        // preempted starts a fresh slice when it runs again.
        vec![
            1, 1, 3, 1, 2, 3, 1, 3, 3, 4, 13, 1, 4, 5, 4, 3, 4, 2, 12, 4, 4, 4, 11, 4, 0, 4, 9,
        ],
        // SLEEP and wake-ups in task order at the same tick; an idle CPU; TICK limits.
        vec![
            1, 3, 2, 3, 5, 1, 1, 2, 3, 5, 1, 2, 2, 3, 3, 4, 4, 4, 1, 4, 3, 12, 3, 4, 50, 3, 50, 3,
            51, 4, 50, 12, 2,
        ],
        // EXIT releases every mutex it holds, in order, each to its first waiter.
        vec![
            1, 1, 1, 5, 1, 5, 2, 5, 3, 1, 2, 4, 5, 2, 1, 3, 5, 5, 1, 1, 4, 6, 5, 3, 10, 12, 1, 12,
            2, 12, 3, 12, 4,
        ],
        // A holder that waits for a semaphore still passes inheritance on; UP wakes it.
        vec![
            7, 1, 0, 1, 1, 1, 5, 1, 8, 1, 1, 2, 5, 5, 1, 12, 1, 9, 1, 6, 1, 10, 10,
        ],
    ]
}

/// A random command stream of at most `MAX_INPUT` words, mostly commands that succeed,
/// whose outputs fit the runtimes' limit.
fn seeded(rng: &mut Lcg) -> Vec<u32> {
    loop {
        let v = attempt(rng);
        if expected(&v).len() <= MAX_OUTPUT {
            return v;
        }
    }
}

fn attempt(rng: &mut Lcg) -> Vec<u32> {
    let mut v: Vec<u32> = vec![];
    let sems = 1 + rng.next(3);
    for s in 1..=sems {
        v.extend([7, s, rng.next(3)]);
    }
    let tasks = 3 + rng.next(4);
    for t in 1..=tasks {
        v.extend([1, t, rng.next(5)]);
    }
    let limit = 100 + rng.next(50) as usize;
    let small = |rng: &mut Lcg, n: u32| {
        if rng.next(30) == 0 {
            rng.next(10)
        } else {
            1 + rng.next(n)
        }
    };
    loop {
        let ev: Vec<u32> = match rng.next(100) {
            0..=19 => vec![5, small(rng, 3)],
            20..=34 => vec![6, small(rng, 3)],
            35..=42 => vec![8, small(rng, sems)],
            43..=50 => vec![9, small(rng, sems)],
            51..=58 => vec![2],
            59..=66 => vec![4, 1 + rng.next(6)],
            67..=71 => vec![3, 1 + rng.next(5)],
            72..=75 => vec![10],
            76..=82 => vec![1, small(rng, 8), rng.next(8)],
            83..=88 => vec![11, small(rng, 8), rng.next(8)],
            _ => vec![12, small(rng, 8)],
        };
        if v.len() + ev.len() > limit {
            match rng.next(6) {
                0 => v.extend(&ev[..ev.len() - 1]),
                1 => v.push(13 + rng.next(50)),
                _ => {}
            }
            return v;
        }
        v.extend(ev);
    }
}

/// The visible cases, then (if `hidden`) the edge cases and 16 seeded ones.
pub fn cases(hidden: bool) -> Vec<Vec<u32>> {
    let mut out = visible();
    if hidden {
        out.extend(edge());
        let mut rng = Lcg(0x5C4E_D002);
        out.extend((0..16).map(|_| seeded(&mut rng)));
    }
    out
}

use super::Mutation;

pub const MUTATIONS: &[Mutation] = &[
    Mutation {
        lang: "A",
        file: "mutex.onu",
        from: "let ew = effective(s, w);",
        to: "let ew = s.base[w];",
        why: "inheritance is not transitive (a waiter's own inherited priority is ignored)",
    },
    Mutation {
        lang: "A",
        file: "step.onu",
        from: "ready::to_front(s, r);",
        to: "ready::to_back(s, r);",
        why: "a preempted task goes to the back of its line, not the front",
    },
    Mutation {
        lang: "A",
        file: "step.onu",
        from: "    s.used = 0;\n    log::started(s, t);",
        to: "    log::started(s, t);",
        why: "the time slice does not start afresh when a task starts running",
    },
    Mutation {
        lang: "A",
        file: "mutex.onu",
        from: "    if pa != pb {\n        return pa > pb;\n    }\n    return s.since[a] < s.since[b];",
        to: "    return s.since[a] < s.since[b];",
        why: "waiters are woken in arrival order, not by priority",
    },
    Mutation {
        lang: "A",
        file: "mutex.onu",
        from: "        x = s.owner[s.obj[x]];",
        to: "        s.res.clear();\n        return false;",
        why: "no deadlock is detected",
    },
    Mutation {
        lang: "A",
        file: "mutex.onu",
        from: "        x = s.owner[s.obj[x]];",
        to: "        x = s.owner[s.obj[x]];\n        if x != r {\n            s.res.clear();\n            return false;\n        }",
        why: "only a cycle of two tasks is found",
    },
    Mutation {
        lang: "rust",
        file: "commands.rs",
        from: "    s.leave_cpu();\n    s.make_ready(r);",
        to: "    s.leave_cpu();\n    s.tasks.get_mut(r).state = State::Ready;\n    s.ready.push_front(r);",
        why: "a yielding task goes to the front of its line, not the back",
    },
    Mutation {
        lang: "rust",
        file: "mutex.rs",
        from: "if pw > pb || (pw == pb && w.since < waiters[b].since) {",
        to: "if w.since < waiters[b].since {",
        why: "waiters are woken in arrival order, not by priority",
    },
    Mutation {
        lang: "rust",
        file: "mutex.rs",
        from: "for m in self.held_by(t) {",
        to: "for m in self.held_by(t).into_iter().take(1) {",
        why: "a task inherits only through the first mutex it holds",
    },
    Mutation {
        lang: "rust",
        file: "mutex.rs",
        from: "let wanted = tasks.get(x).mutex_wanted()?;\n            x = self.owner[wanted]?;",
        to: "let _ = tasks.get(x).mutex_wanted()?;\n            return None;",
        why: "no deadlock is detected",
    },
    Mutation {
        lang: "rust",
        file: "mutex.rs",
        from: "x = self.owner[wanted]?;",
        to: "x = self.owner[wanted]?;\n            if x != r {\n                return None;\n            }",
        why: "only a cycle of two tasks is found",
    },
    Mutation {
        lang: "python",
        file: "scheduler.py",
        from: "elif tick and self.used >= SLICE",
        to: "elif tick and self.used > SLICE",
        why: "a time slice is 5 ticks, not 4",
    },
    Mutation {
        lang: "python",
        file: "scheduler.py",
        from: "            if busy and r == 0:",
        to: "            if r == 0:",
        why: "IDLE is logged also when the CPU was already idle",
    },
    Mutation {
        lang: "python",
        file: "scheduler.py",
        from: "        if w is not None:\n            self.wake(w)\n        elif",
        to: "        if w is not None:\n            self.wake(w)\n            self.sync.count[s] += 1\n        elif",
        why: "UP counts the unit also when it hands it to a waiter",
    },
    Mutation {
        lang: "python",
        file: "scheduler.py",
        from: "elif self.eff(h) > self.eff(r):",
        to: "elif self.eff(h) >= self.eff(r):",
        why: "a ready task of equal priority preempts",
    },
    Mutation {
        lang: "ts",
        file: "sync.ts",
        from: "e = Math.max(e, this.effective(w.num));",
        to: "e = Math.max(e, w.base);",
        why: "inheritance is not transitive (a waiter's own inherited priority is ignored)",
    },
    Mutation {
        lang: "ts",
        file: "scheduler.ts",
        from: "    this.used = 0;\n    this.switches++;",
        to: "    this.switches++;",
        why: "the time slice does not start afresh when a task starts running",
    },
    Mutation {
        lang: "ts",
        file: "scheduler.ts",
        from: "    const r = this.running();\n    m = oneToFour(m);\n    const owner",
        to: "    m = oneToFour(m);\n    const r = this.running();\n    const owner",
        why: "LOCK checks its operand before the running task",
    },
    Mutation {
        lang: "ts",
        file: "scheduler.ts",
        from: "    for (let m = 1; m <= 4; m++) if (this.sync.owner[m] === r) this.release(m);\n",
        to: "",
        why: "EXIT keeps the mutexes the task holds",
    },
];
