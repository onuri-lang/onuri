# The error codes of the task text.

BAD_DIRECTIVE = 1
TRUNCATED = 2
BAD_OPERAND = 3
NO_OBJECT = 4
WRONG_SECTION = 5
DUPLICATE = 6
UNDEFINED = 7
TOO_BIG = 8
OVERFLOW = 9


class Stop(Exception):
    """A reading error: the only error reported, with the directive's position."""

    def __init__(self, code, pos):
        super().__init__(code, pos)
        self.code = code
        self.pos = pos
