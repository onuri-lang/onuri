"""Prototype checker for the shape-B candidate `lower` (onuri ADR-0056).

check(inp, out) returns None if `out` is a valid output for `inp`, else a string naming the first
violated property. Deterministic, stateless, never raises on any `out` (a list of ints in
0..2^32-1); any internal exception is reported as an error string by `check`.

Method: a must-analysis over the blocks. The state at a point is, per register, the value it
holds on every path reaching that point, or None. The meet of two states keeps a register's value
only where both agree. Every transfer is per-register (a COPY reads one register, a SWAP two, a
COMPUTE/CALL sets constants and clears registers holding one value), so the analysis is exact:
a requirement holds on every path iff it holds in the fixpoint state.
"""

U32 = 1 << 32


class Bad(Exception):
    pass


def parse_input(w):
    """Returns dict with k, c, blocks; each block: params (value ids), instrs [(vid, kind, ops)],
    end (kind, ...). Raises Bad on malformed input (inputs come from authoring; still guarded)."""
    pos = 0

    def take():
        nonlocal pos
        if pos >= len(w):
            raise Bad("input ends early")
        v = w[pos]
        pos += 1
        return v

    k = take()
    c = take()
    nb = take()
    if not (2 <= k <= 15 and 1 <= c <= k and 1 <= nb <= 32):
        raise Bad("input header out of range")
    blocks = []
    nv = 0
    for b in range(nb):
        P = take()
        n = take()
        params = list(range(nv, nv + P))
        nv += P
        instrs = []
        for _ in range(n):
            kind = take()
            if kind == 1:
                a = take()
                bb = take()
                instrs.append((nv, 1, (a, bb)))
            elif kind == 2:
                take()
                instrs.append((nv, 2, ()))
            elif kind == 3:
                m = take()
                if m > c:
                    raise Bad("call has too many arguments")
                instrs.append((nv, 3, tuple(take() for _ in range(m))))
            else:
                raise Bad("bad instruction kind")
            nv += 1
        kind = take()
        if kind == 4:
            t = take()
            m = take()
            end = ("jump", [(t, [take() for _ in range(m)])])
        elif kind == 5:
            v = take()
            outs = []
            for _ in range(2):
                t = take()
                m = take()
                outs.append((t, [take() for _ in range(m)]))
            end = ("branch", outs, v)
        elif kind == 6:
            m = take()
            end = ("ret", [take() for _ in range(m)])
        else:
            raise Bad("bad ending kind")
        blocks.append({"params": params, "instrs": instrs, "end": end})
    if pos != len(w):
        raise Bad("trailing input words")
    if nv > 200:
        raise Bad("too many values")
    for b in blocks:
        if b["end"][0] in ("jump", "branch"):
            for t, args in b["end"][1]:
                if not (1 <= t < nb) or len(args) != len(blocks[t]["params"]):
                    raise Bad("bad edge in input")
    if len(blocks[0]["params"]) > k:
        raise Bad("too many parameters in block 0")
    return {"k": k, "c": c, "blocks": blocks, "nv": nv}


def _decode(word, k, where):
    kind, x, y, z = word >> 24, (word >> 16) & 255, (word >> 8) & 255, word & 255
    return kind, x, y, z


