"""Code generation: the body of each block, its endings, and the whole program."""

from words import compute_word, call_word, PlanFail
from moves import parallel_moves
from analysis import operands, edges
from layout import choose_layout

BIG = 10 ** 9


class BlockPlanner(object):
    """Plans the body of one block starting from the given entry registers.

    Needed instructions are computed in order (the input order, or a random
    topological order on retries). A value is computed when it is first needed
    and kept while it is still used. Constants and operations of this block may
    be recomputed when their register is needed for something else.
    """

    def __init__(self, prog, b, entry, exit_set, rng):
        self.prog = prog
        self.b = b
        self.k = prog.k
        self.c = prog.c
        self.regs = list(entry)
        self.body = []
        self.exit_set = exit_set
        self.rng = rng
        instrs = prog.instrs[b]
        # Dead instructions (values nothing needs) are never computed, so their
        # operands must not count as uses either.
        needed = set(exit_set)
        for x in reversed(instrs):
            if x in needed:
                needed |= set(operands(prog, x))
        items = [x for x in instrs if x in needed]
        if rng is not None:
            items = self._random_order(items)
        self.order = items
        self.n = len(items)
        self.uses = {}
        for i, x in enumerate(self.order):
            for u in operands(prog, x):
                self.uses.setdefault(u, []).append(i)
        for v in exit_set:
            self.uses.setdefault(v, []).append(self.n)

    def _random_order(self, items):
        """A random topological order of the needed instructions."""
        inside = set(items)
        pending = list(items)
        done = set()
        out = []
        while pending:
            ready = [x for x in pending
                     if all(u in done or u not in inside for u in operands(self.prog, x))]
            x = self.rng.choice(ready)
            pending.remove(x)
            done.add(x)
            out.append(x)
        return out

    # ---- queries -------------------------------------------------------
    def next_use(self, v, pos):
        best = BIG
        for p in self.uses.get(v, ()):
            if pos < p < best:
                best = p
        return best

    def live_after(self, v, pos):
        return self.next_use(v, pos) < BIG

    def holders(self, v):
        return [r for r in range(self.k) if self.regs[r] == v]

    def is_local_const(self, v):
        return self.prog.vblock[v] == self.b and self.prog.vkind[v] == 'const'

    # ---- register management ------------------------------------------
    def alloc(self, pins, pos):
        """Pick a register to overwrite, never one holding a pinned value."""
        regs = self.regs
        for r in range(self.k):
            if regs[r] is None:
                return r
        cands = []
        for r in range(self.k):
            w = regs[r]
            if w in pins:
                continue
            if not self.live_after(w, pos):
                cls = 0          # dead
            elif len(self.holders(w)) >= 2:
                cls = 1          # another copy exists
            elif self.is_local_const(w):
                cls = 2          # can be recomputed
            elif self.prog.vkind[w] == 'op' and self.prog.vblock[w] == self.b:
                cls = 3          # can be recomputed if its operands are around
            else:
                continue
            tie = self.rng.random() if self.rng is not None else 0
            cands.append((cls, -self.next_use(w, pos), tie, r))
        if not cands:
            raise PlanFail('no register to allocate')
        cands.sort()
        return cands[0][3]

    def ensure(self, v, pins, pos):
        """Make sure value v is in a register (recomputing it if needed); return it."""
        h = self.holders(v)
        if h:
            return h[0]
        prog = self.prog
        if prog.vblock[v] != self.b or prog.vkind[v] not in ('const', 'op'):
            raise PlanFail('value %d is not available' % v)
        if prog.vkind[v] == 'const':
            r = self.alloc(pins, pos)
            self.body.append(compute_word(v, r, 0))
            self.regs[r] = v
            return r
        a, bb = prog.vops[v]
        self.ensure(a, pins, pos)
        self.ensure(bb, pins | set([a]), pos)
        ra = self.holders(a)[0]
        rb = self.holders(bb)[0]
        r = self.alloc(pins | set([a, bb]), pos)
        self.body.append(compute_word(v, r, 16 * ra + rb))
        self.regs[r] = v
        return r

    def do_call(self, i, x, args):
        regs = self.regs
        k, c = self.k, self.c
        m = len(args)
        pins = set(args)
        for a in args:
            self.ensure(a, pins, i)
        # Values still needed after the call (other than recomputable constants)
        # must end up in registers c..k-1; the arguments in registers 0..m-1.
        keep = []
        for w in regs:
            if w is not None and w not in keep and self.live_after(w, i) \
                    and not self.is_local_const(w):
                keep.append(w)
        dest = dict((j, args[j]) for j in range(m))
        used = set(range(m))
        left = []
        for w in keep:
            spot = None
            for t in range(c, k):
                if regs[t] == w and t not in used:
                    spot = t
                    break
            if spot is None:
                left.append(w)
            else:
                dest[spot] = w
                used.add(spot)
        for w in left:
            spot = None
            for t in range(c, k):
                if t not in used and (regs[t] is None or regs[t] not in keep):
                    spot = t
                    break
            if spot is None:
                for t in range(c, k):
                    if t not in used:
                        spot = t
                        break
            if spot is None:
                raise PlanFail('no room to keep a value across a call')
            dest[spot] = w
            used.add(spot)
        self.body.extend(parallel_moves(regs, dest, k, keep))
        for w in keep:
            if all(regs[g] != w for g in range(c, k)):
                raise PlanFail('a value would be lost by a call')
        self.body.append(call_word(x))
        for f in range(c):
            regs[f] = None
        regs[0] = x

    # ---- main ----------------------------------------------------------
    def run(self):
        prog = self.prog
        k = self.k
        for i, x in enumerate(self.order):
            if not self.live_after(x, i):
                continue
            kind = prog.vkind[x]
            if kind == 'const':
                r = self.alloc(set(), i)
                self.body.append(compute_word(x, r, 0))
                self.regs[r] = x
            elif kind == 'op':
                a, bb = prog.vops[x]
                self.ensure(a, set(), i)
                self.ensure(bb, set([a]), i)
                ra = self.holders(a)[0]
                rb = self.holders(bb)[0]
                pins = set(t for t in (a, bb) if self.live_after(t, i))
                r = self.alloc(pins, i)
                self.body.append(compute_word(x, r, 16 * ra + rb))
                self.regs[r] = x
            else:
                self.do_call(i, x, prog.vops[x])
        pos = self.n - 1
        pins = set()
        for v in sorted(self.exit_set):
            self.ensure(v, pins, pos)
            pins.add(v)
        e = prog.ending[self.b]
        if e[0] == 'ret':
            args = e[1]
            dest = dict((j, args[j]) for j in range(len(args)))
            self.body.extend(parallel_moves(self.regs, dest, k))
        return self.body, list(self.regs)


