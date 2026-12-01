UNSIGNED, SIGNED, RESERVED = "unsigned", "signed", "reserved"


def describe(d):
    if 1 <= d <= 32:
        return UNSIGNED, d
    if 65 <= d <= 96:
        return SIGNED, d - 64
    return RESERVED, d - 128


class BitReader:
    def __init__(self, data):
        self.data = data
        self.pos = 0

    def read(self, w):
        v = 0
        for _ in range(w):
            byte = self.data[self.pos // 8]
            v = (v << 1) | ((byte >> (7 - self.pos % 8)) & 1)
            self.pos += 1
        return v


class BitWriter:
    def __init__(self):
        self.bytes = []
        self.used = 0

    def write(self, v, w):
        for b in range(w):
            if self.used % 8 == 0:
                self.bytes.append(0)
            if (v >> b) & 1:
                self.bytes[-1] |= 1 << (self.used % 8)
            self.used += 1


def to_signed(u, w):
    return u - (1 << w) if (u >> (w - 1)) & 1 else u


def zigzag(d, w):
    mask = (1 << w) - 1
    if (d >> (w - 1)) & 1:
        return ((d << 1) ^ mask) & mask
    return (d << 1) & mask


def main():
    data = [host.input(i) for i in range(host.input_len())]
    f = data[0]
    fields = [describe(d) for d in data[1:1 + f]]
    r = data[1 + f]
    stream = data[2 + f:]
    width = sum(w for _, w in fields)

    if len(stream) * 8 < r * width:
        host.output(0xFFFFFFFF)
        host.output(len(stream) * 8 // width)
        return

    reader = BitReader(stream)
    records = [[reader.read(w) for _, w in fields] for _ in range(r)]

    for i, rec in enumerate(records):
        for j, (kind, _) in enumerate(fields):
            if kind == RESERVED and rec[j] != 0:
                host.output(0xFFFFFFFE)
                host.output(i)
                host.output(j)
                return

    if r > 0:
        for j, (kind, w) in enumerate(fields):
            if kind == RESERVED:
                continue
            column = [rec[j] for rec in records]
            if kind == SIGNED:
                column = [to_signed(u, w) for u in column]
            host.output(min(column) & 0xFFFFFFFF)
            host.output(max(column) & 0xFFFFFFFF)

    writer = BitWriter()
    for i, rec in enumerate(records):
        for j in reversed(range(f)):
            kind, w = fields[j]
            if kind == RESERVED:
                continue
            prev = records[i - 1][j] if i > 0 else 0
            d = (rec[j] - prev) % (1 << w)
            z = zigzag(d, w) if kind == SIGNED else d
            writer.write(z, w)
    for b in writer.bytes:
        host.output(b)
    host.output(len(writer.bytes))


main()
