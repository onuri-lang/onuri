//! Usage records: what an account used during its current billing period.

use crate::error::{Error, Result, check};
use crate::plans::DAYS_PER_PERIOD;

/// Records per period.
pub const MAX_RECORDS: usize = 12;
/// Units per record.
pub const MAX_UNITS: u32 = 1000;

/// A record of the period: units used on one day, or a move to another plan from a day on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Record {
    Usage { day: u32, units: u32 },
    Change { day: u32, plan: u32 },
}

impl Record {
    pub fn day(&self) -> u32 {
        match *self {
            Record::Usage { day, .. } | Record::Change { day, .. } => day,
        }
    }

    pub fn units(&self) -> u32 {
        match *self {
            Record::Usage { units, .. } => units,
            Record::Change { .. } => 0,
        }
    }
}

/// A stretch of the period on one plan: its number of days and the units used in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Part {
    pub plan: u32,
    pub start: u32,
    pub days: u32,
    pub units: u32,
}

/// The current billing period of one account: its records, in day order. `start_plan` is the
/// plan the period started on; plan changes are records too.
#[derive(Debug, Clone)]
pub struct Period {
    start_plan: u32,
    records: Vec<Record>,
}

impl Period {
    pub fn new(start_plan: u32) -> Period {
        Period {
            start_plan,
            records: Vec::new(),
        }
    }

    /// The day of the last record, or 0 for an empty period.
    pub fn last_day(&self) -> u32 {
        self.records.last().map_or(0, |r| r.day())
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
        self.records.iter().map(|r| r.units()).sum()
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
        self.records.push(Record::Usage { day, units });
    }

    /// Records a move to `plan` from `day` on; the checks have passed.
    pub fn add_change(&mut self, day: u32, plan: u32) {
        self.records.push(Record::Change { day, plan });
    }

    /// Whether the plan changed during the period.
    pub fn has_changes(&self) -> bool {
        self.records
            .iter()
            .any(|r| matches!(r, Record::Change { .. }))
    }

    /// The period cut at each plan change, with the units recorded in each part.
    pub fn parts(&self) -> Vec<Part> {
        let first = Part {
            plan: self.start_plan,
            start: 0,
            days: 0,
            units: 0,
        };
        let mut parts = vec![first];
        for r in &self.records {
            match *r {
                Record::Change { day, plan } => parts.push(Part {
                    plan,
                    start: day,
                    days: 0,
                    units: 0,
                }),
                Record::Usage { units, .. } => parts.last_mut().unwrap().units += units,
            }
        }
        for k in 0..parts.len() {
            let end = parts.get(k + 1).map_or(DAYS_PER_PERIOD, |next| next.start);
            parts[k].days = end - parts[k].start;
        }
        parts
    }
}
