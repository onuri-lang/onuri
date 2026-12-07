# The scheduler: commands, steps, the log and the dispatch.

import errors
from errors import Failed
from sync import Sync
from tasks import FREE, READY, RUNNING, SLEEPING, WAIT_MUTEX, WAIT_SEM, Tasks

SLICE = 4


class Scheduler:
    def __init__(self):
        self.tasks = Tasks()
        self.sync = Sync(self.tasks)
        self.cur = 0
        self.used = 0
        self.clock = 0
        self.switches = 0
        self.changes = 0
        self.deadlocks = 0
        self.log = []

    # Helpers.

    def eff(self, n):
        return self.sync.effective(n)

    def running(self):
        if self.cur == 0:
            raise Failed(errors.IDLE)
        return self.cur

    @staticmethod
    def task_num(t):
        if not 1 <= t <= 8:
            raise Failed(errors.BAD_TASK)
        return t

    @staticmethod
    def one_to_four(x):
        if not 1 <= x <= 4:
            raise Failed(errors.BAD_ARG)
        return x

    def wake(self, n):
        self.log.append(200 + n)
        self.tasks.to_back(n)

    def wait(self, n, state, what, x):
        self.tasks.start_wait(n, state, what)
        self.log.append(300 + 10 * n + x)
        self.cur = 0

    def release(self, m):
        w = self.sync.first_waiter(WAIT_MUTEX, m)
        if w is None:
            self.sync.owner[m] = 0
        else:
            self.sync.owner[m] = w
            self.wake(w)

    def start(self, n):
        self.tasks.t[n].state = RUNNING
        self.cur = n
        self.used = 0
        self.switches += 1
        self.log.append(100 + n)

    def ready_first(self):
        # Deliberately inefficient variant (ADR-0054): the first ready task is found by ranking each ready task against all the others, O(n^2) instead of one pass
        ready = [t for t in self.tasks.t.values() if t.state == READY]
        if not ready:
            return None

        def before(a, b):
            ea, eb = self.eff(a.num), self.eff(b.num)
            return ea > eb or (ea == eb and a.place < b.place)

        def rank(a):
            return sum(1 for b in ready if b is not a and before(b, a))

        for a in ready:
            if rank(a) == 0:
                return a.num
        return None

    def end_step(self, busy, tick):
        for n, t in self.tasks.t.items():
            if t.state != FREE:
                e = self.eff(n)
                if e != t.shown:
                    t.shown = e
                    self.changes += 1
                    self.log.append(400 + 10 * n + e)
        h = self.ready_first()
        r = self.cur
        if h is None:
            if busy and r == 0:
                self.log.append(500)
        elif r == 0:
            self.start(h)
        elif self.eff(h) > self.eff(r):
            self.tasks.to_front(r)
            self.start(h)
        elif tick and self.used >= SLICE and self.eff(h) == self.eff(r):
            self.tasks.to_back(r)
            self.start(h)

    # Commands.

    def run(self, op, a):
        """Runs one command; returns its results (after the log) or raises Failed."""
        self.log = []
        busy = self.cur != 0
        if op == 4:
            self.tick(a[0])
            return []
        if op == 12:
            return self.stat(a[0])
        handler = {1: self.spawn, 2: self.yield_, 3: self.sleep, 5: self.lock, 6: self.unlock,
                   7: self.sem, 8: self.down, 9: self.up, 10: self.exit, 11: self.prio}[op]
        handler(*a)
        self.end_step(busy, False)
        return []

    def spawn(self, t, p):
        t = self.task_num(t)
        if p > 7:
            raise Failed(errors.BAD_ARG)
        if self.tasks.live(t):
            raise Failed(errors.LIVE)
        task = self.tasks.t[t]
        task.base = task.shown = p
        self.tasks.to_back(t)

    def yield_(self):
        r = self.running()
        self.cur = 0
        self.tasks.to_back(r)

    def sleep(self, k):
        r = self.running()
        if not 1 <= k <= 50:
            raise Failed(errors.BAD_ARG)
        self.tasks.t[r].state = SLEEPING
        self.tasks.t[r].wake_at = self.clock + k
        self.cur = 0

    def tick(self, k):
        if not 1 <= k <= 50:
            raise Failed(errors.BAD_ARG)
        for _ in range(k):
            busy = self.cur != 0
            self.clock += 1
            if busy:
                self.used += 1
            for n, t in self.tasks.t.items():
                if t.state == SLEEPING and t.wake_at == self.clock:
                    self.wake(n)
            self.end_step(busy, True)

    def lock(self, m):
        r = self.running()
        m = self.one_to_four(m)
        owner = self.sync.owner[m]
        if owner == r:
            raise Failed(errors.RELOCK)
        if owner == 0:
            self.sync.owner[m] = r
            return
        cycle = self.sync.cycle(r, m)
        if cycle is not None:
            self.deadlocks += 1
            raise Failed(errors.DEADLOCK, [len(cycle)] + cycle)
        self.wait(r, WAIT_MUTEX, m, m)

    def unlock(self, m):
        r = self.running()
        m = self.one_to_four(m)
        if self.sync.owner[m] != r:
            raise Failed(errors.NOT_OWNER)
        self.release(m)

    def sem(self, s, n):
        if not 1 <= s <= 4 or n > 15:
            raise Failed(errors.BAD_ARG)
        if s in self.sync.count:
            raise Failed(errors.SEM_EXISTS)
        self.sync.count[s] = n

    def down(self, s):
        r = self.running()
        s = self.one_to_four(s)
        if s not in self.sync.count:
            raise Failed(errors.NO_SEM)
        if self.sync.count[s] > 0:
            self.sync.count[s] -= 1
        else:
            self.wait(r, WAIT_SEM, s, 4 + s)

    def up(self, s):
        s = self.one_to_four(s)
        if s not in self.sync.count:
            raise Failed(errors.NO_SEM)
        w = self.sync.first_waiter(WAIT_SEM, s)
        if w is not None:
            self.wake(w)
        elif self.sync.count[s] == 15:
            raise Failed(errors.OVERFLOW)
        else:
            self.sync.count[s] += 1

    def exit(self):
        r = self.running()
        self.tasks.free(r)
        self.cur = 0
        for m in range(1, 5):
            if self.sync.owner[m] == r:
                self.release(m)

    def prio(self, t, p):
        t = self.task_num(t)
        if p > 7:
            raise Failed(errors.BAD_ARG)
        if not self.tasks.live(t):
            raise Failed(errors.NOT_LIVE)
        self.tasks.t[t].base = p

    def stat(self, t):
        t = self.task_num(t)
        task = self.tasks.t[t]
        if task.state == FREE:
            return [0, 0, 0, 0]
        return [task.state, task.base, self.eff(t), self.sync.held(t)]

    def totals(self):
        return [self.switches, self.changes, self.deadlocks, self.clock] + \
            [self.sync.owner[m] for m in range(1, 5)]
