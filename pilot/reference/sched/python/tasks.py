# The tasks, their states and priorities, and the ready line.

FREE, READY, RUNNING, SLEEPING, WAIT_MUTEX, WAIT_SEM = range(6)


class Task:
    def __init__(self, num):
        self.num = num
        self.state = FREE
        self.base = 0
        self.shown = 0  # the effective priority last logged
        self.place = 0  # place in the ready line
        self.wake_at = 0
        self.waits_for = 0  # the mutex or semaphore it waits for
        self.since = 0  # when it started waiting


class Tasks:
    def __init__(self):
        self.t = {n: Task(n) for n in range(1, 9)}
        self.front = 0
        self.back = 0
        self.waits = 0

    def live(self, n):
        return self.t[n].state != FREE

    def free(self, n):
        self.t[n] = Task(n)

    def to_back(self, n):
        self.back += 1
        self.t[n].state = READY
        self.t[n].place = self.back

    def to_front(self, n):
        self.front -= 1
        self.t[n].state = READY
        self.t[n].place = self.front

    def start_wait(self, n, state, what):
        self.waits += 1
        task = self.t[n]
        task.state = state
        task.waits_for = what
        task.since = self.waits

    def waiting(self, state, what):
        return [t for t in self.t.values() if t.state == state and t.waits_for == what]
