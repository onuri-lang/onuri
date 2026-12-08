//! Splits the input words into commands.

use crate::error::Stop;
use crate::wide::{self, Units};

/// One command of the script, with its operands as given (checked when it runs).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Open {
        id: u32,
        class: u32,
        weight: u32,
        /// The size's high word (checked against 255) and the whole size.
        size_hi: u32,
        size: Units,
    },
    Cancel {
        id: u32,
    },
    Weight {
        id: u32,
        weight: u32,
    },
    Hold,
    Release,
    Query {
        id: u32,
    },
}

/// A command and the tick it is stamped with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamped {
    pub tick: u32,
    pub command: Command,
}

/// Operand words after the opcode and the tick, or `None` for an unknown opcode.
fn operands(op: u32) -> Option<usize> {
    match op {
        1 => Some(5),
        2 | 6 => Some(1),
        3 => Some(2),
        4 | 5 => Some(0),
        _ => None,
    }
}

pub struct Reader {
    words: Vec<u32>,
    pos: usize,
}

impl Reader {
    pub fn new() -> Reader {
        let words = (0..crate::host::input_len())
            .map(crate::host::input)
            .collect();
        Reader { words, pos: 0 }
    }

    pub fn done(&self) -> bool {
        self.pos >= self.words.len()
    }

    /// The next command, or why the input cannot be read on.
    pub fn command(&mut self) -> Result<Stamped, Stop> {
        let op = self.words[self.pos];
        let n = operands(op).ok_or(Stop::BadOpcode)?;
        if self.pos + 2 + n > self.words.len() {
            return Err(Stop::Truncated);
        }
        let tick = self.words[self.pos + 1];
        let a = &self.words[self.pos + 2..self.pos + 2 + n];
        self.pos += 2 + n;
        let command = match op {
            1 => Command::Open {
                id: a[0],
                class: a[1],
                weight: a[2],
                size_hi: a[3],
                size: wide::join(a[3], a[4]),
            },
            2 => Command::Cancel { id: a[0] },
            3 => Command::Weight {
                id: a[0],
                weight: a[1],
            },
            4 => Command::Hold,
            5 => Command::Release,
            6 => Command::Query { id: a[0] },
            _ => unreachable!("operands() accepts only opcodes 1-6"),
        };
        Ok(Stamped { tick, command })
    }
}
