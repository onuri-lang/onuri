# Refunds: money paid back on an issued invoice.

from errors import BAD_ARG, CLOSED, TOO_MUCH, check


def check_refund(inv, amount):
    """The checks of a refund of `amount` on `inv`, after the invoice lookup."""
    check(amount > 0, BAD_ARG)
    check(amount <= inv.refundable(), TOO_MUCH)


def apply_refund(inv, amount, accounts):
    """Records the refund; the checks have passed. A refund that empties the invoice gives
    the credit it used back to its account."""
    inv.refunded += amount
    if inv.refunded == inv.total:
        accounts.lookup(inv.account).credit += inv.credit_used


def refund(ledger, accounts, i, amount):
    """REFUND: pays `amount` back on invoice `i`; what is still refundable."""
    inv = ledger.get(i)
    check_refund(inv, amount)
    apply_refund(inv, amount, accounts)
    return inv.refundable()


def credit(ledger, accounts, i, amount):
    """CREDIT: refunds `amount` of invoice `i` as credit; the account's credit."""
    inv = ledger.get(i)
    acc = accounts.lookup(inv.account)
    check(acc.open, CLOSED)
    check_refund(inv, amount)
    acc.credit += amount
    apply_refund(inv, amount, accounts)
    return acc.credit
