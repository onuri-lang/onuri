CLOSED = 0
SYN_RCVD = 1
ESTABLISHED = 2
CLOSE_WAIT = 3


def main():
    n = host.input_len()
    vals = [host.input(i) for i in range(n)]
    state = [CLOSED] * 8
    handle = [0] * 8
    total = [0] * 8
    idle = [0] * 8
    bad = [0] * 8
    opened_at = [0] * 8
    seq = 0
    n_opened = 0
    n_timeout = 0
    n_evicted = 0
    n_violation = 0

    def close(c, send_total):
        if send_total:
            host.conn_send(handle[c], total[c] % 4294967296)
        host.conn_close(handle[c])
        state[c] = CLOSED

    def open_count():
        return sum(1 for c in range(8) if state[c] != CLOSED)

    for e in range(n // 3):
        kind = vals[3 * e]
        cid = vals[3 * e + 1]
        arg = vals[3 * e + 2]
        if kind == 7:
            closed = 0
            for c in range(8):
                if state[c] != CLOSED:
                    idle[c] += 1
                    limit = 2 if state[c] == SYN_RCVD else 3
                    if idle[c] >= limit:
                        close(c, state[c] == CLOSE_WAIT)
                        n_timeout += 1
                        closed += 1
            host.output(closed)
            continue
        if kind < 1 or kind > 7 or cid >= 8:
            host.output(4)
            continue
        c = cid
        st = state[c]
        if st != CLOSED:
            idle[c] = 0
        status = None
        if kind == 1:
            if st == CLOSED:
                if open_count() >= 4:
                    victim = -1
                    for v in range(8):
                        if state[v] == SYN_RCVD:
                            if victim < 0 or opened_at[v] < opened_at[victim]:
                                victim = v
                    if victim < 0:
                        status = 2
                    else:
                        close(victim, False)
                        n_evicted += 1
                if status is None:
                    handle[c] = host.conn_open(c)
                    state[c] = SYN_RCVD
                    total[c] = 0
                    idle[c] = 0
                    bad[c] = 0
                    seq += 1
                    opened_at[c] = seq
                    n_opened += 1
                    status = 0
            else:
                status = -1
        elif kind == 2:
            if st == SYN_RCVD:
                state[c] = ESTABLISHED
                status = 0
            else:
                status = -1
        elif kind == 3:
            if st == ESTABLISHED:
                host.conn_send(handle[c], arg)
                total[c] += arg
                status = 0
            else:
                status = -1
        elif kind == 4:
            if st == ESTABLISHED:
                state[c] = CLOSE_WAIT
                status = 0
            else:
                status = -1
        elif kind == 5:
            if st == CLOSE_WAIT:
                close(c, True)
                status = 0
            else:
                status = -1
        elif kind == 6:
            if st != CLOSED:
                close(c, False)
                status = 0
            else:
                status = -1
        if status == -1:
            if st != CLOSED:
                bad[c] += 1
                if bad[c] >= 3:
                    close(c, False)
                    n_violation += 1
                    status = 3
                else:
                    status = 1
            else:
                status = 1
        host.output(status)

    for c in range(8):
        if state[c] != CLOSED:
            close(c, state[c] == CLOSE_WAIT)

    host.output(n_opened)
    host.output(n_timeout)
    host.output(n_evicted)
    host.output(n_violation)


main()
