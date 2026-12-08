# Runs one command's own step after its actions: writes records and answers lookups.

from errors import NONE
from reader import DEL, FREE, GET, PUT, READ, SNAP


class Commands:
    def __init__(self, chip, store, place):
        self.chip = chip
        self.store = store
        self.place = place

    def run(self, cmd):
        """The command's result words."""
        num, a = cmd.number, cmd.args
        if cmd.op == PUT:
            key = a[0]
            self.store.put(num, key)
            return [self.write(num)]
        if cmd.op == DEL:
            key = a[0]
            self.store.remove(key)
            if any(self.store.key_of(n) == key for _, n in self.chip.records()):
                # Older records of the key stay on the chip: hide them behind a delete record.
                self.store.add_delete_record(num, key)
                return [self.write(num)]
            return [NONE]
        if cmd.op == GET:
            return [self.locate(self.store.version(a[0]))]
        if cmd.op == READ:
            return [self.locate(self.store.snapshot_version(a[0], a[1]))]
        if cmd.op == SNAP:
            self.store.snap()
        elif cmd.op == FREE:
            self.store.free(a[0])
        return []

    def write(self, num):
        d = self.place.dest()
        self.chip.write(d, num)
        return d

    def locate(self, version):
        return NONE if version is None else self.chip.find(version)
