// Pilot runtime for TypeScript submissions (RFC-0001 pilot, ADR-0001 criterion 4).
//
// The grader writes the submission to `main.ts` (an ES module, next to a `package.json` with
// `"type": "module"`) and runs `node pilot_rt.ts <input...>` (this file is `pilot_rt.ts`). It
// reads the input, sets up the global `host` (the same functions and errors as `TaskHost` in
// interp/src/host.rs), imports `main.ts`, and writes the trace to the results file as `out V` /
// `close ID` / `open ID` / `send V` lines and then `end KEY`. The results file and the key come
// from `PILOT_OUT` / `PILOT_KEY`, which are removed from the environment before the submission
// runs; they live only in this module's scope. The file is rewritten from the start at the end,
// so anything the submission wrote to it is discarded.

import * as fs from "node:fs";

const fd = fs.openSync(process.env.PILOT_OUT!, "w");
const key = process.env.PILOT_KEY!;
delete process.env.PILOT_OUT;
delete process.env.PILOT_KEY;
const inp = process.argv.slice(2).map(Number);
process.argv.splice(2);
const trace: string[] = [];
const handles = new Map<number, number>(); // open handle -> file or connection id
let next = 1;

function fail(msg: string): never {
  fs.writeSync(2, msg + "\n");
  process.exit(3);
}

const show = (v: unknown) => (typeof v === "string" ? JSON.stringify(v) : String(v));

function u32(v: unknown, what: string): number {
  if (typeof v !== "number" || !Number.isInteger(v) || v < 0 || v >= 2 ** 32) {
    fail(`${what}: ${show(v)} is not a u32`);
  }
  return v as number;
}

function slot(h: unknown, what: string): number {
  if (typeof h !== "number" || !handles.has(h)) fail(`${what} on handle ${show(h)}, which is not open`);
  return h as number;
}

function fileOpen(id: number): number {
  const h = next++;
  handles.set(h, u32(id, "file_open"));
  return h;
}

function close(h: number, what: string): void {
  const s = slot(h, what);
  trace.push(`close ${handles.get(s)}`);
  handles.delete(s);
}

(globalThis as any).host = Object.freeze({
  input_len: (): number => inp.length,
  input(i: number): number {
    if (typeof i !== "number" || !Number.isInteger(i) || i < 0 || i >= inp.length) {
      fail(`input(${show(i)}) is out of range (len ${inp.length})`);
    }
    return inp[i];
  },
  output(v: number): void {
    trace.push(`out ${u32(v, "output")}`);
  },
  file_open: fileOpen,
  file_read: (h: number): number => (handles.get(slot(h, "file_read"))! * 3 + 1) >>> 0,
  file_close: (h: number): void => close(h, "file_close"),
  conn_open(id: number): number {
    trace.push(`open ${u32(id, "conn_open")}`);
    return fileOpen(id);
  },
  conn_send(h: number, v: number): void {
    slot(h, "conn_send");
    trace.push(`send ${u32(v, "conn_send")}`);
  },
  conn_close: (h: number): void => close(h, "conn_close"),
});

try {
  await import("./main.ts");
} catch (e) {
  // One line, naming the submission's own line.
  const at = e instanceof Error ? /main\.ts:\d+(:\d+)?/.exec(e.stack ?? "") : null;
  const msg = e instanceof Error ? `${e.name}: ${e.message}` : `uncaught ${show(e)}`;
  fail(at ? `${msg} (${at[0]})` : msg);
}
if (handles.size > 0) fail(`${handles.size} file(s) or connection(s) were never closed`);
fs.ftruncateSync(fd, 0);
fs.writeSync(fd, trace.map((t) => t + "\n").join("") + `end ${key}\n`, 0);
process.exit(0);
