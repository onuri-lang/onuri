"""The key-value store and its snapshots.

current maps key -> (value, version) where version is the number of the PUT
that set the value. snaps maps snapshot id -> a copy of current at its SNAP.
named holds every key a PUT or DEL has touched so far.
"""


class Store:
    def __init__(self):
        self.current = {}
        self.named = set()
        self.snaps = {}
        self.snap_count = 0

    def put(self, key, value, num):
        self.named.add(key)
        self.current[key] = (value, num)

    def delete(self, key):
        self.named.add(key)
        self.current.pop(key, None)

    def snapshot(self):
        self.snap_count += 1
        self.snaps[self.snap_count] = dict(self.current)

    def free(self, s):
        del self.snaps[s]

    def required_pairs(self):
        """(key, version) pairs that must stay on the chip for live snapshots."""
        pairs = set()
        for snap in self.snaps.values():
            for key, entry in snap.items():
                pairs.add((key, entry[1]))
        return pairs
