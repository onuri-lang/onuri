//! The receiving half of a connection: the receive window, delivery, acks, the peer's FIN.

use crate::error::Status;
use crate::link::Wire;
use crate::seq::{Seq, ack_word};

/// Sequence numbers `rcv` to `rcv + 7` may be held; up to 8 before `rcv` are old duplicates.
const WINDOW: u32 = 8;

pub struct Receiver {
    rcv: Seq,
    /// The byte held for sequence number `rcv + i`, for `i` below `WINDOW`.
    held: [Option<u32>; WINDOW as usize],
    peer_fin: bool,
}

impl Receiver {
    pub fn new(irs: Seq) -> Receiver {
        Receiver {
            rcv: irs,
            held: [None; WINDOW as usize],
            peer_fin: false,
        }
    }

    pub fn rcv(&self) -> u32 {
        self.rcv.value()
    }

    pub fn peer_fin(&self) -> bool {
        self.peer_fin
    }

    /// Classifies a segment by its sequence number, holding its byte if it is new.
    fn take(&mut self, s: Seq, b: u32) -> Result<(), Status> {
        let ahead = s.since(self.rcv);
        if ahead < WINDOW && !self.peer_fin {
            let slot = &mut self.held[ahead as usize];
            if slot.is_some() {
                return Err(Status::Duplicate);
            }
            *slot = Some(b);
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
        while let Some(b) = self.held[0] {
            got.push(b);
            self.held.rotate_left(1);
            self.held[WINDOW as usize - 1] = None;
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
            self.held = [None; WINDOW as usize];
            self.rcv = s.next();
            Ok(())
        } else {
            Err(Status::Stale)
        };
        wire.ack(ack_word(self.rcv));
        status
    }
}
