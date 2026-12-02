# Error codes of the task text, and the two exceptions that carry them.

BAD_TABLE = 1
NO_TABLE = 2
EXISTS = 3
BAD_ARG = 4
DUPLICATE = 5
NO_ROW = 6
FULL = 7
INDEX = 8
TXN = 9
TRUNCATED = 10
BAD_OPCODE = 11


class DbError(Exception):
    """A command failed: it outputs only this code and changes nothing."""

    def __init__(self, code):
        super().__init__(code)
        self.code = code


class Stop(Exception):
    """The input cannot be read on (error 10 or 11): the program goes to its end."""

    def __init__(self, code):
        super().__init__(code)
        self.code = code
