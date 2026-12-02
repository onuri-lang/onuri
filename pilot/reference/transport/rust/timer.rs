//! The retransmission timer of a sender and its timeout with backoff.

/// The timeout may double up to this many ticks.
const MAX_RTO: u32 = 32;
/// The timeout that makes the retry count reach this aborts the connection.
pub const MAX_RETRIES: u32 = 5;

/// A countdown in ticks, stopped or running.
#[derive(Debug, Default)]
pub struct Timer {
    left: Option<u32>,
}

impl Timer {
    /// Starts the timer with `ticks`, unless it is already running.
    pub fn start_if_stopped(&mut self, ticks: u32) {
        if self.left.is_none() {
            self.left = Some(ticks);
        }
    }

    /// Starts the timer again with `ticks`, whether it runs or not.
    pub fn restart(&mut self, ticks: u32) {
        self.left = Some(ticks);
    }

    pub fn stop(&mut self) {
        self.left = None;
    }

    /// Counts one tick down; gives whether the timer expired (it is then stopped).
    pub fn tick(&mut self) -> bool {
        match self.left {
            Some(1) => {
                self.left = None;
                true
            }
            Some(n) => {
                self.left = Some(n - 1);
                false
            }
            None => false,
        }
    }

    /// Ticks left, 0 when stopped.
    pub fn left(&self) -> u32 {
        self.left.unwrap_or(0)
    }
}

/// The retransmission timeout: `r` from OPEN, doubled at each timeout, and the retry count.
#[derive(Debug)]
pub struct Backoff {
    initial: u32,
    current: u32,
    retries: u32,
}

/// What a timeout leads to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Expiry {
    /// Retransmit the oldest segment in flight and start the timer with the new timeout.
    Retransmit(u32),
    /// The retry limit: close the connection.
    Abort,
}

impl Backoff {
    pub fn new(r: u32) -> Backoff {
        Backoff {
            initial: r,
            current: r,
            retries: 0,
        }
    }

    pub fn rto(&self) -> u32 {
        self.current
    }

    /// A timeout: count it and double the timeout, or give up.
    pub fn expired(&mut self) -> Expiry {
        self.retries += 1;
        if self.retries == MAX_RETRIES {
            return Expiry::Abort;
        }
        self.current = (self.current * 2).min(MAX_RTO);
        Expiry::Retransmit(self.current)
    }

    /// A new ack: the timeout is `r` again and the retry count 0.
    pub fn reset(&mut self) {
        self.current = self.initial;
        self.retries = 0;
    }
}
