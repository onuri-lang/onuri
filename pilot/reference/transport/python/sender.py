# The sending half of a connection: buffer, window, timer, acks and the FIN.

from errors import DUPLICATE, STALE, EventError

BUFFER = 16
MAX_RTO = 32
MAX_RETRIES = 5
FIN_WORD = 65536


def seq(x):
    return x % 256


class Sender:
    def __init__(self, link, totals, isn, window, rto):
        self.link = link          # sends a word on the link
        self.totals = totals
        self.una = self.nxt = isn
        self.window = window
        self.rto0 = self.rto = rto
        self.buf = []             # bytes not yet acked, the one at `una` first
        self.sent = 0             # how many of `buf` are in flight
        self.left = 0             # timer ticks left; 0 when stopped
        self.retries = 0
        self.dups = 0
        self.closing = False
        self.fin_sent = False
        self.done = False

    def in_flight(self):
        return seq(self.nxt - self.una)

    def _first_send(self, word):
        self.nxt = seq(self.nxt + 1)
        if self.left == 0:
            self.left = self.rto
        self.totals.first += 1
        self.link(word)

    def pump(self):
        while self.sent < len(self.buf) and self.sent < self.window:
            byte = self.buf[self.sent]
            self.sent += 1
            self._first_send(self.nxt * 256 + byte)
        if self.closing and not self.buf and not self.fin_sent:
            self.fin_sent = True
            self._first_send(FIN_WORD + self.nxt)

    def retransmit(self):
        if self.sent > 0:
            word = self.una * 256 + self.buf[0]
        else:
            word = FIN_WORD + self.una
        self.totals.retransmits += 1
        self.link(word)

    def write(self, data):
        self.buf.extend(data)
        self.pump()

    def close(self):
        self.closing = True
        self.pump()

    def ack(self, a):
        flight = self.in_flight()
        d = seq(a - self.una)
        if d == 0:
            if flight > 0:
                self.dups += 1
                if self.dups == 3:
                    self.retransmit()
            raise EventError(DUPLICATE)
        if d > flight:
            raise EventError(STALE)
        data = min(d, self.sent)
        del self.buf[:data]
        self.sent -= data
        self.una = a
        self.dups = self.retries = 0
        self.rto = self.rto0
        if d == flight:
            self.left = 0
        if d > data:
            self.done = True
        else:
            self.pump()

    def tick(self):
        """One tick of the timer: None, 'timeout' or 'abort'."""
        if self.left == 0:
            return None
        self.left -= 1
        if self.left > 0:
            return None
        self.retries += 1
        if self.retries == MAX_RETRIES:
            return "abort"
        self.rto = min(self.rto * 2, MAX_RTO)
        self.left = self.rto
        self.retransmit()
        return "timeout"
