# The simulated flash chip: slots holding record numbers, and each page's erase count.


class Chip:
    def __init__(self, pages, slots):
        self.pages = pages
        self.slots = slots
        self.slot = [None] * (pages * slots)  # record number per address, or None if empty
        self.erases = [0] * pages

    def size(self):
        return self.pages * self.slots

    def page_of(self, addr):
        return addr // self.slots

    def page_addrs(self, p):
        return range(p * self.slots, (p + 1) * self.slots)

    def fill(self, p):
        """How many slots of page p hold a record (a page fills from slot 0 up)."""
        n = 0
        while n < self.slots and self.slot[p * self.slots + n] is not None:
            n += 1
        return n

    def is_empty(self, p):
        return self.fill(p) == 0

    def write(self, addr, n):
        self.slot[addr] = n

    def erase(self, p):
        for a in self.page_addrs(p):
            self.slot[a] = None
        self.erases[p] += 1

    def records(self):
        """Every (address, record number) on the chip."""
        return [(a, n) for a, n in enumerate(self.slot) if n is not None]

    def find(self, n):
        """The first address holding record n."""
        return next(a for a, x in enumerate(self.slot) if x == n)

    def lowest_count(self):
        return min(self.erases)

    def gap_after(self, p):
        """The wear gap if page p were erased once more."""
        e = list(self.erases)
        e[p] += 1
        return max(e) - min(e)
