# fairshare: reads commands, runs them on the shared link, then reports.

import host

from commands import Commands
from errors import STOP, Failed
from reader import Reader
from report import report


def main():
    cmds = Commands()
    reader = Reader()
    while not reader.done():
        cmd = reader.next()
        if cmd is None:
            host.output(STOP)
            break
        try:
            results = cmds.run(cmd)
        except Failed as e:
            host.output(e.code)
            continue
        host.output(0)
        for v in results:
            host.output(v)
    cmds.link.run_to(None)
    for v in report(cmds.flows):
        host.output(v)


main()
