//! Stage-2 build task `transport` (ADR-0010 decision 5): a reliable transport over a lossy
//! simulated link, driven by a script of events. Each of 4 connections has a sender (a sliding
//! window with 8-bit sequence numbers, cumulative acks, a retransmission timer with backoff,
//! fast retransmit) and a receiver (in-order delivery, out-of-order bytes held, acks), and a
//! close handshake (a FIN each way). Sends and closes are checked as a trace. The references
//! are packages of at least 4 files (`pilot/reference/transport/`); the Onuri one runs each
//! connection as an RFC-0003 task under an executor written in the program.
//!
//! This is the grader's model: short on purpose, so that it is easy to check against the text.

use std::collections::BTreeMap;

use crate::bench::{Task, Trace};
use crate::pilot::Lcg;

pub static TASK: Task = Task {
    name: "transport",
    text: include_str!("../../../pilot/tasks/transport.md"),
    cases,
    expected,
    trace: Some(trace),
    no_heap: false,
    contract: None,
};

/// The most input words a case has (the text's limit).
pub const MAX_INPUT: usize = 200;

/// Bytes a sender holds that are not yet acked (sent or not).
const BUF: usize = 16;
/// The receive window: a receiver holds bytes with sequence numbers `rcv_nxt` to
/// `rcv_nxt + 7`.
const RWIN: u32 = 8;
const MAX_RTO: u32 = 32;
/// The timeout that aborts instead of retransmitting.
const MAX_RETRIES: u32 = 5;
const FIN_WORD: u32 = 65536;
const ACK_WORD: u32 = 131072;

#[derive(Clone, Default)]
struct Conn {
    open: bool,
    una: u32,
    nxt: u32,
    w: u32,
    rto0: u32,
    rto: u32,
    /// The bytes not yet acked, the one with sequence number `una` first.
    buf: Vec<u32>,
    /// How many of `buf` have been sent.
    sent: usize,
    /// Ticks until the timer expires; 0 when it is stopped.
    left: u32,
    retries: u32,
    dup: u32,
    closing: bool,
    fin_sent: bool,
    fin_acked: bool,
    rcv_nxt: u32,
    held: BTreeMap<u32, u32>,
    peer_fin: bool,
}

#[derive(Default)]
struct Sim {
    c: [Conn; 4],
    t: Trace,
    /// First sends, retransmissions, acks sent, bytes delivered, handshakes done, aborts.
    totals: [u32; 6],
}

fn seq(x: u32) -> u32 {
    x & 255
}

impl Sim {
    fn send(&mut self, word: u32) {
        self.t.push(("send", word));
    }
    fn close(&mut self, id: usize) {
        self.t.push(("close", id as u32));
        self.c[id] = Conn::default();
    }
    /// Send what the window allows, then the FIN once every byte is acked.
    fn pump(&mut self, id: usize) {
        loop {
            let c = &mut self.c[id];
            let word = if c.sent < c.buf.len() && c.sent < c.w as usize {
                c.sent += 1;
                c.nxt * 256 + c.buf[c.sent - 1]
            } else if c.closing && c.buf.is_empty() && !c.fin_sent {
                c.fin_sent = true;
                FIN_WORD + c.nxt
            } else {
                return;
            };
            c.nxt = seq(c.nxt + 1);
            if c.left == 0 {
                c.left = c.rto;
            }
            self.totals[0] += 1;
            self.send(word);
        }
    }
    fn retransmit(&mut self, id: usize) {
        let c = &self.c[id];
        let word = if c.sent > 0 {
            c.una * 256 + c.buf[0]
        } else {
            FIN_WORD + c.una
        };
        self.totals[1] += 1;
        self.send(word);
    }
    fn ack_peer(&mut self, id: usize) {
        self.totals[2] += 1;
        self.send(ACK_WORD + self.c[id].rcv_nxt);
    }
    fn maybe_done(&mut self, id: usize) {
        if self.c[id].fin_acked && self.c[id].peer_fin {
            self.totals[4] += 1;
            self.close(id);
        }
    }
    fn tick(&mut self) -> u32 {
        let mut n = 0;
        for id in 0..4 {
            let c = &mut self.c[id];
            if !c.open || c.left == 0 {
                continue;
            }
            c.left -= 1;
            if c.left > 0 {
                continue;
            }
            n += 1;
            c.retries += 1;
            if c.retries == MAX_RETRIES {
                self.totals[5] += 1;
                self.close(id);
                continue;
            }
            c.rto = (c.rto * 2).min(MAX_RTO);
            c.left = c.rto;
            self.retransmit(id);
        }
        n
    }

