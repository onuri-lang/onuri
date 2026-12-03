# kvlog: a log-structured key-value store on a simulated flash device.

import host

from commands import Machine
from errors import CRASHED, Crash, Failed, Stop
from reader import Reader


def main():
    machine = Machine()
    reader = Reader()
    while not reader.done():
        try:
            op, args = reader.command()
        except Stop as s:
            host.output(s.code)
            break
        try:
            results = machine.run(op, args)
        except Failed as f:
            host.output(f.code)
            for v in f.words:
                host.output(v)
            continue
        except Crash:
            machine.crashed()
            host.output(CRASHED)
            continue
        host.output(0)
        for v in results:
            host.output(v)


main()
