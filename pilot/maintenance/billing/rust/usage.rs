//! Usage records: what an account used during its current billing period.

use crate::error::{Error, Result, check};
use crate::plans::DAYS_PER_PERIOD;

/// Records per period.
pub const MAX_RECORDS: usize = 12;
/// Units per record.
pub const MAX_UNITS: u32 = 1000;

/// Units used on one day of the period.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UsageRecord {
    pub day: u32,
    pub units: u32,
}

/// The current billing period of one account: its records, in day order.
#[derive(Debug, Clone, Default)]
pub struct Period {
    records: Vec<UsageRecord>,
}

impl Period {
    pub fn new() -> Period {
        Period::default()
    }

    /// The day of the last record, or 0 for an empty period.
    pub fn last_day(&self) -> u32 {
        self.records.last().map_or(0, |r| r.day)
    }

    /// How many records the period holds (ACCOUNT outputs it).
    pub fn record_count(&self) -> u32 {
        self.records.len() as u32
    }

    /// Whether the period holds no record (CLOSE needs an empty one).
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    /// The units of every record of the period.
    pub fn units(&self) -> u32 {
        self.records.iter().map(|r| r.units).sum()
    }

    /// `BadDay` unless a record may be made on `day`.
    pub fn check_day(&self, day: u32) -> Result<()> {
        check(day < DAYS_PER_PERIOD, Error::BadDay)?;
        check(day >= self.last_day(), Error::BadDay)
    }

    /// `Full` if the period holds as many records as it may.
    pub fn check_room(&self) -> Result<()> {
        check(self.records.len() < MAX_RECORDS, Error::Full)
    }

    /// The checks of USE, in order: the unit count, the day, the room.
    pub fn check_use(&self, day: u32, units: u32) -> Result<()> {
        check((1..=MAX_UNITS).contains(&units), Error::BadArg)?;
        self.check_day(day)?;
        self.check_room()
    }

    /// Records `units` on `day`; the checks have passed.
    pub fn add(&mut self, day: u32, units: u32) {
        self.records.push(UsageRecord { day, units });
    }
}
