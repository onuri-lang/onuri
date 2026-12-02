# Splits the input words into commands.

import host

from codes import BAD_OPCODE, TRUNCATED, Stop

# Operand words after each opcode.
ARITY = {
    1: 3,   # IFUP i addr mtu
    2: 1,   # IFDOWN i
    3: 4,   # ROUTE p l i gw
    4: 2,   # UNROUTE p l
    5: 2,   # NEIGH addr mac
    6: 1,   # TICK n
    7: 6,   # PACKET i src dst ttl len chk
    8: 1,   # STATS i
    9: 1,   # LOOKUP addr
    10: 0,  # ROUTES
    11: 0,  # NEIGHBOURS
    12: 5,  # ACL action sp sl dp dl
}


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
        """The next command as (opcode, operands); raises Stop for 7 and 8."""
        op = self.take(1)[0]
        if op not in ARITY:
            raise Stop(BAD_OPCODE)
        return op, self.take(ARITY[op])
