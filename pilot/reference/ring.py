class Ring:
    def __init__(self):
        self.buf = [0] * 8
        self.head = 0
        self.count = 0


def push(q, v):
    if q.count == 8:
        return False
    q.buf[(q.head + q.count) % 8] = v
    q.count += 1
    return True


def pop(q):
    if q.count == 0:
        return None
    v = q.buf[q.head]
    q.head = (q.head + 1) % 8
    q.count -= 1
    return v


def main():
    q = Ring()
    for i in range(host.input_len()):
        v = host.input(i)
        if v == 0:
            r = pop(q)
            host.output(4294967294 if r is None else r)
        elif not push(q, v):
            host.output(4294967295)


main()
