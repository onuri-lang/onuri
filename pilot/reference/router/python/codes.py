# Status codes and verdicts, as the task text numbers them.
#
# Commands answer with a status word first. Codes 1-6 are command errors, 7 and 8 stop the
# program, and 10-16 are the verdicts of a packet that was received (0: forwarded).

OK = 0

# Command errors.
BAD_IF = 1
IF_DOWN = 2
BAD_ARG = 3
EXISTS = 4
NOT_FOUND = 5
FULL = 6

# Errors that stop the program.
TRUNCATED = 7
BAD_OPCODE = 8

# Packet verdicts.
FORWARDED = 0
LOCAL = 10
BAD_CHECKSUM = 11
TTL_EXCEEDED = 12
NO_ROUTE = 13
NO_NEIGHBOUR = 14
TOO_BIG = 15
DENIED = 16

# Addresses and limits.
BROADCAST = 0xFFFFFFFF
WORD = 0xFFFFFFFF
INTERFACES = 4
MAX_ROUTES = 8
MAX_RULES = 6
MAX_NEIGHBOURS = 4
NEIGHBOUR_LIFETIME = 30
MAX_TICK = 1000
MIN_MTU = 68
MAX_MTU = 65535
MAX_TTL = 255
MAX_LEN = 65535


class CommandError(Exception):
    """A command failed with `code`; it changed nothing."""

    def __init__(self, code):
        super().__init__(code)
        self.code = code


class Stop(Exception):
    """The input cannot be read any further (TRUNCATED or BAD_OPCODE)."""

    def __init__(self, code):
        super().__init__(code)
        self.code = code


def mask(length):
    """The netmask of a prefix of `length` bits (0 to 32)."""
    if length == 0:
        return 0
    return (WORD << (32 - length)) & WORD


def valid_prefix(prefix, length):
    """Whether `prefix/length` is a prefix the router accepts: no bits outside the mask."""
    if length > 32:
        return False
    return prefix & ~mask(length) & WORD == 0


def covers(prefix, length, address):
    """Whether `address` lies inside `prefix/length`."""
    return address & mask(length) == prefix
