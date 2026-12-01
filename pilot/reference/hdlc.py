FLAG = 0x7E
ESC = 0x7D


def crc16(data):
    crc = 0xFFFF
    for b in data:
        crc ^= b << 8
        for _ in range(8):
            if crc & 0x8000:
                crc = ((crc << 1) ^ 0x1021) & 0xFFFF
            else:
                crc = (crc << 1) & 0xFFFF
    return crc


class Station:
    def __init__(self):
        self.connected = False
        self.expected = 0
        self.bytes = 0


class Decoder:
    def __init__(self):
        self.stations = [Station() for _ in range(8)]
        self.delivered = 0

    def i_frame(self, addr, ctrl, payload):
        st = self.stations[addr]
        if not st.connected:
            return [7]
        ns = (ctrl >> 1) & 7
        if ns != st.expected:
            return [5, st.expected]
        st.expected = (ns + 1) % 8
        st.bytes += len(payload)
        self.delivered += 1
        return [0, addr, len(payload), sum(payload)]

    def s_frame(self, addr):
        st = self.stations[addr]
        if not st.connected:
            return [7]
        return [0, addr, st.expected]

    def u_frame(self, addr, ctrl):
        st = self.stations[addr]
        u = ctrl & 0xEF
        if u == 0x2F:
            st.connected = True
            st.expected = 0
            st.bytes = 0
            return [0, addr]
        if u == 0x43:
            if not st.connected:
                return [7]
            st.connected = False
            return [0, addr, st.bytes]
        return [8]

    def frame(self, content, bad_escape):
        if bad_escape:
            return [2]
        if len(content) > 32:
            return [4]
        if len(content) < 4:
            return [1]
        body = content[:-2]
        fcs = (content[-2] << 8) | content[-1]
        crc = crc16(body)
        if crc != fcs:
            return [3, crc]
        addr, ctrl, payload = body[0], body[1], body[2:]
        if addr >= 8:
            return [6]
        if ctrl & 1 == 0:
            return self.i_frame(addr, ctrl, payload)
        if payload:
            return [8]
        if ctrl & 3 == 1:
            return self.s_frame(addr)
        return self.u_frame(addr, ctrl)


def main():
    data = [host.input(i) for i in range(host.input_len())]
    dec = Decoder()
    started = False
    escaped = False
    content = []
    for b in data:
        if not started:
            started = b == FLAG
        elif b == FLAG:
            if escaped or content:
                for v in dec.frame(content, escaped):
                    host.output(v)
            content = []
            escaped = False
        elif escaped:
            content.append(b ^ 0x20)
            escaped = False
        elif b == ESC:
            escaped = True
        else:
            content.append(b)
    host.output(dec.delivered)
    host.output(1 if (escaped or content) else 0)
    for addr, st in enumerate(dec.stations):
        if st.connected:
            host.output(addr)
            host.output(st.bytes)


main()
