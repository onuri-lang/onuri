// Places the sections, builds the image with its relocations, and the symbol map.

import { type LinkError, OVERFLOW } from "./errors.ts";
import { BSS, DATA, type Obj, TEXT, type Word } from "./objects.ts";
import { lookup } from "./symbols.ts";

const u32 = (x: number): number => x >>> 0;

export class Layout {
  base: number;
  objs: Obj[];
  start: number[][];
  first: number[];
  dataEnd = 0;
  end = 0;

  constructor(base: number, objs: Obj[]) {
    this.base = base;
    this.objs = objs;
    this.start = objs.map(() => [0, 0, 0]);
    this.first = [base, base, base];
    let at = base;
    for (const kind of [TEXT, DATA, BSS]) {
      objs.forEach((ob, o) => {
        const sec = ob.sections[kind];
        at = Math.ceil(at / sec.align) * sec.align;
        this.start[o][kind] = at;
        if (o === 0) this.first[kind] = at;
        at += sec.size;
      });
      if (kind === DATA) this.dataEnd = at;
    }
    this.end = at;
  }

  size(): number {
    return this.dataEnd - this.base;
  }

  addr(o: number, sym: number): number {
    const [d, kind, off] = lookup(this.objs, o, sym)!;
    return this.start[d][kind] + off;
  }

  word(o: number, p: number, w: Word, overflows: number[]): number {
    switch (w.kind) {
      case "lit":
        return w.v;
      case "abs":
        return u32(this.addr(o, w.s) + w.k);
      case "diff":
        return u32(this.addr(o, w.s) - this.addr(o, w.t));
      case "pcend":
        return u32(this.addr(o, w.s) - (p + 1));
      case "br": {
        const d = this.addr(o, w.s) - (p + 1);
        if (d < -128 || d > 127) overflows.push(p);
        return u32(0x10000000 | (d & 0xff));
      }
      case "lda": {
        const x = u32(this.addr(o, w.s) + w.k);
        if (x > 0xffff) overflows.push(p);
        return u32(0x30000000 | (w.r << 16) | (x & 0xffff));
      }
    }
  }

  /** The image words and the overflow errors. */
  image(): [number[], LinkError[]] {
    const out: number[] = [];
    const overflows: number[] = [];
    for (const kind of [TEXT, DATA]) {
      this.objs.forEach((ob, o) => {
        const sec = ob.sections[kind];
        while (this.base + out.length < this.start[o][kind]) out.push(sec.fill());
        for (let i = 0; i < sec.words.length; i++) out.push(0);
      });
    }
    // Deliberately inefficient variant (ADR-0054): for each image word, rescan every word of every section, and recount each word's offset by walking the words before it (was one pass over the sections).
    for (let n = 0; n < out.length; n++) {
      const a = this.base + n;
      for (const kind of [TEXT, DATA]) {
        this.objs.forEach((ob, o) => {
          const sec = ob.sections[kind];
          const start = this.start[o][kind];
            sec.words.forEach((w, i) => {
              let off = 0;
              for (let j = 0; j < i; j++) off++;
              if (start + off === a) out[n] = this.word(o, a, w, overflows);
            });
        });
      }
    }
    return [out, overflows.map((p): LinkError => [OVERFLOW, p])];
  }

  /** [address, symbol] of every global, by address then symbol. */
  symbolMap(): [number, number][] {
    const m: [number, number][] = [];
    this.objs.forEach((ob, o) => {
      for (const d of ob.defs) if (d.global) m.push([this.start[o][d.sec] + d.off, d.sym]);
    });
    return m.sort((a, b) => a[0] - b[0] || a[1] - b[1]);
  }
}
