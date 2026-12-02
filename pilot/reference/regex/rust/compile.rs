//! Compiles the tree to a program for the backtracking machine in `vm`.
//!
//! A repeat becomes a loop with its own counter, so `{m,n}` needs no copies of its body:
//!
//! ```text
//!        RepInit r
//! test:  RepTest r -> body, exit
//! body:  RepBegin r          (one step; unsets the groups inside; records the start)
//!        … the body …
//!        RepEnd r -> test     (fails an empty iteration past the minimum)
//! exit:
//! ```

use crate::ast::{Assertion, ByteSet, Node, Repeat};

#[derive(Debug, Clone)]
pub enum Inst {
    /// One byte from class `classes[i]`.
    Bytes(usize),
    Assert(Assertion),
    Backref(usize),
    /// A capture group begins / ends.
    Open(usize),
    Close(usize),
    /// Go to the first target; on failure come back and go to the second.
    Split(usize, usize),
    Jump(usize),
    RepInit(usize),
    RepTest { rep: usize, body: usize, exit: usize },
    RepBegin(usize),
    RepEnd { rep: usize, test: usize },
    Match,
}

/// The fixed facts of one repeat.
#[derive(Debug, Clone)]
pub struct Loop {
    pub min: u32,
    pub max: Option<u32>,
    pub greedy: bool,
    pub first_group: usize,
    pub end_group: usize,
}

pub struct Program {
    pub code: Vec<Inst>,
    pub classes: Vec<ByteSet>,
    pub loops: Vec<Loop>,
    pub groups: usize,
}

pub fn compile(tree: &Node, groups: usize) -> Program {
    let mut p = Program {
        code: Vec::new(),
        classes: Vec::new(),
        loops: Vec::new(),
        groups,
    };
    p.emit(tree);
    p.code.push(Inst::Match);
    p
}

impl Program {
    fn here(&self) -> usize {
        self.code.len()
    }

    /// Emits a placeholder to patch once its targets are known.
    fn hole(&mut self) -> usize {
        self.code.push(Inst::Jump(usize::MAX));
        self.code.len() - 1
    }

    fn emit(&mut self, n: &Node) {
        match n {
            Node::Bytes(set) => {
                self.classes.push(*set);
                self.code.push(Inst::Bytes(self.classes.len() - 1));
            }
            Node::Assert(a) => self.code.push(Inst::Assert(*a)),
            Node::Backref(k) => self.code.push(Inst::Backref(*k)),
            Node::Group(index, body) => {
                if let Some(k) = index {
                    self.code.push(Inst::Open(*k));
                }
                self.emit(body);
                if let Some(k) = index {
                    self.code.push(Inst::Close(*k));
                }
            }
            Node::Concat(items) => items.iter().for_each(|item| self.emit(item)),
            Node::Alt(alts) => self.alternation(alts),
            Node::Repeat(r) => self.repeat(r),
        }
    }

    /// `Split a, next; a; Jump end; next: Split b, next2; b; Jump end; …; last`.
    fn alternation(&mut self, alts: &[Node]) {
        let mut jumps = Vec::new();
        for (k, alt) in alts.iter().enumerate() {
            if k + 1 == alts.len() {
                self.emit(alt);
                break;
            }
            let split = self.hole();
            self.emit(alt);
            jumps.push(self.hole());
            let next = self.here();
            self.code[split] = Inst::Split(split + 1, next);
        }
        let end = self.here();
        for j in jumps {
            self.code[j] = Inst::Jump(end);
        }
    }

    fn repeat(&mut self, r: &Repeat) {
        let rep = self.loops.len();
        self.loops.push(Loop {
            min: r.min,
            max: r.max,
            greedy: r.greedy,
            first_group: r.groups.start,
            end_group: r.groups.end,
        });
        self.code.push(Inst::RepInit(rep));
        let test = self.hole();
        let body = self.here();
        self.code.push(Inst::RepBegin(rep));
        self.emit(&r.body);
        self.code.push(Inst::RepEnd { rep, test });
        let exit = self.here();
        self.code[test] = Inst::RepTest { rep, body, exit };
    }
}
