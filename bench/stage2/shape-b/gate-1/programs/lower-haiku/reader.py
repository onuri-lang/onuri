"""Parse the input word list into a Program (blocks, values, endings)."""


class Program(object):
    def __init__(self):
        self.k = 0
        self.c = 0
        self.B = 0
        # per value (global numbering in input order)
        self.vkind = []    # 'param', 'op', 'const', 'call'
        self.vblock = []   # defining block
        self.vops = []     # op: (a, b); call: tuple of args; const: x; param: index
        # per block
        self.params = []   # list of value ids
        self.instrs = []   # list of value ids (instruction values, in order)
        self.ending = []   # ('jump', t, args) | ('branch', v, (t1, a1), (t2, a2)) | ('ret', args)


def parse_program(w):
    prog = Program()
    prog.k, prog.c, prog.B = w[0], w[1], w[2]
    pos = 3

    def add(kind, block, ops):
        prog.vkind.append(kind)
        prog.vblock.append(block)
        prog.vops.append(ops)
        return len(prog.vkind) - 1

    for b in range(prog.B):
        P = w[pos]
        pos += 1
        ps = []
        for j in range(P):
            ps.append(add('param', b, j))
        prog.params.append(ps)

        n = w[pos]
        pos += 1
        ins = []
        for _ in range(n):
            tag = w[pos]
            pos += 1
            if tag == 1:
                ins.append(add('op', b, (w[pos], w[pos + 1])))
                pos += 2
            elif tag == 2:
                ins.append(add('const', b, w[pos]))
                pos += 1
            else:
                m = w[pos]
                ins.append(add('call', b, tuple(w[pos + 1:pos + 1 + m])))
                pos += 1 + m
        prog.instrs.append(ins)

        tag = w[pos]
        pos += 1
        if tag == 4:
            t = w[pos]
            m = w[pos + 1]
            args = tuple(w[pos + 2:pos + 2 + m])
            pos += 2 + m
            prog.ending.append(('jump', t, args))
        elif tag == 5:
            v = w[pos]
            t1 = w[pos + 1]
            m1 = w[pos + 2]
            a1 = tuple(w[pos + 3:pos + 3 + m1])
            pos += 3 + m1
            t2 = w[pos]
            m2 = w[pos + 1]
            a2 = tuple(w[pos + 2:pos + 2 + m2])
            pos += 2 + m2
            prog.ending.append(('branch', v, (t1, a1), (t2, a2)))
        else:
            m = w[pos]
            args = tuple(w[pos + 1:pos + 1 + m])
            pos += 1 + m
            prog.ending.append(('ret', args))
    return prog
