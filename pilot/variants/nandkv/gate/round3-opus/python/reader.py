import host


def read_input():
    n = host.input_len()
    words = [host.input(i) for i in range(n)]
    return words


def parse(words):
    P, S, W, M = words[0], words[1], words[2], words[3]
    cmds = []
    i = 4
    n = len(words)
    while i < n:
        op = words[i]
        if op == 1:
            cmds.append((1, words[i + 1], words[i + 2]))
            i += 3
        elif op == 2 or op == 3:
            cmds.append((op, words[i + 1]))
            i += 2
        elif op == 4:
            cmds.append((4,))
            i += 1
        elif op == 5:
            cmds.append((5, words[i + 1]))
            i += 2
        elif op == 6:
            cmds.append((6, words[i + 1], words[i + 2]))
            i += 3
        else:
            break
    return P, S, W, M, cmds
