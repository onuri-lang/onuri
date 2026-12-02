//! Splits the input words into commands.

use crate::error::Stop;

/// One command of the script, with its operands as given (checked when it runs).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Spawn { t: u32, p: u32 },
    Yield,
    Sleep { k: u32 },
    Tick { k: u32 },
    Lock { m: u32 },
    Unlock { m: u32 },
    Sem { s: u32, n: u32 },
    Down { s: u32 },
    Up { s: u32 },
    Exit,
    Prio { t: u32, p: u32 },
    Stat { t: u32 },
}

/// Operand words after each opcode, or `None` for an unknown one.
fn arity(op: u32) -> Option<usize> {
    match op {
        2 | 10 => Some(0),
        3 | 4 | 5 | 6 | 8 | 9 | 12 => Some(1),
        1 | 7 | 11 => Some(2),
        _ => None,
    }
}

pub struct Reader {
    words: Vec<u32>,
    pos: usize,
}

impl Reader {
    pub fn new() -> Reader {
        let words = (0..crate::host::input_len()).map(crate::host::input).collect();
        Reader { words, pos: 0 }
    }

    pub fn done(&self) -> bool {
        self.pos >= self.words.len()
    }

    /// The next command, or why the input cannot be read on.
    pub fn command(&mut self) -> Result<Command, Stop> {
        let op = self.words[self.pos];
        self.pos += 1;
        let n = arity(op).ok_or(Stop::BadOpcode)?;
        if self.pos + n > self.words.len() {
            return Err(Stop::Truncated);
        }
        let a = &self.words[self.pos..self.pos + n];
        self.pos += n;
        Ok(match op {
            1 => Command::Spawn { t: a[0], p: a[1] },
            2 => Command::Yield,
            3 => Command::Sleep { k: a[0] },
            4 => Command::Tick { k: a[0] },
            5 => Command::Lock { m: a[0] },
            6 => Command::Unlock { m: a[0] },
            7 => Command::Sem { s: a[0], n: a[1] },
            8 => Command::Down { s: a[0] },
            9 => Command::Up { s: a[0] },
            10 => Command::Exit,
            11 => Command::Prio { t: a[0], p: a[1] },
            12 => Command::Stat { t: a[0] },
            _ => unreachable!("arity() accepts only opcodes 1-12"),
        })
    }
}
