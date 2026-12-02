# Customer accounts: which plan each one is on, and its current period.

from errors import BAD_ACCOUNT, CLOSED, EXISTS, NO_ACCOUNT, PENDING, check
from usage import Period

ACCOUNT_COUNT = 8


class Account:
    """One customer account. A closed account keeps its number and its invoices."""

    def __init__(self, number, plan):
        self.number = number
        self.plan = plan
        self.open = True
        self.credit = 0
        self.period = Period(plan)

    def start_period(self):
        """Starts a new, empty period on the same plan (after BILL)."""
        self.period = Period(self.plan)

    def change_plan(self, day, p):
        """Moves the account to plan `p` from `day` on; the checks have passed."""
        self.period.add_change(day, p)
        self.plan = p

    def uses_plan(self, p):
        """Whether this account keeps plan `p` from being defined again: it is on it, or
        a part of its current period is."""
        if not self.open:
            return False
        return self.plan == p or any(part.plan == p for part in self.period.parts())


class AccountBook:
    """Every account that was ever opened, by number."""

    def __init__(self):
        self.accounts = {}

    @staticmethod
    def check_number(a):
        """BAD_ACCOUNT unless `a` is an account number."""
        check(1 <= a <= ACCOUNT_COUNT, BAD_ACCOUNT)

    def check_free(self, a):
        """The checks of OPEN for its account: a number never used before."""
        self.check_number(a)
        check(a not in self.accounts, EXISTS)

    def get(self, a):
        """The open account `a`: BAD_ACCOUNT, NO_ACCOUNT or CLOSED otherwise."""
        self.check_number(a)
        check(a in self.accounts, NO_ACCOUNT)
        acc = self.accounts[a]
        check(acc.open, CLOSED)
        return acc

    def lookup(self, a):
        """Account `a`, open or closed, which must exist."""
        return self.accounts[a]

    def open(self, a, plan):
        """Opens account `a` on `plan`; the checks have passed."""
        self.accounts[a] = Account(a, plan)

    def close(self, a):
        """Closes account `a`: PENDING if its period holds records."""
        acc = self.get(a)
        check(acc.period.is_empty(), PENDING)
        acc.open = False

    def plan_in_use(self, p):
        """Whether an open account keeps plan `p` from being defined again."""
        for acc in self.accounts.values():
            if acc.uses_plan(p):
                return True
        return False

    def numbers(self):
        """The numbers of every account ever opened, in order."""
        return sorted(self.accounts)
