# The six commands, each checked in the text's order of errors.

import errors as E
from classes import CLASSES
from flows import CANCELLED, WAITING, Flow, FlowTable
from link import Link
from reader import CANCEL, HOLD, OPEN, QUERY, RELEASE, WEIGHT

MAX_WEIGHT = 65535


def wide(v):
    """A value as two words (hi, lo)."""
    return [v >> 32, v & 0xFFFFFFFF]


class Commands:
    def __init__(self):
        self.link = Link()
        self.flows = FlowTable()
        self.last = 0

    def run(self, cmd):
        """Runs `cmd`: its results after status 0; raises Failed otherwise."""
        if cmd.tick < self.last:
            raise E.Failed(E.EARLY_TICK)
        self.last = cmd.tick
        self.link.run_to(cmd.tick)
        if cmd.op == OPEN:
            return self.open(*cmd.args)
        f = None
        if cmd.op in (CANCEL, WEIGHT, QUERY):
            f = self.flows.get(cmd.args[0])
            if f is None:
                raise E.Failed(E.UNKNOWN)
        if cmd.op == CANCEL:
            return self.cancel(f)
        if cmd.op == WEIGHT:
            return self.weight(f, cmd.args[1])
        if cmd.op == QUERY:
            return [f.state] + wide(f.sent) + wide(f.finish)
        hold = cmd.op == HOLD
        assert hold or cmd.op == RELEASE
        if self.link.held == hold:
            raise E.Failed(E.HOLD_STATE)
        self.link.held = hold
        return []

    def open(self, fid, cls, weight, hi, lo):
        if fid == 0 or self.flows.get(fid) is not None:
            raise E.Failed(E.BAD_ID)
        if cls >= CLASSES:
            raise E.Failed(E.BAD_CLASS)
        if weight == 0 or weight > MAX_WEIGHT:
            raise E.Failed(E.BAD_WEIGHT)
        if (hi == 0 and lo == 0) or hi > 255:
            raise E.Failed(E.BAD_SIZE)
        if self.flows.full():
            raise E.Failed(E.TOO_MANY)
        f = Flow(fid, cls, weight, hi << 32 | lo)
        self.flows.add(f)
        self.link.classes[cls].line.append(f)
        return []

    def cancel(self, f):
        if f.state != WAITING:
            raise E.Failed(E.NOT_ACTIVE)
        self.link.classes[f.cls].remove(f)
        f.state = CANCELLED
        return wide(f.sent)

    def weight(self, f, weight):
        if f.state != WAITING:
            raise E.Failed(E.NOT_ACTIVE)
        if weight == 0 or weight > MAX_WEIGHT:
            raise E.Failed(E.BAD_WEIGHT)
        f.weight = weight
        return []
