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
    def __init__(self):
        self.sections = [Section(TEXT), Section(DATA), Section(BSS)]
        self.current = TEXT
        # Definitions in input order: (symbol, is_global, section, offset).
        self.defs = []

    def section(self):
        return self.sections[self.current]

    def define(self, sym, is_global):
        self.defs.append((sym, is_global, self.current, self.section().size))

    def find(self, sym, only_global=False):
        for d in self.defs:
            if d[0] == sym and (d[1] or not only_global):
                return d
        return None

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
