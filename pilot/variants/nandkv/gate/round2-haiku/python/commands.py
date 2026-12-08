"""Reading the command script from the input words."""


def parse_commands(words):
    """Return a list of (number, opcode, operands); numbers count from 1."""
    commands = []
    i = 0
    num = 0
    while i < len(words):
        op = words[i]
        num += 1
        if op == 1 or op == 6:
            args = (words[i + 1], words[i + 2])
            size = 3
        elif op in (2, 3, 5):
            args = (words[i + 1],)
            size = 2
        elif op == 4:
            args = ()
            size = 1
        else:
            raise ValueError("unknown opcode %d" % op)
        commands.append((num, op, args))
        i += size
    return commands
