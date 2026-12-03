# Compaction: live and dead records, choosing the victim, copying and erasing it.

from bytesio import crc32, u32
from device import SEG
from store import COMMIT, PUT, Rec


def classify(store, seg):
    """The live records of a segment, in order, and its DEL entries that are dead."""
    live = []
    dead_dels = []
    entries = store.entries
    for r in seg.records:
        if r.kind == COMMIT or entries.get(r.key) is not r:
            continue
        if r.kind == PUT or store.elsewhere(r.key, seg.num):
            live.append(r)
        else:
            dead_dels.append(r)
    return live, dead_dels


def stats(store, seg):
    """(live bytes, has a dead record), recomputed only when the segment changed."""
    if seg.num in store.dirty:
        live, _ = classify(store, seg)
        seg.stats = (sum(r.size for r in live), len(live) < len(seg.records))
        store.dirty.discard(seg.num)
    return seg.stats


def victim(store):
    active = store.active
    room = SEG - active.wp if active is not None else -1
    any_free = store.free_count() >= 1
    best = None
    best_key = None
    for seg in store.segs[1:]:
        if not seg.in_use or seg is active:
            continue
        live_bytes, has_dead = stats(store, seg)
        # A candidate with no live bytes copies nothing: it can always be compacted.
        if not has_dead or not (live_bytes == 0 or live_bytes <= room or any_free):
            continue
        k = (live_bytes, seg.seq)
        if best is None or k < best_key:
            best, best_key = seg, k
    return best


def compact(store, seg):
    live, dead_dels = classify(store, seg)
    mem = store.dev.mem
    base = seg.num * SEG
    for r in live:
        start = base + r.off
        data = bytearray(mem[start:start + r.size - 4])
        data[2] = 0
        data[3] = 0
        data += u32(crc32(data))
        copy = Rec(r.kind, r.length, 0, r.key, r.seq)
        store.append(bytes(data), copy)
        store.set_entry(copy)
    store.dev.erase(seg.num)
    for r in dead_dels:
        store.remove_entry(r.key)
    store.release(seg)
    store.compactions += 1


def make_room(store):
    """Compacts while fewer than 2 log segments are free and there is a victim."""
    while store.free_count() < 2:
        v = victim(store)
        if v is None:
            return
        compact(store, v)
