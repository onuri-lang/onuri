//! The 8 tasks and their states.

use crate::log::WaitsFor;

pub const TASKS: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum State {
    #[default]
    Free,
    Ready,
    Running,
    Sleeping {
        until: u32,
    },
    Waiting(WaitsFor),
}

impl State {
    /// The state as `STAT` gives it.
    pub fn code(self) -> u32 {
        match self {
            State::Free => 0,
            State::Ready => 1,
            State::Running => 2,
            State::Sleeping { .. } => 3,
            State::Waiting(WaitsFor::Mutex(_)) => 4,
            State::Waiting(WaitsFor::Semaphore(_)) => 5,
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Task {
    pub state: State,
    pub base: u32,
    /// The effective priority last logged.
    pub shown: u32,
}

impl Task {
    pub fn live(&self) -> bool {
        self.state != State::Free
    }

    pub fn waits_for_mutex(&self, m: usize) -> bool {
        self.state == State::Waiting(WaitsFor::Mutex(m))
    }

    /// The mutex the task waits for, if it waits for one.
    pub fn mutex_wanted(&self) -> Option<usize> {
        match self.state {
            State::Waiting(WaitsFor::Mutex(m)) => Some(m),
            _ => None,
        }
    }
}

/// Tasks 1 to 8 (slot 0 is never used).
pub struct Tasks {
    t: [Task; TASKS + 1],
}

impl Tasks {
    pub fn new() -> Tasks {
        Tasks {
            t: [Task::default(); TASKS + 1],
        }
    }

    pub fn get(&self, t: usize) -> &Task {
        &self.t[t]
    }

    pub fn get_mut(&mut self, t: usize) -> &mut Task {
        &mut self.t[t]
    }

    pub fn numbers() -> impl Iterator<Item = usize> {
        1..=TASKS
    }

    pub fn spawn(&mut self, t: usize, base: u32) {
        self.t[t] = Task {
            state: State::Ready,
            base,
            shown: base,
        };
    }

    pub fn free(&mut self, t: usize) {
        self.t[t] = Task::default();
    }

    /// The live tasks in order of task number.
    pub fn live(&self) -> Vec<usize> {
        Tasks::numbers().filter(|&t| self.t[t].live()).collect()
    }

    /// The sleeping tasks whose time has come at `now`, in order of task number.
    pub fn due(&self, now: u32) -> Vec<usize> {
        Tasks::numbers()
            .filter(|&t| self.t[t].state == State::Sleeping { until: now })
            .collect()
    }
}
