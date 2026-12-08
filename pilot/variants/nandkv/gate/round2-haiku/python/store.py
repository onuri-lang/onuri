"""The key-value store: current versions and live snapshots."""


class Store:
    def __init__(self):
        self.current = {}      # key -> number of the PUT that set its value
        self.snapshots = {}    # snapshot id -> {key: version}
        self.next_id = 1

    def put(self, key, num):
        self.current[key] = num

    def delete(self, key):
        self.current.pop(key, None)

    def take_snapshot(self):
        self.snapshots[self.next_id] = dict(self.current)
        self.next_id += 1

    def free(self, sid):
        self.snapshots.pop(sid, None)

    def value_needed(self, key, num):
        """True if the value record (key, num) is the current version or a live snapshot's."""
        if self.current.get(key) == num:
            return True
        for snap in self.snapshots.values():
            if snap.get(key) == num:
                return True
        return False
