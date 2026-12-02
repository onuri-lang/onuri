# Error codes of the billing program, and the two exceptions that carry them.
#
# A command that fails raises BillingError: it outputs only the code and changes nothing.
# Stop ends the reading of the input (a cut-off command or an unknown opcode).

BAD_PLAN = 1       # a plan number is not 1-4
BAD_ACCOUNT = 2    # an account number is not 1-8
EXISTS = 3         # OPEN of an account number that was opened before
NO_PLAN = 4        # the plan has not been defined
NO_ACCOUNT = 5     # the account has not been opened
CLOSED = 6         # the account is closed
BAD_ARG = 7        # an amount, price, fee, bound or unit count out of range
BAD_DAY = 8        # a day past the period, or before the last record's day
FULL = 9           # the period is full, or no invoice number is left
IN_USE = 10        # PLAN for a plan an open account is on
PENDING = 11       # CLOSE of an account whose period holds records
NO_INVOICE = 12    # the invoice number has not been issued
TOO_MUCH = 13      # a refund larger than what is refundable
TRUNCATED = 14     # the input ends inside a command
BAD_OPCODE = 15    # an opcode the program does not know


class BillingError(Exception):
    """A command failed: it outputs only this code and changes nothing."""

    def __init__(self, code):
        super().__init__(code)
        self.code = code


class Stop(Exception):
    """The input cannot be read on (TRUNCATED or BAD_OPCODE): the program goes to its end."""

    def __init__(self, code):
        super().__init__(code)
        self.code = code


def check(condition, code):
    """Raises BillingError(code) unless `condition` holds."""
    if not condition:
        raise BillingError(code)
