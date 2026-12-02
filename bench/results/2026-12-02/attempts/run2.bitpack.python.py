import host


def main():
    n = host.input_len()
    vals = [host.input(i) for i in range(n)]
    pos = 0
    f = vals[pos]
    pos += 1
    descs = vals[pos:pos + f]
    pos += f
    r = vals[pos]
    pos += 1
    stream = vals[pos:]

    kinds = []  # 0 unsigned, 1 signed, 2 reserved
    widths = []
    for d in descs:
        if 1 <= d <= 32:
            kinds.append(0)
            widths.append(d)
        elif 65 <= d <= 96:
            kinds.append(1)
            widths.append(d - 64)
        else:
            kinds.append(2)
            widths.append(d - 128)
    W = sum(widths)

    nbits = len(stream) * 8
    if nbits < r * W:
        host.output(4294967295)
        host.output(nbits // W if W > 0 else 0)
        return

    bitpos = [0]

    def readbits(w):
        v = 0
        for _ in range(w):
            p = bitpos[0]
            b = (stream[p >> 3] >> (7 - (p & 7))) & 1
            v = (v << 1) | b
            bitpos[0] = p + 1
        return v

    records = []
    for ri in range(r):
        rec = []
        for fi in range(f):
            u = readbits(widths[fi])
            if kinds[fi] == 2 and u != 0:
                host.output(4294967294)
                host.output(ri)
                host.output(fi)
                return
            rec.append(u)
        records.append(rec)

    def sval(u, w):
        if u >> (w - 1):
            return u - (1 << w)
        return u

    if r > 0:
        for fi in range(f):
            if kinds[fi] == 2:
                continue
            w = widths[fi]
            if kinds[fi] == 1:
                vs = [sval(rec[fi], w) for rec in records]
            else:
                vs = [rec[fi] for rec in records]
            host.output(min(vs) & 0xFFFFFFFF)
            host.output(max(vs) & 0xFFFFFFFF)

    out_bits = []
    prev = [0] * f
    for rec in records:
        for fi in range(f - 1, -1, -1):
            if kinds[fi] == 2:
                continue
            w = widths[fi]
            mask = (1 << w) - 1
            u = rec[fi]
            d = (u - prev[fi]) & mask
            if kinds[fi] == 1:
                if (d >> (w - 1)) & 1:
                    z = ((d * 2) ^ mask) & mask
                else:
                    z = (d * 2) & mask
            else:
                z = d
            for k in range(w):
                out_bits.append((z >> k) & 1)
        for fi in range(f):
            prev[fi] = rec[fi]

    nbytes = (len(out_bits) + 7) // 8
    for bi in range(nbytes):
        v = 0
        for k in range(8):
            idx = bi * 8 + k
            if idx < len(out_bits) and out_bits[idx]:
                v |= 1 << k
        host.output(v)
    host.output(nbytes)


main()
