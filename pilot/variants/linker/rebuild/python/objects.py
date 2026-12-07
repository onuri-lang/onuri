# Object files and their sections, as the first pass builds them.

TEXT, DATA, BSS = 0, 1, 2
NOP = 0x70000000
MASK = 0xFFFFFFFF


class Section:
    def __init__(self, kind):
        self.kind = kind
        self.size = 0
        self.align = 1
        # One entry per word (text and data only): ("lit", v), ("abs", s, k), ("diff", s, t),
        # ("br", s), ("lda", r, s, k) or ("pcend", s).
        self.words = []

    def fill(self):
        return NOP if self.kind == TEXT else 0

    def emit(self, word):
        self.size += 1
        if self.kind != BSS:
            self.words.append(word)

    def align_to(self, p):
        a = 1 << p
        self.align = max(self.align, a)
        while self.size % a:
            self.emit(("lit", self.fill()))


class Obj:
    def __init__(self, index):
        self.index = index
        self.sections = [Section(TEXT), Section(DATA), Section(BSS)]
        self.current = TEXT

    def section(self):
        return self.sections[self.current]

    def define(self, table, sym, is_global):
        """Records a definition in the program's table: key obj * 32 + sym, value (object,
        symbol, is_global, section, offset, how many times the object defines it)."""
        key = self.index * 32 + sym
        e = table.get(key)
        if e is None:
            table[key] = (self.index, sym, is_global, self.current, self.section().size, 1)
        else:
            table[key] = (e[0], e[1], e[2] or is_global, e[3], e[4], e[5] + 1)

    def references(self):
        """Every symbol a word of this object names."""
        for sec in self.sections:
            for w in sec.words:
                if w[0] in ("abs", "br", "pcend"):
                    yield w[1]
                elif w[0] == "diff":
                    yield w[1]
                    yield w[2]
                elif w[0] == "lda":
                    yield w[2]
