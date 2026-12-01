import host
from array import array


class Reader:
    def __init__(self, msg):
        self.msg = memoryview(msg)
        self.pos = 0

    def next(self):
        n = self.msg[self.pos]
        tok = self.msg[self.pos + 1:self.pos + 1 + n]  # memoryview slice: no copy
        self.pos += 1 + n
        return tok

    def done(self):
        return self.pos >= len(self.msg)


def main():
    msg = array('I', (host.input(i) for i in range(host.input_len())))
    r = Reader(msg)
    count = 0
    while not r.done():
        host.output(sum(r.next()))
        count += 1
    host.output(count)


main()
