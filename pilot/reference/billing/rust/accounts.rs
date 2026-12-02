//! Customer accounts: which plan each one is on, and its current period.

use crate::error::{Error, Result, check};
use crate::usage::Period;

pub const ACCOUNT_COUNT: u32 = 8;

/// One customer account. A closed account keeps its number and its invoices.
#[derive(Debug, Clone)]
pub struct Account {
    pub plan: u32,
    pub open: bool,
    pub credit: u32,
    pub period: Period,
}

impl Account {
    fn new(plan: u32) -> Account {
        Account {
            plan,
            open: true,
            credit: 0,
            period: Period::new(plan),
        }
    }

    /// Starts a new, empty period on the same plan (after BILL).
    pub fn start_period(&mut self) {
        self.period = Period::new(self.plan);
    }

    /// Moves the account to plan `p` from `day` on; the checks have passed.
    pub fn change_plan(&mut self, day: u32, p: u32) {
        self.period.add_change(day, p);
        self.plan = p;
    }

    /// Whether this account keeps plan `p` from being defined again: it is on it, or a part
    /// of its current period is.
    pub fn uses_plan(&self, p: u32) -> bool {
        self.open && (self.plan == p || self.period.parts().iter().any(|part| part.plan == p))
    }
}

/// Every account that was ever opened, by number.
pub struct AccountBook {
    accounts: Vec<Option<Account>>,
}

impl AccountBook {
    pub fn new() -> AccountBook {
        AccountBook {
            accounts: vec![None; ACCOUNT_COUNT as usize + 1],
        }
    }

    /// `BadAccount` unless `a` is an account number.
    pub fn check_number(a: u32) -> Result<()> {
        check((1..=ACCOUNT_COUNT).contains(&a), Error::BadAccount)
    }

    /// The checks of OPEN for its account: a number never used before.
    pub fn check_free(&self, a: u32) -> Result<()> {
        Self::check_number(a)?;
        check(self.accounts[a as usize].is_none(), Error::Exists)
    }

    /// The open account `a`: `BadAccount`, `NoAccount` or `Closed` otherwise.
    pub fn get(&self, a: u32) -> Result<&Account> {
        Self::check_number(a)?;
        let acc = self.accounts[a as usize].as_ref().ok_or(Error::NoAccount)?;
        check(acc.open, Error::Closed)?;
        Ok(acc)
    }

    /// The open account `a`, to change it; the same checks as `get`.
    pub fn get_mut(&mut self, a: u32) -> Result<&mut Account> {
        self.get(a)?;
        Ok(self.lookup_mut(a))
    }

    /// Account `a`, open or closed, which must exist.
    pub fn lookup(&self, a: u32) -> &Account {
        self.accounts[a as usize].as_ref().expect("account exists")
    }

    /// Account `a`, open or closed, which must exist, to change it.
    pub fn lookup_mut(&mut self, a: u32) -> &mut Account {
        self.accounts[a as usize].as_mut().expect("account exists")
    }

    /// Opens account `a` on `plan`; the checks have passed.
    pub fn open(&mut self, a: u32, plan: u32) {
        self.accounts[a as usize] = Some(Account::new(plan));
    }

    /// Closes account `a`: `Pending` if its period holds records.
    pub fn close(&mut self, a: u32) -> Result<()> {
        let acc = self.get_mut(a)?;
        check(acc.period.is_empty(), Error::Pending)?;
        acc.open = false;
        Ok(())
    }

    /// Whether an open account keeps plan `p` from being defined again.
    pub fn plan_in_use(&self, p: u32) -> bool {
        self.accounts.iter().flatten().any(|acc| acc.uses_plan(p))
    }

    /// The numbers of every account ever opened, in order.
    pub fn numbers(&self) -> Vec<u32> {
        (1..=ACCOUNT_COUNT)
            .filter(|&a| self.accounts[a as usize].is_some())
            .collect()
    }
}
