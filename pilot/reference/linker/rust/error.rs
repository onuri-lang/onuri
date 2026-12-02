//! The errors of the task text, with their codes and reported values.

/// An error that stops reading: reported alone, with the directive's position.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadError {
    BadDirective,
    Truncated,
    BadOperand,
    NoObject,
    WrongSection,
}

impl ReadError {
    pub fn code(self) -> u32 {
        match self {
            ReadError::BadDirective => 1,
            ReadError::Truncated => 2,
            ReadError::BadOperand => 3,
            ReadError::NoObject => 4,
            ReadError::WrongSection => 5,
        }
    }
}

/// A reading error at a position.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stop {
    pub error: ReadError,
    pub pos: u32,
}

impl Stop {
    pub fn new(error: ReadError, pos: u32) -> Stop {
        Stop { error, pos }
    }
}

/// An error of a later stage (symbols, size, overflow).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkError {
    Duplicate(u32),
    Undefined(u32),
    TooBig(u32),
    Overflow(u32),
}

impl LinkError {
    pub fn code(self) -> u32 {
        match self {
            LinkError::Duplicate(_) => 6,
            LinkError::Undefined(_) => 7,
            LinkError::TooBig(_) => 8,
            LinkError::Overflow(_) => 9,
        }
    }

    /// The word reported after the code: the symbol, the image size or the address.
    pub fn value(self) -> u32 {
        match self {
            LinkError::Duplicate(s) | LinkError::Undefined(s) => s,
            LinkError::TooBig(n) => n,
            LinkError::Overflow(p) => p,
        }
    }
}

/// Everything a run can report instead of an image: (code, value) pairs in order.
pub fn report(errors: &[(u32, u32)]) -> Vec<u32> {
    let mut out = vec![errors.len() as u32];
    for &(code, value) in errors {
        out.push(code);
        out.push(value);
    }
    out
}

pub fn pairs(errors: &[LinkError]) -> Vec<(u32, u32)> {
    errors.iter().map(|e| (e.code(), e.value())).collect()
}