    /// Runs one event with operands `a`; gives its outputs.
    fn run(&mut self, op: u32, a: &[u32]) -> Result<Vec<u32>, u32> {
        if op == 7 {
            if a[0] == 0 || a[0] > 100 {
                return Err(4);
            }
            let n = (0..a[0]).map(|_| self.tick()).sum();
            return Ok(vec![n]);
        }
        let id = a[0] as usize;
        if id >= 4 {
            return Err(1);
        }
        if op == 1 {
            if self.c[id].open {
                return Err(3);
            }
            if a[1] > 255 || a[2] > 255 || !(1..=8).contains(&a[3]) || !(1..=8).contains(&a[4]) {
                return Err(4);
            }
            self.t.push(("open", id as u32));
            self.c[id] = Conn {
                open: true,
                una: a[1],
                nxt: a[1],
                rcv_nxt: a[2],
                w: a[3],
                rto0: a[4],
                rto: a[4],
                ..Conn::default()
            };
            return Ok(vec![]);
        }
        if !self.c[id].open {
            return Err(2);
        }
        let c = &mut self.c[id];
        match op {
            2 => {
                let bytes = &a[2..];
                if c.closing {
                    return Err(5);
                }
                if !(1..=BUF).contains(&bytes.len()) || bytes.iter().any(|&b| b > 255) {
                    return Err(4);
                }
                if c.buf.len() + bytes.len() > BUF {
                    return Err(6);
                }
                c.buf.extend(bytes);
                self.pump(id);
            }
            3 => {
                if a[1] > 255 {
                    return Err(4);
                }
                let out = seq(c.nxt + 256 - c.una);
                let d = seq(a[1] + 256 - c.una);
                if d == 0 {
                    if out > 0 {
                        c.dup += 1;
                        if c.dup == 3 {
                            self.retransmit(id);
                        }
                    }
                    return Err(7);
                }
                if d > out {
                    return Err(8);
                }
                let data = (d as usize).min(c.sent);
                c.buf.drain(..data);
                c.sent -= data;
                c.fin_acked = d as usize > data;
                c.una = a[1];
                (c.dup, c.rto, c.retries) = (0, c.rto0, 0);
                if d == out {
                    c.left = 0;
                }
                if c.fin_acked {
                    self.maybe_done(id);
                } else {
                    self.pump(id);
                }
            }
            4 => {
                let (s, b) = (a[1], a[2]);
                if s > 255 || b > 255 {
                    return Err(4);
                }
                let d = seq(s + 256 - c.rcv_nxt);
                let back = seq(c.rcv_nxt + 256 - s);
                let status = if d < RWIN && !c.peer_fin && !c.held.contains_key(&s) {
                    c.held.insert(s, b);
                    0
                } else if (d < RWIN && !c.peer_fin) || (1..=RWIN).contains(&back) {
                    7
                } else {
                    8
                };
                let mut got = Vec::new();
                while let Some(b) = c.held.remove(&c.rcv_nxt) {
                    got.push(b);
                    c.rcv_nxt = seq(c.rcv_nxt + 1);
                }
                self.totals[3] += got.len() as u32;
                self.ack_peer(id);
                if status != 0 {
                    return Err(status);
                }
                got.insert(0, got.len() as u32);
                return Ok(got);
            }
            5 => {
                let s = a[1];
                if s > 255 {
                    return Err(4);
                }
                let status = if c.peer_fin {
                    if seq(s + 1) == c.rcv_nxt { 7 } else { 8 }
                } else if s == c.rcv_nxt {
                    c.peer_fin = true;
                    c.held.clear();
                    c.rcv_nxt = seq(s + 1);
                    0
                } else {
                    8
                };
                self.ack_peer(id);
                self.maybe_done(id);
                if status != 0 {
                    return Err(status);
                }
            }
            6 => {
                if c.closing {
                    return Err(5);
                }
                c.closing = true;
                self.pump(id);
            }
            8 => {
                return Ok(vec![
                    c.una,
                    c.nxt,
                    c.buf.len() as u32,
                    c.rto,
                    c.left,
                    c.rcv_nxt,
                ]);
            }
            _ => unreachable!(),
        }
        Ok(vec![])
    }
}

