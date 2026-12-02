# The pattern tree the parser builds and the matcher walks.


class Byte:
    """One byte from a set: a literal, `.`, a class or a class escape."""

    def __init__(self, allowed):
        self.allowed = frozenset(allowed)


class Assert:
    """`^`, `$`, `\\b` or `\\B` (kind is the pattern byte; `b`/`B` for the boundaries)."""

    def __init__(self, kind):
        self.kind = kind


class Backref:
    def __init__(self, group):
        self.group = group


class Group:
    def __init__(self, index, body):
        self.index = index
        self.body = body


class Seq:
    def __init__(self, items):
        self.items = items


class Alt:
    def __init__(self, alts):
        self.alts = alts


class Repeat:
    """`body` from `lo` to `hi` times (`hi` None: no maximum); `groups` are those inside."""

    def __init__(self, body, lo, hi, greedy, groups):
        self.body = body
        self.lo = lo
        self.hi = hi
        self.greedy = greedy
        self.groups = groups
