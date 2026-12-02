// Object files and their sections, as the first pass builds them.

export const TEXT = 0;
export const DATA = 1;
export const BSS = 2;
export const NOP = 0x70000000;

/** One word of a text or data section before linking. */
export type Word =
  | { kind: "lit"; v: number }
  | { kind: "abs"; s: number; k: number }
  | { kind: "diff"; s: number; t: number }
  | { kind: "br"; s: number }
  | { kind: "lda"; r: number; s: number; k: number }
  | { kind: "pcend"; s: number };

export class Section {
  kind: number;
  size = 0;
  align = 1;
  words: Word[] = [];

  constructor(kind: number) {
    this.kind = kind;
  }

  fill(): number {
    return this.kind === TEXT ? NOP : 0;
  }

  emit(w: Word): void {
    this.size++;
    if (this.kind !== BSS) this.words.push(w);
  }

  alignTo(p: number): void {
    const a = 1 << p;
    this.align = Math.max(this.align, a);
    while (this.size % a !== 0) this.emit({ kind: "lit", v: this.fill() });
  }
}

export interface Def {
  sym: number;
  global: boolean;
  sec: number;
  off: number;
}

export class Obj {
  sections = [new Section(TEXT), new Section(DATA), new Section(BSS)];
  current = TEXT;
  defs: Def[] = [];

  section(): Section {
    return this.sections[this.current];
  }

  define(sym: number, global: boolean): void {
    this.defs.push({ sym, global, sec: this.current, off: this.section().size });
  }

  find(sym: number, onlyGlobal = false): Def | undefined {
    return this.defs.find((d) => d.sym === sym && (d.global || !onlyGlobal));
  }

  /** Every symbol a word of this object names. */
  references(): number[] {
    const out: number[] = [];
    for (const sec of this.sections) {
      for (const w of sec.words) {
        if (w.kind === "diff") out.push(w.s, w.t);
        else if (w.kind !== "lit") out.push(w.s);
      }
    }
    return out;
  }
}
