# transport: runs the event script, then closes what is open and reports the totals.

import host

from errors import EventError, Stop
from events import Transport
from reader import Reader


def main():
    net = Transport()
    reader = Reader()
    while not reader.done():
        try:
            op, args = reader.event()
        except Stop as s:
            host.output(s.code)
            break
        try:
            results = net.run(op, args)
        except EventError as e:
            host.output(e.code)
            continue
        host.output(0)
        for v in results:
            host.output(v)
    net.close_all()
    for v in net.totals.words():
        host.output(v)


main()
