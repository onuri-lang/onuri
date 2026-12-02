//! Splits the input words into typed commands.

use crate::acl::Rule;
use crate::codes::Stop;
use crate::forwarding::Header;
use crate::routes::Route;

/// One command with its operands, as the task text names them.
#[derive(Debug, Clone, Copy)]
pub enum Command {
    IfUp { i: u32, addr: u32, mtu: u32 },
    IfDown { i: u32 },
    Route(Route),
    Unroute { prefix: u32, len: u32 },
    Neigh { addr: u32, mac: u32 },
    Tick { n: u32 },
    Packet { i: u32, header: Header },
    Stats { i: u32 },
    Lookup { addr: u32 },
    Routes,
    Neighbours,
    Acl(Rule),
}

/// Operand words after each opcode, or `None` for an unknown opcode.
fn arity(op: u32) -> Option<usize> {
    Some(match op {
        1 => 3,
        2 => 1,
        3 => 4,
        4 => 2,
        5 => 2,
        6 => 1,
        7 => 6,
        8 => 1,
        9 => 1,
        10 | 11 => 0,
        12 => 5,
        _ => return None,
    })
}

pub struct Reader {
    words: Vec<u32>,
    pos: usize,
}

impl Reader {
    pub fn new() -> Self {
        let n = crate::host::input_len();
        let words = (0..n).map(crate::host::input).collect();
        Reader { words, pos: 0 }
    }

    pub fn done(&self) -> bool {
        self.pos >= self.words.len()
    }

    /// The next command; `Err` for a cut-off command or an unknown opcode.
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
            1 => Command::IfUp {
                i: a[0],
                addr: a[1],
                mtu: a[2],
            },
            2 => Command::IfDown { i: a[0] },
            3 => Command::Route(Route {
                prefix: a[0],
                len: a[1],
                ifc: a[2],
                gateway: a[3],
            }),
            4 => Command::Unroute {
                prefix: a[0],
                len: a[1],
            },
            5 => Command::Neigh {
                addr: a[0],
                mac: a[1],
            },
            6 => Command::Tick { n: a[0] },
            7 => Command::Packet {
                i: a[0],
                header: Header {
                    src: a[1],
                    dst: a[2],
                    ttl: a[3],
                    len: a[4],
                    chk: a[5],
                },
            },
            8 => Command::Stats { i: a[0] },
            9 => Command::Lookup { addr: a[0] },
            10 => Command::Routes,
            11 => Command::Neighbours,
            12 => Command::Acl(Rule {
                permit: a[0],
                src: a[1],
                src_len: a[2],
                dst: a[3],
                dst_len: a[4],
            }),
            _ => unreachable!("arity() accepts only opcodes 1-12"),
        })
    }
}
