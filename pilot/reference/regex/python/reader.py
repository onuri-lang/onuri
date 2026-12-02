# Splits the input words into the pattern, the step budget and the subjects.

import host


def read():
    words = [host.input(i) for i in range(host.input_len())]
    plen = words[0]
    pattern = bytes(words[1:1 + plen])
    budget = words[1 + plen]
    count = words[2 + plen]
    subjects = []
    pos = 3 + plen
    for _ in range(count):
        n = words[pos]
        subjects.append(bytes(words[pos + 1:pos + 1 + n]))
        pos += 1 + n
    return pattern, budget, subjects
