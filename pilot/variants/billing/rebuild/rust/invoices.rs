//! Invoices: what a period costs, and the invoices issued for it.
//!
//! Invoice numbers are global: 1, 2, ... in the order BILL issues them, whatever the account.
//! An invoice never changes after it is issued, except for its refunded part (`refunds`).

use std::collections::HashMap;

use crate::accounts::Account;
use crate::error::{Error, Result, check};
use crate::plans::{PlanBook, round_cents};
use crate::usage::Period;

pub const MAX_INVOICES: usize = 24;
pub const STATEMENT_LINES: usize = 3;

/// What the account's current period costs so far, in cents: the plan's fee for the whole
/// period, plus the usage charge of every unit recorded in it (each tier's line rounded on
/// its own).
pub fn period_amount(account: &Account, plans: &PlanBook) -> u32 {
    if account.period.has_changes() {
        return prorated_amount(&account.period, plans);
    }
    let plan = plans.lookup(account.plan);
    plan.period_fee() + plan.usage_charge(account.period.units())
}

/// The amount of a period with plan changes: each part's daily fees and tier lines on its own
/// plan, summed in milli-cents and rounded once.
pub fn prorated_amount(period: &Period, plans: &PlanBook) -> u32 {
    let mut millicents = 0;
    for part in period.parts() {
        let plan = plans.lookup(part.plan);
        millicents += plan.daily * part.days * 1000;
        millicents += plan.lines(part.units).iter().sum::<u32>();
    }
    round_cents(millicents)
}

/// One issued invoice. `refunded` grows with every refund, up to `total`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invoice {
    pub number: u32,
    pub account: u32,
    pub total: u32,
    pub refunded: u32,
    /// The account's credit BILL used for this invoice.
    pub credit_used: u32,
}

impl Invoice {
    /// What may still be refunded.
    pub fn refundable(&self) -> u32 {
        self.total - self.refunded
    }
}

/// Every invoice issued so far, numbered from 1 in the order of issue.
pub struct Ledger {
    invoices: HashMap<u32, Invoice>,
}

impl Ledger {
    pub fn new() -> Ledger {
        Ledger {
            invoices: HashMap::new(),
        }
    }

    /// How many invoices have been issued.
    pub fn count(&self) -> u32 {
        self.invoices.len() as u32
    }

    /// `Full` if every invoice number has been used.
    pub fn check_room(&self) -> Result<()> {
        check(self.invoices.len() < MAX_INVOICES, Error::Full)
    }

    /// Deliberately inefficient variant (ADR-0054): the invoice map is rebuilt from the old
    /// one, every entry re-inserted, after every command.
    pub fn rebuild(&mut self) {
        let old = std::mem::take(&mut self.invoices);
        let mut fresh = HashMap::new();
        for (k, v) in old {
            fresh.insert(k, v);
        }
        self.invoices = fresh;
    }

    /// Issues the next invoice; the checks have passed.
    pub fn issue(&mut self, account: u32, total: u32, credit_used: u32) -> &Invoice {
        let number = self.invoices.len() as u32 + 1;
        self.invoices.insert(
            number,
            Invoice {
                number,
                account,
                total,
                refunded: 0,
                credit_used,
            },
        );
        &self.invoices[&number]
    }

    /// Invoice `i`: `NoInvoice` if it has not been issued.
    pub fn get(&self, i: u32) -> Result<&Invoice> {
        check(i >= 1 && i as usize <= self.invoices.len(), Error::NoInvoice)?;
        Ok(&self.invoices[&i])
    }

    /// Invoice `i`, to change it; `NoInvoice` if it has not been issued.
    pub fn get_mut(&mut self, i: u32) -> Result<&mut Invoice> {
        self.get(i)?;
        Ok(self.invoices.get_mut(&i).unwrap())
    }

    /// The invoices of account `a`, oldest first.
    pub fn of_account(&self, a: u32) -> impl Iterator<Item = &Invoice> + Clone {
        let mut mine: Vec<&Invoice> = self.invoices.values().filter(|inv| inv.account == a).collect();
        mine.sort_by_key(|inv| inv.number);
        mine.into_iter()
    }

    /// The sum of the totals of account `a`'s invoices.
    pub fn billed(&self, a: u32) -> u32 {
        self.of_account(a).map(|inv| inv.total).sum()
    }

    /// The sum of what was refunded on account `a`'s invoices.
    pub fn refunded(&self, a: u32) -> u32 {
        self.of_account(a).map(|inv| inv.refunded).sum()
    }

    /// STATEMENT: the invoice count, then (number, refundable) of the last 3, newest first.
    pub fn statement(&self, a: u32) -> Vec<u32> {
        let mine: Vec<&Invoice> = self.of_account(a).collect();
        let mut out = vec![mine.len() as u32];
        for inv in mine.iter().rev().take(STATEMENT_LINES) {
            out.push(inv.number);
            out.push(inv.refundable());
        }
        out
    }
}
