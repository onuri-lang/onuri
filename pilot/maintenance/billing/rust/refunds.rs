//! Refunds: money paid back on an issued invoice.

use crate::error::{Error, Result, check};
use crate::invoices::{Invoice, Ledger};

/// The checks of a refund of `amount` on `inv`, after the invoice lookup.
pub fn check_refund(inv: &Invoice, amount: u32) -> Result<()> {
    check(amount > 0, Error::BadArg)?;
    check(amount <= inv.refundable(), Error::TooMuch)
}

/// Records the refund; the checks have passed.
pub fn apply_refund(inv: &mut Invoice, amount: u32) {
    inv.refunded += amount;
}

/// REFUND: pays `amount` back on invoice `i`; what is still refundable.
pub fn refund(ledger: &mut Ledger, i: u32, amount: u32) -> Result<u32> {
    let inv = ledger.get_mut(i)?;
    check_refund(inv, amount)?;
    apply_refund(inv, amount);
    Ok(inv.refundable())
}
