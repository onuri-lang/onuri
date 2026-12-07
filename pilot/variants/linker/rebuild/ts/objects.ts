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

/** A definition in the program's table (key `obj * 32 + sym`); `count` is how many times the object defines it. */
export interface Def {
  obj: number;
  sym: number;
  global: boolean;
  sec: number;
  off: number;
  count: number;
}

export type DefTable = Map<number, Def>;

export class Obj {
  index: number;
  sections = [new Section(TEXT), new Section(DATA), new Section(BSS)];
  current = TEXT;

  constructor(index: number) {
    this.index = index;
  }

  section(): Section {
    return this.sections[this.current];
  }

  define(table: DefTable, sym: number, global: boolean): void {
    const key = this.index * 32 + sym;
    const old = table.get(key);
    if (old) {
      table.set(key, { ...old, global: old.global || global, count: old.count + 1 });
    } else {
      table.set(key, { obj: this.index, sym, global, sec: this.current, off: this.section().size, count: 1 });
    }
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
