# The status codes of the task text, in the order the checks run.

OK = 0
STOP = 1
EARLY_TICK = 2
BAD_ID = 3
BAD_CLASS = 4
BAD_WEIGHT = 5
BAD_SIZE = 6
TOO_MANY = 7
UNKNOWN = 8
NOT_ACTIVE = 9
HOLD_STATE = 10


class Failed(Exception):
    """A command failed with `code`: it outputs only that and changes nothing."""

    def __init__(self, code):
        super().__init__(code)
        self.code = code
