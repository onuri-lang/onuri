//! Splits the input words into commands.

use crate::error::Status;

/// One sub-operation of a BATCH, as read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubOp {
    Put { key: u32, len: u32, w: u32 },
    Del { key: u32 },
    /// A first word that is neither 2 nor 3; it ends the command.
    Invalid,
}

/// The words of a BATCH after its opcode.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BatchInput {
    /// `m` was not 1–8; the command ended there.
    BadCount,
    Ops(Vec<SubOp>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Format { n: u32, cap: u32 },
    Put { key: u32, len: u32, w: u32 },
    Del { key: u32 },
    Get { key: u32 },
    Batch(BatchInput),
    Scan { lo: u32, hi: u32 },
    Compact,
    Config { cap: u32 },
    Crash { b: u32 },
    Recover,
    Poke { a: u32, v: u32 },
    Dump { a: u32, k: u32 },
    Stat,
    Gen { seed: u32, count: u32, keys: u32 },
}

pub const MAX_BATCH: u32 = 8;

pub struct Reader {
    words: Vec<u32>,
    pos: usize,
}

impl Reader {
    pub fn new() -> Reader {
        let words = (0..crate::host::input_len()).map(crate::host::input).collect();
        Reader { words, pos: 0 }
    }

    /// The next word of the current command, or TRUNCATED.
    fn word(&mut self) -> Result<u32, Status> {
        let w = *self.words.get(self.pos).ok_or(Status::Truncated)?;
        self.pos += 1;
        Ok(w)
    }

    fn batch(&mut self) -> Result<BatchInput, Status> {
        let m = self.word()?;
        if !(1..=MAX_BATCH).contains(&m) {
            return Ok(BatchInput::BadCount);
        }
        let mut ops = Vec::with_capacity(m as usize);
        for _ in 0..m {
            let op = match self.word()? {
                2 => SubOp::Put {
                    key: self.word()?,
                    len: self.word()?,
                    w: self.word()?,
                },
                3 => SubOp::Del { key: self.word()? },
                _ => SubOp::Invalid,
            };
            ops.push(op);
            if op == SubOp::Invalid {
                break;
            }
        }
        Ok(BatchInput::Ops(ops))
    }

    /// The next whole command, `None` at the end of the input, or the status that stops
    /// the program.
    pub fn next_command(&mut self) -> Result<Option<Command>, Status> {
        if self.pos >= self.words.len() {
            return Ok(None);
        }
        let cmd = match self.word()? {
            1 => Command::Format { n: self.word()?, cap: self.word()? },
            2 => Command::Put {
                key: self.word()?,
                len: self.word()?,
                w: self.word()?,
            },
            3 => Command::Del { key: self.word()? },
            4 => Command::Get { key: self.word()? },
            5 => Command::Batch(self.batch()?),
            6 => Command::Scan { lo: self.word()?, hi: self.word()? },
            7 => Command::Compact,
            8 => Command::Config { cap: self.word()? },
            9 => Command::Crash { b: self.word()? },
            10 => Command::Recover,
            11 => Command::Poke { a: self.word()?, v: self.word()? },
            12 => Command::Dump { a: self.word()?, k: self.word()? },
            13 => Command::Stat,
            14 => Command::Gen {
                seed: self.word()?,
                count: self.word()?,
                keys: self.word()?,
            },
            _ => return Err(Status::BadOpcode),
        };
        Ok(Some(cmd))
    }
}
