def canonical(lengths):
    maxlen = max(lengths) if lengths else 0
    bl = [0] * (maxlen + 2)
    for l in lengths:
        if l > 0:
            bl[l] += 1
    bl[0] = 0
    nxt = [0] * (maxlen + 2)
    code = 0
    for l in range(1, maxlen + 1):
        code = (code + bl[l - 1]) * 2
        nxt[l] = code
    codes = [None] * len(lengths)
    for s, l in enumerate(lengths):
        if l > 0:
            codes[s] = nxt[l]
            nxt[l] += 1
    return codes


def main():
    total_in = host.input_len()
    data = [host.input(i) for i in range(total_in)]
    pos = 0
    n = data[pos]
    pos += 1
    lengths = data[pos:pos + n]
    pos += n
    count = data[pos]
    pos += 1
    stream = data[pos:]

    K = 0
    for l in lengths:
        if l > 0:
            K += 1 << (7 - l)
    if K > 128:
        host.output(1)
        return
    has_code = any(l > 0 for l in lengths)
    if not has_code and count > 0:
        host.output(4)
        return

    codes = canonical(lengths)
    table = {}
    for s in range(n):
        if lengths[s] > 0:
            table[(lengths[s], codes[s])] = s

    total_bits = len(stream) * 8
    bitpos = 0

    def is_prefix(L, c):
        for s in range(n):
            l = lengths[s]
            if l > L and (codes[s] >> (l - L)) == c:
                return True
        return False

    decoded = []
    for _ in range(count):
        L = 0
        c = 0
        while True:
            if bitpos >= total_bits:
                host.output(3)
                return
            b = (stream[bitpos >> 3] >> (7 - (bitpos & 7))) & 1
            bitpos += 1
            c = (c << 1) | b
            L += 1
            if (L, c) in table:
                sym = table[(L, c)]
                host.output(sym)
                decoded.append(sym)
                break
            if not is_prefix(L, c):
                host.output(2)
                return

    host.output(0)
    host.output(total_bits - bitpos)

    freq = [0] * n
    for s in decoded:
        freq[s] += 1
    newlen = [0] * n
    nodes = []
    for s in range(n):
        if freq[s] > 0:
            nodes.append((freq[s], s, [s]))
    if len(nodes) == 1:
        newlen[nodes[0][1]] = 1
    else:
        next_id = 16
        while len(nodes) > 1:
            nodes.sort(key=lambda t: (t[0], t[1]))
            a = nodes.pop(0)
            b = nodes.pop(0)
            leaves = a[2] + b[2]
            for s in leaves:
                newlen[s] += 1
            nodes.append((a[0] + b[0], next_id, leaves))
            next_id += 1

    for l in newlen:
        host.output(l)
    host.output(sum(freq[s] * newlen[s] for s in range(n)))

    newcodes = canonical(newlen)
    bits = []
    for s in decoded:
        l = newlen[s]
        c = newcodes[s]
        for i in range(l - 1, -1, -1):
            bits.append((c >> i) & 1)
    nbytes = 0
    for i in range(0, len(bits), 8):
        chunk = bits[i:i + 8]
        v = 0
        for j in range(8):
            v = (v << 1) | (chunk[j] if j < len(chunk) else 0)
        host.output(v)
        nbytes += 1
    host.output(nbytes)


main()
