"""Ordering register moves: parallel moves with COPY and SWAP."""


def parallel_move(state, desired, emit):
    """state: list reg->value (or None); desired: dict reg->value.
    Emits ('copy', d, s) / ('swap', a, b) through emit and updates state."""
    pending = {}
    dests = set(desired)
    for d, v in desired.items():
        if state[d] == v:
            continue
        cands = [r for r in range(len(state)) if state[r] == v]
        if not cands:
            raise ValueError('value %d not held' % v)
        # prefer a source that is not itself a pending destination
        cands.sort(key=lambda r: (r in dests and desired[r] != state[r], r))
        pending[d] = cands[0]
    while pending:
        srcs = set(pending.values())
        progress = False
        for d in list(pending):
            if d not in srcs:
                s = pending.pop(d)
                emit(('copy', d, s))
                state[d] = state[s]
                progress = True
                srcs = set(pending.values())
        if progress:
            continue
        d = next(iter(pending))
        s = pending.pop(d)
        emit(('swap', d, s))
        state[d], state[s] = state[s], state[d]
        for dd in list(pending):
            if pending[dd] == d:
                pending[dd] = s
            if pending[dd] == dd:
                del pending[dd]
