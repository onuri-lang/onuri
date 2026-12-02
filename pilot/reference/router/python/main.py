# router: reads commands, runs them, then reports the counters of every interface.
#
# The package:
#   codes.py       status codes, limits, prefix arithmetic
#   reader.py      splits the input words into commands
#   router.py      the router's state and one handler per command
#   interfaces.py  interfaces, their counters, which addresses are the router's own
#   routes.py      the routing table and longest-prefix match
#   neighbours.py  the neighbour cache and its clock
#   forwarding.py  the path of a packet through the router
#   acl.py         the access list

import host

from codes import Stop
from reader import Reader
from router import Router


def main():
    router = Router()
    reader = Reader()
    while not reader.done():
        try:
            op, args = reader.command()
        except Stop as s:
            # A cut-off command or an unknown opcode ends the run; the report still follows.
            host.output(s.code)
            break
        for w in router.run(op, args):
            host.output(w)
    for w in router.report():
        host.output(w)


main()
