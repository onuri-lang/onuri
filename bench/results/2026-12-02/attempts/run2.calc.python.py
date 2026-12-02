import sys
import host

sys.setrecursionlimit(20000)

MASK = 0xFFFFFFFF


class CalcError(Exception):
    def __init__(self, code, pos):
        Exception.__init__(self)
        self.code = code
        self.pos = pos


def tokenize(data, s, e):
    toks = []
    i = s
    while i < e:
        c = data[i]
        if c == 32:
            i += 1
            continue
        if 48 <= c <= 57:
            j = i
            v = 0
            while j < e and 48 <= data[j] <= 57:
                v = v * 10 + (data[j] - 48)
                j += 1
            if v > MASK:
                toks.append(('err', 2, i))
                return toks
            toks.append(('num', v, i))
            i = j
            continue
        if 97 <= c <= 122:
            toks.append(('var', chr(c), i))
            i += 1
            continue
        if c == 60 or c == 62:
            if i + 1 < e and data[i + 1] == c:
                toks.append(('op', '<<' if c == 60 else '>>', i))
                i += 2
                continue
            toks.append(('err', 1, i))
            return toks
        ch = chr(c)
        if ch in '|^&+-*/%~()=':
            toks.append(('op', ch, i))
            i += 1
            continue
        toks.append(('err', 1, i))
        return toks
    toks.append(('end', None, e))
    return toks


class Parser:
    def __init__(self, toks):
        self.toks = toks
        self.idx = 0

    def peek(self):
        t = self.toks[self.idx]
        if t[0] == 'err':
            raise CalcError(t[1], t[2])
        return t

    def is_op(self, ops):
        t = self.peek()
        return t[0] == 'op' and t[1] in ops

    def binary(self, level):
        levels = (('|',), ('^',), ('&',), ('<<', '>>'), ('+', '-'), ('*', '/', '%'))
        if level == len(levels):
            return self.unary()
        ops = levels[level]
        left = self.binary(level + 1)
        while self.is_op(ops):
            t = self.toks[self.idx]
            self.idx += 1
            right = self.binary(level + 1)
            left = ('b', t[1], left, right, t[2])
        return left

    def expr(self):
        return self.binary(0)

    def unary(self):
        t = self.peek()
        if t[0] == 'op' and t[1] in ('-', '~'):
            self.idx += 1
            return ('u', t[1], self.unary())
        return self.primary()

    def primary(self):
        t = self.peek()
        if t[0] == 'num':
            self.idx += 1
            return ('n', t[1])
        if t[0] == 'var':
            self.idx += 1
            return ('v', t[1], t[2])
        if t[0] == 'op' and t[1] == '(':
            self.idx += 1
            e = self.expr()
            t2 = self.peek()
            if t2[0] == 'op' and t2[1] == ')':
                self.idx += 1
                return e
            raise CalcError(1, t2[2])
        raise CalcError(1, t[2])

    def expect_end(self):
        t = self.peek()
        if t[0] != 'end':
            raise CalcError(1, t[2])


def evaluate(node, env):
    k = node[0]
    if k == 'n':
        return node[1]
    if k == 'v':
        if node[1] not in env:
            raise CalcError(3, node[2])
        return env[node[1]]
    if k == 'u':
        v = evaluate(node[2], env)
        if node[1] == '-':
            return (-v) & MASK
        return (~v) & MASK
    op = node[1]
    a = evaluate(node[2], env)
    b = evaluate(node[3], env)
    if op == '|':
        return a | b
    if op == '^':
        return a ^ b
    if op == '&':
        return a & b
    if op == '<<':
        return 0 if b >= 32 else (a << b) & MASK
    if op == '>>':
        return 0 if b >= 32 else a >> b
    if op == '+':
        return (a + b) & MASK
    if op == '-':
        return (a - b) & MASK
    if op == '*':
        return (a * b) & MASK
    if op == '/':
        if b == 0:
            raise CalcError(4, node[4])
        return a // b
    if op == '%':
        if b == 0:
            raise CalcError(4, node[4])
        return a % b
    return 0


def main():
    n = host.input_len()
    data = [host.input(i) for i in range(n)]
    env = {}
    ok = 0
    start = 0
    for i in range(n + 1):
        if i == n or data[i] == 59 or data[i] == 10:
            s, e = start, i
            start = i + 1
            if all(data[j] == 32 for j in range(s, e)):
                continue
            toks = tokenize(data, s, e)
            try:
                p = Parser(toks)
                target = None
                if (len(toks) >= 2 and toks[0][0] == 'var'
                        and toks[1][0] == 'op' and toks[1][1] == '='):
                    target = toks[0][1]
                    p.idx = 2
                tree = p.expr()
                p.expect_end()
                val = evaluate(tree, env)
                if target is not None:
                    env[target] = val
                else:
                    host.output(0)
                    host.output(val)
                ok += 1
            except CalcError as err:
                host.output(1)
                host.output(err.code)
                host.output(err.pos)
    host.output(ok)


main()
