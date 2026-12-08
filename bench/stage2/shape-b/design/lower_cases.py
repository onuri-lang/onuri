"""The gate's case set for `lower`: 3 visible (the text's examples), hand edge cases, and
generated cases chosen for coverage. Writes lower-cases.json."""
import json, sys
sys.path.insert(0, __file__.rsplit("/", 1)[0])
from lower_gen import gen
from lower_ref import lower
from lower_check import check
from lower_brute import valid

VISIBLE = [
    [3,1,1, 2,2, 1,0,1, 1,2,0, 6,2,3,1],
    [3,1,3, 1,1, 2,5, 4,1,2,0,1, 2,1, 1,2,3, 5,4, 1,2,3,4, 2,1,2, 1,0, 6,1,5],
    [4,2,1, 2,2, 3,1,0, 1,2,1, 6,1,3],
]
HAND = [
    [2,1,3, 2,0, 4,1,2,0,1, 2,0, 5,2, 1,2,3,2, 2,1,3, 1,0, 6,1,4],          # loop swaps params, k=2
    [3,1,2, 1,0, 4,1,2,0,0, 2,1, 1,1,2, 6,1,3],                              # one value, two params
    [3,2,1, 2,2, 3,1,0, 1,1,2, 6,1,3],                                       # kept across a call, c=k-1
    [3,1,1, 1,2, 3,1,0, 1,0,1, 6,2,2,0],                                     # argument also kept across
    [3,1,1, 3,0, 6,3,2,0,2],                                                 # RETURN repeats a value
    [3,1,2, 2,0, 5,0, 1,2,0,1, 1,2,1,0, 2,1, 1,2,3, 6,1,4],                  # both ways to one block
    [3,1,3, 3,0, 4,1,3,0,1,2, 3,0, 5,3, 1,3,4,5,3, 2,1,3, 1,0, 6,1,6],      # 3-cycle rotation, k=3
    [3,1,3, 1,1, 2,9, 4,1,1,0, 1,1, 1,2,1, 5,3, 1,1,3, 2,0, 0,1, 1,1,0, 6,1,4],  # live through a loop
    [2,1,1, 1,3, 3,1,0, 3,1,1, 1,1,2, 6,1,3],                                # call chain, k=2
]

def feats(w, o):
    from lower_check import parse_input
    p = parse_input(w)
    f = set()
    if any((x >> 24) == 3 for x in o): f.add("swap")
    if any(ins[1] == 3 for b in p["blocks"] for ins in b["instrs"]): f.add("call")
    if len(p["blocks"]) >= 8: f.add("many")
    if any(b["end"][0] == "branch" and b["end"][1][0][0] == b["end"][1][1][0] for b in p["blocks"]): f.add("same")
    if any(t <= i for i, b in enumerate(p["blocks"]) if b["end"][0] != "ret" for t, _ in b["end"][1]): f.add("loop")
    return f

def main():
    for w in VISIBLE + HAND:
        o = lower(w)
        assert check(w, o) is None and valid(w, o), w
    want = {"swap": 10, "call": 12, "many": 10, "same": 4, "loop": 16}
    got = {k: 0 for k in want}
    gen_cases = []
    seed = 100000
    while len(gen_cases) < 36 and seed < 200000:
        seed += 1
        w = gen(seed, [20, 30, 40][seed % 3])
        if w is None or len(w) < 40:
            continue
        o = lower(w)
        assert check(w, o) is None
        f = feats(w, o)
        if not any(got[x] < want[x] for x in f):
            continue
        for x in f: got[x] += 1
        gen_cases.append(w)
    print("features", got, "generated", len(gen_cases), file=sys.stderr)
    hidden = HAND + gen_cases
    json.dump({"visible": VISIBLE, "hidden": hidden}, open("lower-cases.json", "w"))
    # mutation coverage: each mistake must fail on >= 2 cases
    from lower_fuzz import MISTAKES
    allc = VISIBLE + hidden
    for m in MISTAKES:
        n = sum(1 for w in allc if check(w, lower(w, (m,))) is not None)
        print(m, "fails on", n, "of", len(allc), file=sys.stderr)

main()
