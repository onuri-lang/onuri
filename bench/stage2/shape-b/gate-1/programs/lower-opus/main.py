import time
import os
DEBUG = bool(os.environ.get("LOWER_DEBUG"))
import host
import reader
import facts as factsmod
import schedule
import alloc as allocmod
import writer


def fallback(A, p, f, b):
    end = []
    e = b.end
    if e[0] != 'ret':
        if e[0] == 'branch':
            end.append(0)
        for t, args in e[-1]:
            if t not in A.entry:
                regs = list(range(p.k))
                em = {}
                for v in sorted(f.live_in[t]) + p.blocks[t].params:
                    if regs:
                        em[regs.pop()] = v
                A.entry[t] = em
            end.append(0)
    return [], end


def solve(words):
    t0 = time.time()
    p, n = reader.parse(words)
    f = factsmod.Facts(p)
    A = allocmod.Allocator(p, f)
    A.entry[0] = {j: v for j, v in enumerate(p.blocks[0].params)}
    plans = {}
    nb = len(p.blocks)
    for bi in f.order:
        b = p.blocks[bi]
        ctx = schedule.BlockCtx(p, f, b)
        budget = max(0.05, (5.0 - (time.time() - t0)) / max(1, nb - len(plans)))
        items, sc = schedule.plan(ctx, budget)
        if items is None:
            items = schedule.original(ctx)
        try:
            plans[bi] = A.run_block(ctx, items)
        except Exception:
            if DEBUG:
                raise
            plans[bi] = fallback(A, p, f, b)
    out = []
    for b in p.blocks:
        body, end = plans[b.idx]
        out.extend(allocmod.param_regs(A, b))
        out.append(len(body))
        out.extend(writer.encode(i) for i in body)
        for x in end:
            if isinstance(x, tuple):
                out.append(writer.encode(x))
            else:
                out.append(x)
    return out


def main():
    words = reader.read_words()
    out = solve(words)
    writer.write_words(out)


main()
