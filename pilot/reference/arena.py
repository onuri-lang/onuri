CELLS = 64
SLOTS = 16
ARITY = {1: 1, 2: 1, 3: 3, 4: 2, 5: 0, 6: 0, 7: 2, 8: 1}


class ArenaError(Exception):
    def __init__(self, code):
        self.code = code


class Arena:
    def __init__(self):
        self.cells = [0] * CELLS
        self.used = [False] * SLOTS
        self.start = [0] * SLOTS
        self.size = [0] * SLOTS
        self.gen = [0] * SLOTS

    def taken(self):
        t = [False] * CELLS
        for s in range(SLOTS):
            if self.used[s]:
                for a in range(self.start[s], self.start[s] + self.size[s]):
                    t[a] = True
        return t

    def first_fit(self, n):
        t = self.taken()
        for a in range(CELLS - n + 1):
            if not any(t[a:a + n]):
                return a
        raise ArenaError(2)

    def slot(self, h):
        s = h % SLOTS
        if not self.used[s] or self.gen[s] != h // SLOTS:
            raise ArenaError(3)
        return s

    @staticmethod
    def check_size(n):
        if not 1 <= n <= CELLS:
            raise ArenaError(5)

    def alloc(self, n):
        self.check_size(n)
        free = [s for s in range(SLOTS) if not self.used[s]]
        if not free:
            raise ArenaError(1)
        s = free[0]
        a = self.first_fit(n)
        self.cells[a:a + n] = [0] * n
        self.used[s], self.start[s], self.size[s] = True, a, n
        return [s + SLOTS * self.gen[s]]

    def free(self, h):
        s = self.slot(h)
        self.used[s] = False
        self.gen[s] += 1
        return []

    def cell(self, h, off):
        s = self.slot(h)
        if off >= self.size[s]:
            raise ArenaError(4)
        return self.start[s] + off

    def write(self, h, off, v):
        self.cells[self.cell(h, off)] = v
        return []

    def read(self, h, off):
        return [self.cells[self.cell(h, off)]]

    def compact(self):
        live = sorted((s for s in range(SLOTS) if self.used[s]), key=lambda s: self.start[s])
        nxt = 0
        for s in live:
            a, n = self.start[s], self.size[s]
            self.cells[nxt:nxt + n] = self.cells[a:a + n]
            self.start[s] = nxt
            nxt += n
        return [self.stats()[2]]

    def stats(self):
        t = self.taken()
        used = sum(t)
        runs = best = cur = 0
        for x in t:
            if x:
                cur = 0
            else:
                if cur == 0:
                    runs += 1
                cur += 1
                best = max(best, cur)
        return [used, runs, best]

    def resize(self, h, n):
        s = self.slot(h)
        self.check_size(n)
        a, old = self.start[s], self.size[s]
        if n <= old:
            self.size[s] = n
            return [a]
        t = self.taken()
        if a + n <= CELLS and not any(t[a + old:a + n]):
            self.cells[a + old:a + n] = [0] * (n - old)
            self.size[s] = n
            return [a]
        to = self.first_fit(n)
        data = self.cells[a:a + old]
        self.cells[to:to + n] = data + [0] * (n - old)
        self.start[s], self.size[s] = to, n
        return [to]

    def sum(self, h):
        s = self.slot(h)
        a = self.start[s]
        return [sum(self.cells[a:a + self.size[s]]) % 2**32]

    def run(self, op, args):
        if op == 1:
            return self.alloc(*args)
        if op == 2:
            return self.free(*args)
        if op == 3:
            return self.write(*args)
        if op == 4:
            return self.read(*args)
        if op == 5:
            return self.compact()
        if op == 6:
            return self.stats()
        if op == 7:
            return self.resize(*args)
        return self.sum(*args)


def main():
    data = [host.input(i) for i in range(host.input_len())]
    arena = Arena()
    i = 0
    while i < len(data):
        op = data[i]
        n = ARITY.get(op)
        if n is None or i + n >= len(data):
            host.output(9)
            return
        args = data[i + 1:i + 1 + n]
        i += 1 + n
        try:
            results = arena.run(op, args)
        except ArenaError as e:
            host.output(e.code)
            continue
        host.output(0)
        for v in results:
            host.output(v)
    host.output(sum(arena.used))
    host.output(arena.stats()[0])


main()
