# Syntax error codes of the task text, and the exception that carries one with its position.

UNMATCHED_PAREN = 1
UNCLOSED_GROUP = 2
NOTHING_TO_REPEAT = 3
BAD_REPEAT = 4
REPEAT_ORDER = 5
UNCLOSED_CLASS = 6
BAD_RANGE = 7
BAD_ESCAPE = 8
BAD_BACKREF = 9
TOO_MANY_GROUPS = 10
BAD_GROUP = 11


class RegexError(Exception):
    """A syntax error: its code and the pattern position the text gives for it."""

    def __init__(self, code, pos):
        super().__init__(code, pos)
        self.code = code
        self.pos = pos
