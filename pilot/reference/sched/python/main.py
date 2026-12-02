# sched: reads commands, runs them on the simulated scheduler, then reports.

import host

from errors import Failed, Stop
from reader import Reader
from scheduler import Scheduler


def main():
    s = Scheduler()
    reader = Reader()
    while not reader.done():
        try:
            op, args = reader.command()
        except Stop as stop:
            host.output(stop.code)
            break
        try:
            results = s.run(op, args)
        except Failed as f:
            host.output(f.code)
            for v in f.words:
                host.output(v)
            continue
        host.output(0)
        host.output(len(s.log))
        for v in s.log + results:
            host.output(v)
    for v in s.totals():
        host.output(v)


main()
