//! A connection task's mailbox: the main loop posts one message at a time, the task awaits it
//! and leaves its outcome for the main loop to read.

use std::cell::RefCell;
use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};

use crate::error::Outcome;
use crate::reader::Event;

/// What a connection task is asked to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Msg {
    /// An event that names the connection (not OPEN, not TICK).
    Event(Event),
    /// One tick of the clock.
    Tick,
}

/// What a connection task answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    /// The outcome of an event.
    Outcome(Outcome),
    /// Whether the tick made the timer expire.
    Ticked(bool),
}

#[derive(Default)]
pub struct Mailbox {
    msg: RefCell<Option<Msg>>,
    reply: RefCell<Option<Reply>>,
    waker: RefCell<Option<Waker>>,
}

impl Mailbox {
    /// Posts a message and wakes the task that waits for one.
    pub fn post(&self, msg: Msg) {
        assert!(self.msg.borrow().is_none(), "one message at a time");
        *self.msg.borrow_mut() = Some(msg);
        if let Some(w) = self.waker.borrow_mut().take() {
            w.wake();
        }
    }

    /// The next message, once one is posted.
    pub fn next(&self) -> Next<'_> {
        Next { mailbox: self }
    }

    pub fn reply(&self, reply: Reply) {
        *self.reply.borrow_mut() = Some(reply);
    }

    /// The task's answer to the last message.
    pub fn take_reply(&self) -> Reply {
        self.reply
            .borrow_mut()
            .take()
            .expect("the task answers every message")
    }
}

/// The leaf future of a connection task: ready when a message is posted.
pub struct Next<'a> {
    mailbox: &'a Mailbox,
}

impl Future for Next<'_> {
    type Output = Msg;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Msg> {
        match self.mailbox.msg.borrow_mut().take() {
            Some(msg) => Poll::Ready(msg),
            None => {
                *self.mailbox.waker.borrow_mut() = Some(cx.waker().clone());
                Poll::Pending
            }
        }
    }
}
