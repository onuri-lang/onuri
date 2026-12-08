#!/usr/bin/env python3
"""`fairshare` with the whole text draft (../fairshare-text.md): classes, OPEN, CANCEL, WEIGHT,
HOLD, RELEASE, QUERY, the ten errors and the final report. One command interpreter; the forms
differ only in how the link runs from one command tick to the next:

- `naive`: tick by tick, every tick;
- `turn`:  turn by turn (a turn's units at once), idle stretches skipped;
- `drain`: turn by turn up to the last command, then whole passes for the final run-on
           (the middle form the review of onuri#246 found);
- `ref`:   whole passes at once everywhere.

Usage: fairshare_full.py naive|turn|drain|ref < words
       fairshare_full.py gen SEED small|heavy    (a case in the text's format)
"""
import sys

NONE = 0xFFFFFFFF
MAXFLOWS = 32  # 33 OPENs (231 words) fit in 256, so error 7 is reachable
INF = 1 << 62


class Link:
    def __init__(self, mode):
        self.mode = mode
        self.now = 0
        self.held = False
        self.lines = [[] for _ in range(4)]  # waiting flows per class, front first
        self.holder = [None] * 4  # (flow, budget) per class
        self.flows = {}  # id -> dict
        self.order = []
        self.steps = 0  # loop turns spent running the link

    # --- running the link ---------------------------------------------------------------
    def serving(self):
        for c in range(4):
            if self.holder[c] is not None or self.lines[c]:
                return c
        return None

    def send(self, c, f, bud, s):
        """Flow f of class c, holding the turn with budget bud, sends s units."""
        fl = self.flows[f]
        fl["rem"] -= s
        fl["sent"] += s
        self.now += s
        bud -= s
        if fl["rem"] == 0:
            fl["state"] = 1
            fl["finish"] = self.now
            self.holder[c] = None
        elif bud == 0:
            self.holder[c] = None
            self.lines[c].append(f)
        else:
            self.holder[c] = (f, bud)

    def take_turn(self, c):
        f = self.lines[c].pop(0)
        self.holder[c] = (f, self.flows[f]["w"])

    def run(self, T, jump, tick):
        """Run every tick below T (T = INF: until no flow waits)."""
        while self.now < T:
            self.steps += 1
            if self.held:
                self.now = T
                return
            c = self.serving()
            if c is None:
                self.now = T
                return
            if any(self.holder[h] is not None for h in range(c + 1, 4)):
                self.kept = getattr(self, "kept", 0) + 1  # a turn kept across a class switch
            if self.holder[c] is None:
                if jump:
                    self.jump(c, T)
                    if self.now >= T:
                        return
                self.take_turn(c)
            f, bud = self.holder[c]
            s = 1 if tick else min(bud, self.flows[f]["rem"], T - self.now)
            self.send(c, f, bud, s)

    def jump(self, c, T):
        """At a turn boundary of class c: apply every whole pass through its line in which no
        flow finishes and that ends by T."""
        line = self.lines[c]
        tw = 0
        k = INF
        for f in line:
            fl = self.flows[f]
            tw += fl["w"]
            k = min(k, (fl["rem"] - 1) // fl["w"])
        if T < INF:
            k = min(k, (T - self.now) // tw)
        if k > 0:
            self.jumps = getattr(self, "jumps", 0) + 1
            for f in line:
                fl = self.flows[f]
                fl["rem"] -= k * fl["w"]
                fl["sent"] += k * fl["w"]
            self.now += k * tw
            self.steps += len(line)

    def advance(self, T, final=False):
        m = self.mode
        if m == "naive":
            self.run(T, jump=False, tick=True)
        elif m == "turn":
            self.run(T, jump=False, tick=False)
        elif m == "drain":
            self.run(T, jump=final, tick=False)
        else:
            self.run(T, jump=True, tick=False)


LENS = {1: 7, 2: 3, 3: 4, 4: 2, 5: 2, 6: 3}


def execute(words, mode):
    L = Link(mode)
    out = []
    i = 0
    prev = 0
    opened = 0
    L.trace = []  # (opcode, status) per command, for coverage
    while i < len(words):
        if L.trace and L.trace[-1][1] is None:
            L.trace[-1] = (L.trace[-1][0], out[mark])
        mark = len(out)
        L.trace.append((words[i], None))
        op = words[i]
        if op not in LENS or i + LENS[op] > len(words):
            out.append(1)
            break
        a = words[i:i + LENS[op]]
        i += LENS[op]
        t = a[1]
        if t < prev:
            out.append(2)
            continue
        prev = t
        L.advance(t)
        if op == 1:
            _, _, fid, cl, w, hi, lo = a
            if fid == 0 or fid in L.flows:
                out.append(3)
            elif cl > 3:
                out.append(4)
            elif w == 0 or w > 65535:
                out.append(5)
            elif (hi == 0 and lo == 0) or hi > 255:
                out.append(6)
            elif opened >= MAXFLOWS:
                out.append(7)
            else:
                opened += 1
                L.flows[fid] = {"c": cl, "w": w, "rem": (hi << 32) | lo, "sent": 0, "state": 0,
                                "finish": 0}
                L.order.append(fid)
                L.lines[cl].append(fid)
                out.append(0)
        elif op in (2, 3, 6):
            fid = a[2]
            fl = L.flows.get(fid)
            if fl is None:
                out.append(8)
                continue
            if op == 6:
                s = fl["sent"]
                f = fl["finish"]
                out += [0, fl["state"], s >> 32, s & NONE, f >> 32, f & NONE]
                continue
            if fl["state"] != 0:
                out.append(9)
                continue
            if op == 2:
                c = fl["c"]
                if L.holder[c] is not None and L.holder[c][0] == fid:
                    L.holder[c] = None
                else:
                    L.lines[c].remove(fid)
                fl["state"] = 2
                s = fl["sent"]
                out += [0, s >> 32, s & NONE]
            else:
                w = a[3]
                if w == 0 or w > 65535:
                    out.append(5)
                else:
                    fl["w"] = w
                    out.append(0)
        elif op == 4:
            if L.held:
                out.append(10)
            else:
                L.held = True
                out.append(0)
        else:
            if not L.held:
                out.append(10)
            else:
                L.held = False
                out.append(0)
    if L.trace and L.trace[-1][1] is None:
        L.trace[-1] = (L.trace[-1][0], out[mark])
    L.advance(INF, final=True)
    for fid in L.order:
        fl = L.flows[fid]
        if fl["state"] == 1:
            out += [fl["finish"] >> 32, fl["finish"] & NONE]
        else:
            out += [NONE, NONE]
    execute.last = L
    return out, L.steps


def xorshift(x):
    x ^= (x << 13) & 0xFFFFFFFF
    x ^= x >> 17
    x ^= (x << 5) & 0xFFFFFFFF
    return x


def gen(seed, kind):
    """small: up to 12 commands of every kind with small ticks, sizes, weights and classes,
    some errors (for the cross-check); heavy: 32 OPENs over the u32 range, sizes 2^39..2^40-1,
    weights 1-3, classes 0-1, plus QUERY/WEIGHT/CANCEL commands (the text's heavy shape)."""
    x = seed or 1

    def d(m):
        nonlocal x
        x = xorshift(x)
        return x % m

    w = []
    if kind == "heavy":
        cmds = []
        for k in range(32):
            cmds.append((d(1 << 32), [1, 0, k + 1, d(2), 1 + d(3), 128 + d(128), d(1 << 32)]))
        for k in range(8):
            op = [6, 3, 2][d(3)]
            fid = 1 + d(32)
            body = [op, 0, fid] + ([1 + d(3)] if op == 3 else [])
            cmds.append((d(1 << 32), body))
        cmds.sort(key=lambda c: c[0])
        for t, body in cmds:
            body[1] = t
            w += body
        return w
    t = 0
    if d(40) == 0:  # many OPENs: reaches error 7
        for k in range(33 + d(3)):
            t += d(3)
            w += [1, t, 1 + k, d(4), 1 + d(3), 0, 1 + d(20)]
        return w
    n = 1 + d(12)
    ids = [1 + d(6) for _ in range(6)]
    for _ in range(n):
        t += d(12) if d(8) else 0
        tt = t - 1 if (d(30) == 0 and t > 0) else t
        op = [1, 1, 1, 1, 2, 3, 4, 5, 6, 6, 6][d(11)] if d(60) else 7
        fid = ids[d(6)] if d(20) else 0
        if op == 1:
            w += [1, tt, fid, d(5) if d(20) else 4, (1 + d(4)) if d(25) else 0, 0,
                  (1 + d(30)) if d(25) else 0]
        elif op in (2, 6):
            w += [op, tt, fid]
        elif op == 3:
            w += [3, tt, fid, (1 + d(4)) if d(20) else 70000]
        elif op in (4, 5):
            w += [op, tt]
        else:
            w += [7, tt]
    if d(25) == 0 and w:
        w = w[:-1]  # a truncated last command
    return w


def main():
    if sys.argv[1] == "gen":
        print(" ".join(map(str, gen(int(sys.argv[2]), sys.argv[3]))))
        return
    words = [int(v) for v in sys.stdin.read().split()]
    assert len(words) <= 256
    out, steps = execute(words, sys.argv[1])
    print(" ".join(map(str, out)))
    print("loop turns", steps, file=sys.stderr)


if __name__ == "__main__":
    main()
