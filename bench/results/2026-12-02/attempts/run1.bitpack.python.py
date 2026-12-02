import host


def main():
    n = host.input_len()
    a = [host.input(i) for i in range(n)]
    pos = 0
    f = a[pos]
    pos += 1
    descs = a[pos:pos + f]
    pos += f
    r = a[pos]
    pos += 1
    stream = a[pos:]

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

    bitpos = 0

    def read_bits(w):
        nonlocal bitpos
        v = 0
        for _ in range(w):
            byte = stream[bitpos >> 3]
            bit = (byte >> (7 - (bitpos & 7))) & 1
            v = (v << 1) | bit
            bitpos += 1
        return v

    records = []
    for ri in range(r):
        rec = []
        for fi in range(f):
            rec.append(read_bits(widths[fi]))
        records.append(rec)

    for ri in range(r):
        for fi in range(f):
            if kinds[fi] == 2 and records[ri][fi] != 0:
                host.output(4294967294)
                host.output(ri)
                host.output(fi)
                return

    def signed_val(u, w):
        if u >> (w - 1) & 1:
            return u - (1 << w)
        return u

    if r > 0:
        for fi in range(f):
            if kinds[fi] == 2:
                continue
            w = widths[fi]
            if kinds[fi] == 1:
                vals = [signed_val(rec[fi], w) for rec in records]
            else:
                vals = [rec[fi] for rec in records]
            host.output(min(vals) & 0xFFFFFFFF)
            host.output(max(vals) & 0xFFFFFFFF)

    out_bits = []
    prev = [0] * f
    for rec in records:
        zs = [0] * f
        for fi in range(f):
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
            zs[fi] = z
        for fi in range(f - 1, -1, -1):
            if kinds[fi] == 2:
                continue
            w = widths[fi]
            z = zs[fi]
            for b in range(w):
                out_bits.append((z >> b) & 1)

    out_bytes = []
    for i in range(0, len(out_bits), 8):
        v = 0
        for j, bit in enumerate(out_bits[i:i + 8]):
            v |= bit << j
        out_bytes.append(v)
    for v in out_bytes:
        host.output(v)
    host.output(len(out_bytes))


main()