def _parse_output(prog, out):
    k = prog["k"]
    pos = 0

    def take(what):
        nonlocal pos
        if pos >= len(out):
            raise Bad(f"output ends early (expected {what})")
        v = out[pos]
        pos += 1
        return v

    def reg(v, what):
        if v >= k:
            raise Bad(f"{what}: register {v} is not below k={k}")
        return v

    def move(b, which, i):
        wd = take(f"block {b} {which} move {i}")
        kind, x, y, z = _decode(wd, k, "")
        if kind not in (2, 3) or x != 0 or (wd >> 24) > 255:
            raise Bad(f"block {b} {which} move {i}: not a COPY or SWAP word")
        return (kind, reg(y, f"block {b} {which} move {i}"), reg(z, f"block {b} {which} move {i}"))

    blocks = prog["blocks"]
    res = []
    for b, blk in enumerate(blocks):
        own = {vid: (kd, ops) for vid, kd, ops in blk["instrs"]}
        if b > 0:
            pr = [reg(take(f"block {b} parameter register"), f"block {b} parameter register")
                  for _ in blk["params"]]
            if len(set(pr)) != len(pr):
                raise Bad(f"block {b}: parameter registers are not all different")
        else:
            pr = list(range(len(blk["params"])))
        L = take(f"block {b} body length")
        if L > len(out):
            raise Bad(f"block {b}: body length {L} exceeds the output")
        body = []
        for i in range(L):
            wd = take(f"block {b} instruction {i}")
            kind, x, y, z = _decode(wd, k, "")
            w = f"block {b} instruction {i}"
            if kind == 1:
                if x not in own or own[x][0] == 3:
                    raise Bad(f"{w}: COMPUTE of {x}, not an OP or CONST value of this block")
                if own[x][0] == 1:
                    body.append(("op", x, reg(y, w), reg(z >> 4, w), reg(z & 15, w)))
                else:
                    if z != 0:
                        raise Bad(f"{w}: COMPUTE of a CONST needs z = 0")
                    body.append(("const", x, reg(y, w)))
            elif kind in (2, 3):
                if x != 0:
                    raise Bad(f"{w}: x must be 0")
                body.append(("copy" if kind == 2 else "swap", reg(y, w), reg(z, w)))
            elif kind == 4:
                if x not in own or own[x][0] != 3 or y != 0 or z != 0:
                    raise Bad(f"{w}: CALL of {x}, not a CALL value of this block (or y, z not 0)")
                body.append(("call", x))
            else:
                raise Bad(f"{w}: unknown kind {kind}")
        end = blk["end"]
        if end[0] == "jump":
            M = take(f"block {b} move count")
            if M > len(out):
                raise Bad(f"block {b}: move count {M} exceeds the output")
            ends = ("jump", [[move(b, "jump", i) for i in range(M)]])
        elif end[0] == "branch":
            cr = reg(take(f"block {b} branch register"), f"block {b} branch register")
            ways = []
            for wi in range(2):
                M = take(f"block {b} way {wi + 1} move count")
                if M > len(out):
                    raise Bad(f"block {b}: move count {M} exceeds the output")
                ways.append([move(b, f"way {wi + 1}", i) for i in range(M)])
            ends = ("branch", ways, cr)
        else:
            ends = ("ret",)
        res.append({"pregs": pr, "body": body, "end": ends})
    if pos != len(out):
        raise Bad(f"{len(out) - pos} words after the last block")
    return res


def _run_body(prog, b, code, st, checks):
    """Apply block b's body to state st (list of value-or-None). If checks, raise Bad on a
    violated requirement."""
    blk = prog["blocks"][b]
    own = {vid: ops for vid, kd, ops in blk["instrs"]}
    c = prog["c"]
    for i, ins in enumerate(code["body"]):
        w = f"block {b} instruction {i}"
        if ins[0] == "op":
            _, x, rd, ra, rb = ins
            a, bb = own[x]
            if checks and (st[ra] != a or st[rb] != bb):
                raise Bad(f"{w}: COMPUTE {x} needs r{ra}={a}, r{rb}={bb}; they hold {st[ra]}, {st[rb]}")
            for r in range(len(st)):
                if st[r] == x:
                    st[r] = None
            st[rd] = x
        elif ins[0] == "const":
            _, x, rd = ins
            for r in range(len(st)):
                if st[r] == x:
                    st[r] = None
            st[rd] = x
        elif ins[0] == "copy":
            st[ins[1]] = st[ins[2]]
        elif ins[0] == "swap":
            st[ins[1]], st[ins[2]] = st[ins[2]], st[ins[1]]
        elif ins[0] == "call":
            x = ins[1]
            args = own[x]
            if checks:
                for j, a in enumerate(args):
                    if st[j] != a:
                        raise Bad(f"{w}: CALL {x} needs r{j}={a}; it holds {st[j]}")
            for r in range(c):
                st[r] = None
            for r in range(len(st)):
                if st[r] == x:
                    st[r] = None
            st[0] = x


