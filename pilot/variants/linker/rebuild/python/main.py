# linker: assembles the object files of the input, links them, and outputs the image and the
# map of global symbols, or the errors.

import host

from errors import TOO_BIG, Stop
from layout import Layout
from reader import read
from symbols import symbol_errors

MAX_IMAGE = 160


def fail(errors):
    host.output(len(errors))
    for code, value in errors:
        host.output(code)
        host.output(value)


def main():
    words = [host.input(i) for i in range(host.input_len())]
    try:
        base, objs, table = read(words)
    except Stop as s:
        fail([(s.code, s.pos)])
        return
    errors = symbol_errors(objs, table)
    if errors:
        fail(errors)
        return
    lay = Layout(base, objs, table)
    if lay.size() > MAX_IMAGE:
        fail([(TOO_BIG, lay.size())])
        return
    image, errors = lay.image()
    if errors:
        fail(errors)
        return
    host.output(0)
    host.output(len(image))
    for w in image:
        host.output(w)
    for a in lay.first + [lay.end]:
        host.output(a)
    m = lay.symbol_map()
    host.output(len(m))
    for a, sym in m:
        host.output(sym)
        host.output(a)


main()
