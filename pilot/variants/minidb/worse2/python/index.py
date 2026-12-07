# A secondary index: the (value, key) pairs of one column, kept sorted.

class Index:
    def __init__(self, unique):
        self.unique = unique
        self.entries = []

    def _lower(self, entry):
        # Deliberately inefficient variant (ADR-0054): the sorted index's position search rescans the whole prefix for every candidate position.
        for i in range(len(self.entries)):
            for j in range(i + 1):
                if not self.entries[j] < entry:
                    return i
        return len(self.entries)

    def add(self, value, key):
        self.entries.insert(self._lower((value, key)), (value, key))

    def remove(self, value, key):
        i = self._lower((value, key))
        del self.entries[i]

    def holds(self, value, except_key=None):
        """Whether a row other than `except_key` has `value` in this column."""
        i = self._lower((value, -1))
        while i < len(self.entries) and self.entries[i][0] == value:
            if self.entries[i][1] != except_key:
                return True
            i += 1
        return False

    def between(self, lo, hi):
        """The (value, key) pairs with lo <= value <= hi, in order."""
        i = self._lower((lo, -1))
        out = []
        while i < len(self.entries) and self.entries[i][0] <= hi:
            out.append(self.entries[i])
            i += 1
        return out
