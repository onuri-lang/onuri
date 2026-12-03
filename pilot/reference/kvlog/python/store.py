# The store in memory: segments, records, entries, and appending to the log.

import bisect

from bytesio import u16, u32, with_crc
from device import SEG

PUT = 1
DEL = 2
COMMIT = 3

HEADER = 12


def record_size(length):
    return 16 + 4 * ((length + 3) // 4)


def value_bytes(length, w):
    wb = u32(w)
    return bytes(wb[i & 3] for i in range(length))


def encode(kind, length, batch, key, seq, w=0):
    """The bytes of a record; the value of a PUT is made from `w`."""
    body = bytearray((kind, length)) + u16(batch) + u32(key) + u32(seq)
    if length:
        body += value_bytes(length, w)
        body += bytes(-length & 3)
    return with_crc(body)


class Rec:
    __slots__ = ("seg", "off", "kind", "length", "batch", "key", "seq", "size", "counted")

    def __init__(self, kind, length, batch, key, seq, counted=True):
        self.seg = None
        self.off = 0
        self.kind = kind
        self.length = length
        self.batch = batch
        self.key = key
        self.seq = seq
        self.size = record_size(length)
        self.counted = counted


class Segment:
    def __init__(self, num):
        self.num = num
        self.in_use = False
        self.seq = 0
        self.wp = HEADER
        self.records = []
        self.stats = (0, False)  # live bytes, has a dead record (valid unless dirty)

    def clear(self):
        self.in_use = False
        self.seq = 0
        self.wp = HEADER
        self.records = []


class Store:
    def __init__(self, dev, cap, gen):
        self.dev = dev
        self.cap = cap
        self.gen = gen
        self.segs = [Segment(i) for i in range(dev.n)]
        self.in_use = 0
        self.active = None
        self.rec_seq = 1
        self.seg_seq = 1
        self.batch = 1
        self.compactions = 0
        self.entries = {}  # key -> Rec
        self.live = []  # sorted live keys
        self.tombstones = 0
        self.keysegs = {}  # key -> {segment number: counted PUT/DEL records there}
        self.dirty = set()  # segment numbers whose stats must be recomputed

    # --- segments ---

    def free_count(self):
        return self.dev.n - 1 - self.in_use

    def use(self, seg, seq):
        seg.in_use = True
        seg.seq = seq
        seg.wp = HEADER
        seg.records = []
        self.in_use += 1
        self.dirty.add(seg.num)

    def open_segment(self):
        seg = next(s for s in self.segs[1:] if not s.in_use)
        seq = self.seg_seq
        self.dev.write(seg.num * SEG, with_crc(b"SG" + u16(seg.num) + u32(seq)))
        self.seg_seq += 1
        self.use(seg, seq)
        self.active = seg

    def fits_active(self, size):
        return self.active is not None and self.active.wp + size <= SEG

    def append(self, data, rec):
        """Writes the record's bytes at the write pointer, opening a segment if needed."""
        if not self.fits_active(rec.size):
            self.open_segment()
        seg = self.active
        self.dev.write(seg.num * SEG + seg.wp, data)
        rec.seg = seg.num
        rec.off = seg.wp
        seg.wp += rec.size
        seg.records.append(rec)
        self.dirty.add(seg.num)
        if rec.counted and rec.kind != COMMIT:
            self.count(rec)

    def new_record(self, kind, length, key, w=0, batch=0):
        """Appends a new record with the next record sequence."""
        rec = Rec(kind, length, batch, key, self.rec_seq)
        self.rec_seq += 1
        self.append(encode(kind, length, batch, key, rec.seq, w), rec)
        return rec

    def release(self, seg):
        """Forgets an erased segment's records."""
        for r in seg.records:
            if r.counted and r.kind != COMMIT:
                self.uncount(r)
        seg.clear()
        self.in_use -= 1
        if self.active is seg:
            self.active = None

    # --- counted records per key (for tombstones that still hide something) ---

    def _touch(self, key):
        e = self.entries.get(key)
        if e is not None:
            self.dirty.add(e.seg)

    def count(self, rec):
        d = self.keysegs.get(rec.key)
        if d is None:
            d = self.keysegs[rec.key] = {}
        d[rec.seg] = d.get(rec.seg, 0) + 1
        self._touch(rec.key)

    def uncount(self, rec):
        d = self.keysegs[rec.key]
        c = d[rec.seg] - 1
        if c:
            d[rec.seg] = c
        else:
            del d[rec.seg]
            if not d:
                del self.keysegs[rec.key]
        self._touch(rec.key)

    def elsewhere(self, key, segnum):
        """Whether a segment other than `segnum` holds a counted record of the key."""
        d = self.keysegs.get(key)
        if not d:
            return False
        return len(d) > 1 or segnum not in d

    # --- entries ---

    def is_live(self, key):
        e = self.entries.get(key)
        return e is not None and e.kind == PUT

    def set_entry(self, rec):
        old = self.entries.get(rec.key)
        if old is not None:
            self.dirty.add(old.seg)
            if old.kind == PUT:
                if rec.kind != PUT:
                    self._unlive(rec.key)
            else:
                self.tombstones -= 1
                if rec.kind == PUT:
                    bisect.insort(self.live, rec.key)
        elif rec.kind == PUT:
            bisect.insort(self.live, rec.key)
        if rec.kind != PUT:
            self.tombstones += 1
        self.entries[rec.key] = rec
        self.dirty.add(rec.seg)

    def remove_entry(self, key):
        old = self.entries.pop(key)
        self.dirty.add(old.seg)
        if old.kind == PUT:
            self._unlive(key)
        else:
            self.tombstones -= 1

    def _unlive(self, key):
        i = bisect.bisect_left(self.live, key)
        del self.live[i]
