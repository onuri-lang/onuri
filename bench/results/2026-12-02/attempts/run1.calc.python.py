import sys
import host

M = 0xFFFFFFFF


class CalcError(Exception):
    def __init__(self, code, pos):
        Exception.__init__(self)
        self.code = code
        self.pos = pos


SINGLE = set("|^&+-*/%~()=")


class Parser:
    def __init__(self, s, start, end):
        self.s = s
        self.p = start
        self.end = end
        self.buf = []

    def lex(self):
        s = self.s
        p = self.p
        end = self.end
        while p < end and s[p] == 32:
            p += 1
        if p >= end:
            self.p = p
            return ('eof', None, end)
        c = s[p]
        if 48 <= c <= 57:
            q = p
            v = 0
            while q < end and 48 <= s[q] <= 57:
                v = v * 10 + (s[q] - 48)
                q += 1
            if v > M:
                raise CalcError(2, p)
            self.p = q
            return ('num', v, p)
        if 97 <= c <= 122:
            self.p = p + 1
            return ('var', c - 97, p)
        ch = chr(c)
        if ch == '<' or ch == '>':
            if p + 1 < end and s[p + 1] == c:
                self.p = p + 2
                return (ch + ch, None, p)
            raise CalcError(1, p)
        if ch in SINGLE:
            self.p = p + 1
            return (ch, None, p)
        raise CalcError(1, p)

    def peek(self, k=0):
        while len(self.buf) <= k:
            self.buf.append(self.lex())
        return self.buf[k]

    def next(self):
        t = self.peek()
        self.buf.pop(0)
        return t

    def statement(self):
        t0 = self.peek(0)
        if t0[0] == 'var':
            t1 = self.peek(1)
            if t1[0] == '=':
                self.next()
                self.next()
                e = self.expr()
                self.expect_eof()
                return ('assign', t0[1], e)
        e = self.expr()
        self.expect_eof()
        return ('expr', e)

    def expect_eof(self):
        t = self.peek()
        if t[0] != 'eof':
            raise CalcError(1, t[2])

    def binlevel(self, ops, sub):
        left = sub()
        while True:
            t = self.peek()
            if t[0] in ops:
                self.next()
                right = sub()
                left = ('bin', t[0], left, right, t[2])
            else:
                return left

    def expr(self):
        return self.binlevel(('|',), self.xor_)

    def xor_(self):
        return self.binlevel(('^',), self.and_)

    def and_(self):
        return self.binlevel(('&',), self.shift_)

    def shift_(self):
        return self.binlevel(('<<', '>>'), self.add_)

    def add_(self):
        return self.binlevel(('+', '-'), self.mul_)

    def mul_(self):
        return self.binlevel(('*', '/', '%'), self.unary_)

    def unary_(self):
        ops = []
        while True:
            t = self.peek()
            if t[0] == '-' or t[0] == '~':
                self.next()
                ops.append(t[0])
            else:
                break
        e = self.primary_()
        for op in reversed(ops):
            e = ('un', op, e)
        return e

    def primary_(self):
        t = self.next()
        if t[0] == 'num':
            return ('num', t[1])
        if t[0] == 'var':
            return ('var', t[1], t[2])
        if t[0] == '(':
            e = self.expr()
            t2 = self.next()
            if t2[0] != ')':
                raise CalcError(1, t2[2])
            return e
        raise CalcError(1, t[2])


def evaluate(node, vars_):
    kind = node[0]
    if kind == 'num':
        return node[1]
    if kind == 'var':
        v = vars_[node[1]]
        if v is None:
            raise CalcError(3, node[2])
        return v
    if kind == 'un':
        v = evaluate(node[2], vars_)
        if node[1] == '-':
            return (-v) & M
        return (~v) & M
    op = node[1]
    a = evaluate(node[2], vars_)
    b = evaluate(node[3], vars_)
    if op == '|':
        return a | b
    if op == '^':
        return a ^ b
    if op == '&':
        return a & b
    if op == '<<':
        return 0 if b >= 32 else (a << b) & M
    if op == '>>':
        return 0 if b >= 32 else a >> b
    if op == '+':
        return (a + b) & M
    if op == '-':
        return (a - b) & M
    if op == '*':
        return (a * b) & M
    if op == '/':
        if b == 0:
            raise CalcError(4, node[4])
        return a // b
    if op == '%':
        if b == 0:
            raise CalcError(4, node[4])
        return a % b
    raise CalcError(1, 0)


def main():
    sys.setrecursionlimit(20000)
    n = host.input_len()
    s = [host.input(i) for i in range(n)]
    vars_ = [None] * 26
    ok = 0
    start = 0
    while start <= n:
        end = start
        while end < n and s[end] != 59 and s[end] != 10:
            end += 1
        blank = True
        for i in range(start, end):
            if s[i] != 32:
                blank = False
                break
        if not blank:
            try:
                p = Parser(s, start, end)
                st = p.statement()
                if st[0] == 'assign':
                    v = evaluate(st[2], vars_)
                    vars_[st[1]] = v
                else:
                    v = evaluate(st[1], vars_)
                    host.output(0)
                    host.output(v)
                ok += 1
            except CalcError as e:
                host.output(1)
                host.output(e.code)
                host.output(e.pos)
        start = end + 1
    host.output(ok)


main()
