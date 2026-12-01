CAP = 8


class Ring:
    def __init__(self):
        self.buf = [0] * CAP
        self.head = 0
        self.count = 0


def push(q, v):
    if q.count == CAP:
        return False
    q.buf[(q.head + q.count) % CAP] = v
    q.count += 1
    return True


def pop(q):
    if q.count == 0:
        return None
    v = q.buf[q.head]
    q.head = (q.head + 1) % CAP
    q.count -= 1
    return v


def main():
    q = Ring()
    n = host.input_len()
    for i in range(n):
        v = host.input(i)
        if v == 0:
            r = pop(q)
            host.output(4294967294 if r is None else r)
        elif not push(q, v):
            host.output(4294967295)


main()
