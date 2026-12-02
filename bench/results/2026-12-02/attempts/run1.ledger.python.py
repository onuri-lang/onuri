import host

MAXBAL = 1000000
LOGCAP = 16
ARGC = {1: 1, 2: 2, 3: 2, 4: 3, 5: 1, 6: 0, 7: 0, 8: 0, 9: 1, 10: 1, 11: 0}


def main():
    n = host.input_len()
    is_open = [False] * 8
    bal = [0] * 8
    log = []
    txs = []

    def valid(a):
        return a < 8 and is_open[a]

    def room(k):
        if not txs:
            return True
        return len(log) + k <= LOGCAP

    def record(a):
        if txs:
            log.append((a, is_open[a], bal[a]))

    def rollback_one():
        start = txs.pop()
        while len(log) > start:
            a, o, b = log.pop()
            is_open[a] = o
            bal[a] = b

    pos = 0
    while pos < n:
        op = host.input(pos)
        if op not in ARGC or pos + 1 + ARGC[op] > n:
            host.output(8)
            break
        args = [host.input(pos + 1 + i) for i in range(ARGC[op])]
        pos += 1 + ARGC[op]

        if op == 1:
            a = args[0]
            if not (a < 8 and not is_open[a]):
                host.output(1)
            elif not room(1):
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
            elif bal[a] + x > MAXBAL:
                host.output(3)
            elif not room(1):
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
            elif not room(1):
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
            elif bal[b] + x > MAXBAL:
                host.output(3)
            elif not room(2):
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
            elif not room(1):
                host.output(5)
            else:
                record(a)
                is_open[a] = False
                bal[a] = 0
                host.output(0)
        elif op == 6:
            if len(txs) >= 4:
                host.output(4)
            else:
                txs.append(len(log))
                host.output(0)
        elif op == 7:
            if not txs:
                host.output(4)
            else:
                txs.pop()
                if not txs:
                    del log[:]
                host.output(0)
        elif op == 8:
            if not txs:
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
            charged = [i for i in range(8) if is_open[i] and bal[i] >= x]
            if not room(len(charged)):
                host.output(5)
            else:
                for i in charged:
                    record(i)
                    bal[i] -= x
                host.output(0)
                host.output(len(charged))
        elif op == 11:
            total = sum(bal[i] for i in range(8) if is_open[i])
            host.output(0)
            host.output(total)
            host.output(len(txs))
            host.output(len(log))

    while txs:
        rollback_one()
    cnt = 0
    for i in range(8):
        if is_open[i]:
            host.output(i)
            host.output(bal[i])
            cnt += 1
    host.output(cnt)


main()
