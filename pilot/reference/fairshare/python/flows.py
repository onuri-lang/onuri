# Flows and the table of every flow opened, in opening order.

WAITING, FINISHED, CANCELLED = 0, 1, 2

MAX_FLOWS = 32


class Flow:
    def __init__(self, fid, cls, weight, size):
        self.id = fid
        self.cls = cls
        self.weight = weight
        self.left = size
        self.sent = 0
        self.state = WAITING
        self.finish = 0


class FlowTable:
    def __init__(self):
        self.all = []
        self.by_id = {}

    def get(self, fid):
        return self.by_id.get(fid)

    def full(self):
        return len(self.all) >= MAX_FLOWS

    def add(self, f):
        self.all.append(f)
        self.by_id[f.id] = f
