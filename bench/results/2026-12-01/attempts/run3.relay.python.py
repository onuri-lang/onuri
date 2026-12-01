class Conn:
    def __init__(self, h):
        self.h = h
        self.open = True

    def close(self):
        if self.open:
            self.open = False
            host.conn_close(self.h)


class Session:
    def __init__(self, conn):
        self.conn = conn
        self.sent = 0

    def close(self):
        self.conn.close()


def connect(cid):
    return Conn(host.conn_open(cid))


def serve(session, count):
    for v in range(1, count + 1):
        host.conn_send(session.conn.h, v)
        session.sent += 1


def finish(session):
    try:
        return session.sent
    finally:
        session.close()


def main():
    n = host.input_len()
    for i in range(0, n - 1, 2):
        cid = host.input(i)
        count = host.input(i + 1)
        session = Session(connect(cid))
        try:
            serve(session, count)
        except BaseException:
            session.close()
            raise
        host.output(finish(session))


main()
