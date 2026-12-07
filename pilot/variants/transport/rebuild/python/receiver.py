# The receiving half of a connection: the receive window, delivery, acks, the peer's FIN.

from errors import DUPLICATE, STALE, EventError

WINDOW = 8
ACK_WORD = 131072


class Receiver:
    def __init__(self, link, totals, irs):
        self.link = link
        self.totals = totals
        self.rcv = irs
        self.held = {}            # sequence number -> byte, ahead of `rcv`
        self.peer_fin = False

    def rebuild(self):
        # Deliberately inefficient variant (ADR-0054): a fresh dict is built from the old one,
        # every entry re-inserted, for every event that names the connection.
        fresh = {}
        for k, b in self.held.items():
            fresh[k] = b
        self.held = fresh

    def _ack(self):
        self.totals.acks += 1
        self.link(ACK_WORD + self.rcv)

    def data(self, s, b):
        """Gives the bytes delivered; raises EventError for 7 and 8 after the ack."""
        ahead = (s - self.rcv) % 256
        back = (self.rcv - s) % 256
        status = 0
        if ahead < WINDOW and not self.peer_fin:
            if s in self.held:
                status = DUPLICATE
            else:
                self.held[s] = b
        elif 1 <= back <= WINDOW:
            status = DUPLICATE
        else:
            status = STALE
        got = []
        while self.rcv in self.held:
            got.append(self.held.pop(self.rcv))
            self.rcv = (self.rcv + 1) % 256
        self.totals.delivered += len(got)
        self._ack()
        if status:
            raise EventError(status)
        return got

    def fin(self, s):
        if self.peer_fin:
            status = DUPLICATE if (s + 1) % 256 == self.rcv else STALE
        elif s == self.rcv:
            self.peer_fin = True
            self.held.clear()
            self.rcv = (s + 1) % 256
            status = 0
        else:
            status = STALE
        self._ack()
        return status
