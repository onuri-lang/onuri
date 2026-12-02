# Splits the input words into commands.

import host

from errors import BAD_OPCODE, TRUNCATED, Stop

# Operand words after each opcode; INSERT (3) then takes as many values as its second operand.
ARITY = {1: 2, 2: 1, 3: 2, 4: 2, 5: 2, 6: 4, 7: 3, 8: 2, 9: 4, 10: 4, 11: 3, 12: 1,
         13: 0, 14: 0, 15: 0}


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

    def command(self):
        """The next command as (opcode, operands); raises Stop for 10 and 11."""
        op = self.take(1)[0]
        if op not in ARITY:
            raise Stop(BAD_OPCODE)
        args = self.take(ARITY[op])
        if op == 3:
            args += self.take(args[1])
        return op, args
