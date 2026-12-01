class Conn:
    def __init__(self, h):
        self.h = h

    def close(self):
        host.conn_close(self.h)


class Session:
    def __init__(self, conn):
        self.conn = conn
        self.sent = 0


def connect(id):
    return Conn(host.conn_open(id))


def serve(s, count):
    for v in range(1, count + 1):
        host.conn_send(s.conn.h, v)
        s.sent += 1


def finish(s):
    s.conn.close()
    return s.sent


def main():
    i = 0
    while i + 1 < host.input_len():
        s = Session(connect(host.input(i)))
        serve(s, host.input(i + 1))
        host.output(finish(s))
        i += 2


main()
