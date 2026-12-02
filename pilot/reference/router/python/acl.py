# The access list: an ordered list of rules, checked on every packet after its checksum.
#
# A rule matches a packet whose source lies in `src/src_len` and whose destination lies in
# `dst/dst_len`. The first rule that matches decides; a packet no rule matches is permitted.

from codes import BAD_ARG, FULL, MAX_RULES, CommandError, covers, valid_prefix

PERMIT = 1
DENY = 0


class Rule:
    def __init__(self, action, src, src_len, dst, dst_len):
        self.action = action
        self.src = src
        self.src_len = src_len
        self.dst = dst
        self.dst_len = dst_len

    def matches(self, src, dst):
        return covers(self.src, self.src_len, src) and covers(self.dst, self.dst_len, dst)


class AccessList:
    def __init__(self):
        self.rules = []

    def add(self, action, src, src_len, dst, dst_len):
        """ACL: checks in the order of the text, then appends the rule."""
        if action > PERMIT:
            raise CommandError(BAD_ARG)
        if not valid_prefix(src, src_len) or not valid_prefix(dst, dst_len):
            raise CommandError(BAD_ARG)
        if len(self.rules) == MAX_RULES:
            raise CommandError(FULL)
        self.rules.append(Rule(action, src, src_len, dst, dst_len))

    def permits(self, src, dst):
        """Whether a packet from `src` to `dst` may pass: the first matching rule decides."""
        for rule in self.rules:
            if rule.matches(src, dst):
                return rule.action == PERMIT
        return True
