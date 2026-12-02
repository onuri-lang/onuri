//! The log of one command, and the counts kept over the whole run.

const RUN: u32 = 100;
const WAKE: u32 = 200;
const WAIT: u32 = 300;
const PRIORITY: u32 = 400;
const IDLE: u32 = 500;

/// What a waiting task waits for; it decides the last digit of its wait word.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaitsFor {
    Mutex(usize),
    Semaphore(usize),
}

impl WaitsFor {
    fn digit(self) -> u32 {
        match self {
            WaitsFor::Mutex(m) => m as u32,
            WaitsFor::Semaphore(s) => 4 + s as u32,
        }
    }
}

#[derive(Default)]
pub struct Log {
    words: Vec<u32>,
    /// Over the whole run: tasks started, priority changes, deadlocks refused.
    pub switches: u32,
    pub changes: u32,
    pub deadlocks: u32,
}

impl Log {
    /// Starts the log of a new command.
    pub fn clear(&mut self) {
        self.words.clear();
    }

    pub fn words(&self) -> &[u32] {
        &self.words
    }

    pub fn started(&mut self, t: usize) {
        self.switches += 1;
        self.words.push(RUN + t as u32);
    }

    pub fn woken(&mut self, t: usize) {
        self.words.push(WAKE + t as u32);
    }

    pub fn waits(&mut self, t: usize, what: WaitsFor) {
        self.words.push(WAIT + 10 * t as u32 + what.digit());
    }

    pub fn priority(&mut self, t: usize, p: u32) {
        self.changes += 1;
        self.words.push(PRIORITY + 10 * t as u32 + p);
    }

    pub fn idle(&mut self) {
        self.words.push(IDLE);
    }

    pub fn deadlock(&mut self) {
        self.deadlocks += 1;
    }
}
