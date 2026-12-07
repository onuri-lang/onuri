//! The receiving half of a connection: the receive window, delivery, acks, the peer's FIN.

use std::collections::HashMap;

use crate::error::Status;
use crate::link::Wire;
use crate::seq::{Seq, ack_word};

/// Sequence numbers `rcv` to `rcv + 7` may be held; up to 8 before `rcv` are old duplicates.
const WINDOW: u32 = 8;

pub struct Receiver {
    rcv: Seq,
    /// The byte held for each sequence number ahead of `rcv`.
    held: HashMap<u32, u32>,
    peer_fin: bool,
}

impl Receiver {
    pub fn new(irs: Seq) -> Receiver {
        Receiver {
            rcv: irs,
            held: HashMap::new(),
            peer_fin: false,
        }
    }

    pub fn rcv(&self) -> u32 {
        self.rcv.value()
    }

    pub fn peer_fin(&self) -> bool {
        self.peer_fin
    }

    /// Deliberately inefficient variant (ADR-0054): a fresh map is built from the old one, every
    /// entry re-inserted, for every event that names the connection.
    pub fn rebuild(&mut self) {
        let mut fresh = HashMap::new();
        for (k, v) in self.held.iter() {
            fresh.insert(*k, *v);
        }
        self.held = fresh;
    }

    /// Classifies a segment by its sequence number, holding its byte if it is new.
    fn take(&mut self, s: Seq, b: u32) -> Result<(), Status> {
        let ahead = s.since(self.rcv);
        if ahead < WINDOW && !self.peer_fin {
            if self.held.contains_key(&s.value()) {
                return Err(Status::Duplicate);
            }
            self.held.insert(s.value(), b);
            return Ok(());
        }
        let back = self.rcv.since(s);
        if (1..=WINDOW).contains(&back) {
            Err(Status::Duplicate)
        } else {
            Err(Status::Stale)
        }
    }

    /// Moves `rcv` past the held bytes that are now in order; gives them.
    fn deliver(&mut self) -> Vec<u32> {
        let mut got = Vec::new();
        while let Some(b) = self.held.remove(&self.rcv.value()) {
            got.push(b);
            self.rcv = self.rcv.next();
        }
        got
    }

    /// A data segment: gives the bytes delivered, or status 7 or 8. Acks in every case.
    pub fn data(&mut self, s: Seq, b: u32, wire: &Wire) -> Result<Vec<u32>, Status> {
        let taken = self.take(s, b);
        let got = self.deliver();
        wire.totals.borrow_mut().delivered += got.len() as u32;
        wire.ack(ack_word(self.rcv));
        taken.map(|()| got)
    }

    /// The peer's FIN at sequence number `s`: status 0, 7 or 8. Acks in every case.
    pub fn fin(&mut self, s: Seq, wire: &Wire) -> Result<(), Status> {
        let status = if self.peer_fin {
            if s.next() == self.rcv {
                Err(Status::Duplicate)
            } else {
                Err(Status::Stale)
            }
        } else if s == self.rcv {
            self.peer_fin = true;
            self.held.clear();
            self.rcv = s.next();
            Ok(())
        } else {
            Err(Status::Stale)
        };
        wire.ack(ack_word(self.rcv));
        status
    }
}
