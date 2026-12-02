# Tables and the database: rows by key, indexes kept up to date, capacity.

from errors import BAD_TABLE, NO_TABLE, DbError
from index import Index

ROWS_PER_TABLE = 8
ROWS_TOTAL = 20


class Table:
    def __init__(self, ncols):
        self.ncols = ncols
        self.rows = {}  # key -> list of ncols values
        self.indexes = {}  # column -> Index

    def insert(self, row):
        self.rows[row[0]] = list(row)
        for c, ix in self.indexes.items():
            ix.add(row[c], row[0])

    def delete(self, key):
        row = self.rows.pop(key)
        for c, ix in self.indexes.items():
            ix.remove(row[c], key)

    def set(self, key, c, v):
        row = self.rows[key]
        if c == 0:
            # A new key: every index entry of the row moves.
            self.delete(key)
            row[0] = v
            self.insert(row)
        else:
            if c in self.indexes:
                self.indexes[c].remove(row[c], key)
                self.indexes[c].add(v, key)
            row[c] = v

    def column_unique(self, c):
        values = [row[c] for row in self.rows.values()]
        return len(set(values)) == len(values)

    def build_index(self, c, unique):
        ix = Index(unique)
        for key, row in self.rows.items():
            ix.add(row[c], key)
        self.indexes[c] = ix

    def checksum(self):
        return sum(sum(row) for row in self.rows.values()) % 2**32


class Database:
    def __init__(self):
        self.tables = {}  # number -> Table

    def table(self, t):
        if not 1 <= t <= 4:
            raise DbError(BAD_TABLE)
        if t not in self.tables:
            raise DbError(NO_TABLE)
        return self.tables[t]

    def total_rows(self):
        return sum(len(tab.rows) for tab in self.tables.values())
