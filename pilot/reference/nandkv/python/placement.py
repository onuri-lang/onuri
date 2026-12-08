# Where records go: one open page written in order, and the page being cleaned (the victim).

from errors import Stuck


class Placement:
    def __init__(self, chip):
        self.chip = chip
        self.open = None    # the page being written, if any
        self.victim = None  # the page being cleaned, if any

    def empty_pages(self):
        """Empty pages that are neither open nor being cleaned."""
        return [p for p in range(self.chip.pages)
                if self.chip.is_empty(p) and p != self.open and p != self.victim]

    def low_empty_pages(self):
        """Empty pages with the lowest erase count of the chip."""
        lo = self.chip.lowest_count()
        return [p for p in self.empty_pages() if self.chip.erases[p] == lo]

    def free_slots(self):
        f = self.chip.slots - self.chip.fill(self.open) if self.open is not None else 0
        return f + self.chip.slots * len(self.empty_pages())

    def dest(self):
        """The next address to write, opening the least-worn empty page when needed."""
        o = self.open
        if o is None or self.chip.fill(o) == self.chip.slots:
            cands = self.empty_pages()
            if not cands:
                raise Stuck("no page to write")
            o = min(cands, key=lambda p: (self.chip.erases[p], p))
            self.open = o
        return o * self.chip.slots + self.chip.fill(o)

    def page_erased(self, p):
        self.victim = None
        if self.open == p:
            self.open = None
