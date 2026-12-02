//! Splits the input words into typed commands.

use crate::error::Stop;

/// One command with its operands, as the task text names them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Create { t: u32, n: u32 },
    Drop { t: u32 },
    Insert { t: u32, row: Vec<u32> },
    Delete { t: u32, k: u32 },
    Get { t: u32, k: u32 },
    Set { t: u32, k: u32, c: u32, v: u32 },
    Index { t: u32, c: u32, u: u32 },
    Unindex { t: u32, c: u32 },
    Scan { t: u32, c: u32, lo: u32, hi: u32 },
    Sum { t: u32, c: u32, lo: u32, hi: u32 },
    Join { t: u32, c: u32, s: u32 },
    Count { t: u32 },
    Begin,
    Commit,
    Rollback,
}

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

    pub fn done(&self) -> bool {
        self.pos >= self.words.len()
    }

    fn take(&mut self, n: usize) -> Result<&[u32], Stop> {
        if n > self.words.len() - self.pos {
            return Err(Stop::Truncated);
        }
        let out = &self.words[self.pos..self.pos + n];
        self.pos += n;
        Ok(out)
    }

    fn one(&mut self) -> Result<u32, Stop> {
        Ok(self.take(1)?[0])
    }

    fn two(&mut self) -> Result<(u32, u32), Stop> {
        let w = self.take(2)?;
        Ok((w[0], w[1]))
    }

    fn three(&mut self) -> Result<(u32, u32, u32), Stop> {
        let w = self.take(3)?;
        Ok((w[0], w[1], w[2]))
    }

    fn four(&mut self) -> Result<(u32, u32, u32, u32), Stop> {
        let w = self.take(4)?;
        Ok((w[0], w[1], w[2], w[3]))
    }

    /// The next command, or why the input cannot be read on.
    pub fn command(&mut self) -> Result<Command, Stop> {
        let op = self.one()?;
        let cmd = match op {
            1 => {
                let (t, n) = self.two()?;
                Command::Create { t, n }
            }
            2 => Command::Drop { t: self.one()? },
            3 => {
                let (t, m) = self.two()?;
                let row = self.take(m as usize)?.to_vec();
                Command::Insert { t, row }
            }
            4 => {
                let (t, k) = self.two()?;
                Command::Delete { t, k }
            }
            5 => {
                let (t, k) = self.two()?;
                Command::Get { t, k }
            }
            6 => {
                let (t, k, c, v) = self.four()?;
                Command::Set { t, k, c, v }
            }
            7 => {
                let (t, c, u) = self.three()?;
                Command::Index { t, c, u }
            }
            8 => {
                let (t, c) = self.two()?;
                Command::Unindex { t, c }
            }
            9 => {
                let (t, c, lo, hi) = self.four()?;
                Command::Scan { t, c, lo, hi }
            }
            10 => {
                let (t, c, lo, hi) = self.four()?;
                Command::Sum { t, c, lo, hi }
            }
            11 => {
                let (t, c, s) = self.three()?;
                Command::Join { t, c, s }
            }
            12 => Command::Count { t: self.one()? },
            13 => Command::Begin,
            14 => Command::Commit,
            15 => Command::Rollback,
            _ => return Err(Stop::BadOpcode),
        };
        Ok(cmd)
    }
}

impl Default for Reader {
    fn default() -> Reader {
        Reader::new()
    }
}
