// The store's memory: counters, segments, the active segment and the index of entries.

import { Device, SEG_SIZE } from "./device.ts";
import { HEADER_SIZE, PUT, type Rec, Segment, header, superblock } from "./layout.ts";

/** A key's entry: its latest record and the segment holding it. */
export interface Entry {
  seg: number;
  rec: Rec;
}

export class Store {
  dev = new Device();
  up = false;
  cap = 0;
  gen = 0;
  nextSeq = 1;
  nextSegSeq = 1;
  nextBatch = 1;
  compactions = 0;
  segs: Segment[] = [];
  active = 0; // 0: none
  wp = 0;
  entries = new Map<number, Entry>();
  live = 0;
  tombstones = 0;

  /** Forgets everything held in memory (the device stays). */
  reset(): void {
    this.up = false;
    this.cap = 0;
    this.gen = 0;
    this.nextSeq = 1;
    this.nextSegSeq = 1;
    this.nextBatch = 1;
    this.compactions = 0;
    this.segs = [];
    for (let i = 0; i < this.dev.n; i++) this.segs.push(new Segment(i));
    this.active = 0;
    this.wp = 0;
    this.entries.clear();
    this.live = 0;
    this.tombstones = 0;
  }

  freeCount(): number {
    let free = 0;
    for (let i = 1; i < this.segs.length; i++) if (!this.segs[i].inUse) free++;
    return free;
  }

  /** Whether `size` bytes fit in the active segment after its write pointer. */
  fitsActive(size: number): boolean {
    return this.active !== 0 && this.wp + size <= SEG_SIZE;
  }

  writeSuperblock(cap: number, gen: number): void {
    this.dev.write(((gen - 1) % 2) * 256, superblock(this.dev.n, cap, gen));
  }

  /** Opens the free segment with the lowest number; the active one, if any, is sealed. */
  openSegment(): void {
    let i = 1;
    while (i < this.segs.length && this.segs[i].inUse) i++;
    if (i === this.segs.length) throw new Error("no free segment to open");
    const seq = this.nextSegSeq;
    this.dev.write(i * SEG_SIZE, header(i, seq));
    this.nextSegSeq = seq + 1;
    const seg = this.segs[i];
    seg.inUse = true;
    seg.seq = seq;
    this.active = i;
    this.wp = HEADER_SIZE;
  }

  /** Appends record bytes at the write pointer, opening a segment if needed; returns its segment. */
  append(bytes: Uint8Array, rec: Rec): number {
    if (!this.fitsActive(bytes.length)) this.openSegment();
    this.dev.write(this.active * SEG_SIZE + this.wp, bytes);
    rec.off = this.wp;
    this.wp += bytes.length;
    this.segs[this.active].add(rec);
    return this.active;
  }

  isLive(key: number): boolean {
    const e = this.entries.get(key);
    return e !== undefined && e.rec.type === PUT;
  }

  setEntry(key: number, seg: number, rec: Rec): void {
    this.dropCounts(key);
    this.entries.set(key, { seg, rec });
    if (rec.type === PUT) this.live++;
    else this.tombstones++;
  }

  removeEntry(key: number): void {
    this.dropCounts(key);
    this.entries.delete(key);
  }

  private dropCounts(key: number): void {
    const old = this.entries.get(key);
    if (old === undefined) return;
    if (old.rec.type === PUT) this.live--;
    else this.tombstones--;
  }

  /** The value bytes of a live key's entry. */
  value(key: number): Uint8Array {
    const e = this.entries.get(key)!;
    const at = e.seg * SEG_SIZE + e.rec.off + 12;
    return this.dev.bytes.subarray(at, at + e.rec.len);
  }
}
