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
    total = host.input_len()
    vals = [host.input(i) for i in range(total)]
    pos = 0
    n = vals[pos]; pos += 1
    lengths = vals[pos:pos + n]; pos += n
    count = vals[pos]; pos += 1
    stream = vals[pos:]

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

    bits = []
    for b in stream:
        for k in range(7, -1, -1):
            bits.append((b >> k) & 1)
    nbits = len(bits)

    bp = 0
    decoded = []
    for _ in range(count):
        cur = 0
        clen = 0
        while True:
            if bp >= nbits:
                host.output(3)
                return
            cur = (cur << 1) | bits[bp]
            bp += 1
            clen += 1
            if (clen, cur) in table:
                s = table[(clen, cur)]
                host.output(s)
                decoded.append(s)
                break
            ok = False
            for s in range(n):
                l = lengths[s]
                if l > clen and (codes[s] >> (l - clen)) == cur:
                    ok = True
                    break
            if not ok:
                host.output(2)
                return

    host.output(0)
    host.output(nbits - bp)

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
        nid = 16
        while len(nodes) > 1:
            nodes.sort(key=lambda x: (x[0], x[1]))
            a = nodes.pop(0)
            b = nodes.pop(0)
            for s in a[2]:
                newlen[s] += 1
            for s in b[2]:
                newlen[s] += 1
            nodes.append((a[0] + b[0], nid, a[2] + b[2]))
            nid += 1
    for l in newlen:
        host.output(l)
    host.output(sum(freq[s] * newlen[s] for s in range(n)))

    newcodes = canonical(newlen)
    outbits = []
    for s in decoded:
        l = newlen[s]
        c = newcodes[s]
        for k in range(l - 1, -1, -1):
            outbits.append((c >> k) & 1)
    nbytes = 0
    for i in range(0, len(outbits), 8):
        chunk = outbits[i:i + 8]
        v = 0
        for j in range(8):
            v = (v << 1) | (chunk[j] if j < len(chunk) else 0)
        host.output(v)
        nbytes += 1
    host.output(nbytes)


main()
