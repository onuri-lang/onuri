# Splits the input words into commands.

from dataclasses import dataclass

import host

OPEN, CANCEL, WEIGHT, HOLD, RELEASE, QUERY = range(1, 7)

# Operand words after the opcode and the tick.
OPERANDS = {OPEN: 5, CANCEL: 1, WEIGHT: 2, HOLD: 0, RELEASE: 0, QUERY: 1}


@dataclass
class Command:
    op: int
    tick: int
    args: list


class Reader:
    def __init__(self):
        self.words = [host.input(i) for i in range(host.input_len())]
        self.pos = 0

    def done(self):
        return self.pos >= len(self.words)

    def next(self):
        """The next command, or None if the opcode is unknown or the input ends inside it."""
        op = self.words[self.pos]
        n = OPERANDS.get(op)
        if n is None or self.pos + 2 + n > len(self.words):
            return None
        cmd = Command(op, self.words[self.pos + 1], self.words[self.pos + 2:self.pos + 2 + n])
        self.pos += 2 + n
        return cmd
