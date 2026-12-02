//! Status codes, verdicts and limits of the task text, and the prefix arithmetic every module
//! uses.
//!
//! Commands answer with a status word first. Codes 1-6 are command errors, 7 and 8 stop the
//! program, and 10-16 are the verdicts of a packet that was received (0: forwarded).

pub const BROADCAST: u32 = 0xFFFF_FFFF;
pub const INTERFACES: u32 = 4;
pub const MAX_ROUTES: usize = 8;
pub const MAX_RULES: usize = 6;
pub const MAX_NEIGHBOURS: usize = 4;
pub const NEIGHBOUR_LIFETIME: u32 = 30;
pub const MAX_TICK: u32 = 1000;
pub const MIN_MTU: u32 = 68;
pub const MAX_MTU: u32 = 65535;
pub const MAX_TTL: u32 = 255;
pub const MAX_LEN: u32 = 65535;

/// Why a command failed. A failed command outputs only its code and changes nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    BadIf,
    IfDown,
    BadArg,
    Exists,
    NotFound,
    Full,
    /// LOOKUP of an address no route covers (the code of the NO_ROUTE verdict).
    NoRoute,
}

impl Error {
    pub fn code(self) -> u32 {
        match self {
            Error::BadIf => 1,
            Error::IfDown => 2,
            Error::BadArg => 3,
            Error::Exists => 4,
            Error::NotFound => 5,
            Error::Full => 6,
            Error::NoRoute => 13,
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
            Stop::Truncated => 7,
            Stop::BadOpcode => 8,
        }
    }
}

/// What became of a packet that was received.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Sent out of `ifc` to the link address `mac` with the new TTL and checksum.
    Forwarded {
        ifc: u32,
        mac: u32,
        ttl: u32,
        chk: u32,
    },
    Local,
    BadChecksum,
    TtlExceeded,
    NoRoute,
    NoNeighbour,
    TooBig,
    Denied,
}

impl Verdict {
    /// The words PACKET outputs for this verdict.
    pub fn words(self) -> Vec<u32> {
        match self {
            Verdict::Forwarded { ifc, mac, ttl, chk } => vec![0, ifc, mac, ttl, chk],
            Verdict::Local => vec![10],
            Verdict::BadChecksum => vec![11],
            Verdict::TtlExceeded => vec![12],
            Verdict::NoRoute => vec![13],
            Verdict::NoNeighbour => vec![14],
            Verdict::TooBig => vec![15],
            Verdict::Denied => vec![16],
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// The netmask of a prefix of `len` bits (0 to 32).
pub fn mask(len: u32) -> u32 {
    if len == 0 { 0 } else { u32::MAX << (32 - len) }
}

/// Whether `prefix/len` is a prefix the router accepts: no bits outside the mask.
pub fn valid_prefix(prefix: u32, len: u32) -> bool {
    len <= 32 && prefix & !mask(len) == 0
}

/// Whether `addr` lies inside `prefix/len`.
pub fn covers(prefix: u32, len: u32, addr: u32) -> bool {
    addr & mask(len) == prefix
}
