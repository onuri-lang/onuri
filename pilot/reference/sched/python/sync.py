# Mutexes (with priority inheritance) and counting semaphores.

from tasks import WAIT_MUTEX


class Sync:
    def __init__(self, tasks):
        self.tasks = tasks
        self.owner = {m: 0 for m in range(1, 5)}
        self.count = {}  # semaphore -> count, once created

    def effective(self, n):
        """The base priority raised to that of every task waiting, through any chain of
        owners, for a mutex task n holds."""
        e = self.tasks.t[n].base
        for m, o in self.owner.items():
            if o == n:
                for w in self.tasks.waiting(WAIT_MUTEX, m):
                    e = max(e, self.effective(w.num))
        return e

    def first_waiter(self, state, what):
        ws = self.tasks.waiting(state, what)
        if not ws:
            return None
        return min(ws, key=lambda w: (-self.effective(w.num), w.since)).num

    def cycle(self, r, m):
        """The tasks of the cycle LOCK m by r would close, or None."""
        chain = [r]
        x = self.owner[m]
        while True:
            if x == r:
                return chain
            chain.append(x)
            t = self.tasks.t[x]
            if t.state != WAIT_MUTEX:
                return None
            x = self.owner[t.waits_for]

    def held(self, n):
        return sum(1 << (m - 1) for m, o in self.owner.items() if o == n)
