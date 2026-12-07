# The first pass: reads the base and the directives into objects.

from errors import BAD_DIRECTIVE, BAD_OPERAND, NO_OBJECT, TRUNCATED, WRONG_SECTION, Stop
from objects import BSS, NOP, TEXT, Obj

# Operand count of each directive code.
ARITY = {1: 0, 2: 1, 3: 1, 4: 1, 5: 1, 6: 1, 7: 1, 8: 2, 9: 2, 10: 0, 11: 1, 12: 1,
         13: 3, 14: 2}
INSTRUCTIONS = {10, 11, 12, 13, 14}
DATA_WORDS = {6, 8, 9}


def operands_ok(op, a):
    if op == 2:
        return a[0] <= 2
    if op == 3:
        return a[0] <= 4
    if op in (4, 5, 8, 11, 12):
        return a[0] <= 31
    if op == 7:
        return 1 <= a[0] <= 64
    if op == 9:
        return a[0] <= 31 and a[1] <= 31
    if op in (13, 14):
        return a[0] <= 15 and a[1] <= 31
    return True


def read(words):
    """The base, the objects and the definition table; raises Stop at the first reading error."""
    if not words:
        raise Stop(TRUNCATED, 0)
    base = words[0]
    if base > 0xFFFF:
        raise Stop(BAD_OPERAND, 0)
    objs = []
    table = {}
    pos = 1
    while pos < len(words):
        at, op = pos, words[pos]
        if op not in ARITY:
            raise Stop(BAD_DIRECTIVE, at)
        n = ARITY[op]
        if pos + 1 + n > len(words):
            raise Stop(TRUNCATED, at)
        a = words[pos + 1:pos + 1 + n]
        pos += 1 + n
        if op == 1:
            objs.append(Obj(len(objs)))
            continue
        if not objs:
            raise Stop(NO_OBJECT, at)
        if not operands_ok(op, a):
            raise Stop(BAD_OPERAND, at)
        o = objs[-1]
        if (op in INSTRUCTIONS and o.current != TEXT) or (op in DATA_WORDS and o.current == BSS):
            raise Stop(WRONG_SECTION, at)
        apply(o, table, op, a)
        # Deliberately inefficient variant (ADR-0054): after every command the table is rebuilt: a fresh dict gets
        # every live entry of the old one, and replaces it.
        fresh = {}
        for k, v in table.items():
            fresh[k] = v
        table = fresh
    return base, objs, table


def apply(o, table, op, a):
    sec = o.section()
    if op == 2:
        o.current = a[0]
    elif op == 3:
        sec.align_to(a[0])
    elif op in (4, 5):
        o.define(table, a[0], op == 5)
    elif op == 6:
        sec.emit(("lit", a[0]))
    elif op == 7:
        for _ in range(a[0]):
            sec.emit(("lit", 0))
    elif op == 8:
        sec.emit(("abs", a[0], a[1]))
    elif op == 9:
        sec.emit(("diff", a[0], a[1]))
    elif op == 10:
        sec.emit(("lit", NOP))
    elif op == 11:
        sec.emit(("br", a[0]))
    elif op == 12:
        sec.emit(("lit", 0x20000000))
        sec.emit(("abs", a[0], 0))
    elif op == 13:
        sec.emit(("lda", a[0], a[1], a[2]))
    else:
        sec.emit(("lit", 0x40000000 | a[0] << 16))
        sec.emit(("pcend", a[1]))
