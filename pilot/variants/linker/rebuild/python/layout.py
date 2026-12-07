# Places the sections, builds the image with its relocations, and the symbol map.

from errors import OVERFLOW
from objects import BSS, DATA, MASK, TEXT
from symbols import lookup


class Layout:
    def __init__(self, base, objs, table):
        self.base = base
        self.objs = objs
        self.table = table
        self.start = [[0, 0, 0] for _ in objs]
        self.first = [base, base, base]
        at = base
        for kind in (TEXT, DATA, BSS):
            for o, ob in enumerate(objs):
                sec = ob.sections[kind]
                at = (at + sec.align - 1) // sec.align * sec.align
                self.start[o][kind] = at
                if o == 0:
                    self.first[kind] = at
                at += sec.size
            if kind == DATA:
                self.data_end = at
        self.end = at

    def size(self):
        return self.data_end - self.base

    def addr(self, o, sym):
        d, kind, off = lookup(self.objs, self.table, o, sym)
        return self.start[d][kind] + off

    def word(self, o, p, w, overflows):
        kind = w[0]
        if kind == "lit":
            return w[1]
        if kind == "abs":
            return (self.addr(o, w[1]) + w[2]) & MASK
        if kind == "diff":
            return (self.addr(o, w[1]) - self.addr(o, w[2])) & MASK
        if kind == "pcend":
            return (self.addr(o, w[1]) - (p + 1)) & MASK
        if kind == "br":
            d = self.addr(o, w[1]) - (p + 1)
            if not -128 <= d <= 127:
                overflows.append(p)
            return 0x10000000 | (d & 0xFF)
        x = (self.addr(o, w[2]) + w[3]) & MASK
        if x > 0xFFFF:
            overflows.append(p)
        return 0x30000000 | w[1] << 16 | (x & 0xFFFF)

    def image(self):
        """The image words and the overflow errors."""
        out, overflows = [], []
        for kind in (TEXT, DATA):
            for o, ob in enumerate(self.objs):
                sec = ob.sections[kind]
                start = self.start[o][kind]
                while self.base + len(out) < start:
                    out.append(sec.fill())
                for i, w in enumerate(sec.words):
                    out.append(self.word(o, start + i, w, overflows))
        return out, [(OVERFLOW, p) for p in overflows]

    def symbol_map(self):
        m = []
        for o, sym, is_global, kind, off, _ in self.table.values():
            if is_global:
                m.append((self.start[o][kind] + off, sym))
        return sorted(m)
