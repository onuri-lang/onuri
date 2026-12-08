import host

PUT = 1
DEL = 2
GET = 3
SNAP = 4
FREE = 5
READ = 6


def read_words():
    n = host.input_len()
    return [host.input(i) for i in range(n)]


def read_header(words):
    return words[0], words[1], words[2], words[3]


def parse_commands(words):
    """Return a list of (number, opcode, operand_a, operand_b); unused operands are None."""
    commands = []
    i = 4
    num = 0
    while i < len(words):
        num += 1
        op = words[i]
        if op == PUT or op == READ:
            commands.append((num, op, words[i + 1], words[i + 2]))
            i += 3
        elif op == DEL or op == GET or op == FREE:
            commands.append((num, op, words[i + 1], None))
            i += 2
        elif op == SNAP:
            commands.append((num, op, None, None))
            i += 1
        else:
            raise ValueError("unknown opcode")
    return commands
