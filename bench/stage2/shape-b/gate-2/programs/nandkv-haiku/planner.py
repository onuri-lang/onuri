"""Choosing chip actions: making room by copying live records and erasing pages."""

from chip import VALUE, DELETE


class Planner:
    def __init__(self, chip, store, target_free):
        self.chip = chip
        self.store = store
        self.target_free = target_free

    def victim_moves(self, page):
        """Records that must be copied off `page` before it is erased."""
        chip = self.chip
        outside_values = set()
        outside_deletes = set()
        for q in range(chip.pages):
            if q == page:
                continue
            for rec in chip.records[q][:chip.fill[q]]:
                kind, key, num = rec
                if kind == VALUE:
                    outside_values.add((key, num))
                else:
                    outside_deletes.add((key, num))
        own = chip.records[page][:chip.fill[page]]
        moves = []
        copied = set()
        for rec in own:
            kind, key, num = rec
            if kind != VALUE or rec in copied or (key, num) in outside_values:
                continue
            if self.store.value_needed(key, num):
                moves.append(rec)
                copied.add(rec)
                outside_values.add((key, num))
        for rec in own:
            kind, key, num = rec
            if kind != DELETE or rec in copied:
                continue
            if key in self.store.current or (key, num) in outside_deletes:
                continue
            # A delete record shadows older value records; keep it while one survives.
            if any(k == key and n < num for (k, n) in outside_values):
                moves.append(rec)
                copied.add(rec)
                outside_deletes.add((key, num))
        return moves

    def choose(self, budget, need_gain):
        chip = self.chip
        best = None
        for p in range(chip.pages):
            if chip.fill[p] == 0 or not chip.wear_ok_after_erase(p):
                continue
            moves = self.victim_moves(p)
            if len(moves) + 1 > budget or len(moves) > chip.free_total(exclude=p):
                continue
            gain = chip.fill[p] - len(moves)
            if need_gain and gain <= 0:
                continue
            key = (-gain, len(moves), chip.erases[p], p)
            if best is None or key < best[0]:
                best = (key, p, moves)
        if best is None:
            return None
        return best[1], best[2]

    def collect(self, page, moves):
        chip = self.chip
        for rec in moves:
            src = page * chip.slots + chip.records[page].index(rec)
            chip.move(src, chip.writable_page(exclude=page))
        chip.erase(page)

    def make_room(self):
        """Spare actions of this command are used to keep some free slots and wear balanced."""
        chip = self.chip
        while chip.free_total() < self.target_free:
            budget = chip.max_actions - len(chip.actions)
            choice = self.choose(budget, need_gain=True)
            if choice is None:
                break
            self.collect(*choice)
        # Wear at its limit: erase the least-worn pages now, while spare actions allow it.
        while chip.wear_gap_now() >= chip.wear_gap:
            budget = chip.max_actions - len(chip.actions)
            choice = self.choose(budget, need_gain=False)
            if choice is None:
                break
            self.collect(*choice)

    def reserve_slot(self):
        """Return a page whose next slot can be written, erasing pages if needed."""
        chip = self.chip
        while chip.writable_page() is None:
            budget = chip.max_actions - len(chip.actions)
            choice = self.choose(budget, need_gain=False)
            if choice is None:
                choice = self.choose(10 ** 9, need_gain=False)
            if choice is None:
                raise RuntimeError("no room on the chip")
            self.collect(*choice)
        return chip.writable_page()
