//! Splits the input words into typed commands.

use crate::error::Stop;

/// One command with its operands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Plan {
        p: u32,
        daily: u32,
        b1: u32,
        b2: u32,
        rates: [u32; 3],
    },
    Open {
        a: u32,
        p: u32,
    },
    Close {
        a: u32,
    },
    Use {
        a: u32,
        day: u32,
        units: u32,
    },
    Quote {
        a: u32,
    },
    Bill {
        a: u32,
    },
    Refund {
        i: u32,
        amount: u32,
    },
    Invoice {
        i: u32,
    },
    Account {
        a: u32,
    },
    Price {
        p: u32,
        units: u32,
    },
    Statement {
        a: u32,
    },
    Change {
        a: u32,
        p: u32,
        day: u32,
    },
    Credit {
        i: u32,
        amount: u32,
    },
}

/// The number of operand words after each opcode; `None` for an unknown opcode.
fn arity(op: u32) -> Option<usize> {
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
        12 => 3,
        13 => 2,
        _ => return None,
    })
}

/// Reads the input once, then hands out one command at a time.
pub struct Reader {
    words: Vec<u32>,
    pos: usize,
}

impl Reader {
    pub fn new() -> Reader {
        let n = crate::host::input_len();
        let words = (0..n).map(crate::host::input).collect();
        Reader { words, pos: 0 }
    }

    /// Whether every word has been read.
    pub fn done(&self) -> bool {
        self.pos >= self.words.len()
    }

    /// The next `n` words; `Stop::Truncated` if fewer are left.
    fn take(&mut self, n: usize) -> Result<&[u32], Stop> {
        if self.pos + n > self.words.len() {
            return Err(Stop::Truncated);
        }
        let out = &self.words[self.pos..self.pos + n];
        self.pos += n;
        Ok(out)
    }

    /// The next command, or why the input cannot be read on.
    pub fn command(&mut self) -> Result<Command, Stop> {
        let op = self.take(1)?[0];
        let n = arity(op).ok_or(Stop::BadOpcode)?;
        let x = self.take(n)?;
        Ok(match op {
            1 => Command::Plan {
                p: x[0],
                daily: x[1],
                b1: x[2],
                b2: x[3],
                rates: [x[4], x[5], x[6]],
            },
            2 => Command::Open { a: x[0], p: x[1] },
            3 => Command::Close { a: x[0] },
            4 => Command::Use {
                a: x[0],
                day: x[1],
                units: x[2],
            },
            5 => Command::Quote { a: x[0] },
            6 => Command::Bill { a: x[0] },
            7 => Command::Refund {
                i: x[0],
                amount: x[1],
            },
            8 => Command::Invoice { i: x[0] },
            9 => Command::Account { a: x[0] },
            10 => Command::Price {
                p: x[0],
                units: x[1],
            },
            11 => Command::Statement { a: x[0] },
            12 => Command::Change {
                a: x[0],
                p: x[1],
                day: x[2],
            },
            13 => Command::Credit {
                i: x[0],
                amount: x[1],
            },
            _ => unreachable!("arity() accepts only opcodes 1-13"),
        })
    }
}