/// Operand words of `op` after the opcode (WRITE: the two fixed ones), or `None` if unknown.
fn arity(op: u32) -> Option<usize> {
    Some(match op {
        1 => 5,
        2 | 3 | 5 => 2,
        4 => 3,
        6..=8 => 1,
        _ => return None,
    })
}

fn trace(input: &[u32]) -> Trace {
    run_script(input).0
}

/// The status of every event of a script, in order (for the tests).
pub fn statuses(input: &[u32]) -> Vec<u32> {
    run_script(input).1
}

/// Runs a script: its trace, and the status of every event in order.
fn run_script(input: &[u32]) -> (Trace, Vec<u32>) {
    let mut sim = Sim::default();
    let mut statuses = Vec::new();
    let mut pos = 0;
    while pos < input.len() {
        let op = input[pos];
        let Some(mut n) = arity(op) else {
            sim.t.push(("out", 10));
            statuses.push(10);
            break;
        };
        if op == 2 && pos + 3 <= input.len() {
            n += input[pos + 2] as usize;
        }
        if pos + 1 + n > input.len() {
            sim.t.push(("out", 9));
            statuses.push(9);
            break;
        }
        let out = match sim.run(op, &input[pos + 1..pos + 1 + n]) {
            Ok(r) => [vec![0], r].concat(),
            Err(e) => vec![e],
        };
        statuses.push(out[0]);
        sim.t.extend(out.into_iter().map(|v| ("out", v)));
        pos += 1 + n;
    }
    for id in 0..4 {
        if sim.c[id].open {
            sim.close(id);
        }
    }
    let totals = sim.totals;
    sim.t.extend(totals.map(|v| ("out", v)));
    (sim.t, statuses)
}

pub fn expected(input: &[u32]) -> Vec<u32> {
    trace(input)
        .into_iter()
        .filter(|e| e.0 == "out")
        .map(|e| e.1)
        .collect()
}

/// Whether a case is within the text's limits.
pub fn within(c: &[u32]) -> bool {
    c.len() <= MAX_INPUT
}

