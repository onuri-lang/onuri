// Symbol resolution and the symbol errors.

import { DUPLICATE, type LinkError, UNDEFINED } from "./errors.ts";
import type { DefTable, Obj } from "./objects.ts";

/** The definition a reference from object `o` uses: [object, section, offset]. */
export function lookup(objs: Obj[], table: DefTable, o: number, sym: number): [number, number, number] | null {
  const own = table.get(o * 32 + sym);
  if (own) return [o, own.sec, own.off];
  for (let i = 0; i < objs.length; i++) {
    const d = table.get(i * 32 + sym);
    if (d?.global) return [i, d.sec, d.off];
  }
  return null;
}

/** Duplicates, then undefined symbols, each once and in increasing order. */
export function symbolErrors(objs: Obj[], table: DefTable): LinkError[] {
  const dups = new Set<number>();
  const globals = new Map<number, number>();
  for (const d of table.values()) {
    if (d.count > 1) dups.add(d.sym);
    if (d.global) globals.set(d.sym, (globals.get(d.sym) ?? 0) + 1);
  }
  for (const [s, n] of globals) if (n > 1) dups.add(s);
  const undefinedSyms = new Set<number>();
  objs.forEach((ob, o) => {
    for (const s of ob.references()) {
      if (lookup(objs, table, o, s) === null) undefinedSyms.add(s);
    }
  });
  const byNumber = (a: number, b: number) => a - b;
  const out: LinkError[] = [];
  for (const s of [...dups].sort(byNumber)) out.push([DUPLICATE, s]);
  for (const s of [...undefinedSyms].sort(byNumber)) out.push([UNDEFINED, s]);
  return out;
}
