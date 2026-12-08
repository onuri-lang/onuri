# A class: its line of waiting flows and the flow holding its turn, with its budget.

from collections import deque

CLASSES = 4


class ClassLine:
    def __init__(self):
        self.line = deque()
        self.holder = None
        self.budget = 0

    def busy(self):
        return self.holder is not None or bool(self.line)

    def take_turn(self):
        """The flow at the front of the line takes the turn, with its weight as budget."""
        f = self.line.popleft()
        self.holder = f
        self.budget = f.weight
        return f

    def end_turn(self):
        """The holder's turn ends: it joins the back of the line."""
        self.line.append(self.holder)
        self.holder = None

    def remove(self, f):
        if self.holder is f:
            self.holder = None
        else:
            self.line.remove(f)
