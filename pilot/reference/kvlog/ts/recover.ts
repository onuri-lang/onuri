// RECOVER: rebuilds the store from the device's bytes alone.

import { getU16, getU32, crc32 } from "./bytes.ts";
import { SEG_SIZE } from "./device.ts";
import { CORRUPT, Failed } from "./errors.ts";
import { COMMIT, DEL, HEADER_SIZE, MAX_VALUE, PUT, type Rec, readHeader, readSlot, recordSize } from "./layout.ts";
import { Store } from "./store.ts";

/** The valid record at byte `pos` of the segment at `base`, or null if it is not valid. */
function readRecord(b: Uint8Array, base: number, pos: number): Rec | null {
  const at = base + pos;
  const type = b[at];
  const len = b[at + 1];
  if (type < PUT || type > COMMIT) return null;
  if (len > MAX_VALUE || (type !== PUT && len !== 0)) return null;
  const size = recordSize(len);
  if (pos + size > SEG_SIZE) return null;
  if (getU32(b, at + size - 4) !== crc32(b, at, at + size - 4)) return null;
  return {
    off: pos, type, len, size,
    batch: getU16(b, at + 2),
    key: getU32(b, at + 4),
    seq: getU32(b, at + 8),
    counted: false,
  };
}

/** Runs RECOVER on `st` (the device exists); returns its four result words. */
export function recover(st: Store): number[] {
  const dev = st.dev;
  const b = dev.bytes;
  const n = dev.n;
  st.reset();

  // 1. Superblock.
  const s0 = readSlot(b, 0, n);
  const s1 = readSlot(b, 256, n);
  const sb = s0 && s1 ? (s1[1] > s0[1] ? s1 : s0) : s0 ?? s1;
  if (sb === null) throw new Failed(CORRUPT);
  [st.cap, st.gen] = sb;

  // 2. Erase free segments that are not blank.
  const segSeq: (number | null)[] = [null];
  let erased = 0;
  for (let i = 1; i < n; i++) {
    const base = i * SEG_SIZE;
    const seq = readHeader(b, base, i);
    segSeq.push(seq);
    if (seq !== null) continue;
    let blank = true;
    for (let j = base; j < base + SEG_SIZE; j++) {
      if (b[j] !== 0xff) {
        blank = false;
        break;
      }
    }
    if (!blank) {
      dev.erase(i);
      erased++;
    }
  }

  // 3–4. Scan each segment in use and decide which records count.
  let inUse = 0, counted = 0, dropped = 0;
  let maxSeq = 0, maxBatch = 0, maxSegSeq = 0;
  let newest = 0; // the segment in use with the highest segment sequence
  let newestEnd = -1; // where its log ended cleanly, or -1 if torn
  for (let i = 1; i < n; i++) {
    const seq = segSeq[i];
    if (seq === null) continue;
    const seg = st.segs[i];
    seg.inUse = true;
    seg.seq = seq;
    inUse++;
    const base = i * SEG_SIZE;
    let last = base + SEG_SIZE - 1; // the last byte that is not 0xFF
    while (last >= base && b[last] === 0xff) last--;
    const recs: Rec[] = [];
    let pos = HEADER_SIZE;
    let end = -1;
    for (;;) {
      if (base + pos > last) {
        end = pos;
        break;
      }
      const r = readRecord(b, base, pos);
      if (r === null) break;
      recs.push(r);
      pos += r.size;
    }
    for (let j = 0; j < recs.length; j++) {
      const r = recs[j];
      if (r.type !== COMMIT) {
        if (r.batch === 0) r.counted = true;
        continue;
      }
      let before = 0;
      for (let k = 0; k < j; k++) if (recs[k].type !== COMMIT && recs[k].batch === r.batch) before++;
      if (before !== r.key) continue;
      for (let k = 0; k < j; k++) if (recs[k].type !== COMMIT && recs[k].batch === r.batch) recs[k].counted = true;
    }
    for (const r of recs) {
      seg.add(r);
      if (r.seq > maxSeq) maxSeq = r.seq;
      if (r.batch > maxBatch) maxBatch = r.batch;
      if (r.type === COMMIT) continue;
      if (r.counted) counted++;
      else dropped++;
    }
    if (seq > maxSegSeq || newest === 0) {
      maxSegSeq = Math.max(maxSegSeq, seq);
      newest = i;
      newestEnd = end;
    }
  }

  // 5. Entries: the counted record with the highest sequence, ties to the newer segment.
  for (let i = 1; i < n; i++) {
    const seg = st.segs[i];
    if (!seg.inUse) continue;
    for (const r of seg.recs) {
      if (!r.counted || (r.type !== PUT && r.type !== DEL)) continue;
      const e = st.entries.get(r.key);
      if (e === undefined || r.seq > e.rec.seq || (r.seq === e.rec.seq && seg.seq > st.segs[e.seg].seq)) {
        st.setEntry(r.key, i, r);
      }
    }
  }

  // 6. Counters.
  st.nextSeq = maxSeq + 1;
  st.nextSegSeq = maxSegSeq + 1;
  st.nextBatch = maxBatch >= 65535 ? 1 : maxBatch + 1;

  // 7. Active segment.
  if (newest !== 0 && newestEnd >= 0) {
    st.active = newest;
    st.wp = newestEnd;
  }
  st.up = true;
  return [inUse, counted, dropped, erased];
}
