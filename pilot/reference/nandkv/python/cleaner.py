# Plans a command's chip actions: cleans one victim page at a time within the action budget,
# keeping the wear gap by choosing victims and erasing empty low-count pages.

from errors import Stuck
from keep import needed

MOVE, ERASE = 1, 2

# A safety stop on the planning loop of one command.
MAX_STEPS = 100


class Cleaner:
    def __init__(self, shape, chip, store, place):
        self.shape = shape
        self.chip = chip
        self.store = store
        self.place = place

    def needed_on(self, p):
        """The addresses of page p whose records must be kept, in slot order."""
        return [a for a in self.chip.page_addrs(p)
                if self.chip.slot[a] is not None and needed(self.chip, self.store, self.chip.slot[a], p)]

    def pick_victim(self):
        """The written page (not the open one) that is cheapest to clean without breaking wear."""
        cands = [p for p in range(self.chip.pages)
                 if self.chip.fill(p) > 0 and p != self.place.open]
        ok = [p for p in cands if self.chip.gap_after(p) <= self.shape.max_gap]
        if not ok:
            return None
        return min(ok, key=lambda p: (len(self.needed_on(p)), self.chip.erases[p], p))

    def erase(self, p, acts):
        self.chip.erase(p)
        acts.append((ERASE, p))

    def plan(self):
        """Does and returns the chip actions to run before the next command."""
        acts = []
        steps = 0
        while len(acts) < self.shape.max_actions:
            steps += 1
            if steps > MAX_STEPS:
                break
            v = self.place.victim
            if v is None:
                if self.place.free_slots() >= self.chip.slots + 2:
                    break
                low_empty = self.place.low_empty_pages()
                v = self.pick_victim()
                if v is None:
                    if low_empty and self.chip.gap_after(low_empty[0]) <= self.shape.max_gap:
                        self.erase(low_empty[0], acts)
                        continue
                    lo = self.chip.lowest_count()
                    lowp = [p for p in range(self.chip.pages)
                            if self.chip.erases[p] == lo and p != self.place.open]
                    if not lowp:
                        raise Stuck("wear: no low page")
                    v = lowp[0]
                self.place.victim = v
                continue
            todo = self.needed_on(v)
            if todo:
                src = todo[0]
                d = self.place.dest()
                self.chip.write(d, self.chip.slot[src])
                acts.append((MOVE, src, d))
                continue
            if self.chip.gap_after(v) > self.shape.max_gap:
                low_empty = self.place.low_empty_pages()
                if low_empty:
                    self.erase(low_empty[0], acts)
                    continue
                self.place.victim = None
                break
            self.erase(v, acts)
            self.place.page_erased(v)
        return acts
