//! The status codes of the task text, in the order the checks run.

/// The input cannot be read on (status 1): the script stops, and the report follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    /// The opcode is not 1-6.
    BadOpcode,
    /// The input ends inside the command.
    Truncated,
}

impl Stop {
    pub fn code(self) -> u32 {
        match self {
            Stop::BadOpcode | Stop::Truncated => 1,
        }
    }
}

/// Why a command failed (statuses 2-10). A failed command outputs only its status and
/// changes nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// The tick is below the tick of the last earlier command that was not refused for it.
    EarlyTick,
    /// OPEN: id 0, or an id opened before.
    BadId,
    /// OPEN: a class above 3.
    BadClass,
    /// OPEN or WEIGHT: a weight of 0 or above 65,535.
    BadWeight,
    /// OPEN: a size of 0, or a high word above 255.
    BadSize,
    /// OPEN: 32 flows were opened already.
    TooMany,
    /// CANCEL, WEIGHT or QUERY: no flow with this id was opened.
    Unknown,
    /// CANCEL or WEIGHT: the flow has finished or was cancelled.
    NotActive,
    /// HOLD while held, RELEASE while not held.
    HoldState,
}

impl Failure {
    pub fn code(self) -> u32 {
        match self {
            Failure::EarlyTick => 2,
            Failure::BadId => 3,
            Failure::BadClass => 4,
            Failure::BadWeight => 5,
            Failure::BadSize => 6,
            Failure::TooMany => 7,
            Failure::Unknown => 8,
            Failure::NotActive => 9,
            Failure::HoldState => 10,
        }
    }
}
