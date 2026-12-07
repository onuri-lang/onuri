# billing: reads commands, runs them, then reports every account.
#
# The input is a list of u32 words: commands, each an opcode and its operands (reader.py).
# Every command outputs its status (0, or an error code from errors.py) and, if it succeeded,
# its results. A cut-off command or an unknown opcode stops the reading.
#
# Modules:
#   plans.py     rate plans: daily fee, three usage tiers, the usage charge
#   accounts.py  customer accounts and the plan each one is on
#   usage.py     the usage records of an account's current billing period
#   invoices.py  what a period costs, and the issued invoices
#   refunds.py   money paid back on an invoice
#   commands.py  one function per command, with its checks

import host

import commands
from errors import BillingError, Stop
from reader import Reader


def report(b):
    """The end of the output: the invoice count, then six words per account."""
    host.output(b.ledger.count())
    for a in b.accounts.numbers():
        acc = b.accounts.lookup(a)
        host.output(a)
        host.output(1 if acc.open else 0)
        host.output(acc.plan)
        host.output(len(b.ledger.of_account(a)))
        host.output(b.ledger.billed(a))
        host.output(b.ledger.refunded(a))


def main():
    b = commands.Billing()
    rd = Reader()
    while not rd.done():
        try:
            op, args = rd.command()
        except Stop as s:
            host.output(s.code)
            break
        try:
            results = commands.run(b, op, args)
        except BillingError as e:
            b.ledger.rebuild()
            host.output(e.code)
            continue
        b.ledger.rebuild()
        host.output(0)
        for v in results:
            host.output(v)
    report(b)


main()
