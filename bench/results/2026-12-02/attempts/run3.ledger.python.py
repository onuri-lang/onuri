import host

MAXB = 1000000
LOGCAP = 16


def main():
    n = host.input_len()
    is_open = [False] * 8
    bal = [0] * 8
    log = []
    marks = []
    pos = 0
    nargs = {1: 1, 2: 2, 3: 2, 4: 3, 5: 1, 6: 0, 7: 0, 8: 0, 9: 1, 10: 1, 11: 0}

    def valid(a):
        return a < 8 and is_open[a]

    def need(k):
        if not marks:
            return True
        return len(log) + k <= LOGCAP

    def record(a):
        if marks:
            log.append((a, is_open[a], bal[a]))

    def rollback_one():
        m = marks.pop()
        while len(log) > m:
            a, o, b = log.pop()
            is_open[a] = o
            bal[a] = b

    out = host.output

    while pos < n:
        op = host.input(pos)
        if op not in nargs:
            out(8)
            break
        k = nargs[op]
        if pos + 1 + k > n:
            out(8)
            break
        args = [host.input(pos + 1 + i) for i in range(k)]
        pos += 1 + k

        if op == 1:
            a = args[0]
            if not (a < 8 and not is_open[a]):
                out(1)
            elif not need(1):
                out(5)
            else:
                record(a)
                is_open[a] = True
                bal[a] = 0
                out(0)
        elif op == 2:
            a, x = args
            if not valid(a):
                out(1)
            elif bal[a] + x > MAXB:
                out(3)
            elif not need(1):
                out(5)
            else:
                record(a)
                bal[a] += x
                out(0)
        elif op == 3:
            a, x = args
            if not valid(a):
                out(1)
            elif x > bal[a]:
                out(2)
            elif not need(1):
                out(5)
            else:
                record(a)
                bal[a] -= x
                out(0)
        elif op == 4:
            a, b, x = args
            if not valid(a):
                out(1)
            elif not valid(b):
                out(1)
            elif a == b:
                out(7)
            elif x > bal[a]:
                out(2)
            elif bal[b] + x > MAXB:
                out(3)
            elif not need(2):
                out(5)
            else:
                record(a)
                record(b)
                bal[a] -= x
                bal[b] += x
                out(0)
        elif op == 5:
            a = args[0]
            if not valid(a):
                out(1)
            elif bal[a] != 0:
                out(6)
            elif not need(1):
                out(5)
            else:
                record(a)
                is_open[a] = False
                bal[a] = 0
                out(0)
        elif op == 6:
            if len(marks) >= 4:
                out(4)
            else:
                marks.append(len(log))
                out(0)
        elif op == 7:
            if not marks:
                out(4)
            else:
                marks.pop()
                if not marks:
                    del log[:]
                out(0)
        elif op == 8:
            if not marks:
                out(4)
            else:
                rollback_one()
                out(0)
        elif op == 9:
            a = args[0]
            if not valid(a):
                out(1)
            else:
                out(0)
                out(bal[a])
        elif op == 10:
            x = args[0]
            targets = [i for i in range(8) if is_open[i] and bal[i] >= x]
            if not need(len(targets)):
                out(5)
            else:
                for i in targets:
                    record(i)
                    bal[i] -= x
                out(0)
                out(len(targets))
        elif op == 11:
            s = sum(bal[i] for i in range(8) if is_open[i])
            out(0)
            out(s)
            out(len(marks))
            out(len(log))

    while marks:
        rollback_one()
    cnt = 0
    for i in range(8):
        if is_open[i]:
            out(i)
            out(bal[i])
            cnt += 1
    out(cnt)


main()
