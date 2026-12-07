# Symbol resolution and the symbol errors.

from errors import DUPLICATE, UNDEFINED


def lookup(objs, table, o, sym):
    """The definition a reference from object o uses: (object, section, offset), or None."""
    d = table.get(o * 32 + sym)
    if d is not None:
        return o, d[3], d[4]
    for i in range(len(objs)):
        d = table.get(i * 32 + sym)
        if d is not None and d[2]:
            return i, d[3], d[4]
    return None


def symbol_errors(objs, table):
    """Duplicates, then undefined symbols, each once and in increasing order."""
    dups = set()
    global_count = {}
    for _, sym, is_global, _, _, count in table.values():
        if count > 1:
            dups.add(sym)
        if is_global:
            global_count[sym] = global_count.get(sym, 0) + 1
    dups |= {s for s, n in global_count.items() if n > 1}
    undefined = set()
    for o, ob in enumerate(objs):
        for sym in ob.references():
            if lookup(objs, table, o, sym) is None:
                undefined.add(sym)
    return [(DUPLICATE, s) for s in sorted(dups)] + [(UNDEFINED, s) for s in sorted(undefined)]
