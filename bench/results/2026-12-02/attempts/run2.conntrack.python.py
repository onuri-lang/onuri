CLOSED, SYN_RCVD, ESTABLISHED, CLOSE_WAIT = 0, 1, 2, 3


def main():
    state = [CLOSED] * 8
    handle = [0] * 8
    total = [0] * 8
    idle = [0] * 8
    bad = [0] * 8
    opened_at = [0] * 8
    seq = 0
    n_opened = 0
    n_timeout = 0
    n_evict = 0
    n_viol = 0

    def close(i, send_total):
        if send_total:
            host.conn_send(handle[i], total[i])
        host.conn_close(handle[i])
        state[i] = CLOSED

    n = host.input_len()
    for e in range(n // 3):
        kind = host.input(3 * e)
        cid = host.input(3 * e + 1)
        arg = host.input(3 * e + 2)

        if kind == 7:
            closed = 0
            for i in range(8):
                if state[i] != CLOSED:
                    idle[i] += 1
                    limit = 2 if state[i] == SYN_RCVD else 3
                    if idle[i] >= limit:
                        close(i, state[i] == CLOSE_WAIT)
                        closed += 1
                        n_timeout += 1
            host.output(closed)
            continue

        if kind < 1 or kind > 6 or cid >= 8:
            host.output(4)
            continue

        is_open = state[cid] != CLOSED
        if is_open:
            idle[cid] = 0

        st = state[cid]
        status = None
        if kind == 1:
            if st == CLOSED:
                open_count = sum(1 for s in state if s != CLOSED)
                if open_count >= 4:
                    best = -1
                    for i in range(8):
                        if state[i] == SYN_RCVD and (best < 0 or opened_at[i] < opened_at[best]):
                            best = i
                    if best < 0:
                        status = 2
                    else:
                        close(best, False)
                        n_evict += 1
                if status is None:
                    handle[cid] = host.conn_open(cid)
                    state[cid] = SYN_RCVD
                    total[cid] = 0
                    idle[cid] = 0
                    bad[cid] = 0
                    seq += 1
                    opened_at[cid] = seq
                    n_opened += 1
                    status = 0
        elif kind == 2:
            if st == SYN_RCVD:
                state[cid] = ESTABLISHED
                status = 0
        elif kind == 3:
            if st == ESTABLISHED:
                host.conn_send(handle[cid], arg)
                total[cid] += arg
                status = 0
        elif kind == 4:
            if st == ESTABLISHED:
                state[cid] = CLOSE_WAIT
                status = 0
        elif kind == 5:
            if st == CLOSE_WAIT:
                close(cid, True)
                status = 0
        elif kind == 6:
            if st != CLOSED:
                close(cid, False)
                status = 0

        if status is None:
            status = 1
            if is_open:
                bad[cid] += 1
                if bad[cid] >= 3:
                    close(cid, False)
                    n_viol += 1
                    status = 3
        host.output(status)

    for i in range(8):
        if state[i] != CLOSED:
            close(i, state[i] == CLOSE_WAIT)

    host.output(n_opened)
    host.output(n_timeout)
    host.output(n_evict)
    host.output(n_viol)


main()
