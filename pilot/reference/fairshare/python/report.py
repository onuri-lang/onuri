# The final report: each flow's finish tick, in opening order.

from commands import wide
from flows import FINISHED

NEVER = [0xFFFFFFFF, 0xFFFFFFFF]


def report(flows):
    out = []
    for f in flows.all:
        out += wide(f.finish) if f.state == FINISHED else NEVER
    return out
