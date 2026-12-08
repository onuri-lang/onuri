import time

import reader
from store import build_timeline
from chip import Chip
from planner import Planner
from writer import render, emit, NONE

WEIGHTS = [
    (2.0, 0.0, 1.0),
    (1.0, 0.0, 0.0),
    (1.5, 0.5, 1.0),
    (3.0, 0.0, 2.0),
    (1.5, 0.0, 0.5),
    (1.0, 0.5, 0.0),
    (2.5, 0.0, 0.0),
    (1.2, 0.0, 2.0),
]
SCHEDULE = [(b, wf, wd, wb) for b in (8, 25, 70, 200, 600) for (wf, wd, wb) in WEIGHTS]


def main():
    start = time.time()
    words = reader.read_words()
    P, S, W, M, cmds = reader.parse(words)
    steps, rec_key, rec_val = build_timeline(cmds)
    chip = Chip(P, S, W, rec_key, rec_val)
    deadline = start + 40.0
    result = None
    for beam, wf, wd, wb in SCHEDULE:
        if time.time() > deadline:
            break
        seq = Planner(chip, steps, M, beam, wf, wd, deadline, wb).run()
        if seq is None:
            continue
        result = render(chip, steps, M, seq)
        if result is not None:
            break
    if result is None:
        result = []
        for st in steps:
            result.append(0)
            if st.has_result:
                result.append(NONE)
    emit(result)


main()
