# Usage records: what an account used during its current billing period.

from errors import BAD_ARG, BAD_DAY, FULL, check
from plans import DAYS_PER_PERIOD

MAX_RECORDS = 12      # records per period
MAX_UNITS = 1000      # units per record


class UsageRecord:
    """Units used on one day of the period."""

    def __init__(self, day, units):
        self.day = day
        self.units = units


class PlanChange:
    """A move to another plan from `day` on. It is a record of the period, without units."""

    def __init__(self, day, plan):
        self.day = day
        self.plan = plan
        self.units = 0


class Part:
    """A stretch of the period on one plan: its number of days and the units used in it."""

    def __init__(self, plan, start):
        self.plan = plan
        self.start = start
        self.days = 0
        self.units = 0


class Period:
    """The current billing period of one account: its records, in day order.

    `start_plan` is the plan the period started on; plan changes are records too.
    """

    def __init__(self, start_plan):
        self.start_plan = start_plan
        self.records = []

    def last_day(self):
        """The day of the last record, or 0 for an empty period."""
        if not self.records:
            return 0
        return self.records[-1].day

    def record_count(self):
        """How many records the period holds (ACCOUNT outputs it)."""
        return len(self.records)

    def is_empty(self):
        """Whether the period holds no record (CLOSE needs an empty one)."""
        return not self.records

    def units(self):
        """The units of every record of the period."""
        total = 0
        for r in self.records:
            total += r.units
        return total

    def check_day(self, day):
        """BAD_DAY unless a record may be made on `day`."""
        check(day < DAYS_PER_PERIOD, BAD_DAY)
        check(day >= self.last_day(), BAD_DAY)

    def check_room(self):
        """FULL if the period holds as many records as it may."""
        check(len(self.records) < MAX_RECORDS, FULL)

    def check_use(self, day, units):
        """The checks of USE, in order: the unit count, the day, the room."""
        check(1 <= units <= MAX_UNITS, BAD_ARG)
        self.check_day(day)
        self.check_room()

    def add(self, day, units):
        """Records `units` on `day`; the checks have passed."""
        self.records.append(UsageRecord(day, units))

    def add_change(self, day, plan):
        """Records a move to `plan` from `day` on; the checks have passed."""
        self.records.append(PlanChange(day, plan))

    def has_changes(self):
        """Whether the plan changed during the period."""
        return any(isinstance(r, PlanChange) for r in self.records)

    def parts(self):
        """The period cut at each plan change, with the units recorded in each part."""
        parts = [Part(self.start_plan, 0)]
        for r in self.records:
            if isinstance(r, PlanChange):
                parts.append(Part(r.plan, r.day))
            else:
                parts[-1].units += r.units
        for k, part in enumerate(parts):
            end = parts[k + 1].start if k + 1 < len(parts) else DAYS_PER_PERIOD
            part.days = end - part.start
        return parts
