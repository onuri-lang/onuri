# minidb: reads commands, runs them, then rolls back open transactions and reports.

import host

import commands
from errors import DbError, Stop
from reader import Reader
from tables import Database
from txn import Transactions


def main():
    db = Database()
    tx = Transactions()
    reader = Reader()
    while not reader.done():
        try:
            op, args = reader.command()
        except Stop as s:
            host.output(s.code)
            break
        try:
            results = commands.run(db, tx, op, args)
        except DbError as e:
            host.output(e.code)
            continue
        host.output(0)
        for v in results:
            host.output(v)
    host.output(tx.rollback_all(db))
    for t in sorted(db.tables):
        tab = db.tables[t]
        for v in (t, len(tab.rows), len(tab.indexes), tab.checksum()):
            host.output(v)


main()
