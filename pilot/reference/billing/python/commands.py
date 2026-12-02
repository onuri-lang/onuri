# One function per command: the checks in the documented order, then the change or the query.
# Each returns the words to output after the status 0. A failed check raises BillingError
# before anything has changed, so a failed command never leaves a half-made change behind.
#
# "The account's checks" are BAD_ACCOUNT, NO_ACCOUNT and CLOSED, in that order
# (AccountBook.get).

import invoices
import reader
import refunds
from accounts import AccountBook
from errors import BAD_ARG, IN_USE, check
from invoices import Ledger
from plans import MAX_PRICED_UNITS, PlanBook


class Billing:
    """Everything the commands work on."""

    def __init__(self):
        self.plans = PlanBook()
        self.accounts = AccountBook()
        self.ledger = Ledger()


def plan(b, p, daily, b1, b2, r1, r2, r3):
    """PLAN p daily b1 b2 r1 r2 r3: defines or redefines plan `p`.

    Checks, in order: BAD_PLAN, IN_USE (an open account is on the plan), BAD_ARG.
    """
    b.plans.check_number(p)
    check(not b.accounts.plan_in_use(p), IN_USE)
    rates = [r1, r2, r3]
    b.plans.validate(daily, b1, b2, rates)
    b.plans.define(p, daily, b1, b2, rates)
    return []


def open_account(b, a, p):
    """OPEN a p: opens account `a` on plan `p`, with an empty period.

    Checks, in order: BAD_ACCOUNT, EXISTS, BAD_PLAN, NO_PLAN.
    """
    b.accounts.check_free(a)
    b.plans.get(p)
    b.accounts.open(a, p)
    return []


def close(b, a):
    """CLOSE a: the account keeps its number and its invoices.

    Checks, in order: BAD_ACCOUNT, NO_ACCOUNT, CLOSED, PENDING.
    """
    b.accounts.close(a)
    return []


def use(b, a, day, units):
    """USE a day units: one usage record; outputs the units of the period.

    Checks, in order: the account's, BAD_ARG (units), BAD_DAY, FULL.
    """
    acc = b.accounts.get(a)
    acc.period.check_use(day, units)
    acc.period.add(day, units)
    return [acc.period.units()]


def quote(b, a):
    """QUOTE a: what BILL would charge now. Changes nothing.

    Checks: the account's.
    """
    acc = b.accounts.get(a)
    amount = invoices.period_amount(acc, b.plans)
    return [amount - min(acc.credit, amount)]


def bill(b, a):
    """BILL a: issues the invoice for the period and starts a new one on the same plan.

    Checks, in order: the account's, FULL (no invoice number left).
    Outputs the invoice number and its total.
    """
    acc = b.accounts.get(a)
    b.ledger.check_room()
    amount = invoices.period_amount(acc, b.plans)
    used = min(acc.credit, amount)
    acc.credit -= used
    inv = b.ledger.issue(a, amount - used, used)
    acc.start_period()
    return [inv.number, inv.total]


def refund(b, i, amount):
    """REFUND i amount: pays money back on invoice `i`.

    Checks, in order: NO_INVOICE, BAD_ARG (amount 0), TOO_MUCH.
    Outputs what is still refundable.
    """
    return [refunds.refund(b.ledger, b.accounts, i, amount)]


def invoice(b, i):
    """INVOICE i: its account, total and refunded part.

    Checks: NO_INVOICE.
    """
    inv = b.ledger.get(i)
    return [inv.account, inv.total, inv.refunded]


def account(b, a):
    """ACCOUNT a: plan, records, units, invoice count, sum of totals.

    Checks: the account's.
    """
    acc = b.accounts.get(a)
    return [
        acc.plan,
        acc.period.record_count(),
        acc.period.units(),
        len(b.ledger.of_account(a)),
        b.ledger.billed(a),
    ]


def price(b, p, units):
    """PRICE p units: the usage charge alone, without the daily fee.

    Checks, in order: BAD_PLAN, NO_PLAN, BAD_ARG (more units than PRICE accepts).
    """
    pl = b.plans.get(p)
    check(units <= MAX_PRICED_UNITS, BAD_ARG)
    return [pl.usage_charge(units)]


def statement(b, a):
    """STATEMENT a: the account's invoice count and its last invoices.

    Checks: the account's.
    """
    b.accounts.get(a)
    return b.ledger.statement(a)


def change(b, a, p, day):
    """CHANGE a p day: moves the account to plan `p` from `day` of its period.

    Checks, in order: the account's, BAD_PLAN, NO_PLAN, BAD_ARG (already on the plan),
    BAD_DAY, FULL.
    """
    acc = b.accounts.get(a)
    b.plans.get(p)
    check(acc.plan != p, BAD_ARG)
    acc.period.check_day(day)
    acc.period.check_room()
    acc.change_plan(day, p)
    return []


def credit(b, i, amount):
    """CREDIT i amount: a refund paid as credit to the invoice's account.

    Checks, in order: NO_INVOICE, CLOSED, BAD_ARG (amount 0), TOO_MUCH.
    """
    return [refunds.credit(b.ledger, b.accounts, i, amount)]


HANDLERS = {
    reader.PLAN: plan,
    reader.OPEN: open_account,
    reader.CLOSE: close,
    reader.USE: use,
    reader.QUOTE: quote,
    reader.BILL: bill,
    reader.REFUND: refund,
    reader.INVOICE: invoice,
    reader.ACCOUNT: account,
    reader.PRICE: price,
    reader.STATEMENT: statement,
    reader.CHANGE: change,
    reader.CREDIT: credit,
}


def run(b, op, args):
    """Runs one command; raises BillingError if a check fails."""
    return HANDLERS[op](b, *args)
