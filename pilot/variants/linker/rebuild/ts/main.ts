// linker: assembles the object files of the input, links them, and outputs the image and the
// map of global symbols, or the errors.

import { type LinkError, Stop, TOO_BIG } from "./errors.ts";
import { Layout } from "./layout.ts";
import type { DefTable, Obj } from "./objects.ts";
import { read } from "./reader.ts";
import { symbolErrors } from "./symbols.ts";

const MAX_IMAGE = 160;

function fail(errors: LinkError[]): void {
  host.output(errors.length);
  for (const [code, value] of errors) {
    host.output(code);
    host.output(value);
  }
}

function main(): void {
  const words: number[] = [];
  const n = host.input_len();
  for (let i = 0; i < n; i++) words.push(host.input(i));
  let base: number;
  let objs: Obj[];
  let table: DefTable;
  try {
    [base, objs, table] = read(words);
  } catch (e) {
    if (!(e instanceof Stop)) throw e;
    fail([[e.code, e.pos]]);
    return;
  }
  const symErrors = symbolErrors(objs, table);
  if (symErrors.length > 0) return fail(symErrors);
  const lay = new Layout(base, objs, table);
  if (lay.size() > MAX_IMAGE) return fail([[TOO_BIG, lay.size()]]);
  const [image, overflows] = lay.image();
  if (overflows.length > 0) return fail(overflows);
  host.output(0);
  host.output(image.length);
  for (const w of image) host.output(w);
  for (const a of [...lay.first, lay.end]) host.output(a);
  const m = lay.symbolMap();
  host.output(m.length);
  for (const [a, sym] of m) {
    host.output(sym);
    host.output(a);
  }
}

main();
