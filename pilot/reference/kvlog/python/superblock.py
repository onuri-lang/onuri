# The superblock: two slots of 16 bytes in segment 0.

from bytesio import crc32, get_u16, get_u32, u16, u32, with_crc

MAGIC = b"KVLG"
VERSION = 2


def superblock_bytes(n, cap, gen):
    return with_crc(MAGIC + bytes((VERSION, n)) + u16(cap) + u32(gen))


def superblock_addr(gen):
    return ((gen - 1) % 2) * 256


def read_slot(mem, n, base):
    """(capacity, generation) of a valid slot, or None."""
    b = mem[base:base + 16]
    if b[0:4] != MAGIC or b[4] != VERSION or b[5] != n:
        return None
    cap = get_u16(b, 6)
    if not 1 <= cap <= 4096 or crc32(b[0:12]) != get_u32(b, 12):
        return None
    return cap, get_u32(b, 8)
