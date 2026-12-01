MASK = 0xFFFFFFFF
LEVELS = [["|"], ["^"], ["&"], ["<<", ">>"], ["+", "-"], ["*", "/", "%"]]


class CalcError(Exception):
    def __init__(self, code, pos):
        self.code = code
        self.pos = pos


def tokenize(src, start, end):
    """Tokens (kind, value, pos) of src[start:end]; a lexical error becomes a 'bad' token."""
    toks = []
    i = start
    while i < end:
        c = chr(src[i])
        if c == " ":
            i += 1
        elif c.isdigit():
            j = i
            v = 0
            while j < end and chr(src[j]).isdigit():
                v = v * 10 + src[j] - 48
                j += 1
            if v > MASK:
                toks.append(("bad", 2, i))
                break
            toks.append(("num", v, i))
            i = j
        elif "a" <= c <= "z":
            toks.append(("var", ord(c) - 97, i))
            i += 1
        elif c in "<>" and i + 1 < end and chr(src[i + 1]) == c:
            toks.append((c + c, 0, i))
            i += 2
        elif c in "|^&+-*/%~()=":
            toks.append((c, 0, i))
            i += 1
        else:
            toks.append(("bad", 1, i))
            break
    toks.append(("end", 0, end))
    return toks


class Parser:
    def __init__(self, toks, variables, evaluate):
        self.toks = toks
        self.at = 0
        self.vars = variables
        self.evaluate = evaluate

    def peek(self):
        return self.toks[self.at]

    def fail(self):
        kind, val, pos = self.peek()
        raise CalcError(val if kind == "bad" else 1, pos)

    def binary(self, level):
        if level == len(LEVELS):
            return self.unary()
        left = self.binary(level + 1)
        while self.peek()[0] in LEVELS[level]:
            op, _, pos = self.peek()
            self.at += 1
            right = self.binary(level + 1)
            if self.evaluate:
                left = apply(op, left, right, pos)
        return left

    def unary(self):
        kind, val, pos = self.peek()
        if kind in ("-", "~"):
            self.at += 1
            v = self.unary()
            return (-v) & MASK if kind == "-" else (~v) & MASK
        if kind == "num":
            self.at += 1
            return val
        if kind == "var":
            self.at += 1
            if self.vars[val] is None:
                if self.evaluate:
                    raise CalcError(3, pos)
                return 0
            return self.vars[val]
        if kind == "(":
            self.at += 1
            v = self.binary(0)
            if self.peek()[0] != ")":
                self.fail()
            self.at += 1
            return v
        self.fail()

    def statement(self, assign):
        self.at = 2 if assign else 0
        v = self.binary(0)
        if self.peek()[0] != "end":
            self.fail()
        return v


def apply(op, a, b, pos):
    if op == "|":
        return a | b
    if op == "^":
        return a ^ b
    if op == "&":
        return a & b
    if op == "<<":
        return 0 if b >= 32 else (a << b) & MASK
    if op == ">>":
        return 0 if b >= 32 else a >> b
    if op == "+":
        return (a + b) & MASK
    if op == "-":
        return (a - b) & MASK
    if op == "*":
        return (a * b) & MASK
    if b == 0:
        raise CalcError(4, pos)
    return a // b if op == "/" else a % b


def main():
    src = [host.input(i) for i in range(host.input_len())]
    variables = [None] * 26
    good = 0
    start = 0
    for i in range(len(src) + 1):
        if i < len(src) and src[i] not in (59, 10):
            continue
        toks = tokenize(src, start, i)
        start = i + 1
        if len(toks) == 1:
            continue
        assign = toks[0][0] == "var" and toks[1][0] == "="
        try:
            Parser(toks, variables, False).statement(assign)
            v = Parser(toks, variables, True).statement(assign)
        except CalcError as e:
            host.output(1)
            host.output(e.code)
            host.output(e.pos)
            continue
        good += 1
        if assign:
            variables[toks[0][1]] = v
        else:
            host.output(0)
            host.output(v)
    host.output(good)


main()
