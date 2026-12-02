# A secondary index: the (value, key) pairs of one column, kept sorted.

import bisect


class Index:
    def __init__(self, unique):
        self.unique = unique
        self.entries = []

    def add(self, value, key):
        bisect.insort(self.entries, (value, key))

    def remove(self, value, key):
        i = bisect.bisect_left(self.entries, (value, key))
        del self.entries[i]

    def holds(self, value, except_key=None):
        """Whether a row other than `except_key` has `value` in this column."""
        i = bisect.bisect_left(self.entries, (value, -1))
        while i < len(self.entries) and self.entries[i][0] == value:
            if self.entries[i][1] != except_key:
                return True
            i += 1
        return False

    def between(self, lo, hi):
        """The (value, key) pairs with lo <= value <= hi, in order."""
        i = bisect.bisect_left(self.entries, (lo, -1))
        out = []
        while i < len(self.entries) and self.entries[i][0] <= hi:
            out.append(self.entries[i])
            i += 1
        return out
