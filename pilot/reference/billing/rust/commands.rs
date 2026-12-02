//! One function per command: the checks in the documented order, then the change or the
//! query. Each returns the words to output after the status 0. A failed check returns its
//! error before anything has changed, so a failed command never leaves a half-made change
//! behind.
//!
//! "The account's checks" are `BadAccount`, `NoAccount` and `Closed`, in that order
//! (`AccountBook::get`).

use crate::accounts::AccountBook;
use crate::error::{Error, Result, check};
use crate::invoices::{self, Ledger};
use crate::plans::{MAX_PRICED_UNITS, Plan, PlanBook};
use crate::reader::Command;
use crate::refunds;

/// Everything the commands work on.
pub struct Billing {
    pub plans: PlanBook,
    pub accounts: AccountBook,
    pub ledger: Ledger,
}

impl Billing {
    pub fn new() -> Billing {
        Billing {
            plans: PlanBook::new(),
            accounts: AccountBook::new(),
            ledger: Ledger::new(),
        }
    }
}

/// PLAN p daily b1 b2 r1 r2 r3: defines or redefines plan `p`.
///
/// Checks, in order: `BadPlan`, `InUse` (an open account is on the plan), `BadArg`.
fn plan(b: &mut Billing, p: u32, daily: u32, b1: u32, b2: u32, rates: [u32; 3]) -> Result<Vec<u32>> {
    PlanBook::check_number(p)?;
    check(!b.accounts.plan_in_use(p), Error::InUse)?;
    PlanBook::validate(daily, b1, b2, &rates)?;
    b.plans.define(p, Plan { daily, b1, b2, rates });
    Ok(vec![])
}

/// OPEN a p: opens account `a` on plan `p`, with an empty period.
///
/// Checks, in order: `BadAccount`, `Exists`, `BadPlan`, `NoPlan`.
fn open(b: &mut Billing, a: u32, p: u32) -> Result<Vec<u32>> {
    b.accounts.check_free(a)?;
    b.plans.get(p)?;
    b.accounts.open(a, p);
    Ok(vec![])
}

/// CLOSE a: the account keeps its number and its invoices.
///
/// Checks, in order: `BadAccount`, `NoAccount`, `Closed`, `Pending`.
fn close(b: &mut Billing, a: u32) -> Result<Vec<u32>> {
    b.accounts.close(a)?;
    Ok(vec![])
}

/// USE a day units: one usage record; outputs the units of the period.
///
/// Checks, in order: the account's, `BadArg` (units), `BadDay`, `Full`.
fn use_units(b: &mut Billing, a: u32, day: u32, units: u32) -> Result<Vec<u32>> {
    let acc = b.accounts.get_mut(a)?;
    acc.period.check_use(day, units)?;
    acc.period.add(day, units);
    Ok(vec![acc.period.units()])
}

/// QUOTE a: what BILL would charge now. Changes nothing.
///
/// Checks: the account's.
fn quote(b: &Billing, a: u32) -> Result<Vec<u32>> {
    let acc = b.accounts.get(a)?;
    let amount = invoices::period_amount(acc, &b.plans);
    Ok(vec![amount - acc.credit.min(amount)])
}

/// BILL a: issues the invoice for the period and starts a new one on the same plan.
///
/// Checks, in order: the account's, `Full` (no invoice number left). Outputs the invoice
/// number and its total.
fn bill(b: &mut Billing, a: u32) -> Result<Vec<u32>> {
    let acc = b.accounts.get(a)?;
    b.ledger.check_room()?;
    let amount = invoices::period_amount(acc, &b.plans);
    let used = acc.credit.min(amount);
    let inv = b.ledger.issue(a, amount - used, used);
    let out = vec![inv.number, inv.total];
    let acc = b.accounts.lookup_mut(a);
    acc.credit -= used;
    acc.start_period();
    Ok(out)
}

/// REFUND i amount: pays money back on invoice `i`.
///
/// Checks, in order: `NoInvoice`, `BadArg` (amount 0), `TooMuch`. Outputs what is still
/// refundable.
fn refund(b: &mut Billing, i: u32, amount: u32) -> Result<Vec<u32>> {
    Ok(vec![refunds::refund(&mut b.ledger, &mut b.accounts, i, amount)?])
}

/// INVOICE i: its account, total and refunded part.
///
/// Checks: `NoInvoice`.
fn invoice(b: &Billing, i: u32) -> Result<Vec<u32>> {
    let inv = b.ledger.get(i)?;
    Ok(vec![inv.account, inv.total, inv.refunded])
}

/// ACCOUNT a: plan, records, units, invoice count, sum of totals.
///
/// Checks: the account's.
fn account(b: &Billing, a: u32) -> Result<Vec<u32>> {
    let acc = b.accounts.get(a)?;
    Ok(vec![
        acc.plan,
        acc.period.record_count(),
        acc.period.units(),
        b.ledger.of_account(a).count() as u32,
        b.ledger.billed(a),
    ])
}

/// PRICE p units: the usage charge alone, without the daily fee.
///
/// Checks, in order: `BadPlan`, `NoPlan`, `BadArg` (more units than PRICE accepts).
fn price(b: &Billing, p: u32, units: u32) -> Result<Vec<u32>> {
    let plan = b.plans.get(p)?;
    check(units <= MAX_PRICED_UNITS, Error::BadArg)?;
    Ok(vec![plan.usage_charge(units)])
}

/// STATEMENT a: the account's invoice count and its last invoices.
///
/// Checks: the account's.
fn statement(b: &Billing, a: u32) -> Result<Vec<u32>> {
    b.accounts.get(a)?;
    Ok(b.ledger.statement(a))
}

/// CHANGE a p day: moves the account to plan `p` from `day` of its period.
///
/// Checks, in order: the account's, `BadPlan`, `NoPlan`, `BadArg` (already on the plan),
/// `BadDay`, `Full`.
fn change(b: &mut Billing, a: u32, p: u32, day: u32) -> Result<Vec<u32>> {
    let acc = b.accounts.get_mut(a)?;
    b.plans.get(p)?;
    check(acc.plan != p, Error::BadArg)?;
    acc.period.check_day(day)?;
    acc.period.check_room()?;
    acc.change_plan(day, p);
    Ok(vec![])
}

/// CREDIT i amount: a refund paid as credit to the invoice's account.
///
/// Checks, in order: `NoInvoice`, `Closed`, `BadArg` (amount 0), `TooMuch`.
fn credit(b: &mut Billing, i: u32, amount: u32) -> Result<Vec<u32>> {
    Ok(vec![refunds::credit(&mut b.ledger, &mut b.accounts, i, amount)?])
}

/// Runs one command.
pub fn run(b: &mut Billing, cmd: &Command) -> Result<Vec<u32>> {
    match *cmd {
        Command::Plan {
            p,
            daily,
            b1,
            b2,
            rates,
        } => plan(b, p, daily, b1, b2, rates),
        Command::Open { a, p } => open(b, a, p),
        Command::Close { a } => close(b, a),
        Command::Use { a, day, units } => use_units(b, a, day, units),
        Command::Quote { a } => quote(b, a),
        Command::Bill { a } => bill(b, a),
        Command::Refund { i, amount } => refund(b, i, amount),
        Command::Invoice { i } => invoice(b, i),
        Command::Account { a } => account(b, a),
        Command::Price { p, units } => price(b, p, units),
        Command::Statement { a } => statement(b, a),
        Command::Change { a, p, day } => change(b, a, p, day),
        Command::Credit { i, amount } => credit(b, i, amount),
    }
}
