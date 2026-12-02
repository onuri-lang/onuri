//! The sending half of a connection: the buffer, the window, the timer, acks and the FIN.

use std::collections::VecDeque;

use crate::error::Status;
use crate::link::Wire;
use crate::seq::{Seq, data_word, fin_word};
use crate::timer::{Backoff, Expiry, Timer};

/// Bytes a sender keeps until they are acked.
pub const BUFFER: usize = 16;
/// The duplicate ack that triggers a fast retransmit.
const FAST_RETRANSMIT: u32 = 3;

pub struct Sender {
    una: Seq,
    nxt: Seq,
    window: usize,
    /// Bytes not yet acked, the one with sequence number `una` first.
    buf: VecDeque<u32>,
    /// How many of `buf` are in flight.
    sent: usize,
    timer: Timer,
    backoff: Backoff,
    dups: u32,
    closing: bool,
    fin_sent: bool,
    done: bool,
}

/// What an ack did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AckKind {
    New,
    Duplicate,
    Stale,
}

impl Sender {
    pub fn new(isn: Seq, window: u32, rto: u32) -> Sender {
        Sender {
            una: isn,
            nxt: isn,
            window: window as usize,
            buf: VecDeque::new(),
            sent: 0,
            timer: Timer::default(),
            backoff: Backoff::new(rto),
            dups: 0,
            closing: false,
            fin_sent: false,
            done: false,
        }
    }

    /// Segments in flight: bytes sent and not acked, plus the FIN once sent and not acked.
    fn in_flight(&self) -> u32 {
        self.nxt.since(self.una)
    }

    /// Whether the FIN has been acked.
    pub fn done(&self) -> bool {
        self.done
    }

    /// The checks of WRITE after the connection's own: 5, 4, 6.
    pub fn check_write(&self, bytes: &[u32]) -> Result<(), Status> {
        if self.closing {
            return Err(Status::Closing);
        }
        if bytes.is_empty() || bytes.len() > BUFFER || bytes.iter().any(|&b| b > 255) {
            return Err(Status::BadArg);
        }
        if self.buf.len() + bytes.len() > BUFFER {
            return Err(Status::Full);
        }
        Ok(())
    }

    pub fn write(&mut self, bytes: &[u32], wire: &Wire) {
        self.buf.extend(bytes.iter().copied());
        self.pump(wire);
    }

    pub fn close(&mut self, wire: &Wire) -> Result<(), Status> {
        if self.closing {
            return Err(Status::Closing);
        }
        self.closing = true;
        self.pump(wire);
        Ok(())
    }

    /// Sends a new segment: the next sequence number, and the timer if it is stopped.
    fn send_new(&mut self, word: u32, wire: &Wire) {
        self.nxt = self.nxt.next();
        self.timer.start_if_stopped(self.backoff.rto());
        wire.first(word);
    }

    /// Sends what the window allows, then the FIN once every byte is acked.
    fn pump(&mut self, wire: &Wire) {
        while self.sent < self.buf.len() && self.sent < self.window {
            let word = data_word(self.nxt, self.buf[self.sent]);
            self.sent += 1;
            self.send_new(word, wire);
        }
        if self.closing && self.buf.is_empty() && !self.fin_sent {
            self.fin_sent = true;
            self.send_new(fin_word(self.nxt), wire);
        }
    }

    /// Sends the oldest segment in flight again: a byte, or the FIN.
    fn retransmit(&self, wire: &Wire) {
        let word = if self.sent > 0 {
            data_word(self.una, self.buf[0])
        } else {
            fin_word(self.una)
        };
        wire.again(word);
    }

    /// A cumulative ack: `a` is the sequence number the peer expects next.
    pub fn ack(&mut self, a: Seq, wire: &Wire) -> AckKind {
        let flight = self.in_flight();
        let d = a.since(self.una);
        if d == 0 {
            if flight > 0 {
                self.dups += 1;
                if self.dups == FAST_RETRANSMIT {
                    self.retransmit(wire);
                }
            }
            return AckKind::Duplicate;
        }
        if d > flight {
            return AckKind::Stale;
        }
        let bytes = (d as usize).min(self.sent);
        self.buf.drain(..bytes);
        self.sent -= bytes;
        self.una = a;
        self.dups = 0;
        self.backoff.reset();
        if d == flight {
            self.timer.stop();
        }
        if d as usize > bytes {
            self.done = true;
        } else {
            self.pump(wire);
        }
        AckKind::New
    }

    /// One tick of the timer: `None`, or what its expiry led to.
    pub fn tick(&mut self, wire: &Wire) -> Option<Expiry> {
        if !self.timer.tick() {
            return None;
        }
        let what = self.backoff.expired();
        if let Expiry::Retransmit(rto) = what {
            self.retransmit(wire);
            self.timer.restart(rto);
        }
        Some(what)
    }

    /// `una`, `nxt`, the bytes in the buffer, `rto` and the ticks left, as STAT shows them.
    pub fn stat(&self) -> [u32; 5] {
        [
            self.una.value(),
            self.nxt.value(),
            self.buf.len() as u32,
            self.backoff.rto(),
            self.timer.left(),
        ]
    }
}
