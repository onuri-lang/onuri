# Rate plans: a daily fee and three usage tiers with prices in milli-cents per unit.
#
# Example: a plan with b1 = 50, b2 = 1000 and prices 1250, 750, 125. Of 104 units, 50 are in
# tier 1 (62500 milli-cents, a line of 63 cents) and 54 in tier 2 (40500 milli-cents, a line
# of 41 cents): the usage charge is 104 cents. Fees and charges are in cents; only the lines
# are computed in milli-cents, and each line is rounded to cents on its own.
#
# The limits (fee, prices, units) keep every amount, also in milli-cents, below 2**32, so the
# programs in other languages can use u32 arithmetic.

from errors import BAD_ARG, BAD_PLAN, NO_PLAN, check

PLAN_COUNT = 4
DAYS_PER_PERIOD = 30
MAX_DAILY_FEE = 10000      # cents
MAX_PRICE = 10000          # milli-cents per unit
MAX_PRICED_UNITS = 12000   # the most units PRICE accepts
TIERS = 3


def round_cents(millicents):
    """Milli-cents to cents, half a cent rounding up."""
    return (millicents + 500) // 1000


class Plan:
    """One rate plan.

    Of `u` units, the first `b1` are in tier 1, the units after them up to the `b2`-th in
    tier 2, and the rest in tier 3. Each tier has its own price.
    """

    def __init__(self, daily, b1, b2, rates):
        self.daily = daily
        self.b1 = b1
        self.b2 = b2
        self.rates = list(rates)

    def period_fee(self):
        """The fixed part of a period's amount, in cents."""
        return self.daily * DAYS_PER_PERIOD

    def tier_units(self, units):
        """How many of `units` fall in each tier."""
        first = min(units, self.b1)
        second = min(units, self.b2) - first
        third = units - min(units, self.b2)
        return [first, second, third]

    def lines(self, units):
        """The usage charge of `units`, one line per tier, in milli-cents."""
        split = self.tier_units(units)
        return [split[t] * self.rates[t] for t in range(TIERS)]

    def usage_charge(self, units):
        """The usage charge of `units` in cents: each tier's line rounded on its own."""
        total = 0
        for line in self.lines(units):
            total += round_cents(line)
        return total


class PlanBook:
    """The plans defined so far, by number."""

    def __init__(self):
        self.plans = {}

    @staticmethod
    def check_number(p):
        """BAD_PLAN unless `p` is a plan number."""
        check(1 <= p <= PLAN_COUNT, BAD_PLAN)

    def get(self, p):
        """Plan `p`: BAD_PLAN or NO_PLAN if there is none."""
        self.check_number(p)
        check(p in self.plans, NO_PLAN)
        return self.plans[p]

    def lookup(self, p):
        """Plan `p`, which must exist (an account is on it)."""
        return self.plans[p]

    @staticmethod
    def validate(daily, b1, b2, rates):
        """BAD_ARG unless the fee, the bounds and the prices are within the limits."""
        check(daily <= MAX_DAILY_FEE, BAD_ARG)
        check(b1 <= b2, BAD_ARG)
        for r in rates:
            check(r <= MAX_PRICE, BAD_ARG)

    def define(self, p, daily, b1, b2, rates):
        """Defines plan `p`, replacing an older definition."""
        self.plans[p] = Plan(daily, b1, b2, rates)
