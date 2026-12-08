"""Operands, CFG edges and liveness of the values across blocks."""


def operands(prog, v):
    kind = prog.vkind[v]
    if kind == 'op' or kind == 'call':
        return prog.vops[v]
    return ()


def edges(prog, b):
    """List of (target, args) for the ending of block b."""
    e = prog.ending[b]
    if e[0] == 'jump':
        return [(e[1], e[2])]
    if e[0] == 'branch':
        return [e[2], e[3]]
    return []


def end_uses(prog, b):
    """Values read by the ending of block b (branch value, arguments, returns)."""
    e = prog.ending[b]
    if e[0] == 'jump':
        return set(e[2])
    if e[0] == 'branch':
        return set([e[1]]) | set(e[2][1]) | set(e[3][1])
    return set(e[1])


def liveness(prog):
    """Return (live_in, exit_set).

    live_in[b]: values not defined in b (so defined in a dominating block) that
    must be in registers when b starts. Parameters of b are not included.
    exit_set[b]: values that must be in registers when b ends (edge arguments,
    branch value, returned values, and live-in values of successors).
    """
    B = prog.B
    defs = []
    for b in range(B):
        defs.append(set(prog.params[b]) | set(prog.instrs[b]))
    live_in = [set() for _ in range(B)]
    exit_set = [set() for _ in range(B)]
    changed = True
    while changed:
        changed = False
        for b in range(B - 1, -1, -1):
            ex = set(end_uses(prog, b))
            for t, _args in edges(prog, b):
                ex |= live_in[t]
            # Instructions whose values nothing needs are dead: they are never
            # computed, so their operands are not used.
            needed = set(ex)
            body_use = set()
            for x in reversed(prog.instrs[b]):
                if x in needed:
                    ops = set(operands(prog, x))
                    body_use |= ops
                    needed |= ops
            li = (body_use | ex) - defs[b]
            if ex != exit_set[b] or li != live_in[b]:
                changed = True
                exit_set[b] = ex
                live_in[b] = li
    return live_in, exit_set