/// The visible cases: the text's examples.
fn visible() -> Vec<Vec<u32>> {
    vec![
        // A window of 2, a new ack that lets the third byte go, a byte received, the close
        // handshake (our FIN, the peer's FIN, the ack of our FIN), then STAT of a closed one.
        vec![
            1, 0, 10, 50, 2, 3, 2, 0, 3, 7, 8, 9, 3, 0, 12, 4, 0, 50, 65, 3, 0, 13, 6, 0, 5, 0, 51,
            3, 0, 14, 8, 0,
        ],
        // Sequence numbers wrap; a timeout retransmits the oldest byte and doubles rto; a new
        // ack does not restart the timer; the third duplicate ack retransmits once; a stale ack.
        vec![
            1, 1, 254, 0, 4, 2, 2, 1, 5, 1, 2, 3, 4, 5, 7, 2, 3, 1, 0, 8, 1, 3, 1, 0, 3, 1, 0, 3,
            1, 0, 3, 1, 7, 7, 4,
        ],
        // The receiver holds an out-of-order byte, delivers in order across 255, acks every
        // segment; duplicates and stale segments; the peer's FIN first, then ours; a stop.
        vec![
            1, 2, 0, 250, 1, 1, 4, 2, 252, 66, 4, 2, 250, 64, 4, 2, 251, 65, 4, 2, 252, 66, 4, 2,
            100, 1, 5, 2, 254, 5, 2, 253, 4, 2, 253, 9, 1, 2, 0, 0, 1, 1, 1, 4, 0, 0, 1, 1, 2, 3,
            1, 5, 6, 2, 3, 2, 1, 9, 3, 2,
        ],
        // The retry limit: four retransmissions with rto 1, 2, 4, 8, then the fifth timeout
        // aborts the connection.
        vec![1, 3, 0, 0, 1, 1, 2, 3, 1, 42, 7, 100, 8, 3],
    ]
}

