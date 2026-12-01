class Reader:
    def __init__(self, msg):
        self.msg = msg
        self.pos = 0

    def done(self):
        return self.pos >= len(self.msg)

    def next(self):
        n = self.msg[self.pos]
        start = self.pos + 1
        self.pos = start + n
        return memoryview(self.msg)[start:start + n]


def main():
    from array import array
    msg = array('I', (host.input(i) for i in range(host.input_len())))
    r = Reader(msg)
    count = 0
    while not r.done():
        host.output(sum(r.next()))
        count += 1
    host.output(count)


main()
