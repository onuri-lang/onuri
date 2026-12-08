#!/usr/bin/env python3
"""Shape-A design prototype for `fairshare` (ADR-0055 decision 2, A1): the scale-critical core only.

Core rules (the full text draft is in ../DESIGN.md):
- flows 0..n-1, each with an arrival tick a, a weight w >= 1 and a size s >= 1 (units);
- at the start of tick t, the flows arriving at t join the back of the rotation, in input order;
- if no flow holds the turn and the rotation is not empty, its head takes the turn with a
  budget of w units;
- the flow holding the turn sends one unit in tick t; if that was its last unit it completes
  at t + 1; else if its budget is spent it goes to the back of the rotation.

Input words: n, then n times (a, w, size_hi, size_lo). Output: per flow, completion (hi, lo).

Three forms:
- `ref`:   the efficient one (whole rotations skipped in one step; O(n) per event);
- `half`:  one turn at a time (cost ~ total units / weight): the natural "smarter" form;
- `naive`: one tick at a time (cost ~ total units, plus idle ticks).

Usage: fairshare.py ref|drain|half|naive  < words   (words on stdin, whitespace separated)
       fairshare.py gen SEED heavy32|heavy|medium|small       (prints a case)
"""
import sys
from collections import deque

INF = 1 << 62


def parse(words):
    n = words[0]
    flows = []
    for i in range(n):
        a, w, hi, lo = words[1 + 4 * i: 5 + 4 * i]
        flows.append((a, w, (hi << 32) | lo))
    return flows


def solve_ref(flows, drain=False):
    n = len(flows)
    rem = [s for (_, _, s) in flows]
    w = [f[1] for f in flows]
    done = [0] * n
    q = deque()
    cur = -1  # flow holding the turn
    bud = 0
    now = 0

    def advance(T):
        nonlocal cur, bud, now
        while now < T:
            if cur >= 0:
                s = min(bud, rem[cur], T - now)
                rem[cur] -= s
                bud -= s
                now += s
                if rem[cur] == 0:
                    done[cur] = now
                    cur = -1
                elif bud == 0:
                    q.append(cur)
                    cur = -1
                continue
            if not q:
                now = T
                return
            # At a turn boundary: skip whole rotations in which no flow completes.
            # drain (the middle form of the onuri#246 review): turn by turn until the last
            # arrival, whole passes only in the final run-on (T == INF).
            tw = 0
            k = 0
            if not drain or T == INF:
                k = INF
                for f in q:
                    tw += w[f]
                    c = (rem[f] - 1) // w[f]
                    if c < k:
                        k = c
                k = min(k, (T - now) // tw)
            if k > 0:
                for f in q:
                    rem[f] -= k * w[f]
                now += k * tw
            # Then at most one rotation turn by turn: a completion or T happens in it.
            for _ in range(len(q)):
                if now >= T or not q:
                    break
                f = q.popleft()
                s = min(w[f], rem[f], T - now)
                rem[f] -= s
                now += s
                if rem[f] == 0:
                    done[f] = now
                elif s == w[f]:
                    q.append(f)
                else:
                    cur, bud = f, w[f] - s
                    break

    i = 0
    while i < n:
        t = flows[i][0]
        advance(t)
        while i < n and flows[i][0] == t:
            q.append(i)
            i += 1
    advance(INF)
    return done


def solve_half(flows):
    """One turn at a time; idle gaps skipped."""
    n = len(flows)
    rem = [s for (_, _, s) in flows]
    w = [f[1] for f in flows]
    done = [0] * n
    q = deque()
    cur, bud, now, i = -1, 0, 0, 0
    while True:
        nxt = flows[i][0] if i < n else INF
        while i < n and flows[i][0] <= now:
            q.append(i)
            i += 1
            nxt = flows[i][0] if i < n else INF
        if cur < 0:
            if not q:
                if i >= n:
                    return done
                now = nxt
                continue
            cur, bud = q.popleft(), None
            bud = w[cur]
        s = min(bud, rem[cur], nxt - now)
        rem[cur] -= s
        bud -= s
        now += s
        if rem[cur] == 0:
            done[cur] = now
            cur = -1
        elif bud == 0:
            q.append(cur)
            cur = -1


def solve_naive(flows):
    """One tick at a time, every tick from 0 (the text transcribed)."""
    n = len(flows)
    rem = [s for (_, _, s) in flows]
    w = [f[1] for f in flows]
    done = [0] * n
    q = deque()
    cur, bud, t, i, left = -1, 0, 0, 0, n
    while left:
        while i < n and flows[i][0] == t:
            q.append(i)
            i += 1
        if cur < 0 and q:
            cur = q.popleft()
            bud = w[cur]
        if cur >= 0:
            rem[cur] -= 1
            bud -= 1
            if rem[cur] == 0:
                done[cur] = t + 1
                cur = -1
                left -= 1
            elif bud == 0:
                q.append(cur)
                cur = -1
        t += 1
    return done


def xorshift(x):
    x ^= (x << 13) & 0xFFFFFFFF
    x ^= x >> 17
    x ^= (x << 5) & 0xFFFFFFFF
    return x


def gen(seed, kind):
    """A case from a seed. heavy32: 32 flows (the text's heavy scale: 32 OPENs of 7 words fit
    in 256 words with room for other commands), weights 1-3, sizes 2^39 .. 2^40 - 1, arrivals
    over the u32 range; heavy: the same with 60 flows (above the text's scale); medium: sizes
    near 2^23, for rates; small: 1-8 flows, small values (for the cross-check)."""
    x = seed or 1
    out = []

    def draw():
        nonlocal x
        x = xorshift(x)
        return x

    if kind in ("heavy", "heavy32"):
        n = 60 if kind == "heavy" else 32
        arr = sorted(draw() for _ in range(n))
        for a in arr:
            w = 1 + draw() % 3
            hi = 128 + draw() % 128  # sizes 2^39 .. 2^40 - 1
            out.append((a, w, hi, draw()))
    elif kind == "medium":  # sizes up to 2^24: the naive form finishes; for rate measurement
        n = 60
        arr = sorted(draw() % 1000 for _ in range(n))
        for a in arr:
            out.append((a, 1 + draw() % 3, 0, (1 << 23) + draw() % (1 << 23)))
    else:
        n = 1 + draw() % 8
        arr = sorted(draw() % 40 for _ in range(n))
        for a in arr:
            out.append((a, 1 + draw() % 5, 0, 1 + draw() % 30))
    words = [n]
    for f in out:
        words.extend(f)
    return words


def main():
    mode = sys.argv[1]
    if mode == "gen":
        print(" ".join(map(str, gen(int(sys.argv[2]), sys.argv[3]))))
        return
    words = [int(v) for v in sys.stdin.read().split()]
    assert len(words) <= 256
    flows = parse(words)
    done = {"ref": solve_ref, "drain": lambda f: solve_ref(f, True), "half": solve_half,
            "naive": solve_naive}[mode](flows)
    out = []
    for d in done:
        out += [d >> 32, d & 0xFFFFFFFF]
    print(" ".join(map(str, out)))


if __name__ == "__main__":
    main()
