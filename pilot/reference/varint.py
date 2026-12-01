def decode(msg, pos):
    v = 0
    shift = 0
    while True:
        b = msg[pos]
        pos += 1
        v |= (b & 127) << shift
        if b < 128:
            return v, pos
        shift += 7


def main():
    msg = [host.input(i) for i in range(host.input_len())]
    pos = 0
    count = 0
    while pos < len(msg):
        v, pos = decode(msg, pos)
        host.output(v)
        count += 1
    host.output(count)


main()
