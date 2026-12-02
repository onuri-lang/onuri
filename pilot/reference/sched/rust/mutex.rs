//! The 4 mutexes: owners, waiters, priority inheritance and deadlock detection.

use crate::task::Tasks;

pub const MUTEXES: usize = 4;

/// A task waiting for a mutex or a semaphore, with the moment it started waiting.
#[derive(Debug, Clone, Copy)]
pub struct Waiter {
    pub task: usize,
    pub since: u32,
}

/// Removes and returns the waiter that goes first: the highest effective priority, then the
/// one that started waiting first.
pub fn take_first(waiters: &mut Vec<Waiter>, eff: impl Fn(usize) -> u32) -> Option<usize> {
    let mut best: Option<usize> = None;
    for (i, w) in waiters.iter().enumerate() {
        best = match best {
            None => Some(i),
            Some(b) => {
                let (pb, pw) = (eff(waiters[b].task), eff(w.task));
                if pw > pb || (pw == pb && w.since < waiters[b].since) {
                    Some(i)
                } else {
                    Some(b)
                }
            }
        };
    }
    best.map(|i| waiters.remove(i).task)
}

pub struct Mutexes {
    owner: [Option<usize>; MUTEXES + 1],
    waiters: [Vec<Waiter>; MUTEXES + 1],
}

impl Mutexes {
    pub fn new() -> Mutexes {
        Mutexes {
            owner: [None; MUTEXES + 1],
            waiters: Default::default(),
        }
    }

    pub fn owner(&self, m: usize) -> Option<usize> {
        self.owner[m]
    }

    pub fn take(&mut self, m: usize, t: usize) {
        self.owner[m] = Some(t);
    }

    pub fn add_waiter(&mut self, m: usize, w: Waiter) {
        self.waiters[m].push(w);
    }

    /// The mutexes `t` holds, in order of number.
    pub fn held_by(&self, t: usize) -> Vec<usize> {
        (1..=MUTEXES).filter(|&m| self.owner[m] == Some(t)).collect()
    }

    /// The mutexes held as `STAT` gives them: bit `m - 1` for mutex `m`.
    pub fn held_bits(&self, t: usize) -> u32 {
        self.held_by(t).iter().map(|&m| 1 << (m - 1)).sum()
    }

    /// The effective priority of `t`: its base priority, raised to the effective priority of
    /// every task waiting for a mutex it holds (and so, through them, along whole chains).
    pub fn effective(&self, tasks: &Tasks, t: usize) -> u32 {
        let mut e = tasks.get(t).base;
        for m in self.held_by(t) {
            for w in &self.waiters[m] {
                e = e.max(self.effective(tasks, w.task));
            }
        }
        e
    }

    /// The cycle that `r` waiting for mutex `m` would close: `r`, then the owners reached
    /// from `m`'s owner along the mutexes they wait for. `None` if the chain ends elsewhere.
    pub fn cycle(&self, tasks: &Tasks, r: usize, m: usize) -> Option<Vec<usize>> {
        let mut chain = vec![r];
        let mut x = self.owner[m]?;
        loop {
            if x == r {
                return Some(chain);
            }
            chain.push(x);
            let wanted = tasks.get(x).mutex_wanted()?;
            x = self.owner[wanted]?;
        }
    }

    /// Lets `m` go: its first waiter becomes the owner (returned, to be woken), or it is
    /// free.
    pub fn hand_over(&mut self, tasks: &Tasks, m: usize) -> Option<usize> {
        let mut waiters = std::mem::take(&mut self.waiters[m]);
        let next = take_first(&mut waiters, |t| self.effective(tasks, t));
        self.waiters[m] = waiters;
        self.owner[m] = next;
        next
    }

    /// The owners of mutexes 1 to 4, 0 for a free one.
    pub fn owners(&self) -> Vec<u32> {
        (1..=MUTEXES)
            .map(|m| self.owner[m].map_or(0, |t| t as u32))
            .collect()
    }
}
