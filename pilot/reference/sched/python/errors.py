# The status codes of the task text.

BAD_TASK = 1
LIVE = 2
NOT_LIVE = 3
BAD_ARG = 4
IDLE = 5
NO_SEM = 6
SEM_EXISTS = 7
RELOCK = 8
NOT_OWNER = 9
OVERFLOW = 10
DEADLOCK = 11
TRUNCATED = 12
BAD_OPCODE = 13


class Failed(Exception):
    """A command that fails: its status and the words that follow it (only for DEADLOCK)."""

    def __init__(self, code, words=()):
        super().__init__(code)
        self.code = code
        self.words = list(words)


class Stop(Exception):
    """TRUNCATED or BAD_OPCODE: the program reads no further."""

    def __init__(self, code):
        super().__init__(code)
        self.code = code
