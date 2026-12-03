// The commands: their checks, in the order of the task text, and their results.

import { crc32, getU32 } from "./bytes.ts";
import { compact, findVictim, makeRoom } from "./compact.ts";
import * as E from "./errors.ts";
import { Crash, Failed } from "./errors.ts";
import { COMMIT, DEL, MAX_VALUE, PUT, type Rec, encodeRecord, recordSize } from "./layout.ts";
import type { Command } from "./reader.ts";
import { recover } from "./recover.ts";
import { Store } from "./store.ts";

function newRec(type: number, len: number, batch: number, key: number, seq: number): Rec {
  return { off: 0, type, len, batch, key, seq, size: recordSize(len), counted: type !== COMMIT };
}

export class Commands {
  st = new Store();

  /** Runs one command; returns its words, the status first. */
  run(cmd: Command): number[] {
    try {
      return [E.OK, ...this.dispatch(cmd)];
    } catch (e) {
      if (e instanceof Failed) return [e.code, ...e.words];
      if (e instanceof Crash) {
        this.st.reset();
        return [E.CRASHED];
      }
      throw e;
    }
  }

  private dispatch(c: Command): number[] {
    const a = c.args;
    switch (c.op) {
      case 1: return this.format(a[0], a[1]);
      case 2: return this.put(a[0], a[1], a[2]);
      case 3: return this.del(a[0]);
      case 4: return this.get(a[0]);
      case 5: return this.batch(a[0], c.subs);
      case 6: return this.scan(a[0], a[1]);
      case 7: return this.compactCmd();
      case 8: return this.config(a[0]);
      case 9: return this.crash(a[0]);
      case 10: return this.recoverCmd();
      case 11: return this.poke(a[0], a[1]);
      case 12: return this.dump(a[0], a[1]);
      case 13: return this.stat();
      case 14: return this.gen(a[0], a[1], a[2]);
    }
    throw new Error(`opcode ${c.op}`);
  }

  private needDevice(): void {
    if (!this.st.dev.exists()) throw new Failed(E.NO_DEVICE);
  }

  private needUp(): void {
    this.needDevice();
    if (!this.st.up) throw new Failed(E.DOWN);
  }

  /** Compacts, then checks that `size` bytes of new records fit (else NOSPACE). */
  private makeSpace(size: number): void {
    const st = this.st;
    makeRoom(st);
    if (!st.fitsActive(size) && st.freeCount() < 2) throw new Failed(E.NOSPACE);
  }

  private format(n: number, cap: number): number[] {
    if (n < 4 || n > 64 || cap < 1 || cap > 4096) throw new Failed(E.BAD_ARG);
    const st = this.st;
    st.dev.format(n);
    st.reset();
    st.writeSuperblock(cap, 1);
    st.cap = cap;
    st.gen = 1;
    st.openSegment();
    st.up = true;
    return [];
  }

  private put(key: number, len: number, w: number): number[] {
    if (len > MAX_VALUE) throw new Failed(E.BAD_ARG);
    this.needUp();
    const st = this.st;
    if (!st.isLive(key) && st.live >= st.cap) throw new Failed(E.FULL);
    this.makeSpace(recordSize(len));
    const seq = st.nextSeq++;
    const rec = newRec(PUT, len, 0, key, seq);
    st.setEntry(key, st.append(encodeRecord(PUT, len, 0, key, seq, w), rec), rec);
    return [];
  }

  private del(key: number): number[] {
    this.needUp();
    const st = this.st;
    if (!st.isLive(key)) throw new Failed(E.NOT_FOUND);
    this.makeSpace(recordSize(0));
    const seq = st.nextSeq++;
    const rec = newRec(DEL, 0, 0, key, seq);
    st.setEntry(key, st.append(encodeRecord(DEL, 0, 0, key, seq, 0), rec), rec);
    return [];
  }

  private get(key: number): number[] {
    this.needUp();
    const st = this.st;
    if (!st.isLive(key)) throw new Failed(E.NOT_FOUND);
    const v = st.value(key);
    const out = [v.length];
    for (let i = 0; i < v.length; i += 4) {
      let word = 0;
      for (let j = 0; j < 4 && i + j < v.length; j++) word |= v[i + j] << (8 * j);
      out.push(word >>> 0);
    }
    return out;
  }

