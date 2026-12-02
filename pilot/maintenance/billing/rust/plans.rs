//! Rate plans: a daily fee and three usage tiers with prices in milli-cents per unit.
//!
//! Example: a plan with b1 = 50, b2 = 1000 and prices 1250, 750, 125. Of 104 units, 50 are in
//! tier 1 (62500 milli-cents, a line of 63 cents) and 54 in tier 2 (40500 milli-cents, a line
//! of 41 cents): the usage charge is 104 cents. Fees and charges are in cents; only the lines
//! are computed in milli-cents, and each line is rounded to cents on its own.
//!
//! The limits (fee, prices, units) keep every amount, also in milli-cents, below 2^32, so
//! plain `u32` arithmetic never overflows.

use crate::error::{Error, Result, check};

pub const PLAN_COUNT: u32 = 4;
pub const DAYS_PER_PERIOD: u32 = 30;
/// Cents.
pub const MAX_DAILY_FEE: u32 = 10000;
/// Milli-cents per unit.
pub const MAX_PRICE: u32 = 10000;
/// The most units PRICE accepts.
pub const MAX_PRICED_UNITS: u32 = 12000;
pub const TIERS: usize = 3;

/// Milli-cents to cents, half a cent rounding up.
pub fn round_cents(millicents: u32) -> u32 {
    (millicents + 500) / 1000
}

/// One rate plan. Of `u` units, the first `b1` are in tier 1, the units after them up to the
/// `b2`-th in tier 2, and the rest in tier 3. Each tier has its own price.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Plan {
    pub daily: u32,
    pub b1: u32,
    pub b2: u32,
    pub rates: [u32; TIERS],
}

impl Plan {
    /// The fixed part of a period's amount, in cents.
    pub fn period_fee(&self) -> u32 {
        self.daily * DAYS_PER_PERIOD
    }

    /// How many of `units` fall in each tier.
    pub fn tier_units(&self, units: u32) -> [u32; TIERS] {
        let first = units.min(self.b1);
        let second = units.min(self.b2) - first;
        let third = units - units.min(self.b2);
        [first, second, third]
    }

    /// The usage charge of `units`, one line per tier, in milli-cents.
    pub fn lines(&self, units: u32) -> [u32; TIERS] {
        let split = self.tier_units(units);
        let mut out = [0; TIERS];
        for t in 0..TIERS {
            out[t] = split[t] * self.rates[t];
        }
        out
    }

    /// The usage charge of `units` in cents: each tier's line rounded on its own.
    pub fn usage_charge(&self, units: u32) -> u32 {
        self.lines(units).iter().map(|&line| round_cents(line)).sum()
    }
}

/// The plans defined so far, by number.
pub struct PlanBook {
    plans: [Option<Plan>; PLAN_COUNT as usize + 1],
}

impl PlanBook {
    pub fn new() -> PlanBook {
        PlanBook {
            plans: [None; PLAN_COUNT as usize + 1],
        }
    }

    /// `BadPlan` unless `p` is a plan number.
    pub fn check_number(p: u32) -> Result<()> {
        check((1..=PLAN_COUNT).contains(&p), Error::BadPlan)
    }

    /// Plan `p`: `BadPlan` or `NoPlan` if there is none.
    pub fn get(&self, p: u32) -> Result<Plan> {
        Self::check_number(p)?;
        self.plans[p as usize].ok_or(Error::NoPlan)
    }

    /// Plan `p`, which must exist (an account is on it).
    pub fn lookup(&self, p: u32) -> Plan {
        self.plans[p as usize].expect("an account's plan is defined")
    }

    /// `BadArg` unless the fee, the bounds and the prices are within the limits.
    pub fn validate(daily: u32, b1: u32, b2: u32, rates: &[u32; TIERS]) -> Result<()> {
        check(daily <= MAX_DAILY_FEE, Error::BadArg)?;
        check(b1 <= b2, Error::BadArg)?;
        for &r in rates {
            check(r <= MAX_PRICE, Error::BadArg)?;
        }
        Ok(())
    }

    /// Defines plan `p`, replacing an older definition.
    pub fn define(&mut self, p: u32, plan: Plan) {
        self.plans[p as usize] = Some(plan);
    }
}
