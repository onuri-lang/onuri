# Nested transactions: a copy of the whole database at each BEGIN.

import copy

from errors import TXN, DbError

MAX_DEPTH = 3


class Transactions:
    def __init__(self):
        self.saved = []

    def begin(self, db):
        if len(self.saved) == MAX_DEPTH:
            raise DbError(TXN)
        self.saved.append(copy.deepcopy(db.tables))

    def commit(self):
        if not self.saved:
            raise DbError(TXN)
        self.saved.pop()

    def rollback(self, db):
        if not self.saved:
            raise DbError(TXN)
        db.tables = self.saved.pop()

    def rollback_all(self, db):
        n = len(self.saved)
        while self.saved:
            self.rollback(db)
        return n
