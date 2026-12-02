# Recursive-descent parser: pattern bytes to a tree, or the first syntax error.

from classes import ALL, CONTROLS, ESCAPES, is_alnum
from errors import (BAD_BACKREF, BAD_ESCAPE, BAD_GROUP, BAD_RANGE, BAD_REPEAT,
                    NOTHING_TO_REPEAT, REPEAT_ORDER, TOO_MANY_GROUPS, UNCLOSED_CLASS,
                    UNCLOSED_GROUP, UNMATCHED_PAREN, RegexError)
from nodes import Alt, Assert, Backref, Byte, Group, Repeat, Seq

MAX_GROUPS = 9
QUANTIFIERS = b"*+?{"


class Parser:
    def __init__(self, pattern):
        self.p = pattern
        self.i = 0
        self.groups = 0
        self.closed = set()

    def peek(self, ahead=0):
        j = self.i + ahead
        return self.p[j] if j < len(self.p) else None

    def parse(self):
        node = self.alternation()
        if self.i < len(self.p):
            raise RegexError(UNMATCHED_PAREN, self.i)
        return node, self.groups

    def alternation(self):
        alts = [self.sequence()]
        while self.peek() == ord("|"):
            self.i += 1
            alts.append(self.sequence())
        return alts[0] if len(alts) == 1 else Alt(alts)

    def sequence(self):
        items = []
        while self.peek() is not None and self.peek() not in b"|)":
            if self.peek() in QUANTIFIERS:
                raise RegexError(NOTHING_TO_REPEAT, self.i)
            first_group = self.groups + 1
            node, repeatable = self.atom()
            q = self.peek()
            if q is not None and q in QUANTIFIERS:
                if not repeatable:
                    raise RegexError(NOTHING_TO_REPEAT, self.i)
                lo, hi = self.quantifier()
                greedy = self.peek() != ord("?")
                if not greedy:
                    self.i += 1
                node = Repeat(node, lo, hi, greedy, range(first_group, self.groups + 1))
            items.append(node)
        return Seq(items)

    def quantifier(self):
        q = self.p[self.i]
        if q != ord("{"):
            self.i += 1
            return {ord("*"): (0, None), ord("+"): (1, None), ord("?"): (0, 1)}[q]
        at = self.i
        self.i += 1
        lo = self.number(at)
        hi = lo
        if self.peek() == ord(","):
            self.i += 1
            hi = None if self.peek() == ord("}") else self.number(at)
        if self.peek() != ord("}"):
            raise RegexError(BAD_REPEAT, at)
        self.i += 1
        if lo > 255 or (hi is not None and hi > 255):
            raise RegexError(BAD_REPEAT, at)
        if hi is not None and lo > hi:
            raise RegexError(REPEAT_ORDER, at)
        return lo, hi

    def number(self, at):
        start = self.i
        while self.peek() is not None and 48 <= self.peek() <= 57:
            self.i += 1
        digits = self.p[start:self.i]
        if not 1 <= len(digits) <= 3:
            raise RegexError(BAD_REPEAT, at)
        return int(digits)

    def atom(self):
        at = self.i
        c = self.p[at]
        self.i += 1
        if c == ord("("):
            return self.group(at), True
        if c == ord("["):
            return Byte(self.cls(at)), True
        if c == ord("."):
            return Byte(ALL), True
        if c in b"^$":
            return Assert(c), False
        if c == ord("\\"):
            return self.escape(at)
        return Byte([c]), True

    def group(self, at):
        index = 0
        if self.peek() == ord("?"):
            if self.peek(1) != ord(":"):
                raise RegexError(BAD_GROUP, at)
            self.i += 2
        else:
            if self.groups == MAX_GROUPS:
                raise RegexError(TOO_MANY_GROUPS, at)
            self.groups += 1
            index = self.groups
        body = self.alternation()
        if self.peek() != ord(")"):
            raise RegexError(UNCLOSED_GROUP, at)
        self.i += 1
        if index == 0:
            return body
        self.closed.add(index)
        return Group(index, body)

    def escape(self, at):
        e = self.peek()
        if e is None:
            raise RegexError(BAD_ESCAPE, at)
        self.i += 1
        if e in ESCAPES:
            return Byte(ESCAPES[e]), True
        if e in b"bB":
            return Assert(e), False
        if 49 <= e <= 57:
            if e - 48 not in self.closed:
                raise RegexError(BAD_BACKREF, at)
            return Backref(e - 48), True
        if e in CONTROLS:
            return Byte([CONTROLS[e]]), True
        if is_alnum(e):
            raise RegexError(BAD_ESCAPE, at)
        return Byte([e]), True

    def class_item(self):
        """A byte (int) or a set of bytes (frozenset)."""
        at = self.i
        c = self.p[at]
        self.i += 1
        if c != ord("\\"):
            return c
        e = self.peek()
        if e is None:
            raise RegexError(BAD_ESCAPE, at)
        self.i += 1
        if e in ESCAPES:
            return ESCAPES[e]
        if e in CONTROLS:
            return CONTROLS[e]
        if is_alnum(e):
            raise RegexError(BAD_ESCAPE, at)
        return e

    def cls(self, start):
        negate = self.peek() == ord("^")
        if negate:
            self.i += 1
        members = set()
        first = True
        while True:
            c = self.peek()
            if c is None:
                raise RegexError(UNCLOSED_CLASS, start)
            if c == ord("]") and not first:
                self.i += 1
                break
            first = False
            at = self.i
            item = self.class_item()
            if isinstance(item, frozenset):
                members |= item
                continue
            if self.peek() == ord("-") and self.peek(1) is not None and self.peek(1) != ord("]"):
                self.i += 1
                hi = self.class_item()
                if isinstance(hi, frozenset) or hi < item:
                    raise RegexError(BAD_RANGE, at)
                members.update(range(item, hi + 1))
            else:
                members.add(item)
        return ALL - members if negate else members


def parse(pattern):
    return Parser(pattern).parse()