  private batch(m: number, subs: number[][]): number[] {
    if (m < 1 || m > 8) throw new Failed(E.BAD_ARG, [0]);
    for (let i = 0; i < subs.length; i++) {
      const s = subs[i];
      if ((s[0] !== 2 && s[0] !== 3) || (s[0] === 2 && s[2] > MAX_VALUE)) throw new Failed(E.BAD_ARG, [i + 1]);
    }
    this.needUp();
    const st = this.st;
    // The sub-operations in order, each as if it ran alone after the ones before it.
    const liveNow = new Map<number, boolean>();
    let live = st.live;
    let size = recordSize(0); // the COMMIT
    for (let i = 0; i < subs.length; i++) {
      const [op, key] = subs[i];
      const wasLive = liveNow.get(key) ?? st.isLive(key);
      if (op === 3) {
        if (!wasLive) throw new Failed(E.NOT_FOUND, [i + 1]);
        liveNow.set(key, false);
        live--;
        size += recordSize(0);
      } else {
        if (!wasLive && live >= st.cap) throw new Failed(E.FULL, [i + 1]);
        if (!wasLive) live++;
        liveNow.set(key, true);
        size += recordSize(subs[i][2]);
      }
    }
    this.makeSpace(size);
    if (!st.fitsActive(size)) st.openSegment();
    const b = st.nextBatch;
    for (const s of subs) {
      const seq = st.nextSeq++;
      const [type, len, w] = s[0] === 2 ? [PUT, s[2], s[3]] : [DEL, 0, 0];
      const rec = newRec(type, len, b, s[1], seq);
      st.setEntry(s[1], st.append(encodeRecord(type, len, b, s[1], seq, w), rec), rec);
    }
    const seq = st.nextSeq++;
    st.append(encodeRecord(COMMIT, 0, b, subs.length, seq, 0), newRec(COMMIT, 0, b, subs.length, seq));
    st.nextBatch = b === 65535 ? 1 : b + 1;
    return [];
  }

  private scan(lo: number, hi: number): number[] {
    if (lo > hi) throw new Failed(E.BAD_ARG);
    this.needUp();
    const keys: number[] = [];
    for (const [k, e] of this.st.entries) if (e.rec.type === PUT && k >= lo && k <= hi) keys.push(k);
    keys.sort((x, y) => x - y);
    const out = [keys.length];
    for (const k of keys.slice(0, 8)) out.push(k, this.st.entries.get(k)!.rec.len);
    return out;
  }

  private compactCmd(): number[] {
    this.needUp();
    const v = findVictim(this.st);
    if (v !== 0) compact(this.st, v);
    return [v];
  }

  private config(cap: number): number[] {
    if (cap < 1 || cap > 4096) throw new Failed(E.BAD_ARG);
    this.needUp();
    const st = this.st;
    if (cap < st.live) throw new Failed(E.FULL);
    st.writeSuperblock(cap, st.gen + 1);
    st.gen++;
    st.cap = cap;
    return [];
  }

  private crash(b: number): number[] {
    if (b === 0) throw new Failed(E.BAD_ARG);
    this.needDevice();
    this.st.dev.budget = b;
    return [];
  }

  private recoverCmd(): number[] {
    this.needDevice();
    return recover(this.st);
  }

  private poke(a: number, v: number): number[] {
    this.needDevice();
    const dev = this.st.dev;
    if (v > 255 || a >= dev.bytes.length) throw new Failed(E.BAD_ARG);
    if (this.st.up) throw new Failed(E.UP);
    dev.bytes[a] = v;
    return [];
  }

  private dump(a: number, k: number): number[] {
    this.needDevice();
    const b = this.st.dev.bytes;
    if (a % 4 !== 0 || k < 1 || k > 16 || a + 4 * k > b.length) throw new Failed(E.BAD_ARG);
    const out: number[] = [];
    for (let i = 0; i < k; i++) out.push(getU32(b, a + 4 * i));
    return out;
  }

  private stat(): number[] {
    this.needUp();
    const st = this.st;
    return [
      st.live, st.tombstones, st.freeCount(), st.active, st.active === 0 ? 0 : st.wp,
      st.nextSeq, st.nextSegSeq, st.gen, st.compactions, crc32(st.dev.bytes),
    ];
  }

  /** Runs a generated command: its words, the status first (a crash propagates). */
  private sub(f: () => number[]): number[] {
    try {
      return [E.OK, ...f()];
    } catch (e) {
      if (e instanceof Failed) return [e.code, ...e.words];
      throw e;
    }
  }

  private gen(seed: number, count: number, keys: number): number[] {
    if (count < 1 || count > 5000 || keys < 1 || keys > 65536) throw new Failed(E.BAD_ARG);
    this.needUp();
    let x = seed === 0 ? 1 : seed;
    const draw = (): number => {
      x = (x ^ (x << 13)) >>> 0;
      x = (x ^ (x >>> 17)) >>> 0;
      x = (x ^ (x << 5)) >>> 0;
      return x;
    };
    let h = 2166136261;
    let ok = 0;
    for (let i = 0; i < count; i++) {
      const r = draw();
      const key = draw() % keys;
      const kind = r % 16;
      let words: number[];
      if (kind <= 6) {
        const a = draw();
        const b = draw();
        words = this.sub(() => this.put(key, a % 33, b));
      } else if (kind <= 8) words = this.sub(() => this.del(key));
      else if (kind <= 14) words = this.sub(() => this.get(key));
      else {
        const s = draw();
        words = this.sub(() => this.scan(key, key + (s % 256)));
      }
      if (words[0] === E.OK) ok++;
      for (const v of words) h = Math.imul(h ^ v, 16777619) >>> 0;
    }
    return [ok, h];
  }
}
