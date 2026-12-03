# The simulated flash device: bytes, writes and erases under a write budget.

from errors import Crash

SEG = 512


class Device:
    def __init__(self, n, budget=None):
        self.n = n
        self.mem = bytearray(b"\xff" * (n * SEG))
        self.budget = budget  # None: unlimited

    def size(self):
        return self.n * SEG

    def _spend(self, units):
        """How many of `units` may happen; the budget is gone once it runs out."""
        if self.budget is None:
            return units
        if self.budget >= units:
            self.budget -= units
            return units
        k = self.budget
        self.budget = None
        return k

    def write(self, addr, data):
        k = self._spend(len(data))
        self.mem[addr:addr + k] = data[:k]
        if k < len(data):
            raise Crash()

    def erase(self, seg):
        if self._spend(1) < 1:
            raise Crash()
        self.mem[seg * SEG:(seg + 1) * SEG] = b"\xff" * SEG

    def word(self, addr):
        m = self.mem
        return m[addr] | (m[addr + 1] << 8) | (m[addr + 2] << 16) | (m[addr + 3] << 24)
