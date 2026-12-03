# Splits the input words into commands.

import host

from errors import BAD_OPCODE, TRUNCATED, Stop

BATCH = 5

# Operand words after each opcode (BATCH is read on its own).
ARITY = {1: 2, 2: 3, 3: 1, 4: 1, 6: 2, 7: 0, 8: 1, 9: 1, 10: 0, 11: 2, 12: 2, 13: 0, 14: 3}


class Reader:
    def __init__(self):
        self.words = [host.input(i) for i in range(host.input_len())]
        self.pos = 0

    def done(self):
        return self.pos >= len(self.words)

    def _take(self, n):
        if self.pos + n > len(self.words):
            raise Stop(TRUNCATED)
        out = self.words[self.pos:self.pos + n]
        self.pos += n
        return out

    def command(self):
        """The next command as (opcode, operands); raises Stop for 1 and 2.

        For BATCH the operands are (m, subs, bad): `subs` the sub-operations read, each a
        tuple (2, key, L, w) or (3, key), and `bad` the number of the first faulty one (0 if
        none, or if m is out of range)."""
        op = self.words[self.pos]
        self.pos += 1
        if op == BATCH:
            return op, self._batch()
        if op not in ARITY:
            raise Stop(BAD_OPCODE)
        return op, self._take(ARITY[op])

    def _batch(self):
        (m,) = self._take(1)
        if not 1 <= m <= 8:
            return m, [], 0
        subs = []
        bad = 0
        for i in range(1, m + 1):
            (t,) = self._take(1)
            if t == 2:
                key, length, w = self._take(3)
                subs.append((2, key, length, w))
                if length > 32 and not bad:
                    bad = i
            elif t == 3:
                (key,) = self._take(1)
                subs.append((3, key))
            else:
                if not bad:
                    bad = i
                break
        return m, subs, bad
