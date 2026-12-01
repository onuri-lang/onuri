CLOSED, SYN_RCVD, ESTABLISHED, CLOSE_WAIT = range(4)


class Conn:
    def __init__(self):
        self.state = CLOSED
        self.handle = None
        self.total = 0
        self.idle = 0
        self.bad = 0
        self.born = 0

    def is_open(self):
        return self.state != CLOSED


class Tracker:
    def __init__(self):
        self.conns = [Conn() for _ in range(8)]
        self.stamp = 0
        self.opened = self.timeouts = self.evicted = self.violations = 0

    def open_count(self):
        return sum(1 for c in self.conns if c.is_open())

    def close(self, i, send_total):
        c = self.conns[i]
        if send_total and c.state == CLOSE_WAIT:
            host.conn_send(c.handle, c.total)
        host.conn_close(c.handle)
        c.state = CLOSED

    def open(self, i):
        c = self.conns[i]
        c.handle = host.conn_open(i)
        c.state = SYN_RCVD
        c.total = c.idle = c.bad = 0
        c.born = self.stamp
        self.stamp += 1
        self.opened += 1

    def tick(self):
        closed = 0
        for i, c in enumerate(self.conns):
            if not c.is_open():
                continue
            c.idle += 1
            limit = 2 if c.state == SYN_RCVD else 3
            if c.idle >= limit:
                self.close(i, True)
                self.timeouts += 1
                closed += 1
        return closed

    def syn(self, i):
        if self.open_count() == 4:
            syns = [j for j, c in enumerate(self.conns) if c.state == SYN_RCVD]
            if not syns:
                return 2
            victim = min(syns, key=lambda j: self.conns[j].born)
            self.close(victim, False)
            self.evicted += 1
        self.open(i)
        return 0

    def event(self, kind, i, arg):
        c = self.conns[i]
        if c.is_open():
            c.idle = 0
        if kind == 1 and c.state == CLOSED:
            return self.syn(i)
        if kind == 2 and c.state == SYN_RCVD:
            c.state = ESTABLISHED
            return 0
        if kind == 3 and c.state == ESTABLISHED:
            host.conn_send(c.handle, arg)
            c.total = (c.total + arg) % 2**32
            return 0
        if kind == 4 and c.state == ESTABLISHED:
            c.state = CLOSE_WAIT
            return 0
        if kind == 5 and c.state == CLOSE_WAIT:
            self.close(i, True)
            return 0
        if kind == 6 and c.is_open():
            self.close(i, False)
            return 0
        if not c.is_open():
            return 1
        c.bad += 1
        if c.bad == 3:
            self.close(i, False)
            self.violations += 1
            return 3
        return 1


def main():
    t = Tracker()
    for e in range(host.input_len() // 3):
        kind, i, arg = host.input(3 * e), host.input(3 * e + 1), host.input(3 * e + 2)
        if kind == 7:
            host.output(t.tick())
        elif not 1 <= kind <= 6 or i >= 8:
            host.output(4)
        else:
            host.output(t.event(kind, i, arg))
    for i, c in enumerate(t.conns):
        if c.is_open():
            t.close(i, True)
    for v in (t.opened, t.timeouts, t.evicted, t.violations):
        host.output(v)


main()
