# Splits the input words into commands.

import host

from errors import BAD_OPCODE, TRUNCATED, Stop

# Opcodes, and the number of operand words that follow each one.
PLAN = 1
OPEN = 2
CLOSE = 3
USE = 4
QUOTE = 5
BILL = 6
REFUND = 7
INVOICE = 8
ACCOUNT = 9
PRICE = 10
STATEMENT = 11
CHANGE = 12
CREDIT = 13

ARITY = {
    PLAN: 7,
    OPEN: 2,
    CLOSE: 1,
    USE: 3,
    QUOTE: 1,
    BILL: 1,
    REFUND: 2,
    INVOICE: 1,
    ACCOUNT: 1,
    PRICE: 2,
    STATEMENT: 1,
    CHANGE: 3,
    CREDIT: 2,
}


class Reader:
    """Reads the input once, then hands out one command at a time."""

    def __init__(self):
        self.words = [host.input(i) for i in range(host.input_len())]
        self.pos = 0

    def done(self):
        """Whether every word has been read."""
        return self.pos >= len(self.words)

    def take(self, n):
        """The next `n` words; Stop(TRUNCATED) if fewer are left."""
        if self.pos + n > len(self.words):
            raise Stop(TRUNCATED)
        out = self.words[self.pos:self.pos + n]
        self.pos += n
        return out

    def command(self):
        """The next command as (opcode, operands); raises Stop for 14 and 15."""
        op = self.take(1)[0]
        if op not in ARITY:
            raise Stop(BAD_OPCODE)
        return op, self.take(ARITY[op])
