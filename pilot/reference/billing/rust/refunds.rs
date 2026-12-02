//! Refunds: money paid back on an issued invoice.

use crate::accounts::AccountBook;
use crate::error::{Error, Result, check};
use crate::invoices::{Invoice, Ledger};

/// The checks of a refund of `amount` on `inv`, after the invoice lookup.
pub fn check_refund(inv: &Invoice, amount: u32) -> Result<()> {
    check(amount > 0, Error::BadArg)?;
    check(amount <= inv.refundable(), Error::TooMuch)
}

/// Records the refund; the checks have passed. A refund that empties the invoice gives the
/// credit it used back to its account.
pub fn apply_refund(inv: &mut Invoice, amount: u32, accounts: &mut AccountBook) {
    inv.refunded += amount;
    if inv.refunded == inv.total {
        accounts.lookup_mut(inv.account).credit += inv.credit_used;
    }
}

/// REFUND: pays `amount` back on invoice `i`; what is still refundable.
pub fn refund(ledger: &mut Ledger, accounts: &mut AccountBook, i: u32, amount: u32) -> Result<u32> {
    let inv = ledger.get_mut(i)?;
    check_refund(inv, amount)?;
    apply_refund(inv, amount, accounts);
    Ok(inv.refundable())
}

/// CREDIT: refunds `amount` of invoice `i` as credit; the account's credit.
pub fn credit(ledger: &mut Ledger, accounts: &mut AccountBook, i: u32, amount: u32) -> Result<u32> {
    let inv = ledger.get_mut(i)?;
    let a = inv.account;
    check(accounts.lookup(a).open, Error::Closed)?;
    check_refund(inv, amount)?;
    accounts.lookup_mut(a).credit += amount;
    apply_refund(inv, amount, accounts);
    Ok(accounts.lookup(a).credit)
}
