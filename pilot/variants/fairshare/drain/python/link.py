# Deliberately inefficient variant (ADR-0054): turn by turn up to each command's tick; whole passes only in the final run-on after the last command.
#
# The link: runs the classes tick by tick as the text states, but applies every whole pass
# through the serving line in which no flow finishes at once.

from classes import CLASSES, ClassLine
from flows import FINISHED


class Link:
    def __init__(self):
        self.now = 0
        self.held = False
        self.classes = [ClassLine() for _ in range(CLASSES)]

    def serving(self):
        for c in self.classes:
            if c.busy():
                return c
        return None

    def run_to(self, until=None):
        """Runs every tick below `until` (None: until nothing is left to send)."""
        while (until is None or self.now < until) and not self.held:
            c = self.serving()
            if c is None:
                break
            if c.holder is None:
                # Deliberately inefficient variant (ADR-0054): whole passes only after the last
                # command.
                if until is None:
                    self._whole_passes(c, until)
                if until is not None and self.now >= until:
                    return
                c.take_turn()
            n = min(c.budget, c.holder.left)
            if until is not None:
                n = min(n, until - self.now)
            self._send(c, n)
        if until is not None and self.now < until:
            self.now = until

    def _send(self, c, n):
        """The holder of `c` sends `n` units in ticks now .. now + n - 1."""
        f = c.holder
        f.left -= n
        f.sent += n
        c.budget -= n
        self.now += n
        if f.left == 0:
            f.state = FINISHED
            f.finish = self.now
            c.holder = None
        elif c.budget == 0:
            c.end_turn()

    def _whole_passes(self, c, until):
        """At a turn boundary: every flow of the line takes a whole turn `k` times over, if
        none finishes and the last ends by `until`; the line's order is the same afterwards."""
        total = sum(f.weight for f in c.line)
        k = min((f.left - 1) // f.weight for f in c.line)
        if until is not None:
            k = min(k, (until - self.now) // total)
        if k <= 0:
            return
        for f in c.line:
            f.left -= k * f.weight
            f.sent += k * f.weight
        self.now += k * total
