# Symbol resolution and the symbol errors.

from errors import DUPLICATE, UNDEFINED


def lookup(objs, o, sym):
    """The definition a reference from object o uses: (object, section, offset), or None."""
    d = objs[o].find(sym)
    if d is not None:
        return o, d[2], d[3]
    for i, ob in enumerate(objs):
        d = ob.find(sym, only_global=True)
        if d is not None:
            return i, d[2], d[3]
    return None


def symbol_errors(objs):
    """Duplicates, then undefined symbols, each once and in increasing order."""
    dups = set()
    global_count = {}
    for ob in objs:
        seen = set()
        for sym, is_global, _, _ in ob.defs:
            if sym in seen:
                dups.add(sym)
            seen.add(sym)
            if is_global:
                global_count[sym] = global_count.get(sym, 0) + 1
    dups |= {s for s, n in global_count.items() if n > 1}
    undefined = set()
    for o, ob in enumerate(objs):
        for sym in ob.references():
            if lookup(objs, o, sym) is None:
                undefined.add(sym)
    return [(DUPLICATE, s) for s in sorted(dups)] + [(UNDEFINED, s) for s in sorted(undefined)]
