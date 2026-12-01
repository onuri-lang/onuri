class Stop(Exception):
    def __init__(self, status):
        self.status = status


def canonical(lens):
    """Canonical codes (DEFLATE order) for the lengths; 0 means no code."""
    longest = max(lens, default=0)
    bl = [0] * (longest + 1)
    for l in lens:
        if l > 0:
            bl[l] += 1
    bl[0] = 0
    nxt = [0] * (longest + 1)
    code = 0
    for l in range(1, longest + 1):
        code = (code + bl[l - 1]) * 2
        nxt[l] = code
    codes = []
    for l in lens:
        if l > 0:
            codes.append(nxt[l])
            nxt[l] += 1
        else:
            codes.append(0)
    return codes


class BitReader:
    def __init__(self, data):
        self.data = data
        self.pos = 0

    def total(self):
        return len(self.data) * 8

    def read(self):
        if self.pos >= self.total():
            raise Stop(3)
        byte = self.data[self.pos // 8]
        bit = (byte >> (7 - self.pos % 8)) & 1
        self.pos += 1
        return bit


class BitWriter:
    def __init__(self):
        self.bytes = []
        self.used = 0

    def write(self, code, length):
        for j in range(length - 1, -1, -1):
            if self.used % 8 == 0:
                self.bytes.append(0)
            if (code >> j) & 1:
                self.bytes[-1] |= 1 << (7 - self.used % 8)
            self.used += 1


def decode_one(reader, lens, codes):
    code = 0
    k = 0
    while True:
        code = code * 2 + reader.read()
        k += 1
        for s, l in enumerate(lens):
            if l == k and codes[s] == code:
                return s
        if not any(l > k and codes[s] >> (l - k) == code for s, l in enumerate(lens)):
            raise Stop(2)


def huffman_lengths(freq):
    n = len(freq)
    lens = [0] * n
    nodes = [(f, s) for s, f in enumerate(freq) if f > 0]
    if not nodes:
        return lens
    if len(nodes) == 1:
        lens[nodes[0][1]] = 1
        return lens
    parent = {}
    next_id = 16
    while len(nodes) > 1:
        nodes.sort()
        a = nodes.pop(0)
        b = nodes.pop(0)
        parent[a[1]] = next_id
        parent[b[1]] = next_id
        nodes.append((a[0] + b[0], next_id))
        next_id += 1
    for s in range(n):
        if freq[s] > 0:
            depth, v = 0, s
            while v in parent:
                v = parent[v]
                depth += 1
            lens[s] = depth
    return lens


def main():
    data = [host.input(i) for i in range(host.input_len())]
    n = data[0]
    lens = data[1:1 + n]
    count = data[1 + n]
    stream = data[2 + n:]

    kraft = sum(1 << (7 - l) for l in lens if l > 0)
    if kraft > 128:
        host.output(1)
        return
    if kraft == 0 and count > 0:
        host.output(4)
        return

    codes = canonical(lens)
    reader = BitReader(stream)
    decoded = []
    try:
        for _ in range(count):
            s = decode_one(reader, lens, codes)
            host.output(s)
            decoded.append(s)
    except Stop as e:
        host.output(e.status)
        return
    host.output(0)
    host.output(reader.total() - reader.pos)

    freq = [0] * n
    for s in decoded:
        freq[s] += 1
    new = huffman_lengths(freq)
    for l in new:
        host.output(l)
    host.output(sum(f * l for f, l in zip(freq, new)))

    new_codes = canonical(new)
    writer = BitWriter()
    for s in decoded:
        writer.write(new_codes[s], new[s])
    for b in writer.bytes:
        host.output(b)
    host.output(len(writer.bytes))


main()
