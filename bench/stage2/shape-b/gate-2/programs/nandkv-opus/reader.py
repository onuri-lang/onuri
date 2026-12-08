import host


def read_words():
    n = host.input_len()
    return [host.input(i) for i in range(n)]


def parse(words):
    """Return (P, S, W, M, commands); a command is (opcode, operands tuple)."""
    P, S, W, M = words[0], words[1], words[2], words[3]
    cmds = []
    i = 4
    arity = {1: 2, 2: 1, 3: 1, 4: 0, 5: 1, 6: 2}
    n = len(words)
    while i < n:
        op = words[i]
        k = arity[op]
        cmds.append((op, tuple(words[i + 1:i + 1 + k])))
        i += 1 + k
    return P, S, W, M, cmds
