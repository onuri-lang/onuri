# Invoices: what a period costs, and the invoices issued for it.
#
# Invoice numbers are global: 1, 2, ... in the order BILL issues them, whatever the account.
# An invoice never changes after it is issued, except for its refunded part (refunds.py).

from errors import FULL, NO_INVOICE, check
from plans import round_cents

MAX_INVOICES = 24
STATEMENT_LINES = 3


def period_amount(account, plans):
    """What the account's current period costs so far, in cents.

    The plan's fee for the whole period, plus the usage charge of every unit recorded in it
    (each tier's line rounded on its own).
    """
    if account.period.has_changes():
        return prorated_amount(account.period, plans)
    plan = plans.lookup(account.plan)
    return plan.period_fee() + plan.usage_charge(account.period.units())


def prorated_amount(period, plans):
    """The amount of a period with plan changes: each part's daily fees and tier lines on
    its own plan, summed in milli-cents and rounded once."""
    millicents = 0
    for part in period.parts():
        plan = plans.lookup(part.plan)
        millicents += plan.daily * part.days * 1000
        millicents += sum(plan.lines(part.units))
    return round_cents(millicents)


class Invoice:
    """One issued invoice. `refunded` grows with every refund, up to `total`."""

    def __init__(self, number, account, total, credit_used):
        self.number = number
        self.account = account
        self.total = total
        self.refunded = 0
        self.credit_used = credit_used

    def refundable(self):
        """What may still be refunded."""
        return self.total - self.refunded


class Ledger:
    """Every invoice issued so far, numbered from 1 in the order of issue."""

    def __init__(self):
        self.invoices = {}

    def count(self):
        """How many invoices have been issued."""
        return len(self.invoices)

    def rebuild(self):
        """Deliberately inefficient variant (ADR-0054): the invoice map is rebuilt from the
        old one, every entry re-inserted, after every command."""
        fresh = {}
        for number, inv in self.invoices.items():
            fresh[number] = inv
        self.invoices = fresh

    def check_room(self):
        """FULL if every invoice number has been used."""
        check(len(self.invoices) < MAX_INVOICES, FULL)

    def issue(self, account, total, credit_used):
        """Issues the next invoice; the checks have passed."""
        inv = Invoice(len(self.invoices) + 1, account, total, credit_used)
        self.invoices[inv.number] = inv
        return inv

    def get(self, i):
        """Invoice `i`: NO_INVOICE if it has not been issued."""
        check(i in self.invoices, NO_INVOICE)
        return self.invoices[i]

    def of_account(self, a):
        """The invoices of account `a`, oldest first."""
        return [inv for _, inv in sorted(self.invoices.items()) if inv.account == a]

    def billed(self, a):
        """The sum of the totals of account `a`'s invoices."""
        total = 0
        for inv in self.of_account(a):
            total += inv.total
        return total

    def refunded(self, a):
        """The sum of what was refunded on account `a`'s invoices."""
        total = 0
        for inv in self.of_account(a):
            total += inv.refunded
        return total

    def statement(self, a):
        """STATEMENT: the invoice count, then (number, refundable) of the last 3, newest first."""
        mine = self.of_account(a)
        out = [len(mine)]
        for inv in reversed(mine[-STATEMENT_LINES:]):
            out.append(inv.number)
            out.append(inv.refundable())
        return out