/// Hand-written cases: every error code of every event in its check order, the limits, and
/// the rules first tries tend to miss.
fn edge() -> Vec<Vec<u32>> {
    let mut v = vec![
        vec![],
        // Unknown opcodes stop at once: 0, 9 and a huge one, also with a connection open.
        vec![0, 1, 0, 0, 0, 1, 1],
        vec![1, 0, 0, 0, 1, 1, 2, 0, 1, 5, 9, 2, 0, 1, 6],
        vec![4294967295],
        // Truncated events: a WRITE whose count runs past the end (no effect), a huge count,
        // a short OPEN, a TICK without its count, a short DATA.
        vec![1, 0, 0, 0, 1, 1, 2, 0, 3, 1, 2],
        vec![1, 0, 0, 0, 1, 1, 2, 0, 4294967295, 1],
        vec![1, 0, 0, 0, 1],
        vec![1, 1, 5, 5, 1, 1, 2, 1, 1, 7, 7],
        vec![1, 1, 5, 5, 1, 1, 4, 1, 5],
        // TRUNCATED comes before every other check: a short OPEN of an open connection, a
        // short ACK, CLOSE and STAT.
        vec![1, 0, 0, 0, 1, 1, 1, 0, 0, 0],
        vec![1, 0, 0, 0, 1, 1, 3, 0],
        vec![1, 0, 0, 0, 1, 1, 6],
        vec![1, 0, 0, 0, 1, 1, 8],
        // CLOSE of a connection that is not open, then of a bad one.
        vec![6, 2, 6, 4, 1, 2, 0, 0, 1, 1, 6, 2, 6, 2],
        // A duplicate segment keeps the byte held: 7 (not 9) is delivered after 5.
        vec![1, 0, 0, 0, 1, 1, 4, 0, 1, 7, 4, 0, 1, 9, 4, 0, 0, 5],
        // OPEN checks: 1 before 3 before 4, and every operand range.
        vec![
            1, 4, 0, 0, 1, 1, 1, 9, 300, 0, 0, 0, 1, 0, 256, 0, 1, 1, 1, 0, 0, 256, 1, 1, 1, 0, 0,
            0, 0, 1, 1, 0, 0, 0, 9, 1, 1, 0, 0, 0, 1, 0, 1, 0, 0, 0, 1, 9, 1, 0, 255, 255, 8, 8, 1,
            0, 0, 0, 1, 1, 1, 0, 1, 1, 9, 9, 8, 0,
        ],
        // WRITE checks in order: 1, 2, 5 before 4, a count of 0 or 17 (its bytes are taken),
        // a byte of 256, FULL at 17 buffered bytes, room again after an ack.
        vec![
            2, 4, 1, 5, 2, 0, 1, 5, 1, 0, 0, 0, 1, 2, 2, 0, 0, 2, 0, 17, 1, 2, 3, 4, 5, 6, 7, 8, 9,
            10, 11, 12, 13, 14, 15, 16, 17, 2, 0, 2, 255, 256, 2, 0, 16, 0, 1, 2, 3, 4, 5, 6, 7, 8,
            9, 10, 11, 12, 13, 14, 15, 2, 0, 1, 99, 3, 0, 1, 2, 0, 1, 99, 2, 0, 1, 98, 8, 0, 6, 0,
            2, 0, 0, 2, 0, 1, 5, 6, 0,
        ],
        // ACK checks: 1, 2, 4; duplicates with nothing in flight count nothing, so the fast
        // retransmit comes at the third duplicate with bytes in flight.
        vec![
            3, 4, 0, 3, 0, 0, 1, 0, 7, 0, 3, 1, 3, 0, 256, 3, 0, 7, 3, 0, 7, 2, 0, 2, 1, 2, 3, 0,
            7, 3, 0, 7, 3, 0, 7, 3, 0, 7, 3, 0, 7, 3, 0, 8, 3, 0, 7, 3, 0, 7, 3, 0, 8, 3, 0, 8, 3,
            0, 8, 8, 0,
        ],
        // A new ack that leaves bytes in flight does not restart the timer: it expires 4 ticks
        // after the first send. A send while it runs does not restart it either.
        vec![
            1, 0, 0, 0, 3, 4, 2, 0, 3, 1, 2, 3, 7, 3, 3, 0, 1, 8, 0, 7, 1, 8, 0, 1, 1, 0, 0, 3, 3,
            2, 1, 1, 7, 7, 2, 2, 1, 1, 8, 7, 1, 8, 1,
        ],
        // A duplicate ack does not restart the timer, reset rto or the retry count.
        vec![
            1, 0, 0, 0, 1, 2, 2, 0, 2, 1, 2, 7, 2, 8, 0, 3, 0, 0, 3, 0, 0, 8, 0, 7, 3, 8, 0, 3, 0,
            0, 7, 100, 8, 0,
        ],
        // rto doubles up to 32; a new ack sets it back to r and resets the retry count, so the
        // connection survives four more timeouts before the fifth aborts it.
        vec![
            1, 0, 0, 0, 1, 8, 2, 0, 2, 5, 6, 7, 8, 8, 0, 7, 16, 8, 0, 7, 32, 8, 0, 7, 31, 8, 0, 7,
            1, 8, 0, 3, 0, 1, 8, 0, 7, 32, 8, 0, 7, 100, 8, 0,
        ],
        // The FIN waits until every byte is acked, not just sent; after our FIN is acked the
        // connection still receives; WRITE and CLOSE after CLOSE are 5; the peer's FIN ends it.
        vec![
            1, 1, 100, 7, 4, 3, 2, 1, 3, 1, 2, 3, 6, 1, 8, 1, 3, 1, 102, 8, 1, 3, 1, 103, 8, 1, 2,
            1, 1, 4, 6, 1, 3, 1, 104, 8, 1, 4, 1, 7, 70, 5, 1, 9, 5, 1, 8, 8, 1, 1, 1, 0, 0, 1, 1,
        ],
        // The peer's FIN first: the sender still sends; a duplicate and a stale FIN; our FIN
        // is retransmitted by the timer and by a fast retransmit, then acked.
        vec![
            1, 0, 30, 200, 2, 2, 5, 0, 200, 5, 0, 200, 5, 0, 199, 5, 0, 7, 2, 0, 2, 11, 22, 3, 0,
            32, 6, 0, 7, 2, 3, 0, 32, 3, 0, 32, 3, 0, 32, 4, 0, 200, 1, 8, 0, 3, 0, 33, 8, 0,
        ],
        // Wrap at 256 with a full window of 8 and 16 bytes; stale acks just past nxt and just
        // before una; acks across 0.
        vec![
            1, 2, 250, 0, 8, 5, 2, 2, 16, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 8,
            2, 3, 2, 3, 3, 2, 249, 3, 2, 255, 8, 2, 3, 2, 2, 8, 2, 3, 2, 10, 3, 2, 11, 8, 2, 6, 2,
            3, 2, 11, 8, 2,
        ],
        // The receive window: 7 ahead is held, 8 ahead is stale; old duplicates up to 8 back,
        // 9 back is stale; a held byte is not replaced; delivery across 255.
        vec![
            1, 3, 0, 253, 1, 1, 4, 3, 4, 40, 4, 3, 5, 50, 4, 3, 254, 2, 4, 3, 254, 3, 4, 3, 253, 1,
            4, 3, 255, 9, 4, 3, 0, 10, 4, 3, 1, 11, 4, 3, 2, 12, 4, 3, 3, 13, 4, 3, 253, 0, 4, 3,
            251, 0, 4, 3, 250, 0, 8, 3,
        ],
        // The peer's FIN drops held bytes; afterwards data is a duplicate or stale.
        vec![
            1, 0, 0, 10, 1, 1, 4, 0, 12, 5, 4, 0, 10, 4, 5, 0, 11, 4, 0, 11, 6, 4, 0, 12, 5, 4, 0,
            3, 1, 8, 0, 5, 0, 10, 5, 0, 11, 8, 0,
        ],
        // DATA and FIN checks: 1, 2, 4.
        vec![
            4, 5, 0, 0, 4, 1, 0, 0, 5, 6, 0, 5, 1, 0, 1, 1, 0, 0, 1, 1, 4, 1, 256, 0, 4, 1, 0, 256,
            5, 1, 256, 8, 1,
        ],
        // Two connections time out in the same tick: retransmissions in connection order,
        // whatever order they were opened in; one of them aborts in that tick.
        vec![
            1, 3, 0, 0, 1, 2, 2, 3, 1, 33, 1, 1, 100, 0, 1, 2, 2, 1, 1, 11, 7, 2, 3, 3, 0, 7, 2, 3,
            1, 101, 7, 4, 7, 8, 7, 16, 8, 1, 8, 3,
        ],
        // Reopen after the handshake and after an abort: a fresh start each time.
        vec![
            1, 0, 5, 5, 1, 1, 6, 0, 5, 0, 5, 3, 0, 6, 1, 0, 9, 9, 1, 1, 8, 0, 2, 0, 1, 4, 7, 31, 8,
            0, 1, 0, 7, 7, 2, 2, 8, 0, 2, 0, 1, 1, 8, 0,
        ],
        // TICK checks: 0 and 101 are 4, 100 is fine; STAT checks 1, 2.
        vec![7, 0, 7, 101, 7, 100, 8, 4, 8, 0],
        // A stop closes the open connections in order of number, after the status.
        vec![
            1, 2, 0, 0, 1, 1, 1, 0, 0, 0, 1, 1, 2, 2, 1, 5, 2, 0, 1, 6, 4, 0, 0, 1, 3, 2, 9,
        ],
        // The fast retransmit happens at exactly 3 duplicates, again after a new ack.
        vec![
            1, 1, 0, 0, 4, 8, 2, 1, 4, 1, 2, 3, 4, 3, 1, 0, 3, 1, 0, 3, 1, 0, 3, 1, 0, 3, 1, 0, 3,
            1, 1, 3, 1, 1, 3, 1, 1, 3, 1, 1, 8, 1, 3, 1, 4, 8, 1,
        ],
        // An abort while closing, with the FIN in flight.
        vec![1, 0, 0, 0, 1, 1, 6, 0, 8, 0, 7, 30, 8, 0, 6, 0],
    ];
    // Small writes on all four connections with a window of 1: sends wait for acks.
    let mut busy = Vec::new();
    for c in 0..4 {
        busy.extend([1, c, 60 * c, 0, 1, 3]);
    }
    for i in 0..6 {
        for c in 0..4 {
            busy.extend([2, c, 1, 10 * c + i]);
        }
        let c = i % 4;
        busy.extend([3, c, 60 * c + 1 + i / 4]);
    }
    busy.extend([7, 3, 8, 0, 8, 3]);
    assert!(busy.len() <= MAX_INPUT);
    v.push(busy);
    v
}

