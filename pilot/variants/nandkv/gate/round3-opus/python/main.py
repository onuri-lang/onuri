import sys
import time
import random
import reader
import model
import chip as chipmod
import planner
import writer


def main():
    sys.setrecursionlimit(14000)
    words = reader.read_input()
    P, S, W, M, cmds = reader.parse(words)
    pre, post, rkey, rkind, info, lu = model.build_phases(cmds)
    ch = chipmod.Chip(P, S, W, rkey, rkind)
    ch.set_life(lu)
    pl = planner.Planner(ch, M, cmds, pre, post, info)
    pl.setup_budget(len(words))
    pages = tuple(() for _ in range(P))
    counts = tuple(0 for _ in range(P))
    ok = False
    limit = 20000
    attempt = 0
    start = time.process_time()
    pl.deadline = start + 80
    while True:
        pl.nodes = 0
        pl.node_limit = limit
        pl.acts = []
        pl.words = 0
        try:
            ok = pl.solve(0, 0, pages, counts)
            break
        except planner.Abort:
            pass
        if time.process_time() - start > 79:
            break
        attempt += 1
        pl.rng = random.Random(attempt)
        limit = int(limit * 1.3)
    out = pl.out
    if not ok:
        out = [w if w is not None else [0] for w in out]
    writer.emit(out)


main()
