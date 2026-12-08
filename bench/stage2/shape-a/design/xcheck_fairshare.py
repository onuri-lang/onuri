#!/usr/bin/env python3
"""Reproduces the cross-checks and mutants recorded in ../DESIGN.md.

1. Core (fairshare.py): `ref` = `drain` = `half` = `naive` on 20,000 small seeded cases; `ref` = `half`
   on 3,000 random cases of up to 60 flows (the first 300 also = `naive`).
2. Full rules (fairshare_full.py): `ref` = `naive` = `turn` = `drain` on N small seeded cases
   in the text's format, with coverage: every status, every opcode, jumps taken, turns kept
   across a class switch, held links at the end, truncated scripts.
3. Mutants of the jump (one edit each, in the core and in the full form): each must diverge.

Usage: xcheck_fairshare.py [N_full=20000]
"""
import random
import re
import sys
import types
from collections import Counter

import fairshare as F
import fairshare_full as FF


def core():
    bad = 0
    for seed in range(1, 20001):
        fl = F.parse(F.gen(seed, "small"))
        bad += not (F.solve_ref(fl) == F.solve_ref(fl, True) == F.solve_half(fl)
                    == F.solve_naive(fl))
    for s in range(3000):
        R = random.Random(s)
        n = R.randint(1, 60)
        arr = sorted(R.randint(0, R.choice([10, 1000, 100000])) for _ in range(n))
        fl = [(a, R.randint(1, R.choice([1, 3, 50])), R.randint(1, R.choice([5, 500, 20000])))
              for a in arr]
        r = F.solve_ref(fl)
        bad += r != F.solve_half(fl)
        if s < 300:
            bad += r != F.solve_naive(fl)
    print(f"core: 23,000 cases, {bad} divergences")
    return bad


def full(n):
    bad = 0
    status, opcodes = Counter(), Counter()
    jumps = kept = held_end = trunc = 0
    for seed in range(1, n + 1):
        w = FF.gen(seed, "small")
        r, _ = FF.execute(w, "ref")
        L = FF.execute.last
        jumps += getattr(L, "jumps", 0) > 0
        held_end += L.held
        for op, st in L.trace:
            status[st] += 1
            opcodes[op] += 1
        trunc += bool(L.trace) and L.trace[-1][1] == 1
        nv, _ = FF.execute(w, "naive")
        kept += getattr(FF.execute.last, "kept", 0) > 0
        for m in ("turn", "drain"):
            bad += FF.execute(w, m)[0] != r
        bad += nv != r
    print(f"full: {n} cases, {bad} divergences")
    print(f"  statuses: {dict(sorted(status.items()))}")
    print(f"  opcodes: {dict(sorted(opcodes.items()))}")
    print(f"  cases with a jump: {jumps}; with a turn kept across a class switch: {kept}; "
          f"held at the end: {held_end}; ending in error 1: {trunc}")
    return bad


CORE_MUTANTS = [
    ("c = (rem[f] - 1) // w[f]", "c = rem[f] // w[f]"),
    ("k = min(k, (T - now) // tw)", "k = min(k, (T - now + tw - 1) // tw)"),
    ("                elif s == w[f]:", "                elif s >= 1:"),
]
FULL_MUTANTS = [
    ('k = min(k, (fl["rem"] - 1) // fl["w"])', 'k = min(k, fl["rem"] // fl["w"])'),
    ("k = min(k, (T - self.now) // tw)", "k = min(k, (T - self.now + tw - 1) // tw)"),
    ('            tw += fl["w"]', '            tw += 1'),
]


def mutant(mod, old, new):
    src = open(mod.__file__).read()
    assert old in src, old
    m = types.ModuleType(mod.__name__ + "_mut")
    m.__file__ = mod.__file__
    exec(compile(src.replace(old, new), mod.__file__, "exec"), m.__dict__)
    return m


def mutants():
    alive = 0
    for old, new in CORE_MUTANTS:
        M = mutant(F, old, new)
        d = 0
        for seed in range(1, 5001):
            fl = F.parse(F.gen(seed, "small"))
            try:
                r = M.solve_ref(fl)
            except Exception:
                r = None
            d += r != F.solve_naive(fl)
        print(f"core mutant {new.strip()!r}: {d} of 5,000 diverge")
        alive += d == 0
    for old, new in FULL_MUTANTS:
        M = mutant(FF, old, new)
        d = 0
        for seed in range(1, 5001):
            w = FF.gen(seed, "small")
            try:
                r = M.execute(w, "ref")[0]
            except Exception:
                r = None
            d += r != FF.execute(w, "naive")[0]
        print(f"full mutant {new.strip()!r}: {d} of 5,000 diverge")
        alive += d == 0
    return alive


if __name__ == "__main__":
    n = int(sys.argv[1]) if len(sys.argv) > 1 else 20000
    b = core() + full(n)
    a = mutants()
    print("OK" if b == 0 and a == 0 else f"FAIL: {b} divergences, {a} mutants alive")
    sys.exit(b != 0 or a != 0)
