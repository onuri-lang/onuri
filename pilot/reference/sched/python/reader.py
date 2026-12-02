# Splits the input words into commands.

import host

from errors import BAD_OPCODE, TRUNCATED, Stop

# Operand words after each opcode.
ARITY = {1: 2, 2: 0, 3: 1, 4: 1, 5: 1, 6: 1, 7: 2, 8: 1, 9: 1, 10: 0, 11: 2, 12: 1}


class Reader:
    def __init__(self):
        self.words = [host.input(i) for i in range(host.input_len())]
        self.pos = 0

    def done(self):
        return self.pos >= len(self.words)

    def command(self):
        """The next command as (opcode, operands); raises Stop for 12 and 13."""
        op = self.words[self.pos]
        self.pos += 1
        if op not in ARITY:
            raise Stop(BAD_OPCODE)
        n = ARITY[op]
        if self.pos + n > len(self.words):
            raise Stop(TRUNCATED)
        args = self.words[self.pos:self.pos + n]
        self.pos += n
        return op, args
