import host


def decode(pos):
    value = 0
    shift = 0
    while True:
        b = host.input(pos)
        pos += 1
        value |= (b & 127) << shift
        shift += 7
        if b < 128:
            return value & 0xFFFFFFFF, pos


def main():
    n = host.input_len()
    pos = 0
    count = 0
    while pos < n:
        v, pos = decode(pos)
        host.output(v)
        count += 1
    host.output(count)


main()
