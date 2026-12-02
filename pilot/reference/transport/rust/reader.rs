//! Splits the input words into typed events.

use crate::error::Stop;

/// One event with its operands, as the task text names them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Open {
        c: u32,
        isn: u32,
        irs: u32,
        w: u32,
        r: u32,
    },
    Write {
        c: u32,
        bytes: Vec<u32>,
    },
    Ack {
        c: u32,
        a: u32,
    },
    Data {
        c: u32,
        s: u32,
        b: u32,
    },
    Fin {
        c: u32,
        s: u32,
    },
    Close {
        c: u32,
    },
    Tick {
        k: u32,
    },
    Stat {
        c: u32,
    },
}

impl Event {
    /// The connection the event names, if it names one.
    pub fn conn(&self) -> Option<u32> {
        match *self {
            Event::Open { c, .. }
            | Event::Write { c, .. }
            | Event::Ack { c, .. }
            | Event::Data { c, .. }
            | Event::Fin { c, .. }
            | Event::Close { c }
            | Event::Stat { c } => Some(c),
            Event::Tick { .. } => None,
        }
    }
}

/// Operand words after each opcode; WRITE then takes as many bytes as its second operand.
fn arity(op: u32) -> Option<usize> {
    match op {
        1 => Some(5),
        2 | 3 | 5 => Some(2),
        4 => Some(3),
        6..=8 => Some(1),
        _ => None,
    }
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
        if self.words.len() - self.pos < n {
            return Err(Stop::Truncated);
        }
        let out = &self.words[self.pos..self.pos + n];
        self.pos += n;
        Ok(out)
    }

    /// The next event, or why reading stops.
    pub fn event(&mut self) -> Result<Event, Stop> {
        let op = self.take(1)?[0];
        let n = arity(op).ok_or(Stop::BadOpcode)?;
        let a = self.take(n)?.to_vec();
        Ok(match op {
            1 => Event::Open {
                c: a[0],
                isn: a[1],
                irs: a[2],
                w: a[3],
                r: a[4],
            },
            2 => {
                let count = a[1] as usize;
                let bytes = self.take(count)?.to_vec();
                Event::Write { c: a[0], bytes }
            }
            3 => Event::Ack { c: a[0], a: a[1] },
            4 => Event::Data {
                c: a[0],
                s: a[1],
                b: a[2],
            },
            5 => Event::Fin { c: a[0], s: a[1] },
            6 => Event::Close { c: a[0] },
            7 => Event::Tick { k: a[0] },
            _ => Event::Stat { c: a[0] },
        })
    }
}
