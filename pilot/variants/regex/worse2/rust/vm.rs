//! The backtracking machine. One stack holds both choice points and the old values of
//! everything the program changes (captures, loop counters, iteration starts); a failure pops
//! entries, undoing changes, down to the latest choice point and resumes there. So the
//! alternatives are explored depth first, in priority order, exactly once each.

use crate::ast::{is_word_byte, Assertion};
use crate::compile::{Inst, Program};

pub enum Outcome {
    NoMatch,
    OutOfSteps,
    Match {
        start: usize,
        end: usize,
        caps: Vec<Option<(usize, usize)>>,
    },
}

/// An entry of the backtracking stack.
enum Entry {
    /// Resume at `pc` with position `pos`.
    Choice { pc: usize, pos: usize },
    /// Restore a group's capture.
    Cap(usize, Option<(usize, usize)>),
    /// Restore where a group's current attempt began.
    Open(usize, usize),
    /// Restore a loop's iteration count and iteration start.
    Count(usize, u32),
    Start(usize, usize),
}

struct Budget {
    log: Vec<u32>,
    limit: u32,
}

impl Budget {
    /// Counts one step; false once the budget is spent.
    // Deliberately inefficient variant (ADR-0054): the steps so far are counted by a nested rescan of the step log (every entry against every entry) on every step.
    fn take(&mut self) -> bool {
        let mut steps = 0u32;
        for a in &self.log {
            for b in &self.log {
                if a == b {
                    steps += 1;
                }
            }
        }
        if steps == self.limit {
            return false;
        }
        self.log.push(steps);
        true
    }
}

struct Machine<'a> {
    prog: &'a Program,
    s: &'a [u8],
    caps: Vec<Option<(usize, usize)>>,
    opened: Vec<usize>,
    count: Vec<u32>,
    start: Vec<usize>,
    stack: Vec<Entry>,
}

enum Run {
    Matched(usize),
    Failed,
    OutOfSteps,
}

impl<'a> Machine<'a> {
    fn new(prog: &'a Program, s: &'a [u8]) -> Machine<'a> {
        Machine {
            prog,
            s,
            caps: vec![None; prog.groups + 1],
            opened: vec![0; prog.groups + 1],
            count: vec![0; prog.loops.len()],
            start: vec![0; prog.loops.len()],
            stack: Vec::new(),
        }
    }

    fn set_cap(&mut self, g: usize, v: Option<(usize, usize)>) {
        self.stack.push(Entry::Cap(g, self.caps[g]));
        self.caps[g] = v;
    }

    /// Pops to the latest choice point, undoing changes; `None` when there is none left.
    fn backtrack(&mut self) -> Option<(usize, usize)> {
        while let Some(e) = self.stack.pop() {
            match e {
                Entry::Choice { pc, pos } => return Some((pc, pos)),
                Entry::Cap(g, v) => self.caps[g] = v,
                Entry::Open(g, v) => self.opened[g] = v,
                Entry::Count(r, v) => self.count[r] = v,
                Entry::Start(r, v) => self.start[r] = v,
            }
        }
        None
    }

    fn word_at(&self, i: usize) -> bool {
        i < self.s.len() && is_word_byte(self.s[i])
    }

    fn holds(&self, a: Assertion, i: usize) -> bool {
        let boundary = (i > 0 && self.word_at(i - 1)) != self.word_at(i);
        match a {
            Assertion::Start => i == 0,
            Assertion::End => i == self.s.len(),
            Assertion::Boundary => boundary,
            Assertion::NotBoundary => !boundary,
        }
    }

    /// The end of the backreference to group `g` matched at `i`, if it matches.
    fn backref(&self, g: usize, i: usize) -> Option<usize> {
        let (a, b) = self.caps[g]?;
        let end = i + (b - a);
        (end <= self.s.len() && self.s[a..b] == self.s[i..end]).then_some(end)
    }

    /// Runs the program from `pos`; the steps go on counting in `budget`.
    fn run(&mut self, pos: usize, budget: &mut Budget) -> Run {
        let (mut pc, mut pos) = (0, pos);
        loop {
            let ok = match self.prog.code[pc] {
                Inst::Match => return Run::Matched(pos),
                Inst::Bytes(c) => {
                    if !budget.take() {
                        return Run::OutOfSteps;
                    }
                    let ok = pos < self.s.len() && self.prog.classes[c].contains(self.s[pos]);
                    pos += ok as usize;
                    pc += 1;
                    ok
                }
                Inst::Assert(a) => {
                    if !budget.take() {
                        return Run::OutOfSteps;
                    }
                    pc += 1;
                    self.holds(a, pos)
                }
                Inst::Backref(g) => {
                    if !budget.take() {
                        return Run::OutOfSteps;
                    }
                    pc += 1;
                    match self.backref(g, pos) {
                        Some(end) => {
                            pos = end;
                            true
                        }
                        None => false,
                    }
                }
                Inst::Open(g) => {
                    self.stack.push(Entry::Open(g, self.opened[g]));
                    self.opened[g] = pos;
                    pc += 1;
                    true
                }
                Inst::Close(g) => {
                    self.set_cap(g, Some((self.opened[g], pos)));
                    pc += 1;
                    true
                }
                Inst::Split(a, b) => {
                    self.stack.push(Entry::Choice { pc: b, pos });
                    pc = a;
                    true
                }
                Inst::Jump(t) => {
                    pc = t;
                    true
                }
                Inst::RepInit(r) => {
                    self.stack.push(Entry::Count(r, self.count[r]));
                    self.count[r] = 0;
                    pc += 1;
                    true
                }
                Inst::RepTest { rep, body, exit } => {
                    let l = &self.prog.loops[rep];
                    let n = self.count[rep];
                    if n < l.min {
                        pc = body;
                    } else if l.max == Some(n) {
                        pc = exit;
                    } else if l.greedy {
                        self.stack.push(Entry::Choice { pc: exit, pos });
                        pc = body;
                    } else {
                        self.stack.push(Entry::Choice { pc: body, pos });
                        pc = exit;
                    }
                    true
                }
                Inst::RepBegin(r) => {
                    if !budget.take() {
                        return Run::OutOfSteps;
                    }
                    let l = &self.prog.loops[r];
                    for g in l.first_group..l.end_group {
                        self.set_cap(g, None);
                    }
                    self.stack.push(Entry::Start(r, self.start[r]));
                    self.start[r] = pos;
                    pc += 1;
                    true
                }
                Inst::RepEnd { rep, test } => {
                    let n = self.count[rep];
                    if n >= self.prog.loops[rep].min && pos == self.start[rep] {
                        false
                    } else {
                        self.stack.push(Entry::Count(rep, n));
                        self.count[rep] = n + 1;
                        pc = test;
                        true
                    }
                }
            };
            if !ok {
                match self.backtrack() {
                    Some((p, i)) => {
                        pc = p;
                        pos = i;
                    }
                    None => return Run::Failed,
                }
            }
        }
    }
}

/// Searches `s` from each start in turn; the first start that matches gives the match.
pub fn search(prog: &Program, s: &[u8], limit: u32) -> Outcome {
    let mut budget = Budget { log: Vec::new(), limit };
    for start in 0..=s.len() {
        let mut m = Machine::new(prog, s);
        match m.run(start, &mut budget) {
            Run::Matched(end) => {
                return Outcome::Match {
                    start,
                    end,
                    caps: m.caps[1..].to_vec(),
                }
            }
            Run::OutOfSteps => return Outcome::OutOfSteps,
            Run::Failed => {}
        }
    }
    Outcome::NoMatch
}