/// A random event script of at most `MAX_INPUT` words. Operands are chosen from the model's
/// state, so that most acks, segments and FINs land near the windows.
fn seeded(rng: &mut Lcg) -> Vec<u32> {
    let mut sim = Sim::default();
    let mut v: Vec<u32> = Vec::new();
    let limit = 120 + rng.next(70) as usize;
    loop {
        let id = if rng.next(25) == 0 {
            4 + rng.next(3)
        } else {
            rng.next(4)
        };
        let c = sim.c.get(id as usize).cloned().unwrap_or_default();
        let near = |rng: &mut Lcg, x: u32, spread: u32| seq(x + 256 - 2 + rng.next(spread + 3));
        let ev: Vec<u32> = match rng.next(100) {
            _ if !c.open && id < 4 && rng.next(3) > 0 => vec![
                1,
                id,
                rng.next(256),
                rng.next(256),
                1 + rng.next(8),
                1 + rng.next(6),
            ],
            0..=21 => {
                let n = if rng.next(20) == 0 {
                    rng.next(18)
                } else {
                    1 + rng.next(5)
                };
                let mut e = vec![2, id, n];
                e.extend((0..n).map(|_| rng.next(256)));
                e
            }
            22..=45 => vec![3, id, near(rng, c.una, seq(c.nxt + 256 - c.una))],
            46..=63 => vec![4, id, near(rng, c.rcv_nxt, 8), rng.next(256)],
            64..=68 => vec![5, id, near(rng, c.rcv_nxt, 1)],
            69..=74 => vec![6, id],
            75..=90 => {
                let span = if rng.next(4) == 0 { 40 } else { 6 };
                vec![7, 1 + rng.next(span)]
            }
            91..=95 => vec![8, id],
            _ => vec![
                1,
                id,
                rng.next(256),
                rng.next(256),
                rng.next(10),
                rng.next(10),
            ],
        };
        if v.len() + ev.len() > limit {
            // Sometimes end on a cut-off event or an unknown opcode.
            match rng.next(6) {
                0 => v.extend(&ev[..ev.len() - 1]),
                1 => v.push(9 + rng.next(50)),
                _ => {}
            }
            return v;
        }
        let _ = sim.run(ev[0], &ev[1..]);
        v.extend(ev);
    }
}

