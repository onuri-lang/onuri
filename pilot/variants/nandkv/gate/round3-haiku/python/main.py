from reader import read_words, read_header, parse_commands, PUT, DEL, GET, SNAP, FREE, READ
from chip import Chip, VALUE, DELETE, NONE_ADDR
from store import Store
from planner import make_room
from writer import Writer


def main():
    words = read_words()
    P, S, W, M = read_header(words)
    chip = Chip(P, S, W, M)
    store = Store()
    writer = Writer()
    for num, op, a, b in parse_commands(words):
        if op == PUT:
            actions = make_room(chip, store)
            addr = chip.pick_write_address()
            writer.emit(actions, addr)
            chip.write(addr, (VALUE, a, b, num))
            store.put(a, b, num)
        elif op == DEL:
            if a in store.current:
                actions = make_room(chip, store)
                addr = chip.pick_write_address()
                writer.emit(actions, addr)
                chip.write(addr, (DELETE, a, None, num))
            else:
                writer.emit([], NONE_ADDR)
            store.delete(a)
        elif op == GET:
            cur = store.current.get(a)
            addr = NONE_ADDR if cur is None else chip.find(VALUE, a, cur[1])
            writer.emit([], addr)
        elif op == SNAP:
            store.snapshot()
            writer.emit([])
        elif op == FREE:
            store.free(a)
            writer.emit([])
        elif op == READ:
            entry = store.snaps[a].get(b)
            addr = NONE_ADDR if entry is None else chip.find(VALUE, b, entry[1])
            writer.emit([], addr)
    writer.flush()


main()
