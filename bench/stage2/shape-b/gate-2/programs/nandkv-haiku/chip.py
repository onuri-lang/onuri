"""The simulated flash chip: pages, slots, erase counts and chip actions."""

VALUE = 0
DELETE = 1
NO_SLOT = 4294967295


class Chip:
    def __init__(self, pages, slots, wear_gap, max_actions):
        self.pages = pages
        self.slots = slots
        self.wear_gap = wear_gap
        self.max_actions = max_actions
        self.records = [[None] * slots for _ in range(pages)]
        self.fill = [0] * pages
        self.erases = [0] * pages
        self.actions = []

    def begin_command(self):
        self.actions = []

    def writable_page(self, exclude=None):
        """A page whose next slot may be written; the fullest such page is preferred."""
        best = None
        for p in range(self.pages):
            if p == exclude or self.fill[p] >= self.slots:
                continue
            if best is None or self.fill[p] > self.fill[best]:
                best = p
        return best

    def free_total(self, exclude=None):
        return sum(self.slots - self.fill[p] for p in range(self.pages) if p != exclude)

    def place(self, page, record):
        """Write a record into the next slot of a page (a write, not a chip action)."""
        j = self.fill[page]
        self.records[page][j] = record
        self.fill[page] += 1
        return page * self.slots + j

    def move(self, src_addr, dst_page):
        src_page, src_j = divmod(src_addr, self.slots)
        dst = self.place(dst_page, self.records[src_page][src_j])
        self.actions.append((1, src_addr, dst))
        return dst

    def erase(self, page):
        self.records[page] = [None] * self.slots
        self.fill[page] = 0
        self.erases[page] += 1
        self.actions.append((2, page))

    def wear_gap_now(self):
        return max(self.erases) - min(self.erases)

    def wear_ok_after_erase(self, page):
        counts = list(self.erases)
        counts[page] += 1
        return max(counts) - min(counts) <= self.wear_gap

    def find(self, record):
        for p in range(self.pages):
            for j in range(self.fill[p]):
                if self.records[p][j] == record:
                    return p * self.slots + j
        return None
