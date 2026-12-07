//! A connection as an async task: it owns its link, awaits one message at a time from its
//! mailbox, runs it on its sender and receiver, and ends when the handshake is done or the
//! retry limit is reached. Ending (or being cancelled) drops the link, which closes it.

use std::rc::Rc;

use crate::error::{Outcome, Status};
use crate::link::{Link, SharedTotals, Wire};
use crate::mailbox::{Mailbox, Msg, Reply};
use crate::reader::Event;
use crate::receiver::Receiver;
use crate::sender::{AckKind, Sender};
use crate::seq::Seq;
use crate::timer::Expiry;

/// The operands of OPEN, checked by the caller.
#[derive(Debug, Clone, Copy)]
pub struct Params {
    pub isn: u32,
    pub irs: u32,
    pub window: u32,
    pub rto: u32,
}

struct Conn {
    tx: Sender,
    rx: Receiver,
}

/// Whether the connection goes on after a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Next {
    Continue,
    Finished,
    Aborted,
}

impl Conn {
    fn new(p: Params) -> Conn {
        Conn {
            tx: Sender::new(Seq::new(p.isn), p.window, p.rto),
            rx: Receiver::new(Seq::new(p.irs)),
        }
    }

    fn finished(&self) -> bool {
        self.tx.done() && self.rx.peer_fin()
    }

    /// Runs an event that names this connection, after its connection checks.
    fn event(&mut self, ev: &Event, wire: &Wire) -> Outcome {
        self.rx.rebuild();
        match *ev {
            Event::Write { ref bytes, .. } => {
                self.tx.check_write(bytes)?;
                self.tx.write(bytes, wire);
                Ok(vec![])
            }
            Event::Ack { a, .. } => {
                if a > 255 {
                    return Err(Status::BadArg);
                }
                match self.tx.ack(Seq::new(a), wire) {
                    AckKind::New => Ok(vec![]),
                    AckKind::Duplicate => Err(Status::Duplicate),
                    AckKind::Stale => Err(Status::Stale),
                }
            }
            Event::Data { s, b, .. } => {
                if s > 255 || b > 255 {
                    return Err(Status::BadArg);
                }
                let got = self.rx.data(Seq::new(s), b, wire)?;
                let mut out = vec![got.len() as u32];
                out.extend(got);
                Ok(out)
            }
            Event::Fin { s, .. } => {
                if s > 255 {
                    return Err(Status::BadArg);
                }
                self.rx.fin(Seq::new(s), wire)?;
                Ok(vec![])
            }
            Event::Close { .. } => {
                self.tx.close(wire)?;
                Ok(vec![])
            }
            Event::Stat { .. } => {
                let mut out = self.tx.stat().to_vec();
                out.push(self.rx.rcv());
                Ok(out)
            }
            Event::Open { .. } | Event::Tick { .. } => {
                unreachable!("OPEN and TICK are not posted to a connection")
            }
        }
    }

    /// Runs one message; gives the reply and whether the connection goes on.
    fn message(&mut self, msg: Msg, wire: &Wire) -> (Reply, Next) {
        match msg {
            Msg::Tick => match self.tx.tick(wire) {
                None => (Reply::Ticked(false), Next::Continue),
                Some(Expiry::Retransmit(_)) => (Reply::Ticked(true), Next::Continue),
                Some(Expiry::Abort) => (Reply::Ticked(true), Next::Aborted),
            },
            Msg::Event(ev) => {
                let outcome = self.event(&ev, wire);
                let next = if self.finished() {
                    Next::Finished
                } else {
                    Next::Continue
                };
                (Reply::Outcome(outcome), next)
            }
        }
    }
}

/// The task of one open connection.
pub async fn connection(link: Link, p: Params, inbox: Rc<Mailbox>, totals: SharedTotals) {
    let mut conn = Conn::new(p);
    loop {
        let msg = inbox.next().await;
        let wire = Wire {
            link: &link,
            totals: &totals,
        };
        let (reply, next) = conn.message(msg, &wire);
        inbox.reply(reply);
        match next {
            Next::Continue => {}
            Next::Finished => {
                totals.borrow_mut().finished += 1;
                return;
            }
            Next::Aborted => {
                totals.borrow_mut().aborted += 1;
                return;
            }
        }
    }
}
