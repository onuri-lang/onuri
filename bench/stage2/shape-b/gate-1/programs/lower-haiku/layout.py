"""Choose the entry registers of a block from the state of its first predecessor."""

from words import PlanFail


def _pick(prefer, reserved, state, order):
    for r in prefer:
        if r not in reserved:
            return r
    for r in order:
        if r not in reserved and state[r] is None:
            return r
    for r in order:
        if r not in reserved:
            return r
    raise PlanFail('no register for a block layout')


def choose_layout(prog, t, live_in_t, state, args, rng):
    """Return (lay, pregs) for block t.

    lay: dict register -> value for the live-in values of t (kept in place when
    possible); pregs: the register of each parameter of t, in parameter order.
    state: register contents at the end of the predecessor's body.
    """
    k = prog.k
    order = list(range(k))
    if rng is not None:
        rng.shuffle(order)
    reserved = set()
    lay = {}
    for v in sorted(live_in_t):
        prefer = [r for r in range(k) if state[r] == v]
        r = _pick(prefer, reserved, state, order)
        reserved.add(r)
        lay[r] = v
    pregs = []
    for a in args:
        prefer = [r for r in range(k) if state[r] == a]
        r = _pick(prefer, reserved, state, order)
        reserved.add(r)
        pregs.append(r)
    return lay, pregs