def plan_program(prog, live_in, exit_set, rng):
    """Return the output word list for the whole program (raises PlanFail)."""
    k, B = prog.k, prog.B
    if len(prog.params[0]) > k or live_in[0]:
        raise PlanFail('block 0 cannot start this way')
    lay = [None] * B      # block -> dict register -> live-in value
    pregs = [None] * B    # block -> registers of its parameters
    pregs[0] = list(range(len(prog.params[0])))
    lay[0] = {}
    results = [None] * B  # block -> (body, branch register, [move lists])
    queue = [0]
    seen = set([0])
    while queue:
        b = queue.pop(0)
        entry = [None] * k
        for reg, v in lay[b].items():
            entry[reg] = v
        for j, reg in enumerate(pregs[b]):
            entry[reg] = prog.params[b][j]
        body, end = BlockPlanner(prog, b, entry, exit_set[b], rng).run()
        e = prog.ending[b]
        if e[0] == 'ret':
            results[b] = (body, None, [])
            continue
        moves = []
        for t, args in edges(prog, b):
            if lay[t] is None:
                lay[t], pregs[t] = choose_layout(prog, t, live_in[t], end, args, rng)
            dest = dict(lay[t])
            for j, reg in enumerate(pregs[t]):
                dest[reg] = args[j]
            moves.append(parallel_moves(list(end), dest, k))
            if t not in seen:
                seen.add(t)
                queue.append(t)
        brreg = end.index(e[1]) if e[0] == 'branch' else None
        results[b] = (body, brreg, moves)

    out = []
    for b in range(B):
        if results[b] is None or pregs[b] is None:
            raise PlanFail('block %d is not reached' % b)
        if b > 0:
            out.extend(pregs[b])
        body, brreg, moves = results[b]
        out.append(len(body))
        out.extend(body)
        e = prog.ending[b]
        if e[0] == 'jump':
            out.append(len(moves[0]))
            out.extend(moves[0])
        elif e[0] == 'branch':
            out.append(brreg)
            out.append(len(moves[0]))
            out.extend(moves[0])
            out.append(len(moves[1]))
            out.extend(moves[1])
    return out
