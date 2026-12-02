//! The link a connection sends on, and the totals every connection adds to.

use std::cell::RefCell;
use std::rc::Rc;

/// An open connection of the host. Dropping it closes it, exactly once.
pub struct Link {
    handle: i32,
    id: u32,
}

impl Link {
    pub fn open(id: u32) -> Link {
        Link {
            handle: crate::host::conn_open(id),
            id,
        }
    }

    pub fn id(&self) -> u32 {
        self.id
    }

    pub fn send(&self, word: u32) {
        crate::host::conn_send(self.handle, word);
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        crate::host::conn_close(self.handle);
    }
}

/// The six totals reported at the end.
#[derive(Debug, Default)]
pub struct Totals {
    pub first: u32,
    pub retransmits: u32,
    pub acks: u32,
    pub delivered: u32,
    pub finished: u32,
    pub aborted: u32,
}

impl Totals {
    pub fn words(&self) -> [u32; 6] {
        [
            self.first,
            self.retransmits,
            self.acks,
            self.delivered,
            self.finished,
            self.aborted,
        ]
    }
}

/// The totals, shared by the connection tasks and the main loop.
pub type SharedTotals = Rc<RefCell<Totals>>;

/// What a connection sends with: its link and the shared totals.
pub struct Wire<'a> {
    pub link: &'a Link,
    pub totals: &'a SharedTotals,
}

impl Wire<'_> {
    /// A segment sent for the first time.
    pub fn first(&self, word: u32) {
        self.totals.borrow_mut().first += 1;
        self.link.send(word);
    }

    /// A segment sent again.
    pub fn again(&self, word: u32) {
        self.totals.borrow_mut().retransmits += 1;
        self.link.send(word);
    }

    /// A receiver's ack.
    pub fn ack(&self, word: u32) {
        self.totals.borrow_mut().acks += 1;
        self.link.send(word);
    }
}
