# Splits the input words into the chip's shape and the commands.

from dataclasses import dataclass

import host

PUT, DEL, GET, SNAP, FREE, READ = range(1, 7)

# Operand words after each opcode.
OPERANDS = {PUT: 2, DEL: 1, GET: 1, SNAP: 0, FREE: 1, READ: 2}


@dataclass
class Shape:
    pages: int
    slots: int
    max_gap: int
    max_actions: int


@dataclass
class Command:
    number: int
    op: int
    args: list


def read_input():
    """The chip's shape and the list of commands (the input is well formed)."""
    words = [host.input(i) for i in range(host.input_len())]
    shape = Shape(*words[:4])
    cmds = []
    pos = 4
    while pos < len(words):
        op = words[pos]
        n = OPERANDS[op]
        cmds.append(Command(len(cmds) + 1, op, words[pos + 1:pos + 1 + n]))
        pos += 1 + n
    return shape, cmds
