import host


def encode(ins):
    t = ins[0]
    if t == 'compute':
        _, x, rd, ra, rb = ins
        return 16777216 * 1 + 65536 * x + 256 * rd + 16 * ra + rb
    if t == 'const':
        _, x, rd = ins
        return 16777216 * 1 + 65536 * x + 256 * rd
    if t == 'copy':
        return 16777216 * 2 + 256 * ins[1] + ins[2]
    if t == 'swap':
        return 16777216 * 3 + 256 * ins[1] + ins[2]
    if t == 'call':
        return 16777216 * 4 + 65536 * ins[1]
    raise ValueError(t)


def write_words(words):
    for w in words:
        host.output(w)
