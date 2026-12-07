# One function per command: checks in the text's order, then the change or the query.

from errors import (BAD_ARG, BAD_TABLE, DUPLICATE, EXISTS, FULL, INDEX, NO_ROW, DbError)
from tables import ROWS_PER_TABLE, ROWS_TOTAL, Table


def create(db, t, n):
    if not 1 <= t <= 4:
        raise DbError(BAD_TABLE)
    if t in db.tables:
        raise DbError(EXISTS)
    if not 1 <= n <= 4:
        raise DbError(BAD_ARG)
    db.tables[t] = Table(n)
    return []


def drop(db, t):
    db.table(t)
    del db.tables[t]
    return []


def insert(db, t, row):
    tab = db.table(t)
    if len(row) != tab.ncols:
        raise DbError(BAD_ARG)
    if row[0] in tab.rows:
        raise DbError(DUPLICATE)
    for c, ix in tab.indexes.items():
        if ix.unique and ix.holds(row[c]):
            raise DbError(DUPLICATE)
    if len(tab.rows) == ROWS_PER_TABLE or db.total_rows() == ROWS_TOTAL:
        raise DbError(FULL)
    tab.insert(row)
    return []


def find(tab, key):
    if key not in tab.rows:
        raise DbError(NO_ROW)
    return tab.rows[key]


def delete(db, t, k):
    tab = db.table(t)
    find(tab, k)
    tab.delete(k)
    return []


def get(db, t, k):
    return list(find(db.table(t), k))


def set_value(db, t, k, c, v):
    tab = db.table(t)
    if c >= tab.ncols:
        raise DbError(BAD_ARG)
    find(tab, k)
    if c == 0 and v != k and v in tab.rows:
        raise DbError(DUPLICATE)
    ix = tab.indexes.get(c)
    if ix is not None and ix.unique and ix.holds(v, except_key=k):
        raise DbError(DUPLICATE)
    tab.set(k, c, v)
    return []


def index(db, t, c, u):
    tab = db.table(t)
    if c == 0 or c >= tab.ncols or u > 1:
        raise DbError(BAD_ARG)
    if c in tab.indexes:
        raise DbError(INDEX)
    if u == 1 and not tab.column_unique(c):
        raise DbError(DUPLICATE)
    tab.build_index(c, u == 1)
    return []


def unindex(db, t, c):
    tab = db.table(t)
    if c == 0 or c >= tab.ncols:
        raise DbError(BAD_ARG)
    if c not in tab.indexes:
        raise DbError(INDEX)
    del tab.indexes[c]
    return []


def scan(db, t, c, lo, hi):
    tab = db.table(t)
    if c >= tab.ncols:
        raise DbError(BAD_ARG)
    if c == 0:
        found = sorted((k, k) for k in tab.rows if lo <= k <= hi)
    elif c in tab.indexes:
        found = tab.indexes[c].between(lo, hi)
    else:
        raise DbError(INDEX)
    return [len(found)] + [key for _, key in found[:4]]


def total(db, t, c, lo, hi):
    tab = db.table(t)
    if c >= tab.ncols:
        raise DbError(BAD_ARG)
    s = sum(row[c] for k, row in tab.rows.items() if lo <= k <= hi)
    return [s % 2**32]


def join(db, t, c, s):
    left = db.table(t)
    right = db.table(s)
    if c >= left.ncols:
        raise DbError(BAD_ARG)
    pairs = sorted((k, row[c]) for k, row in left.rows.items() if row[c] in right.rows)
    out = [len(pairs)]
    for k, other in pairs[:3]:
        out += [k, other]
    return out


def count(db, t):
    return [len(db.table(t).rows)]


def run(db, tx, op, a):
    """Run one command; its results, or DbError."""
    # Deliberately inefficient variant (ADR-0054): the table map is rebuilt from the old one (every entry re-inserted) for every command.
    for tab in db.tables.values():
        fresh = {}
        for key, row in tab.rows.items():
            fresh[key] = row
        tab.rows = fresh
    if op == 1:
        return create(db, a[0], a[1])
    if op == 2:
        return drop(db, a[0])
    if op == 3:
        return insert(db, a[0], a[2:])
    if op == 4:
        return delete(db, a[0], a[1])
    if op == 5:
        return get(db, a[0], a[1])
    if op == 6:
        return set_value(db, a[0], a[1], a[2], a[3])
    if op == 7:
        return index(db, a[0], a[1], a[2])
    if op == 8:
        return unindex(db, a[0], a[1])
    if op == 9:
        return scan(db, a[0], a[1], a[2], a[3])
    if op == 10:
        return total(db, a[0], a[1], a[2], a[3])
    if op == 11:
        return join(db, a[0], a[1], a[2])
    if op == 12:
        return count(db, a[0])
    if op == 13:
        tx.begin(db)
    elif op == 14:
        tx.commit()
    else:
        tx.rollback(db)
    return []
