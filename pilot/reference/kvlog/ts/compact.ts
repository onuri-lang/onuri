// Compaction: which records are live, the victim, and copying it out.

import { SEG_SIZE } from "./device.ts";
import { COMMIT, DEL, PUT, type Rec, unbatch } from "./layout.ts";
import { Store } from "./store.ts";

/** Whether record `rec` of sealed segment `seg` is live. */
export function recordLive(st: Store, seg: number, rec: Rec): boolean {
  if (!rec.counted || rec.type === COMMIT) return false;
  const e = st.entries.get(rec.key);
  if (e === undefined || e.rec !== rec) return false;
  if (rec.type === PUT) return true;
  for (let i = 1; i < st.segs.length; i++) {
    const other = st.segs[i];
    if (i !== seg && other.inUse && other.keys.has(rec.key)) return true;
  }
  return false;
}

/** The victim's segment number, or 0 if there is none. */
export function findVictim(st: Store): number {
  const cands: { num: number; liveBytes: number; seq: number }[] = [];
  for (let i = 1; i < st.segs.length; i++) {
    const seg = st.segs[i];
    if (!seg.inUse || i === st.active) continue;
    let liveBytes = 0;
    let dead = false;
    for (const r of seg.recs) {
      if (recordLive(st, i, r)) liveBytes += r.size;
      else dead = true;
    }
    if (dead) cands.push({ num: i, liveBytes, seq: seg.seq });
  }
  cands.sort((a, b) => a.liveBytes - b.liveBytes || a.seq - b.seq);
  const free = st.freeCount();
  for (const c of cands) {
    // A candidate with no live bytes copies nothing: it can always be compacted.
    if (c.liveBytes === 0 || st.fitsActive(c.liveBytes) || free > 0) return c.num;
  }
  return 0;
}

/** Copies the live records of `victim` to the log, erases it, and drops its dead tombstones. */
export function compact(st: Store, victim: number): void {
  const seg = st.segs[victim];
  const live: Rec[] = [];
  const deadDels: Rec[] = [];
  for (const r of seg.recs) {
    if (recordLive(st, victim, r)) live.push(r);
    else if (r.type === DEL && st.entries.get(r.key)?.rec === r) deadDels.push(r);
  }
  for (const r of live) {
    const at = victim * SEG_SIZE + r.off;
    const bytes = unbatch(st.dev.bytes.slice(at, at + r.size));
    const copy: Rec = { ...r, batch: 0, counted: true };
    const where = st.append(bytes, copy);
    st.setEntry(r.key, where, copy);
  }
  st.dev.erase(victim);
  seg.clear();
  for (const r of deadDels) st.removeEntry(r.key);
  st.compactions++;
}

/** Before a write: while fewer than 2 log segments are free and there is a victim, compact it. */
export function makeRoom(st: Store): void {
  while (st.freeCount() < 2) {
    const v = findVictim(st);
    if (v === 0) return;
    compact(st, v);
  }
}
