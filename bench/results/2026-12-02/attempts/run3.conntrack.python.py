import host

CLOSED = 0
SYN_RCVD = 1
ESTABLISHED = 2
CLOSE_WAIT = 3


class Conn:
    def __init__(self):
        self.state = CLOSED
        self.h = None
        self.total = 0
        self.idle = 0
        self.bad = 0
        self.opened_at = 0

    def is_open(self):
        return self.state != CLOSED

    def close(self, send_total):
        if send_total:
            host.conn_send(self.h, self.total)
        host.conn_close(self.h)
        self.h = None
        self.state = CLOSED


def main():
    n = host.input_len()
    vals = [host.input(i) for i in range(n)]
    conns = [Conn() for _ in range(8)]
    opened = 0
    timed_out = 0
    evicted = 0
    violations = 0
    seq = 0

    for e in range(0, n - n % 3, 3):
        kind, cid, arg = vals[e], vals[e + 1], vals[e + 2]
        if kind == 7:
            closed = 0
            for c in conns:
                if c.is_open():
                    c.idle += 1
                    limit = 2 if c.state == SYN_RCVD else 3
                    if c.idle >= limit:
                        c.close(c.state == CLOSE_WAIT)
                        closed += 1
                        timed_out += 1
            host.output(closed)
            continue
        if kind < 1 or kind > 7 or cid >= 8:
            host.output(4)
            continue
        c = conns[cid]
        if c.is_open():
            c.idle = 0
        status = None
        if kind == 1:
            if c.state == CLOSED:
                open_count = sum(1 for x in conns if x.is_open())
                ok = True
                if open_count >= 4:
                    victim = None
                    for x in conns:
                        if x.state == SYN_RCVD and (victim is None or x.opened_at < victim.opened_at):
                            victim = x
                    if victim is None:
                        ok = False
                    else:
                        victim.close(False)
                        evicted += 1
                if ok:
                    c.h = host.conn_open(cid)
                    c.state = SYN_RCVD
                    c.total = 0
                    c.idle = 0
                    c.bad = 0
                    seq += 1
                    c.opened_at = seq
                    opened += 1
                    status = 0
                else:
                    status = 2
        elif kind == 2:
            if c.state == SYN_RCVD:
                c.state = ESTABLISHED
                status = 0
        elif kind == 3:
            if c.state == ESTABLISHED:
                host.conn_send(c.h, arg)
                c.total += arg
                status = 0
        elif kind == 4:
            if c.state == ESTABLISHED:
                c.state = CLOSE_WAIT
                status = 0
        elif kind == 5:
            if c.state == CLOSE_WAIT:
                c.close(True)
                status = 0
        elif kind == 6:
            if c.state in (SYN_RCVD, ESTABLISHED, CLOSE_WAIT):
                c.close(False)
                status = 0
        if status is None:
            status = 1
            if c.is_open():
                c.bad += 1
                if c.bad >= 3:
                    c.close(False)
                    violations += 1
                    status = 3
        host.output(status)

    for c in conns:
        if c.is_open():
            c.close(c.state == CLOSE_WAIT)

    host.output(opened)
    host.output(timed_out)
    host.output(evicted)
    host.output(violations)


main()
