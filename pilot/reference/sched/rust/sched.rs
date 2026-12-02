//! The scheduler's state and what ends every step: logging priority changes and the
//! dispatch.

use crate::error::{Failure, Result};
use crate::log::{Log, WaitsFor};
use crate::mutex::{Mutexes, Waiter};
use crate::ready::ReadyLine;
use crate::semaphore::Semaphores;
use crate::task::{State, Tasks};

/// Ticks a task runs before it lets a ready task of equal priority have the CPU.
const SLICE: u32 = 4;

pub struct Scheduler {
    pub tasks: Tasks,
    pub ready: ReadyLine,
    pub mutexes: Mutexes,
    pub semaphores: Semaphores,
    pub log: Log,
    /// The running task; `None` when the CPU is idle.
    pub current: Option<usize>,
    /// Ticks the running task has run since it last started running.
    pub used: u32,
    pub clock: u32,
    /// Counts the waits started, to order waiters.
    waits: u32,
}

impl Scheduler {
    pub fn new() -> Scheduler {
        Scheduler {
            tasks: Tasks::new(),
            ready: ReadyLine::new(),
            mutexes: Mutexes::new(),
            semaphores: Semaphores::new(),
            log: Log::default(),
            current: None,
            used: 0,
            clock: 0,
            waits: 0,
        }
    }

    pub fn effective(&self, t: usize) -> u32 {
        self.mutexes.effective(&self.tasks, t)
    }

    /// Error 5 unless a task runs; that task.
    pub fn running(&self) -> Result<usize> {
        self.current.ok_or(Failure::Idle)
    }

    /// Puts `t` at the back of the ready line.
    pub fn make_ready(&mut self, t: usize) {
        self.tasks.get_mut(t).state = State::Ready;
        self.ready.push_back(t);
    }

    /// Wakes `t`: it goes to the back of the line.
    pub fn wake(&mut self, t: usize) {
        self.log.woken(t);
        self.make_ready(t);
    }

    /// The running task leaves the CPU.
    pub fn leave_cpu(&mut self) {
        self.current = None;
    }

    /// The running task `r` starts to wait.
    pub fn start_wait(&mut self, r: usize, what: WaitsFor) {
        self.waits += 1;
        let w = Waiter {
            task: r,
            since: self.waits,
        };
        match what {
            WaitsFor::Mutex(m) => self.mutexes.add_waiter(m, w),
            WaitsFor::Semaphore(s) => self.semaphores.add_waiter(s, w),
        }
        self.tasks.get_mut(r).state = State::Waiting(what);
        self.log.waits(r, what);
        self.leave_cpu();
    }

    /// The owner lets mutex `m` go; its first waiter, if any, takes it and is woken.
    pub fn release(&mut self, m: usize) {
        if let Some(w) = self.mutexes.hand_over(&self.tasks, m) {
            self.wake(w);
        }
    }

    fn start(&mut self, t: usize) {
        self.ready.remove(t);
        self.tasks.get_mut(t).state = State::Running;
        self.current = Some(t);
        self.used = 0;
        self.log.started(t);
    }

    /// Logs every effective priority that changed since it was last logged.
    fn log_priorities(&mut self) {
        for t in self.tasks.live() {
            let e = self.effective(t);
            if e != self.tasks.get(t).shown {
                self.tasks.get_mut(t).shown = e;
                self.log.priority(t, e);
            }
        }
    }

    /// The end of a step: priorities, then the dispatch. `busy`: a task ran when the step
    /// began; `tick`: the step is a tick (time slices end only then).
    pub fn end_step(&mut self, busy: bool, tick: bool) {
        self.log_priorities();
        let first = self.ready.first(|t| self.effective(t));
        match (self.current, first) {
            (None, None) => {
                if busy {
                    self.log.idle();
                }
            }
            (None, Some(h)) => self.start(h),
            (Some(r), Some(h)) => {
                let (er, eh) = (self.effective(r), self.effective(h));
                if eh > er {
                    self.tasks.get_mut(r).state = State::Ready;
                    self.ready.push_front(r);
                    self.start(h);
                } else if tick && self.used >= SLICE && eh == er {
                    self.make_ready(r);
                    self.start(h);
                }
            }
            (Some(_), None) => {}
        }
    }

    /// One tick: the clock, the running task's slice, the sleepers whose time has come.
    pub fn tick(&mut self) {
        let busy = self.current.is_some();
        self.clock += 1;
        if busy {
            self.used += 1;
        }
        for t in self.tasks.due(self.clock) {
            self.wake(t);
        }
        self.end_step(busy, true);
    }

    /// The totals of "At the end".
    pub fn totals(&self) -> Vec<u32> {
        let mut out = vec![
            self.log.switches,
            self.log.changes,
            self.log.deadlocks,
            self.clock,
        ];
        out.extend(self.mutexes.owners());
        out
    }
}
