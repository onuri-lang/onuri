def main():
    n = host.input_len()
    vals = [host.input(i) for i in range(n)]
    pos = 0
    f = vals[pos]; pos += 1
    kinds = []
    widths = []
    for _ in range(f):
        d = vals[pos]; pos += 1
        if 1 <= d <= 32:
            kinds.append(0); widths.append(d)
        elif 65 <= d <= 96:
            kinds.append(1); widths.append(d - 64)
        else:
            kinds.append(2); widths.append(d - 128)
    r = vals[pos]; pos += 1
    stream = vals[pos:]
    W = sum(widths)
    total_bits = len(stream) * 8
    if total_bits < r * W:
        host.output(4294967295)
        host.output(total_bits // W)
        return

    bitpos = 0

    def read_bits(w):
        nonlocal bitpos
        v = 0
        for _ in range(w):
            b = (stream[bitpos >> 3] >> (7 - (bitpos & 7))) & 1
            v = (v << 1) | b
            bitpos += 1
        return v

    records = []
    for ri in range(r):
        rec = []
        for fi in range(f):
            u = read_bits(widths[fi])
            if kinds[fi] == 2 and u != 0:
                host.output(4294967294)
                host.output(ri)
                host.output(fi)
                return
            rec.append(u)
        records.append(rec)

    if r > 0:
        for fi in range(f):
            if kinds[fi] == 2:
                continue
            w = widths[fi]
            if kinds[fi] == 1:
                vs = []
                for rec in records:
                    u = rec[fi]
                    if u >> (w - 1):
                        u -= (1 << w)
                    vs.append(u)
            else:
                vs = [rec[fi] for rec in records]
            host.output(min(vs) & 0xFFFFFFFF)
            host.output(max(vs) & 0xFFFFFFFF)

    out_bytes = []
    cur = 0
    nbits = 0
    prev = [0] * f
    for rec in records:
        for fi in range(f - 1, -1, -1):
            if kinds[fi] == 2:
                continue
            w = widths[fi]
            mask = (1 << w) - 1
            u = rec[fi]
            d = (u - prev[fi]) & mask
            prev[fi] = u
            if kinds[fi] == 1:
                if (d >> (w - 1)) & 1:
                    z = ((d * 2) ^ mask) & mask
                else:
                    z = (d * 2) & mask
            else:
                z = d
            for k in range(w):
                b = (z >> k) & 1
                cur |= b << nbits
                nbits += 1
                if nbits == 8:
                    out_bytes.append(cur)
                    cur = 0
                    nbits = 0
    if nbits > 0:
        out_bytes.append(cur)
    for b in out_bytes:
        host.output(b)
    host.output(len(out_bytes))


main()
