# CRC-32 (zlib) and little-endian encoding.


def _make_table():
    table = []
    for i in range(256):
        c = i
        for _ in range(8):
            c = (c >> 1) ^ 0xEDB88320 if c & 1 else c >> 1
        table.append(c)
    return table


TABLE = _make_table()


def crc32(data):
    c = 0xFFFFFFFF
    t = TABLE
    for b in data:
        c = t[(c ^ b) & 0xFF] ^ (c >> 8)
    return c ^ 0xFFFFFFFF


def u16(v):
    return bytes((v & 0xFF, (v >> 8) & 0xFF))


def u32(v):
    return (v & 0xFFFFFFFF).to_bytes(4, "little")


def get_u16(b, i):
    return b[i] | (b[i + 1] << 8)


def get_u32(b, i):
    return b[i] | (b[i + 1] << 8) | (b[i + 2] << 16) | (b[i + 3] << 24)


def with_crc(body):
    """The bytes followed by the u32 CRC-32 of them."""
    return bytes(body) + u32(crc32(body))
