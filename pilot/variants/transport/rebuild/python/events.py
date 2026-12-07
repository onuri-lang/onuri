# The four connections and the events that act on them, with their checks in order.

import host

from errors import (BAD_ARG, BAD_CONN, CLOSING, FULL, IS_OPEN, NOT_OPEN, EventError)
from reader import ACK, CLOSE, DATA, FIN, OPEN, STAT, TICK, WRITE
from receiver import Receiver
from sender import BUFFER, Sender


class Totals:
    def __init__(self):
        self.first = self.retransmits = self.acks = 0
        self.delivered = self.finished = self.aborted = 0

    def words(self):
        return [self.first, self.retransmits, self.acks, self.delivered,
                self.finished, self.aborted]


class Connection:
    def __init__(self, cid, totals, isn, irs, window, rto):
        self.handle = host.conn_open(cid)
        link = lambda word: host.conn_send(self.handle, word)
        self.tx = Sender(link, totals, isn, window, rto)
        self.rx = Receiver(link, totals, irs)

    def finished(self):
        return self.tx.done and self.rx.peer_fin


class Transport:
    def __init__(self):
        self.conns = [None] * 4
        self.totals = Totals()

    def _close(self, cid):
        host.conn_close(self.conns[cid].handle)
        self.conns[cid] = None

    def _check_finished(self, cid):
        if self.conns[cid].finished():
            self.totals.finished += 1
            self._close(cid)

    def _conn(self, cid):
        if cid >= 4:
            raise EventError(BAD_CONN)
        if self.conns[cid] is None:
            raise EventError(NOT_OPEN)
        return self.conns[cid]

    def close_all(self):
        for cid in range(4):
            if self.conns[cid] is not None:
                self._close(cid)

    def run(self, op, args):
        """Runs one event; gives its results after status 0, or raises EventError."""
        if op == TICK:
            k = args[0]
            if not 1 <= k <= 100:
                raise EventError(BAD_ARG)
            return [sum(self._tick() for _ in range(k))]
        if op == OPEN:
            cid, isn, irs, window, rto = args
            if cid >= 4:
                raise EventError(BAD_CONN)
            if self.conns[cid] is not None:
                raise EventError(IS_OPEN)
            if isn > 255 or irs > 255 or not 1 <= window <= 8 or not 1 <= rto <= 8:
                raise EventError(BAD_ARG)
            self.conns[cid] = Connection(cid, self.totals, isn, irs, window, rto)
            return []
        cid = args[0]
        c = self._conn(cid)
        c.rx.rebuild()
        if op == WRITE:
            data = args[2:]
            if c.tx.closing:
                raise EventError(CLOSING)
            if not 1 <= len(data) <= BUFFER or any(b > 255 for b in data):
                raise EventError(BAD_ARG)
            if len(c.tx.buf) + len(data) > BUFFER:
                raise EventError(FULL)
            c.tx.write(data)
        elif op == ACK:
            if args[1] > 255:
                raise EventError(BAD_ARG)
            c.tx.ack(args[1])
            if c.tx.done:
                self._check_finished(cid)
        elif op == DATA:
            if args[1] > 255 or args[2] > 255:
                raise EventError(BAD_ARG)
            got = c.rx.data(args[1], args[2])
            return [len(got)] + got
        elif op == FIN:
            if args[1] > 255:
                raise EventError(BAD_ARG)
            status = c.rx.fin(args[1])
            self._check_finished(cid)
            if status:
                raise EventError(status)
        elif op == CLOSE:
            if c.tx.closing:
                raise EventError(CLOSING)
            c.tx.close()
        elif op == STAT:
            t = c.tx
            return [t.una, t.nxt, len(t.buf), t.rto, t.left, c.rx.rcv]
        return []

    def _tick(self):
        n = 0
        for cid in range(4):
            c = self.conns[cid]
            if c is None:
                continue
            what = c.tx.tick()
            if what is None:
                continue
            n += 1
            if what == "abort":
                self.totals.aborted += 1
                self._close(cid)
        return n
