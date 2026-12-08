# nandkv (design G): a key-value store on a simulated flash chip. For each command, plans and
# does the chip actions, then runs the command and reports both.

import host

from chip import Chip
from cleaner import Cleaner
from commands import Commands
from errors import Stuck
from placement import Placement
from reader import read_input
from store import Store


def main():
    shape, cmds = read_input()
    chip = Chip(shape.pages, shape.slots)
    store = Store()
    place = Placement(chip)
    cleaner = Cleaner(shape, chip, store, place)
    runner = Commands(chip, store, place)
    try:
        for cmd in cmds:
            acts = cleaner.plan()
            words = [len(acts)]
            for act in acts:
                words.extend(act)
            words.extend(runner.run(cmd))
            for v in words:
                host.output(v)
    except Stuck:
        return  # this design found no valid next step: stop here


main()
