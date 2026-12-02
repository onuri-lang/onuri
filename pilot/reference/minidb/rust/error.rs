//! Error codes of the task text.

/// Why a command failed. A failed command outputs only its code and changes nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    BadTable,
    NoTable,
    Exists,
    BadArg,
    Duplicate,
    NoRow,
    Full,
    Index,
    Txn,
}

impl Error {
    pub fn code(self) -> u32 {
        match self {
            Error::BadTable => 1,
            Error::NoTable => 2,
            Error::Exists => 3,
            Error::BadArg => 4,
            Error::Duplicate => 5,
            Error::NoRow => 6,
            Error::Full => 7,
            Error::Index => 8,
            Error::Txn => 9,
        }
    }
}

/// Why the input cannot be read on. The program then goes to its end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    Truncated,
    BadOpcode,
}

impl Stop {
    pub fn code(self) -> u32 {
        match self {
            Stop::Truncated => 10,
            Stop::BadOpcode => 11,
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;
