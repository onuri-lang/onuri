// The first pass: reads the base and the directives into objects.

import { BAD_DIRECTIVE, BAD_OPERAND, NO_OBJECT, Stop, TRUNCATED, WRONG_SECTION } from "./errors.ts";
import { BSS, type DefTable, NOP, Obj, TEXT } from "./objects.ts";

// Operand count of each directive code (index = code); -1: unknown.
const ARITY = [-1, 0, 1, 1, 1, 1, 1, 1, 2, 2, 0, 1, 1, 3, 2];

function operandsOk(op: number, a: number[]): boolean {
  switch (op) {
    case 2:
      return a[0] <= 2;
    case 3:
      return a[0] <= 4;
    case 4:
    case 5:
    case 8:
    case 11:
    case 12:
      return a[0] <= 31;
    case 7:
      return a[0] >= 1 && a[0] <= 64;
    case 9:
      return a[0] <= 31 && a[1] <= 31;
    case 13:
    case 14:
      return a[0] <= 15 && a[1] <= 31;
    default:
      return true;
  }
}

/** The base, the objects and the definition table; throws Stop at the first reading error. */
export function read(words: number[]): [number, Obj[], DefTable] {
  if (words.length === 0) throw new Stop(TRUNCATED, 0);
  const base = words[0];
  if (base > 0xffff) throw new Stop(BAD_OPERAND, 0);
  const objs: Obj[] = [];
  let table: DefTable = new Map();
  let pos = 1;
  while (pos < words.length) {
    const at = pos;
    const op = words[pos];
    if (op >= ARITY.length || ARITY[op] < 0) throw new Stop(BAD_DIRECTIVE, at);
    const n = ARITY[op];
    if (pos + 1 + n > words.length) throw new Stop(TRUNCATED, at);
    const a = words.slice(pos + 1, pos + 1 + n);
    pos += 1 + n;
    if (op === 1) {
      objs.push(new Obj(objs.length));
      continue;
    }
    if (objs.length === 0) throw new Stop(NO_OBJECT, at);
    if (!operandsOk(op, a)) throw new Stop(BAD_OPERAND, at);
    const o = objs[objs.length - 1];
    const instr = op >= 10;
    const dataWord = op === 6 || op === 8 || op === 9;
    if ((instr && o.current !== TEXT) || (dataWord && o.current === BSS)) {
      throw new Stop(WRONG_SECTION, at);
    }
    apply(o, table, op, a);
    // Deliberately inefficient variant (ADR-0054): after every command the table is rebuilt: a fresh Map gets every
    // live entry of the old one, and replaces it.
    const fresh: DefTable = new Map();
    for (const [k, v] of table) fresh.set(k, v);
    table = fresh;
  }
  return [base, objs, table];
}

function apply(o: Obj, table: DefTable, op: number, a: number[]): void {
  const sec = o.section();
  switch (op) {
    case 2:
      o.current = a[0];
      break;
    case 3:
      sec.alignTo(a[0]);
      break;
    case 4:
    case 5:
      o.define(table, a[0], op === 5);
      break;
    case 6:
      sec.emit({ kind: "lit", v: a[0] });
      break;
    case 7:
      for (let i = 0; i < a[0]; i++) sec.emit({ kind: "lit", v: 0 });
      break;
    case 8:
      sec.emit({ kind: "abs", s: a[0], k: a[1] });
      break;
    case 9:
      sec.emit({ kind: "diff", s: a[0], t: a[1] });
      break;
    case 10:
      sec.emit({ kind: "lit", v: NOP });
      break;
    case 11:
      sec.emit({ kind: "br", s: a[0] });
      break;
    case 12:
      sec.emit({ kind: "lit", v: 0x20000000 });
      sec.emit({ kind: "abs", s: a[0], k: 0 });
      break;
    case 13:
      sec.emit({ kind: "lda", r: a[0], s: a[1], k: a[2] });
      break;
    default:
      sec.emit({ kind: "lit", v: (0x40000000 | (a[0] << 16)) >>> 0 });
      sec.emit({ kind: "pcend", s: a[1] });
  }
}
