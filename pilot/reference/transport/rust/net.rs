//! The four connection slots: OPEN starts a task, other events go to the task's mailbox, a
//! TICK goes to every live task in order of connection number, one tick at a time.

use std::rc::Rc;

use crate::conn::{Params, connection};
use crate::error::{Outcome, Status};
use crate::exec::Executor;
use crate::link::{Link, SharedTotals};
use crate::mailbox::{Mailbox, Msg, Reply};
use crate::reader::Event;

pub const CONNS: usize = 4;
const MAX_TICKS: u32 = 100;

pub struct Net {
    exec: Executor,
    inboxes: Vec<Rc<Mailbox>>,
    totals: SharedTotals,
}

impl Net {
    pub fn new() -> Net {
        Net {
            exec: Executor::new(CONNS),
            inboxes: (0..CONNS).map(|_| Rc::new(Mailbox::default())).collect(),
            totals: SharedTotals::default(),
        }
    }

    /// Runs one event to its outcome.
    pub fn run(&mut self, ev: Event) -> Outcome {
        match ev {
            Event::Tick { k } => self.ticks(k),
            Event::Open { c, isn, irs, w, r } => self.open(c, isn, irs, w, r),
            _ => {
                let c = ev.conn().expect("the event names a connection");
                let slot = self.slot(c)?;
                if !self.exec.live(slot) {
                    return Err(Status::NotOpen);
                }
                match self.send(slot, Msg::Event(ev)) {
                    Reply::Outcome(o) => o,
                    Reply::Ticked(_) => unreachable!("an event gets an outcome"),
                }
            }
        }
    }

    fn slot(&self, c: u32) -> Result<usize, Status> {
        if c as usize >= CONNS {
            return Err(Status::BadConn);
        }
        Ok(c as usize)
    }

    fn open(&mut self, c: u32, isn: u32, irs: u32, w: u32, r: u32) -> Outcome {
        let slot = self.slot(c)?;
        if self.exec.live(slot) {
            return Err(Status::IsOpen);
        }
        if isn > 255 || irs > 255 || !(1..=8).contains(&w) || !(1..=8).contains(&r) {
            return Err(Status::BadArg);
        }
        let p = Params {
            isn,
            irs,
            window: w,
            rto: r,
        };
        let link = Link::open(c);
        debug_assert_eq!(link.id(), c);
        let task = connection(link, p, self.inboxes[slot].clone(), self.totals.clone());
        self.exec.spawn(slot, task);
        self.exec.run();
        Ok(vec![])
    }

    /// Posts a message to the task in `slot`, runs the executor, and reads the reply.
    fn send(&mut self, slot: usize, msg: Msg) -> Reply {
        self.inboxes[slot].post(msg);
        self.exec.run();
        self.inboxes[slot].take_reply()
    }

    fn ticks(&mut self, k: u32) -> Outcome {
        if k == 0 || k > MAX_TICKS {
            return Err(Status::BadArg);
        }
        let mut timeouts = 0;
        for _ in 0..k {
            for slot in 0..CONNS {
                if !self.exec.live(slot) {
                    continue;
                }
                if let Reply::Ticked(true) = self.send(slot, Msg::Tick) {
                    timeouts += 1;
                }
            }
        }
        Ok(vec![timeouts])
    }

    /// Cancels every live task in order of connection number (each closes its link), then
    /// gives the totals.
    pub fn finish(mut self) -> [u32; 6] {
        for slot in 0..CONNS {
            if self.exec.live(slot) {
                self.exec.cancel(slot);
            }
        }
        self.totals.borrow().words()
    }
}
