"""nandkv: a key-value store with snapshots on a simulated flash chip."""

import host
from chip import Chip, VALUE, DELETE, NO_SLOT
from store import Store
from planner import Planner
from commands import parse_commands
from output import Output

# Free slots kept in reserve when spare actions allow it.
TARGET_FREE = 2


def execute(num, op, args, chip, store, planner):
    """Run one command; return its result word, or None for SNAP and FREE."""
    if op == 1:
        key, _value = args
        page = planner.reserve_slot()
        addr = chip.place(page, (VALUE, key, num))
        store.put(key, num)
        return addr
    if op == 2:
        key = args[0]
        if key not in store.current:
            return NO_SLOT
        page = planner.reserve_slot()
        addr = chip.place(page, (DELETE, key, num))
        store.delete(key)
        return addr
    if op == 3:
        key = args[0]
        if key not in store.current:
            return NO_SLOT
        return chip.find((VALUE, key, store.current[key]))
    if op == 4:
        store.take_snapshot()
        return None
    if op == 5:
        store.free(args[0])
        return None
    # op == 6: READ s key
    sid, key = args
    snap = store.snapshots[sid]
    if key not in snap:
        return NO_SLOT
    return chip.find((VALUE, key, snap[key]))


def main():
    words = [host.input(i) for i in range(host.input_len())]
    pages, slots, wear_gap, max_actions = words[0], words[1], words[2], words[3]
    chip = Chip(pages, slots, wear_gap, max_actions)
    store = Store()
    planner = Planner(chip, store, TARGET_FREE)
    out = Output()
    for num, op, args in parse_commands(words[4:]):
        chip.begin_command()
        planner.make_room()
        result = execute(num, op, args, chip, store, planner)
        out.add(chip.actions, result)
    for w in out.words:
        host.output(w)


main()
