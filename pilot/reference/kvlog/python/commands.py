# The commands: their checks, their effects and their results.

import bisect

from bytesio import crc32
from compaction import compact, make_room, victim
from device import SEG, Device
from errors import (BAD_ARG, CORRUPT, DOWN, FULL, NO_DEVICE, NOSPACE, NOT_FOUND, UP, Failed)
from recovery import recover
from store import COMMIT, DEL, PUT, Store, record_size
from superblock import superblock_addr, superblock_bytes

# The first word of a BATCH sub-operation.
SUB_PUT = 2
SUB_DEL = 3


class Machine:
    def __init__(self):
        self.dev = None
        self.store = None  # None while the store is down

    def crashed(self):
        self.store = None

    def up(self):
        if self.dev is None:
            raise Failed(NO_DEVICE)
        if self.store is None:
            raise Failed(DOWN)
        return self.store

    def run(self, op, args):
        return HANDLERS[op](self, *args)

    # --- 1 FORMAT ---

    def format(self, n, cap):
        if not 4 <= n <= 64 or not 1 <= cap <= 4096:
            raise Failed(BAD_ARG)
        budget = self.dev.budget if self.dev is not None else None
        self.dev = Device(n, budget)
        self.store = None
        st = Store(self.dev, cap, 1)
        self.dev.write(superblock_addr(1), superblock_bytes(n, cap, 1))
        st.open_segment()
        self.store = st
        return ()

    # --- 2 PUT, 3 DEL, 4 GET ---

    def put(self, key, length, w):
        if length > 32:
            raise Failed(BAD_ARG)
        st = self.up()
        if not st.is_live(key) and len(st.live) >= st.cap:
            raise Failed(FULL)
        room_for(st, record_size(length))
        st.set_entry(st.new_record(PUT, length, key, w))
        return ()

    def delete(self, key):
        st = self.up()
        if not st.is_live(key):
            raise Failed(NOT_FOUND)
        room_for(st, record_size(0))
        st.set_entry(st.new_record(DEL, 0, key))
        return ()

    def get(self, key):
        st = self.up()
        if not st.is_live(key):
            raise Failed(NOT_FOUND)
        e = st.entries[key]
        start = e.seg * SEG + e.off + 12
        value = st.dev.mem[start:start + e.length]
        out = [e.length]
        for i in range(0, e.length, 4):
            out.append(int.from_bytes(value[i:i + 4], "little"))
        return out

    # --- 5 BATCH ---

    def batch(self, m, subs, bad):
        if not 1 <= m <= 8:
            raise Failed(BAD_ARG, [0])
        if bad:
            raise Failed(BAD_ARG, [bad])
        st = self.up()
        changed = {}  # key -> live after the sub-operations so far
        live = len(st.live)
        total = record_size(0)
        for i, sub in enumerate(subs, 1):
            key = sub[1]
            was = changed[key] if key in changed else st.is_live(key)
            if sub[0] == SUB_DEL:
                if not was:
                    raise Failed(NOT_FOUND, [i])
                live -= 1
                changed[key] = False
            else:
                if not was:
                    if live >= st.cap:
                        raise Failed(FULL, [i])
                    live += 1
                changed[key] = True
                total += record_size(sub[2])
                continue
            total += record_size(0)
        room_for(st, total)
        if not st.fits_active(total):
            st.open_segment()
        b = st.batch
        for sub in subs:
            if sub[0] == SUB_PUT:
                st.set_entry(st.new_record(PUT, sub[2], sub[1], sub[3], b))
            else:
                st.set_entry(st.new_record(DEL, 0, sub[1], 0, b))
        st.new_record(COMMIT, 0, len(subs), 0, b)
        st.batch = b + 1 if b < 65535 else 1
        return ()

    # --- 6 SCAN, 7 COMPACT, 8 CONFIG ---

    def scan(self, lo, hi):
        if lo > hi:
            raise Failed(BAD_ARG)
        st = self.up()
        i = bisect.bisect_left(st.live, lo)
        j = bisect.bisect_right(st.live, hi)
        out = [j - i]
        for key in st.live[i:min(j, i + 8)]:
            out.append(key)
            out.append(st.entries[key].length)
        return out

    def compact(self):
        st = self.up()
        v = victim(st)
        if v is None:
            return [0]
        num = v.num
        compact(st, v)
        return [num]

    def config(self, cap):
        if not 1 <= cap <= 4096:
            raise Failed(BAD_ARG)
        st = self.up()
        if cap < len(st.live):
            raise Failed(FULL)
        gen = st.gen + 1
        self.dev.write(superblock_addr(gen), superblock_bytes(self.dev.n, cap, gen))
        st.gen = gen
        st.cap = cap
        return ()

    # --- 9 CRASH, 10 RECOVER, 11 POKE, 12 DUMP ---

    def crash(self, b):
        if b == 0:
            raise Failed(BAD_ARG)
        if self.dev is None:
            raise Failed(NO_DEVICE)
        self.dev.budget = b
        return ()

    def recover(self):
        if self.dev is None:
            raise Failed(NO_DEVICE)
        self.store = None
        try:
            self.store, out = recover(self.dev)
        except Failed as f:
            if f.code == CORRUPT:
                self.store = None
            raise
        return out

    def poke(self, a, v):
        if self.dev is None:
            raise Failed(NO_DEVICE)
        if v > 255 or a >= self.dev.size():
            raise Failed(BAD_ARG)
        if self.store is not None:
            raise Failed(UP)
        self.dev.mem[a] = v
        return ()

    def dump(self, a, k):
        if self.dev is None:
            raise Failed(NO_DEVICE)
        if a % 4 or not 1 <= k <= 16 or a + 4 * k > self.dev.size():
            raise Failed(BAD_ARG)
        return [self.dev.word(a + 4 * i) for i in range(k)]

    # --- 13 STAT, 14 GEN ---

    def stat(self):
        st = self.up()
        active = st.active
        return [len(st.live), st.tombstones, st.free_count(),
                active.num if active else 0, active.wp if active else 0,
                st.rec_seq, st.seg_seq, st.gen, st.compactions, crc32(self.dev.mem)]

    def gen(self, seed, count, keys):
        if not 1 <= count <= 5000 or not 1 <= keys <= 65536:
            raise Failed(BAD_ARG)
        self.up()
        x = seed or 1

        def draw():
            nonlocal x
            x ^= (x << 13) & 0xFFFFFFFF
            x ^= x >> 17
            x ^= (x << 5) & 0xFFFFFFFF
            return x

        h = 2166136261
        ok = 0
        for _ in range(count):
            r = draw()
            key = draw() % keys
            kind = r % 16
            try:
                if kind <= 6:
                    a = draw()
                    b = draw()
                    words = self.put(key, a % 33, b)
                elif kind <= 8:
                    words = self.delete(key)
                elif kind <= 14:
                    words = self.get(key)
                else:
                    words = self.scan(key, key + draw() % 256)
                status = 0
                ok += 1
            except Failed as f:
                status = f.code
                words = f.words
            h = ((h ^ status) * 16777619) & 0xFFFFFFFF
            for v in words:
                h = ((h ^ v) * 16777619) & 0xFFFFFFFF
        return [ok, h]


def room_for(st, size):
    """Compacts, then checks that `size` bytes of user records fit (status 8 if not)."""
    make_room(st)
    if not st.fits_active(size) and st.free_count() < 2:
        raise Failed(NOSPACE)


HANDLERS = {
    1: Machine.format, 2: Machine.put, 3: Machine.delete, 4: Machine.get, 5: Machine.batch,
    6: Machine.scan, 7: Machine.compact, 8: Machine.config, 9: Machine.crash,
    10: Machine.recover, 11: Machine.poke, 12: Machine.dump, 13: Machine.stat, 14: Machine.gen,
}
