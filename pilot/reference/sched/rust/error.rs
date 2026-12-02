//! The status codes of the task text.

/// Why a command failed. Every failure but `Deadlock` changes nothing and outputs only its
/// code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    BadTask,
    Live,
    NotLive,
    BadArg,
    Idle,
    NoSem,
    SemExists,
    Relock,
    NotOwner,
    Overflow,
    /// The tasks of the cycle the lock would close, the requester first.
    Deadlock(Vec<usize>),
}

impl Failure {
    pub fn code(&self) -> u32 {
        match self {
            Failure::BadTask => 1,
            Failure::Live => 2,
            Failure::NotLive => 3,
            Failure::BadArg => 4,
            Failure::Idle => 5,
            Failure::NoSem => 6,
            Failure::SemExists => 7,
            Failure::Relock => 8,
            Failure::NotOwner => 9,
            Failure::Overflow => 10,
            Failure::Deadlock(_) => 11,
        }
    }

    /// The words a failure outputs after its code.
    pub fn words(&self) -> Vec<u32> {
        match self {
            Failure::Deadlock(cycle) => {
                let mut out = vec![cycle.len() as u32];
                out.extend(cycle.iter().map(|&t| t as u32));
                out
            }
            _ => Vec::new(),
        }
    }
}

/// Why the program stops reading.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    Truncated,
    BadOpcode,
}

impl Stop {
    pub fn code(self) -> u32 {
        match self {
            Stop::Truncated => 12,
            Stop::BadOpcode => 13,
        }
    }
}

pub type Result<T> = std::result::Result<T, Failure>;

/// Error 1 unless `t` is a task number.
pub fn task_number(t: u32) -> Result<usize> {
    if (1..=8).contains(&t) {
        Ok(t as usize)
    } else {
        Err(Failure::BadTask)
    }
}

/// Error 4 unless `x` is a mutex or semaphore number.
pub fn object_number(x: u32) -> Result<usize> {
    if (1..=4).contains(&x) {
        Ok(x as usize)
    } else {
        Err(Failure::BadArg)
    }
}

/// Error 4 unless `p` is a priority.
pub fn priority(p: u32) -> Result<u32> {
    if p <= 7 { Ok(p) } else { Err(Failure::BadArg) }
}

/// Error 4 unless `k` is a number of ticks.
pub fn ticks(k: u32) -> Result<u32> {
    if (1..=50).contains(&k) {
        Ok(k)
    } else {
        Err(Failure::BadArg)
    }
}
