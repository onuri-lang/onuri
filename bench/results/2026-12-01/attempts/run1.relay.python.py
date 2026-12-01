import host


class Conn:
    def __init__(self, h):
        self.h = h

    def close(self):
        if self.h is not None:
            host.conn_close(self.h)
            self.h = None


class Session:
    def __init__(self, conn):
        self.conn = conn
        self.sent = 0

    def close(self):
        self.conn.close()


def connect(cid):
    return Conn(host.conn_open(cid))


def serve(s, count):
    for v in range(1, count + 1):
        host.conn_send(s.conn.h, v)
        s.sent += 1


def finish(s):
    n = s.sent
    s.close()
    return n


def main():
    n = host.input_len()
    for i in range(0, n - 1, 2):
        cid = host.input(i)
        count = host.input(i + 1)
        s = Session(connect(cid))
        serve(s, count)
        host.output(finish(s))


main()
