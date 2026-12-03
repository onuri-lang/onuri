# The status codes of the task text and the exceptions that carry them.

OK = 0
BAD_OPCODE = 1
TRUNCATED = 2
BAD_ARG = 3
NO_DEVICE = 4
DOWN = 5
NOT_FOUND = 6
FULL = 7
NOSPACE = 8
CRASHED = 9
CORRUPT = 10
UP = 11


class Failed(Exception):
    """A command that fails: its status and the words that follow it (only for BATCH)."""

    def __init__(self, code, words=()):
        super().__init__(code)
        self.code = code
        self.words = list(words)


class Crash(Exception):
    """A write or erase found the write budget spent."""


class Stop(Exception):
    """BAD_OPCODE or TRUNCATED: the program reads no further."""

    def __init__(self, code):
        super().__init__(code)
        self.code = code
