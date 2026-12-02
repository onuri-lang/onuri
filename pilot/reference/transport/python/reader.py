# Splits the input words into events.

import host

from errors import BAD_OPCODE, TRUNCATED, Stop

OPEN, WRITE, ACK, DATA, FIN, CLOSE, TICK, STAT = range(1, 9)

# Operand words after each opcode; WRITE then takes as many bytes as its second operand.
ARITY = {OPEN: 5, WRITE: 2, ACK: 2, DATA: 3, FIN: 2, CLOSE: 1, TICK: 1, STAT: 1}


class Reader:
    def __init__(self):
        self.words = [host.input(i) for i in range(host.input_len())]
        self.pos = 0

    def done(self):
        return self.pos >= len(self.words)

    def take(self, n):
        if self.pos + n > len(self.words):
            raise Stop(TRUNCATED)
        out = self.words[self.pos:self.pos + n]
        self.pos += n
        return out

    def event(self):
        """The next event as (opcode, operands); raises Stop for 9 and 10."""
        op = self.take(1)[0]
        if op not in ARITY:
            raise Stop(BAD_OPCODE)
        args = self.take(ARITY[op])
        if op == WRITE:
            args += self.take(args[1])
        return op, args
