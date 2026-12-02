# Status codes, and the exceptions that carry them.

BAD_CONN = 1
NOT_OPEN = 2
IS_OPEN = 3
BAD_ARG = 4
CLOSING = 5
FULL = 6
DUPLICATE = 7
STALE = 8
TRUNCATED = 9
BAD_OPCODE = 10


class EventError(Exception):
    """An event that fails: its status is the only output."""

    def __init__(self, code):
        super().__init__(code)
        self.code = code


class Stop(Exception):
    """The input cannot be read further (TRUNCATED or BAD_OPCODE)."""

    def __init__(self, code):
        super().__init__(code)
        self.code = code
