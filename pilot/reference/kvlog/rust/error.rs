//! Status codes and the crash signal.

/// The status a command reports as its first word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Ok = 0,
    BadOpcode = 1,
    Truncated = 2,
    BadArg = 3,
    NoDevice = 4,
    Down = 5,
    NotFound = 6,
    Full = 7,
    NoSpace = 8,
    Crashed = 9,
    Corrupt = 10,
    Up = 11,
}

impl Status {
    pub fn code(self) -> u32 {
        self as u32
    }

    /// The words of a command that ends with this status and nothing more.
    pub fn alone(self) -> Vec<u32> {
        vec![self.code()]
    }

    /// The words of a failure that also names the item at fault.
    pub fn with(self, word: u32) -> Vec<u32> {
        vec![self.code(), word]
    }
}

/// A write or erase found the budget spent: the running command stops at once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Crashed;

/// The result of anything that may write to the device.
pub type Io<T> = Result<T, Crashed>;

/// The words a successful command outputs: status 0, then its results.
pub fn success(results: &[u32]) -> Vec<u32> {
    let mut words = Vec::with_capacity(results.len() + 1);
    words.push(Status::Ok.code());
    words.extend_from_slice(results);
    words
}
