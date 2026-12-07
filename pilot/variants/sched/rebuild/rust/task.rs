//! The 8 tasks and their states.

use std::collections::HashMap;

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

/// Tasks 1 to 8, in a hash map keyed by task number.
pub struct Tasks {
    t: HashMap<usize, Task>,
}

impl Tasks {
    pub fn new() -> Tasks {
        Tasks {
            t: (1..=TASKS).map(|n| (n, Task::default())).collect(),
        }
    }

    // Deliberately inefficient variant (ADR-0054): the task map is rebuilt from the old one for every command
    pub fn rebuild(&mut self) {
        let mut fresh = HashMap::new();
        for (&n, &task) in &self.t {
            fresh.insert(n, task);
        }
        self.t = fresh;
    }

    pub fn get(&self, t: usize) -> &Task {
        &self.t[&t]
    }

    pub fn get_mut(&mut self, t: usize) -> &mut Task {
        self.t.get_mut(&t).unwrap()
    }

    pub fn numbers() -> impl Iterator<Item = usize> {
        1..=TASKS
    }

    pub fn spawn(&mut self, t: usize, base: u32) {
        self.t.insert(
            t,
            Task {
                state: State::Ready,
                base,
                shown: base,
            },
        );
    }

    pub fn free(&mut self, t: usize) {
        self.t.insert(t, Task::default());
    }

    /// The live tasks in order of task number.
    pub fn live(&self) -> Vec<usize> {
        Tasks::numbers().filter(|&t| self.t[&t].live()).collect()
    }

    /// The sleeping tasks whose time has come at `now`, in order of task number.
    pub fn due(&self, now: u32) -> Vec<usize> {
        Tasks::numbers()
            .filter(|&t| self.t[&t].state == State::Sleeping { until: now })
            .collect()
    }
}
