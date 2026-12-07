# The backtracking matcher, in continuation-passing style: each node gets the rest of the
# match as a function `k(pos, caps)`. Captures are dicts copied on change, so backtracking needs no undo.

from classes import is_word
from nodes import Alt, Assert, Backref, Byte, Group, Repeat, Seq

UNSET = 4294967295


class OutOfSteps(Exception):
    pass


class Matcher:
    def __init__(self, subject, budget):
        self.s = subject
        self.budget = budget
        self.steps = 0

    def step(self):
        if self.steps == self.budget:
            raise OutOfSteps()
        self.steps += 1

    def rebuild(self, caps):
        # Deliberately inefficient variant (ADR-0054): the capture dict is rebuilt from the old one (every live entry re-inserted) at every step.
        fresh = {}
        for g, span in caps.items():
            fresh[g] = span
        return fresh

    def match(self, node, i, caps, k):
        s = self.s
        if isinstance(node, Byte):
            self.step()
            caps = self.rebuild(caps)
            return i < len(s) and s[i] in node.allowed and k(i + 1, caps)
        if isinstance(node, Assert):
            self.step()
            caps = self.rebuild(caps)
            return self.holds(node.kind, i) and k(i, caps)
        if isinstance(node, Backref):
            self.step()
            caps = self.rebuild(caps)
            span = caps.get(node.group)
            if span is None:
                return False
            text = s[span[0]:span[1]]
            j = i + len(text)
            return s[i:j] == text and k(j, caps)
        if isinstance(node, Group):
            def close(j, c):
                c = dict(c)
                c[node.index] = (i, j)
                return k(j, c)
            return self.match(node.body, i, caps, close)
        if isinstance(node, Seq):
            return self.seq(node.items, 0, i, caps, k)
        if isinstance(node, Alt):
            return any(self.match(a, i, caps, k) for a in node.alts)
        assert isinstance(node, Repeat)
        return self.repeat(node, 0, i, caps, k)

    def holds(self, kind, i):
        if kind == ord("^"):
            return i == 0
        if kind == ord("$"):
            return i == len(self.s)
        boundary = is_word(self.s, i - 1) != is_word(self.s, i)
        return boundary == (kind == ord("b"))

    def seq(self, items, n, i, caps, k):
        if n == len(items):
            return k(i, caps)
        return self.match(items[n], i, caps, lambda j, c: self.seq(items, n + 1, j, c, k))

    def repeat(self, r, count, i, caps, k):
        def again():
            if r.hi is not None and count == r.hi:
                return False
            self.step()
            c = self.rebuild(caps)
            for g in r.groups:
                c.pop(g, None)

            def after(j, c2):
                # An iteration past the minimum must consume a byte.
                if count >= r.lo and j == i:
                    return False
                return self.repeat(r, count + 1, j, c2, k)
            return self.match(r.body, i, c, after)

        if count < r.lo:
            return again()
        if r.greedy:
            return again() or k(i, caps)
        return k(i, caps) or again()


def search(node, groups, subject, budget):
    """The result words for one subject."""
    m = Matcher(subject, budget)
    found = []

    def done(j, caps):
        found.append((j, caps))
        return True

    try:
        for start in range(len(subject) + 1):
            if m.match(node, start, {}, done):
                end, caps = found[0]
                out = [1, start, end]
                for g in range(1, groups + 1):
                    out.extend(caps.get(g, (UNSET, UNSET)))
                return out
    except OutOfSteps:
        return [2]
    return [0]
