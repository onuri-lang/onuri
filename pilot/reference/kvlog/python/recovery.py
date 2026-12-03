# Recovery: rebuilding the store from the device's bytes alone.

from bytesio import crc32, get_u16, get_u32
from device import SEG
from errors import CORRUPT, Failed
from store import COMMIT, HEADER, PUT, Rec, Store, record_size
from superblock import read_slot


def header_seq(mem, num):
    """The segment sequence of a valid header, or None."""
    b = mem[num * SEG:num * SEG + HEADER]
    if b[0] != 0x53 or b[1] != 0x47 or get_u16(b, 2) != num:
        return None
    if crc32(b[0:8]) != get_u32(b, 8):
        return None
    return get_u32(b, 4)


def scan(seg_bytes):
    """The valid records of a segment's log as Recs (offset set), and where it ends cleanly
    (None if it ends torn)."""
    clean_from = len(seg_bytes.rstrip(b"\xff"))
    recs = []
    p = HEADER
    while True:
        if p >= clean_from:
            return recs, p
        kind = seg_bytes[p]
        if not 1 <= kind <= 3 or p + 2 > SEG:
            return recs, None
        length = seg_bytes[p + 1]
        if length > 32 or (length and kind != PUT):
            return recs, None
        size = record_size(length)
        if p + size > SEG:
            return recs, None
        if crc32(seg_bytes[p:p + size - 4]) != get_u32(seg_bytes, p + size - 4):
            return recs, None
        r = Rec(kind, length, get_u16(seg_bytes, p + 2), get_u32(seg_bytes, p + 4),
                get_u32(seg_bytes, p + 8), counted=False)
        r.off = p
        recs.append(r)
        p += size


def mark_counted(recs):
    """Step 4: which PUT and DEL records count."""
    pending = {}  # batch number -> its PUT/DEL records so far
    for r in recs:
        if r.kind != COMMIT:
            if r.batch == 0:
                r.counted = True
            else:
                pending.setdefault(r.batch, []).append(r)
        else:
            before = pending.get(r.batch, [])
            if r.batch != 0 and len(before) == r.key:
                for x in before:
                    x.counted = True


def recover(dev):
    """Returns (store, outputs); raises Failed(CORRUPT) or Crash."""
    mem = dev.mem
    n = dev.n
    best = None
    for slot in (0, 1):
        s = read_slot(mem, n, slot * 256)
        if s is not None and (best is None or s[1] > best[1]):
            best = s
    if best is None:
        raise Failed(CORRUPT)
    cap, gen = best

    erased = 0
    for num in range(1, n):
        if header_seq(mem, num) is None and mem[num * SEG:(num + 1) * SEG].count(0xFF) != SEG:
            dev.erase(num)
            erased += 1

    store = Store(dev, cap, gen)
    max_rec = 0
    max_seg = 0
    max_batch = 0
    counted = dropped = 0
    top = None  # (segment sequence, segment, clean end)
    best_entry = {}  # key -> (seq, segment sequence, Rec)
    for seg in store.segs[1:]:
        seq = header_seq(mem, seg.num)
        if seq is None:
            continue
        store.use(seg, seq)
        recs, end = scan(bytes(mem[seg.num * SEG:(seg.num + 1) * SEG]))
        mark_counted(recs)
        for r in recs:
            r.seg = seg.num
            max_rec = max(max_rec, r.seq)
            max_batch = max(max_batch, r.batch)
            if r.kind == COMMIT:
                continue
            if r.counted:
                counted += 1
                store.count(r)
                k = (r.seq, seq)
                cur = best_entry.get(r.key)
                if cur is None or k > cur[0]:
                    best_entry[r.key] = (k, r)
            else:
                dropped += 1
        seg.records = recs
        seg.wp = end if end is not None else SEG
        max_seg = max(max_seg, seq)
        if top is None or seq > top[0]:
            top = (seq, seg, end)

    for _, r in best_entry.values():
        store.set_entry(r)
    store.rec_seq = max_rec + 1
    store.seg_seq = max_seg + 1
    store.batch = max_batch + 1 if max_batch < 65535 else 1
    if top is not None and top[2] is not None:
        store.active = top[1]
    store.dirty = set(range(1, n))
    return store, [store.in_use, counted, dropped, erased]
