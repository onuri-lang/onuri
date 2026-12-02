import heapq


def canonical(lengths):
    maxl = max(lengths) if lengths else 0
    bl = [0] * (maxl + 2)
    for l in lengths:
        if l > 0:
            bl[l] += 1
    bl[0] = 0
    nxt = [0] * (maxl + 2)
    code = 0
    for l in range(1, maxl + 1):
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

    def is_prefix(blen, bits):
        for s in range(n):
            l = lengths[s]
            if l >= blen and (codes[s] >> (l - blen)) == bits:
                return True
        return False

    nbits = len(stream) * 8
    bitpos = 0
    decoded = []
    for _ in range(count):
        cur = 0
        clen = 0
        while True:
            if bitpos >= nbits:
                host.output(3)
                return
            b = (stream[bitpos >> 3] >> (7 - (bitpos & 7))) & 1
            bitpos += 1
            cur = (cur << 1) | b
            clen += 1
            if (clen, cur) in table:
                s = table[(clen, cur)]
                host.output(s)
                decoded.append(s)
                break
            if not is_prefix(clen, cur):
                host.output(2)
                return
    host.output(0)
    host.output(nbits - bitpos)

    freq = [0] * n
    for s in decoded:
        freq[s] += 1
    newlen = [0] * n
    syms = [s for s in range(n) if freq[s] > 0]
    if len(syms) == 1:
        newlen[syms[0]] = 1
    elif len(syms) > 1:
        heap = [(freq[s], s) for s in syms]
        heapq.heapify(heap)
        parent = {}
        nid = 16
        while len(heap) > 1:
            w1, a = heapq.heappop(heap)
            w2, b = heapq.heappop(heap)
            parent[a] = nid
            parent[b] = nid
            heapq.heappush(heap, (w1 + w2, nid))
            nid += 1
        for s in syms:
            d = 0
            x = s
            while x in parent:
                x = parent[x]
                d += 1
            newlen[s] = d
    for l in newlen:
        host.output(l)
    host.output(sum(freq[s] * newlen[s] for s in range(n)))

    ncodes = canonical(newlen)
    bits = []
    for s in decoded:
        l = newlen[s]
        c = ncodes[s]
        for i in range(l - 1, -1, -1):
            bits.append((c >> i) & 1)
    out = []
    for i in range(0, len(bits), 8):
        chunk = bits[i:i + 8]
        v = 0
        for j in range(8):
            v = (v << 1) | (chunk[j] if j < len(chunk) else 0)
        out.append(v)
    for v in out:
        host.output(v)
    host.output(len(out))


main()
