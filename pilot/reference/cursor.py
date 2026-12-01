class Reader:
    def __init__(self, msg):
        self.msg = msg
        self.pos = 0

    def done(self):
        return self.pos >= len(self.msg)

    def next(self):
        """The next token as (start, end) positions in the message."""
        n = self.msg[self.pos]
        start = self.pos + 1
        self.pos = start + n
        return start, start + n


def main():
    msg = [host.input(i) for i in range(host.input_len())]
    r = Reader(msg)
    count = 0
    while not r.done():
        start, end = r.next()
        host.output(sum(msg[i] for i in range(start, end)))
        count += 1
    host.output(count)


main()
