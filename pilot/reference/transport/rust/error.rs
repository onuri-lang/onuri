//! Status codes: the per-event errors, and the two that stop the program.

/// Why an event failed. Its code is the event's only output.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    BadConn,
    NotOpen,
    IsOpen,
    BadArg,
    Closing,
    Full,
    Duplicate,
    Stale,
}

impl Status {
    pub fn code(self) -> u32 {
        match self {
            Status::BadConn => 1,
            Status::NotOpen => 2,
            Status::IsOpen => 3,
            Status::BadArg => 4,
            Status::Closing => 5,
            Status::Full => 6,
            Status::Duplicate => 7,
            Status::Stale => 8,
        }
    }
}

/// Why reading stopped: the input ended inside an event, or an opcode is unknown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    Truncated,
    BadOpcode,
}

impl Stop {
    pub fn code(self) -> u32 {
        match self {
            Stop::Truncated => 9,
            Stop::BadOpcode => 10,
        }
    }
}

/// The result of one event: its result words, or the status it failed with.
pub type Outcome = Result<Vec<u32>, Status>;
