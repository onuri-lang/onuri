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

    def process(content, bad):
        nonlocal delivered
        if bad:
            host.output(2)
            return
        if len(content) > 32:
            host.output(4)
            return
        if len(content) < 4:
            host.output(1)
            return
        body = content[:-2]
        fcs = (content[-2] << 8) | content[-1]
        c = crc16(body)
        if c != fcs:
            host.output(3)
            host.output(c)
            return
        addr = body[0]
        if addr >= 8:
            host.output(6)
            return
        ctrl = body[1]
        payload = body[2:]
        if ctrl & 1 == 0:
            ns = (ctrl >> 1) & 7
            if not connected[addr]:
                host.output(7)
            elif ns != expected[addr]:
                host.output(5)
                host.output(expected[addr])
            else:
                host.output(0)
                host.output(addr)
                host.output(len(payload))
                host.output(sum(payload))
                expected[addr] = (ns + 1) % 8
                count[addr] += len(payload)
                delivered += 1
            return
        if len(payload) != 0:
            host.output(8)
            return
        if ctrl & 3 == 1:
            if not connected[addr]:
                host.output(7)
            else:
                host.output(0)
                host.output(addr)
                host.output(expected[addr])
            return
        u = ctrl & 0xEF
        if u == 0x2F:
            connected[addr] = True
            expected[addr] = 0
            count[addr] = 0
            host.output(0)
            host.output(addr)
        elif u == 0x43:
            if not connected[addr]:
                host.output(7)
            else:
                host.output(0)
                host.output(addr)
                host.output(count[addr])
                connected[addr] = False
        else:
            host.output(8)

    started = False
    content = []
    raw = 0
    esc = False
    for b in data:
        if b == 0x7E:
            if started and raw > 0:
                process(content, esc)
            started = True
            content = []
            raw = 0
            esc = False
        elif started:
            raw += 1
            if esc:
                content.append(b ^ 0x20)
                esc = False
            elif b == 0x7D:
                esc = True
            else:
                content.append(b)

    incomplete = 1 if (started and raw > 0) else 0
    host.output(delivered)
    host.output(incomplete)
    for a in range(8):
        if connected[a]:
            host.output(a)
            host.output(count[a])


main()