def _apply_moves(moves, st):
    for kind, y, z in moves:
        if kind == 2:
            st[y] = st[z]
        else:
            st[y], st[z] = st[z], st[y]


def _enter(prog, code, t, args, st, checks, where):
    """Edge into block t: check the parameter registers, then the entry effects. Returns new state."""
    blk = prog["blocks"][t]
    pr = code[t]["pregs"]
    if checks:
        for j, a in enumerate(args):
            if st[pr[j]] != a:
                raise Bad(f"{where}: going to block {t}, r{pr[j]} must hold {a} (parameter {j + 1}); it holds {st[pr[j]]}")
    kill = set(blk["params"]) | {vid for vid, _, _ in blk["instrs"]}
    st = [None if v in kill else v for v in st]
    for j, p in enumerate(blk["params"]):
        st[pr[j]] = p
    return st


def _edges(prog, code, b, st_end, checks):
    """Yield (target, entry_state) for every way out of block b, given the state after the body."""
    blk = prog["blocks"][b]
    end = blk["end"]
    cend = code[b]["end"]
    if end[0] == "jump":
        t, args = end[1][0]
        st = list(st_end)
        _apply_moves(cend[1][0], st)
        yield t, _enter(prog, code, t, args, st, checks, f"block {b} jump")
    elif end[0] == "branch":
        v = end[2]
        if checks and st_end[cend[2]] != v:
            raise Bad(f"block {b} branch: r{cend[2]} must hold {v}; it holds {st_end[cend[2]]}")
        for wi in range(2):
            t, args = end[1][wi]
            st = list(st_end)
            _apply_moves(cend[1][wi], st)
            yield t, _enter(prog, code, t, args, st, checks, f"block {b} way {wi + 1}")
    else:
        if checks:
            for j, a in enumerate(end[1]):
                if st_end[j] != a:
                    raise Bad(f"block {b} return: r{j} must hold {a}; it holds {st_end[j]}")


def _meet(s1, s2):
    return [a if a == b else None for a, b in zip(s1, s2)]


def check_raw(inp, out):
    n = len(inp)
    limit = 2 * n + 32
    if len(out) > limit:
        raise Bad(f"output has {len(out)} words, more than 2*N+32 = {limit}")
    for v in out:
        if not (isinstance(v, int) and 0 <= v < U32):
            raise Bad("output word out of range")
    prog = parse_input(inp)
    code = _parse_output(prog, out)
    k = prog["k"]
    nb = len(prog["blocks"])
    entry = [None] * nb
    init = [None] * k
    for j, p in enumerate(prog["blocks"][0]["params"]):
        init[j] = p
    entry[0] = init
    work = [0]
    inq = {0}
    # Fixpoint. Each state only loses registers (meet), so this ends after at most
    # nb * k * (number of states) updates.
    while work:
        b = work.pop()
        inq.discard(b)
        st = list(entry[b])
        _run_body(prog, b, code[b], st, False)
        for t, nst in _edges(prog, code, b, st, False):
            new = nst if entry[t] is None else _meet(entry[t], nst)
            if new != entry[t]:
                entry[t] = new
                if t not in inq:
                    inq.add(t)
                    work.append(t)
    for b in range(nb):
        if entry[b] is None:
            raise Bad(f"block {b} is not reached")  # cannot happen on a well-formed input
        st = list(entry[b])
        _run_body(prog, b, code[b], st, True)
        for _ in _edges(prog, code, b, st, True):
            pass
    return None


def check(inp, out):
    try:
        check_raw(list(inp), list(out))
        return None
    except Bad as e:
        return str(e)
    except Exception as e:  # never panics: anything unexpected is a rejection with a reason
        return f"malformed output ({type(e).__name__})"
