MASK = 0xFFFFFFFF


class CalcError(Exception):
    def __init__(self, code, pos):
        Exception.__init__(self)
        self.code = code
        self.pos = pos


def tokenize(data, s, e):
    # returns list of tokens (kind, value, pos); stops at first lexical error with ('err', code, pos)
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
            toks.append(('var', c - 97, i))
            i += 1
            continue
        ch = chr(c)
        if ch in '|^&+-*/%~()=':
            toks.append(('op', ch, i))
            i += 1
            continue
        if ch == '<' or ch == '>':
            if i + 1 < e and data[i + 1] == c:
                toks.append(('op', ch + ch, i))
                i += 2
                continue
            toks.append(('err', 1, i))
            return toks
        toks.append(('err', 1, i))
        return toks
    toks.append(('end', None, e))
    return toks


class Parser:
    def __init__(self, toks):
        self.toks = toks
        self.p = 0

    def peek(self):
        t = self.toks[self.p]
        if t[0] == 'err':
            raise CalcError(t[1], t[2])
        return t

    def fail(self):
        t = self.peek()
        raise CalcError(1, t[2])

    def is_op(self, ops):
        t = self.peek()
        return t[0] == 'op' and t[1] in ops

    def binary(self, level):
        if level == len(LEVELS):
            return self.unary()
        left = self.binary(level + 1)
        while self.is_op(LEVELS[level]):
            t = self.toks[self.p]
            self.p += 1
            right = self.binary(level + 1)
            left = ('bin', t[1], t[2], left, right)
        return left

    def unary(self):
        t = self.peek()
        if t[0] == 'op' and t[1] in ('-', '~'):
            self.p += 1
            inner = self.unary()
            return ('un', t[1], t[2], inner)
        return self.primary()

    def primary(self):
        t = self.peek()
        if t[0] == 'num':
            self.p += 1
            return ('num', t[1])
        if t[0] == 'var':
            self.p += 1
            return ('var', t[1], t[2])
        if t[0] == 'op' and t[1] == '(':
            self.p += 1
            inner = self.binary(0)
            t2 = self.peek()
            if t2[0] == 'op' and t2[1] == ')':
                self.p += 1
                return inner
            self.fail()
        self.fail()

    def expect_end(self):
        t = self.peek()
        if t[0] != 'end':
            self.fail()


LEVELS = [('|',), ('^',), ('&',), ('<<', '>>'), ('+', '-'), ('*', '/', '%')]


def evaluate(node, vars_):
    k = node[0]
    if k == 'num':
        return node[1]
    if k == 'var':
        v = vars_[node[1]]
        if v is None:
            raise CalcError(3, node[2])
        return v
    if k == 'un':
        x = evaluate(node[3], vars_)
        if node[1] == '-':
            return (-x) & MASK
        return (~x) & MASK
    op = node[1]
    a = evaluate(node[3], vars_)
    b = evaluate(node[4], vars_)
    if op == '|':
        return a | b
    if op == '^':
        return a ^ b
    if op == '&':
        return a & b
    if op == '<<':
        if b >= 32:
            return 0
        return (a << b) & MASK
    if op == '>>':
        if b >= 32:
            return 0
        return a >> b
    if op == '+':
        return (a + b) & MASK
    if op == '-':
        return (a - b) & MASK
    if op == '*':
        return (a * b) & MASK
    if op == '/':
        if b == 0:
            raise CalcError(4, node[2])
        return a // b
    if op == '%':
        if b == 0:
            raise CalcError(4, node[2])
        return a % b
    return 0


def main():
    n = host.input_len()
    data = [host.input(i) for i in range(n)]
    vars_ = [None] * 26
    ok = 0
    s = 0
    while s <= n:
        e = s
        while e < n and data[e] != 59 and data[e] != 10:
            e += 1
        empty = True
        for i in range(s, e):
            if data[i] != 32:
                empty = False
                break
        if not empty:
            toks = tokenize(data, s, e)
            try:
                pr = Parser(toks)
                target = None
                if len(toks) >= 2 and toks[0][0] == 'var' and toks[1][0] == 'op' and toks[1][1] == '=':
                    target = toks[0][1]
                    pr.p = 2
                tree = pr.binary(0)
                pr.expect_end()
                val = evaluate(tree, vars_)
                if target is not None:
                    vars_[target] = val
                else:
                    host.output(0)
                    host.output(val)
                ok += 1
            except CalcError as err:
                host.output(1)
                host.output(err.code)
                host.output(err.pos)
        s = e + 1
    host.output(ok)


main()
