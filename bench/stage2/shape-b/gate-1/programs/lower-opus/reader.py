import host


def read_words():
    n = host.input_len()
    return [host.input(i) for i in range(n)]


class Block:
    def __init__(self, idx):
        self.idx = idx
        self.params = []
        self.instrs = []      # value ids in order
        self.end = None       # ('jump', [(t, args)]) | ('branch', v, [(t1,a1),(t2,a2)]) | ('ret', args)


class Program:
    def __init__(self):
        self.k = self.c = 0
        self.blocks = []
        self.kind = []        # per value: 'param' | 'op' | 'const' | 'call'
        self.data = []        # op: (a,b); const: x; call: args; param: index
        self.owner = []


def parse(w):
    p = Program()
    p.k, p.c, nb = w[0], w[1], w[2]
    pos = 3

    def new_value(b, kind, data):
        p.kind.append(kind)
        p.data.append(data)
        p.owner.append(b)
        return len(p.kind) - 1

    def read_args():
        nonlocal pos
        m = w[pos]
        a = list(w[pos + 1:pos + 1 + m])
        pos += 1 + m
        return a

    for bi in range(nb):
        b = Block(bi)
        np_, n = w[pos], w[pos + 1]
        pos += 2
        for j in range(np_):
            b.params.append(new_value(bi, 'param', j))
        for _ in range(n):
            kd = w[pos]
            if kd == 1:
                v = new_value(bi, 'op', (w[pos + 1], w[pos + 2]))
                pos += 3
            elif kd == 2:
                v = new_value(bi, 'const', w[pos + 1])
                pos += 2
            else:
                pos += 1
                v = new_value(bi, 'call', read_args())
            b.instrs.append(v)
        kd = w[pos]
        pos += 1
        if kd == 4:
            t = w[pos]
            pos += 1
            b.end = ('jump', [(t, read_args())])
        elif kd == 5:
            v = w[pos]
            pos += 1
            t1 = w[pos]
            pos += 1
            a1 = read_args()
            t2 = w[pos]
            pos += 1
            a2 = read_args()
            b.end = ('branch', v, [(t1, a1), (t2, a2)])
        else:
            b.end = ('ret', read_args())
        p.blocks.append(b)
    return p, len(w)
