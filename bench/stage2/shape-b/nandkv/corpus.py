"""Writes the checker-fuzz corpus of `nandkv` (interp/tests/data/nandkv-corpus.txt), and with
`fuzz N SEED` the inputs of the authoring fuzz.

    corpus.py                 the corpus: `label|input|output` lines for the 26 cases and 120
                              seeded inputs: the prototype designs' outputs (G, O) and the 5
                              plausible mistakes' outputs (where the mistaken program finishes)
    corpus.py fuzz N SEED     N seeded inputs, one per line (for the four references' runs);
                              half the gate-2 generator's small inputs, half the amendment-2
                              profiles (family and general alternating), all within the text

Every input is solved by design G (the generators keep only those), so each has a valid output.
"""
import json
import os
import random
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, "..", "design", "nandkv"))
from nand_gen import gen, gen3  # noqa: E402
from nand_cases import FAM, GEN  # noqa: E402
import nand_ref  # noqa: E402
import nand_ref_o  # noqa: E402

MISTAKES = ["notomb", "oldver", "nosnap", "budget", "nowear"]
REPO = os.path.join(HERE, "..", "..", "..", "..")


def inputs(n, seed):
    ws, s = [], seed
    while len(ws) < n:
        s += 1
        if s % 2:
            w = gen(s, random.Random(s).randint(3, 25), True)
        else:
            w = gen3(s, GEN if s % 4 == 0 else FAM, 256)
        if w and len(w) <= 128:
            ws.append(w)
    return ws


def line(label, w, o):
    return f"{label}|{' '.join(map(str, w))}|{' '.join(map(str, o))}"


def main():
    if sys.argv[1:2] == ["fuzz"]:
        for w in inputs(int(sys.argv[2]), int(sys.argv[3])):
            print(" ".join(map(str, w)))
        return
    cs = json.load(open(os.path.join(HERE, "..", "design", "nandkv", "nand-cases.json")))
    allw = cs["visible"] + cs["hidden"] + inputs(120, 700000)
    out = ["# nandkv checker corpus: bench/stage2/shape-b/nandkv/corpus.py (label|input|output)"]
    for w in allw:
        out.append(line("G", w, nand_ref.run(w)))
        out.append(line("O", w, nand_ref_o.run(w)))
        for m in MISTAKES:
            try:
                o = nand_ref.run(w, (m,))
            except Exception:
                continue
            if len(o) <= 256:
                out.append(line(m, w, o))
    path = os.path.join(REPO, "interp", "tests", "data", "nandkv-corpus.txt")
    open(path, "w").write("\n".join(out) + "\n")


if __name__ == "__main__":
    main()
