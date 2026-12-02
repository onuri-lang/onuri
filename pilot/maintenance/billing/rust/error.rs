//! Error codes of the billing program.

/// Why a command failed. A failed command outputs only its code and changes nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// A plan number is not 1-4.
    BadPlan,
    /// An account number is not 1-8.
    BadAccount,
    /// OPEN of an account number that was opened before.
    Exists,
    /// The plan has not been defined.
    NoPlan,
    /// The account has not been opened.
    NoAccount,
    /// The account is closed.
    Closed,
    /// An amount, price, fee, bound or unit count out of range.
    BadArg,
    /// A day past the period, or before the last record's day.
    BadDay,
    /// The period is full, or no invoice number is left.
    Full,
    /// PLAN for a plan an open account is on.
    InUse,
    /// CLOSE of an account whose period holds records.
    Pending,
    /// The invoice number has not been issued.
    NoInvoice,
    /// A refund larger than what is refundable.
    TooMuch,
}

impl Error {
    pub fn code(self) -> u32 {
        match self {
            Error::BadPlan => 1,
            Error::BadAccount => 2,
            Error::Exists => 3,
            Error::NoPlan => 4,
            Error::NoAccount => 5,
            Error::Closed => 6,
            Error::BadArg => 7,
            Error::BadDay => 8,
            Error::Full => 9,
            Error::InUse => 10,
            Error::Pending => 11,
            Error::NoInvoice => 12,
            Error::TooMuch => 13,
        }
    }
}

/// Why the input cannot be read on. The program then goes to its end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    /// The input ends inside a command.
    Truncated,
    /// An opcode the program does not know.
    BadOpcode,
}

impl Stop {
    pub fn code(self) -> u32 {
        match self {
            Stop::Truncated => 14,
            Stop::BadOpcode => 15,
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// `Err(e)` unless `condition` holds.
pub fn check(condition: bool, e: Error) -> Result<()> {
    if condition { Ok(()) } else { Err(e) }
}
