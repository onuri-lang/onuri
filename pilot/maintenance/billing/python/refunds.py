# Refunds: money paid back on an issued invoice.

from errors import BAD_ARG, TOO_MUCH, check


def check_refund(inv, amount):
    """The checks of a refund of `amount` on `inv`, after the invoice lookup."""
    check(amount > 0, BAD_ARG)
    check(amount <= inv.refundable(), TOO_MUCH)


def apply_refund(inv, amount):
    """Records the refund; the checks have passed."""
    inv.refunded += amount


def refund(ledger, i, amount):
    """REFUND: pays `amount` back on invoice `i`; what is still refundable."""
    inv = ledger.get(i)
    check_refund(inv, amount)
    apply_refund(inv, amount)
    return inv.refundable()
