class Cache:
    def __init__(self, p, q):
        self.p, self.q = p, q
        self.probation = []  # (id, handle), least recently used first
        self.protected = []
        self.hits = self.misses = self.evictions = 0

    def evict(self):
        _, h = self.probation.pop(0)
        host.file_close(h)
        self.evictions += 1

    def demote(self):
        self.probation.append(self.protected.pop(0))
        if len(self.probation) > self.p:
            self.evict()
            return 1
        return 0

    @staticmethod
    def find(seg, id):
        for i, (x, _) in enumerate(seg):
            if x == id:
                return i
        return None

    def get(self, id):
        i = self.find(self.protected, id)
        if i is not None:
            e = self.protected.pop(i)
            self.protected.append(e)
            self.hits += 1
            return e[1]
        i = self.find(self.probation, id)
        if i is not None:
            e = self.probation.pop(i)
            if len(self.protected) == self.q:
                self.demote()
            self.protected.append(e)
            self.hits += 1
            return e[1]
        if len(self.probation) == self.p:
            self.evict()
        h = host.file_open(id)
        self.probation.append((id, h))
        self.misses += 1
        return h

    def invalidate(self, id):
        for seg in (self.probation, self.protected):
            i = self.find(seg, id)
            if i is not None:
                host.file_close(seg.pop(i)[1])
                return 1
        return 0

    def flush(self):
        n = 0
        for seg in (self.probation, self.protected):
            for _, h in seg:
                host.file_close(h)
                n += 1
            seg.clear()
        return n


def main():
    cache = Cache(host.input(0), host.input(1))
    for k in range(2, host.input_len()):
        r = host.input(k)
        if r < 100:
            host.output(host.file_read(cache.get(r)))
        elif r < 200:
            host.output(cache.invalidate(r - 100))
        elif r == 200:
            host.output(cache.flush())
        elif r == 201:
            host.output(len(cache.probation))
            host.output(len(cache.protected))
        elif r < 400:
            cache.p = r - 300
            n = 0
            while len(cache.probation) > cache.p:
                cache.evict()
                n += 1
            host.output(n)
        else:
            cache.q = r - 400
            n = 0
            while len(cache.protected) > cache.q:
                n += cache.demote()
            host.output(n)
    cache.flush()
    host.output(cache.hits)
    host.output(cache.misses)
    host.output(cache.evictions)


main()
