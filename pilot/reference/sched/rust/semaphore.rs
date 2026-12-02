//! The 4 counting semaphores.

use crate::error::{Failure, Result};
use crate::mutex::{Waiter, take_first};

pub const SEMAPHORES: usize = 4;
const MAX_COUNT: u32 = 15;

#[derive(Default)]
struct Semaphore {
    count: u32,
    waiters: Vec<Waiter>,
}

/// What `DOWN` does to the running task.
pub enum Down {
    /// A unit was free: the task goes on running.
    Took,
    /// No unit: the task waits.
    Waits,
}

pub struct Semaphores {
    s: [Option<Semaphore>; SEMAPHORES + 1],
}

impl Semaphores {
    pub fn new() -> Semaphores {
        Semaphores {
            s: Default::default(),
        }
    }

    pub fn create(&mut self, s: usize, n: u32) -> Result<()> {
        if self.s[s].is_some() {
            return Err(Failure::SemExists);
        }
        self.s[s] = Some(Semaphore {
            count: n,
            waiters: Vec::new(),
        });
        Ok(())
    }

    fn get(&mut self, s: usize) -> Result<&mut Semaphore> {
        self.s[s].as_mut().ok_or(Failure::NoSem)
    }

    /// Error 6 unless `s` exists.
    pub fn exists(&mut self, s: usize) -> Result<()> {
        self.get(s).map(|_| ())
    }

    pub fn down(&mut self, s: usize) -> Result<Down> {
        let sem = self.get(s)?;
        if sem.count > 0 {
            sem.count -= 1;
            Ok(Down::Took)
        } else {
            Ok(Down::Waits)
        }
    }

    pub fn add_waiter(&mut self, s: usize, w: Waiter) {
        if let Some(sem) = self.s[s].as_mut() {
            sem.waiters.push(w);
        }
    }

    /// `UP`: the first waiter (returned, to be woken) takes the unit, or the count goes up.
    pub fn up(&mut self, s: usize, eff: impl Fn(usize) -> u32) -> Result<Option<usize>> {
        let sem = self.get(s)?;
        if let Some(t) = take_first(&mut sem.waiters, eff) {
            return Ok(Some(t));
        }
        if sem.count == MAX_COUNT {
            return Err(Failure::Overflow);
        }
        sem.count += 1;
        Ok(None)
    }
}
