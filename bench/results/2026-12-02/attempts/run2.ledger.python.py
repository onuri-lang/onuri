import host

MAXB = 1000000
LOGCAP = 16
NARGS = {1: 1, 2: 2, 3: 2, 4: 3, 5: 1, 6: 0, 7: 0, 8: 0, 9: 1, 10: 1, 11: 0}


def main():
    is_open = [False] * 8
    bal = [0] * 8
    log = []
    starts = []

    def valid(a):
        return a < 8 and is_open[a]

    def need(n):
        if not starts:
            return True
        return len(log) + n <= LOGCAP

    def record(a):
        if starts:
            log.append((a, is_open[a], bal[a]))

    def rollback_one():
        s = starts.pop()
        while len(log) > s:
            a, o, b = log.pop()
            is_open[a] = o
            bal[a] = b

    n = host.input_len()
    pos = 0
    while pos < n:
        op = host.input(pos)
        if op not in NARGS or pos + 1 + NARGS[op] > n:
            host.output(8)
            break
        args = [host.input(pos + 1 + i) for i in range(NARGS[op])]
        pos += 1 + NARGS[op]

        if op == 1:
            a = args[0]
            if not (a < 8 and not is_open[a]):
                host.output(1)
            elif not need(1):
                host.output(5)
            else:
                record(a)
                is_open[a] = True
                bal[a] = 0
                host.output(0)
        elif op == 2:
            a, x = args
            if not valid(a):
                host.output(1)
            elif bal[a] + x > MAXB:
                host.output(3)
            elif not need(1):
                host.output(5)
            else:
                record(a)
                bal[a] += x
                host.output(0)
        elif op == 3:
            a, x = args
            if not valid(a):
                host.output(1)
            elif x > bal[a]:
                host.output(2)
            elif not need(1):
                host.output(5)
            else:
                record(a)
                bal[a] -= x
                host.output(0)
        elif op == 4:
            a, b, x = args
            if not valid(a):
                host.output(1)
            elif not valid(b):
                host.output(1)
            elif a == b:
                host.output(7)
            elif x > bal[a]:
                host.output(2)
            elif bal[b] + x > MAXB:
                host.output(3)
            elif not need(2):
                host.output(5)
            else:
                record(a)
                record(b)
                bal[a] -= x
                bal[b] += x
                host.output(0)
        elif op == 5:
            a = args[0]
            if not valid(a):
                host.output(1)
            elif bal[a] != 0:
                host.output(6)
            elif not need(1):
                host.output(5)
            else:
                record(a)
                is_open[a] = False
                bal[a] = 0
                host.output(0)
        elif op == 6:
            if len(starts) >= 4:
                host.output(4)
            else:
                starts.append(len(log))
                host.output(0)
        elif op == 7:
            if not starts:
                host.output(4)
            else:
                starts.pop()
                if not starts:
                    del log[:]
                host.output(0)
        elif op == 8:
            if not starts:
                host.output(4)
            else:
                rollback_one()
                host.output(0)
        elif op == 9:
            a = args[0]
            if not valid(a):
                host.output(1)
            else:
                host.output(0)
                host.output(bal[a])
        elif op == 10:
            x = args[0]
            charged = [a for a in range(8) if is_open[a] and bal[a] >= x]
            if not need(len(charged)):
                host.output(5)
            else:
                for a in charged:
                    record(a)
                    bal[a] -= x
                host.output(0)
                host.output(len(charged))
        elif op == 11:
            total = sum(bal[a] for a in range(8) if is_open[a])
            host.output(0)
            host.output(total)
            host.output(len(starts))
            host.output(len(log))

    while starts:
        rollback_one()
    cnt = 0
    for a in range(8):
        if is_open[a]:
            host.output(a)
            host.output(bal[a])
            cnt += 1
    host.output(cnt)


main()
