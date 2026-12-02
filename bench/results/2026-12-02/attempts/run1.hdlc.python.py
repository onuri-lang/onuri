import host


def crc16(data):
    crc = 0xFFFF
    for b in data:
        crc ^= (b << 8)
        for _ in range(8):
            if crc & 0x8000:
                crc = ((crc << 1) ^ 0x1021) & 0xFFFF
            else:
                crc = (crc << 1) & 0xFFFF
    return crc


def main():
    n = host.input_len()
    data = [host.input(i) for i in range(n)]

    connected = [False] * 8
    expected = [0] * 8
    count = [0] * 8
    delivered = 0

    def out(v):
        host.output(v)

    def process(content, bad):
        nonlocal delivered
        if bad:
            out(2)
            return
        if len(content) > 32:
            out(4)
            return
        if len(content) < 4:
            out(1)
            return
        body = content[:-2]
        fcs = (content[-2] << 8) | content[-1]
        c = crc16(body)
        if c != fcs:
            out(3)
            out(c)
            return
        addr = body[0]
        ctrl = body[1]
        payload = body[2:]
        if addr >= 8:
            out(6)
            return
        if ctrl & 1 == 0:
            ns = (ctrl >> 1) & 7
            if not connected[addr]:
                out(7)
                return
            if ns != expected[addr]:
                out(5)
                out(expected[addr])
                return
            out(0)
            out(addr)
            out(len(payload))
            out(sum(payload))
            expected[addr] = (ns + 1) % 8
            count[addr] += len(payload)
            delivered += 1
            return
        if len(payload) != 0:
            out(8)
            return
        if ctrl & 3 == 1:
            if not connected[addr]:
                out(7)
                return
            out(0)
            out(addr)
            out(expected[addr])
            return
        u = ctrl & 0xEF
        if u == 0x2F:
            connected[addr] = True
            expected[addr] = 0
            count[addr] = 0
            out(0)
            out(addr)
        elif u == 0x43:
            if not connected[addr]:
                out(7)
                return
            out(0)
            out(addr)
            out(count[addr])
            connected[addr] = False
        else:
            out(8)

    seen_flag = False
    raw_count = 0
    content = []
    esc = False
    bad = False
    for b in data:
        if b == 0x7E:
            if seen_flag and raw_count > 0:
                if esc:
                    bad = True
                process(content, bad)
            seen_flag = True
            raw_count = 0
            content = []
            esc = False
            bad = False
            continue
        if not seen_flag:
            continue
        raw_count += 1
        if esc:
            content.append(b ^ 0x20)
            esc = False
        elif b == 0x7D:
            esc = True
        else:
            content.append(b)

    incomplete = 1 if (seen_flag and raw_count > 0) else 0
    out(delivered)
    out(incomplete)
    for a in range(8):
        if connected[a]:
            out(a)
            out(count[a])


main()
