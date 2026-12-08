# The store, its snapshots, and what every record number stands for.

from dataclasses import dataclass


@dataclass
class Record:
    is_value: bool  # a value record (PUT) or a delete record (DEL)
    key: int


class Store:
    def __init__(self):
        self.current = {}    # key -> version (number of the PUT that set it)
        self.snapshots = {}  # live snapshot id -> copy of `current`
        self.taken = 0       # snapshots taken so far
        self.records = {}    # record number -> Record

    def key_of(self, n):
        return self.records[n].key

    def put(self, num, key):
        self.records[num] = Record(True, key)
        self.current[key] = num

    def remove(self, key):
        self.current.pop(key, None)

    def add_delete_record(self, num, key):
        self.records[num] = Record(False, key)

    def snap(self):
        self.taken += 1
        self.snapshots[self.taken] = dict(self.current)

    def free(self, s):
        del self.snapshots[s]

    def version(self, key):
        return self.current.get(key)

    def snapshot_version(self, s, key):
        return self.snapshots[s].get(key)

    def pinned_by_snapshot(self, key, n):
        """Does some live snapshot hold record n as the version of `key`?"""
        return any(m.get(key) == n for m in self.snapshots.values())
