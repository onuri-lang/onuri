"""Entry point: read the program, plan every block, write the machine code."""

import random

import host
from reader import parse_program
from analysis import liveness
from planner import plan_program


def solve(w):
    prog = parse_program(w)
    live_in, exit_set = liveness(prog)
    budget = 2 * len(w) + 32
    best = None
    for attempt in range(40):
        rng = None if attempt == 0 else random.Random(attempt)
        try:
            out = plan_program(prog, live_in, exit_set, rng)
        except Exception:
            continue
        if len(out) <= budget:
            return out
        if best is None or len(out) < len(best):
            best = out
    return best if best is not None else []


def main():
    n = host.input_len()
    w = [host.input(i) for i in range(n)]
    for v in solve(w):
        host.output(v)


main()