/// The visible cases, then (if `hidden`) the edge cases and 12 seeded ones.
pub fn cases(hidden: bool) -> Vec<Vec<u32>> {
    let mut out = visible();
    if hidden {
        out.extend(edge());
        let mut rng = Lcg(0x7EA5_0003);
        out.extend((0..12).map(|_| seeded(&mut rng)));
    }
    out
}

use super::Mutation;

pub const MUTATIONS: &[Mutation] = &[
    Mutation {
        lang: "A",
        file: "seq.onu",
        from: "return (s + n) % 256;",
        to: "return s + n;",
        why: "sequence numbers do not wrap at 256",
    },
    Mutation {
        lang: "A",
        file: "sender.onu",
        from: "        timer::stop(&mut s.timer);\n    }\n",
        to: "        timer::stop(&mut s.timer);\n    } else {\n        s.timer.left = s.timer.rto;\n    }\n",
        why: "a new ack that leaves bytes in flight restarts the timer",
    },
    Mutation {
        lang: "A",
        file: "sender.onu",
        from: "if s.closing && s.len == 0 && !s.fin_sent {",
        to: "if s.closing && s.sent == s.len && !s.fin_sent {",
        why: "the FIN goes out once every byte is sent, not acked",
    },
    Mutation {
        lang: "A",
        file: "sender.onu",
        from: "    if d == 0 {\n        if flight > 0 {\n",
        to: "    if d == 0 {\n        timer::reset_backoff(&mut s.timer);\n        if flight > 0 {\n",
        why: "a duplicate ack resets the timeout and the retry count",
    },
    Mutation {
        lang: "rust",
        file: "sender.rs",
        from: "        if d == flight {\n            self.timer.stop();\n        }\n",
        to: "        if d == flight {\n            self.timer.stop();\n        } else {\n            self.timer.restart(self.backoff.rto());\n        }\n",
        why: "a new ack that leaves bytes in flight restarts the timer",
    },
    Mutation {
        lang: "rust",
        file: "net.rs",
        from: "for slot in 0..CONNS {\n            if self.exec.live(slot) {\n                self.exec.cancel(slot);",
        to: "for slot in (0..CONNS).rev() {\n            if self.exec.live(slot) {\n                self.exec.cancel(slot);",
        why: "the connections open at the end are closed in the wrong order",
    },
    Mutation {
        lang: "rust",
        file: "sender.rs",
        from: "            if flight > 0 {\n                self.dups += 1;",
        to: "            {\n                self.dups += 1;",
        why: "a duplicate ack with nothing in flight counts toward the fast retransmit",
    },
    Mutation {
        lang: "rust",
        file: "timer.rs",
        from: "self.current = (self.current * 2).min(MAX_RTO);",
        to: "self.current = (self.current * 2).min(MAX_RTO * 2);",
        why: "the timeout doubles past 32",
    },
    Mutation {
        lang: "python",
        file: "sender.py",
        from: "self.nxt = seq(self.nxt + 1)",
        to: "self.nxt = self.nxt + 1",
        why: "sequence numbers do not wrap at 256",
    },
    Mutation {
        lang: "python",
        file: "sender.py",
        from: "if self.closing and not self.buf and not self.fin_sent:",
        to: "if self.closing and self.sent == len(self.buf) and not self.fin_sent:",
        why: "the FIN goes out once every byte is sent, not acked",
    },
    Mutation {
        lang: "python",
        file: "sender.py",
        from: "        if d == 0:\n            if flight > 0:\n",
        to: "        if d == 0:\n            self.left = self.rto if flight > 0 else 0\n            if flight > 0:\n",
        why: "a duplicate ack restarts the timer",
    },
    Mutation {
        lang: "python",
        file: "sender.py",
        from: "if self.retries == MAX_RETRIES:",
        to: "if self.retries > MAX_RETRIES:",
        why: "the connection survives a fifth timeout",
    },
    Mutation {
        lang: "ts",
        file: "sender.ts",
        from: "this.nxt = seq(this.nxt + 1);",
        to: "this.nxt = this.nxt + 1;",
        why: "sequence numbers do not wrap at 256",
    },
    Mutation {
        lang: "ts",
        file: "sender.ts",
        from: "if (d === flight) this.left = 0;",
        to: "this.left = d === flight ? 0 : this.rto;",
        why: "a new ack that leaves bytes in flight restarts the timer",
    },
    Mutation {
        lang: "ts",
        file: "receiver.ts",
        from: "if (ahead < WINDOW && !this.peerFin) {",
        to: "if (ahead <= WINDOW && !this.peerFin) {",
        why: "the receive window holds 9 sequence numbers",
    },
    Mutation {
        lang: "ts",
        file: "receiver.ts",
        from: "if (this.held.has(s)) status = DUPLICATE;\n      else this.held.set(s, b);",
        to: "if (this.held.has(s)) status = DUPLICATE;\n      this.held.set(s, b);",
        why: "a duplicate segment replaces the byte held",
    },
];
