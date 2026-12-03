// Byte layouts: the superblock, segment headers and records, and the per-segment bookkeeping.

import { crc32, getU16, getU32, putU16, putU32 } from "./bytes.ts";

export const PUT = 1;
export const DEL = 2;
export const COMMIT = 3;
export const HEADER_SIZE = 12;
export const SLOT_SIZE = 16;
export const MAX_VALUE = 32;

export function recordSize(len: number): number {
  return 16 + 4 * Math.ceil(len / 4);
}

export function superblock(n: number, cap: number, gen: number): Uint8Array {
  const b = new Uint8Array(SLOT_SIZE);
  b.set([0x4b, 0x56, 0x4c, 0x47, 2, n]);
  putU16(b, 6, cap);
  putU32(b, 8, gen);
  putU32(b, 12, crc32(b, 0, 12));
  return b;
}

/** The slot at `at` of `dev` if valid, as [capacity, generation]; null if not. */
export function readSlot(dev: Uint8Array, at: number, n: number): [number, number] | null {
  const ok =
    dev[at] === 0x4b && dev[at + 1] === 0x56 && dev[at + 2] === 0x4c && dev[at + 3] === 0x47 &&
    dev[at + 4] === 2 && dev[at + 5] === n;
  if (!ok) return null;
  const cap = getU16(dev, at + 6);
  if (cap < 1 || cap > 4096) return null;
  if (getU32(dev, at + 12) !== crc32(dev, at, at + 12)) return null;
  return [cap, getU32(dev, at + 8)];
}

export function header(num: number, seq: number): Uint8Array {
  const b = new Uint8Array(HEADER_SIZE);
  b[0] = 0x53;
  b[1] = 0x47;
  putU16(b, 2, num);
  putU32(b, 4, seq);
  putU32(b, 8, crc32(b, 0, 8));
  return b;
}

/** The segment sequence if the header at `at` (segment `num`) is valid; null if not. */
export function readHeader(dev: Uint8Array, at: number, num: number): number | null {
  if (dev[at] !== 0x53 || dev[at + 1] !== 0x47 || getU16(dev, at + 2) !== num) return null;
  if (getU32(dev, at + 8) !== crc32(dev, at, at + 8)) return null;
  return getU32(dev, at + 4);
}

/** The bytes of a record; the value is `len` bytes cycling through the bytes of `w`. */
export function encodeRecord(type: number, len: number, batch: number, key: number, seq: number, w: number): Uint8Array {
  const b = new Uint8Array(recordSize(len));
  b[0] = type;
  b[1] = len;
  putU16(b, 2, batch);
  putU32(b, 4, key);
  putU32(b, 8, seq);
  for (let i = 0; i < len; i++) b[12 + i] = (w >>> (8 * (i % 4))) & 0xff;
  putU32(b, b.length - 4, crc32(b, 0, b.length - 4));
  return b;
}

/** Sets the batch number of record bytes `b` to 0 and its CRC to match. */
export function unbatch(b: Uint8Array): Uint8Array {
  putU16(b, 2, 0);
  putU32(b, b.length - 4, crc32(b, 0, b.length - 4));
  return b;
}

/** What the store knows about a record on the device. */
export interface Rec {
  off: number; // byte offset in its segment
  type: number;
  len: number;
  batch: number;
  key: number;
  seq: number;
  size: number;
  counted: boolean;
}

/** One log segment's bookkeeping. */
export class Segment {
  num: number;
  inUse = false;
  seq = 0;
  recs: Rec[] = [];
  /** For each key, how many counted PUT and DEL records of it this segment holds. */
  keys = new Map<number, number>();

  constructor(num: number) {
    this.num = num;
  }

  add(r: Rec): void {
    this.recs.push(r);
    if (r.counted && r.type !== COMMIT) this.keys.set(r.key, (this.keys.get(r.key) ?? 0) + 1);
  }

  clear(): void {
    this.inUse = false;
    this.seq = 0;
    this.recs = [];
    this.keys.clear();
  }
}
