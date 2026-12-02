// Pilot runtime for TypeScript submissions (RFC-0001 pilot, ADR-0001 criterion 4).
//
// The grader writes the submission to `main.ts` (an ES module, next to a `package.json` with
// `"type": "module"`) and runs `node pilot_rt.ts <input...>` (this file is `pilot_rt.ts`) in a
// fresh directory per case. It reads the input, sets up the global `host` (the same functions
// and errors as `TaskHost` in interp/src/host.rs), imports `main.ts`, and when the event loop is
// empty writes the trace to the results file as `out V` / `close ID` / `open ID` / `send V` lines
// and then `end KEY`. The results file and the per-case key come from `PILOT_OUT` / `PILOT_KEY`,
// which are removed from `process.env` before the submission runs; they live only in this
// module's scope. The file is rewritten from the start at the end, so anything the submission
// wrote to it is discarded.
//
// Every function the runtime uses is captured before the submission runs, and the trace and
// handle table avoid prototype methods, so patching `process`, `fs` or built-in prototypes does
// not switch the checks off. The runtime ends the process with `process.reallyExit` (Node's
// internal exit, which `process.exit` calls after the `exit` event), so `exit` listeners of the
// submission never run after the results are written.
//
// ponytail: not a sandbox. A submission that reads the process's initial environment through
// the OS could forge a result. That is deliberate cheating, not a mistake an agent makes; the
// grader flags submissions that use `process.`, `fs`, `child_process`, `require(` or `import(`.

import * as fs from "node:fs";

const writeSync = fs.writeSync;
const ftruncateSync = fs.ftruncateSync;
const isInteger = Number.isInteger;
const on = process.on.bind(process);
const proc = process as unknown as { reallyExit?: (code: number) => never };
const reallyExit: (code: number) => never = proc.reallyExit ?? process.exit.bind(process);

const fd = fs.openSync(process.env.PILOT_OUT!, "w");
const key = process.env.PILOT_KEY!;
delete process.env.PILOT_OUT;
delete process.env.PILOT_KEY;
const inp: number[] = [];
for (let i = 2; i < process.argv.length; i++) inp[i - 2] = Number(process.argv[i]);
process.argv.length = 2;
// Plain arrays and objects written by index, so no prototype method is involved.
const trace: string[] = [];
const handles: Record<number, number> = Object.create(null); // open handle -> id
let open = 0;
let next = 1;
let imported = false;

function record(t: string): void {
  trace[trace.length] = t;
}

function fail(msg: string): never {
  writeSync(2, msg + "\n");
  return reallyExit(3);
}

// Never runs the submission's own `toString`.
const show = (v: unknown) => (typeof v === "number" ? `${v}` : `a ${typeof v}`);

function u32(v: unknown, what: string): number {
  if (typeof v !== "number" || !isInteger(v) || v < 0 || v >= 2 ** 32) {
    fail(`${what}: ${show(v)} is not a u32`);
  }
  return v as number;
}

function slot(h: unknown, what: string): number {
  if (typeof h !== "number" || !(h in handles)) fail(`${what} on handle ${show(h)}, which is not open`);
  return h as number;
}

function fileOpen(id: number): number {
  const h = next++;
  handles[h] = u32(id, "file_open");
  open++;
  return h;
}

function close(h: number, what: string): void {
  const s = slot(h, what);
  record(`close ${handles[s]}`);
  delete handles[s];
  open--;
}

function describe(e: unknown): string {
  try {
    if (e instanceof Error) {
      // The innermost frame in a file of the submission (`main.ts` or a module it imports).
      const frames = `${e.stack}`.replace(/file:\/\/[^\s)]*\//g, "").match(/[\w.-]+\.ts:\d+(:\d+)?/g) ?? [];
      const at = frames.filter((f) => !f.startsWith("pilot_rt.ts"));
      return `${e.name}: ${e.message}${at.length ? ` (${at[0]})` : ""}`;
    }
  } catch {
    // Fall through: an odd error object still fails the run.
  }
  return `uncaught ${show(e)}`;
}

function finish(): never {
  if (!imported) fail("the program never finished (a top-level `await` never settled)");
  if (open > 0) fail(`${open} file(s) or connection(s) were never closed`);
  let data = "";
  for (let i = 0; i < trace.length; i++) data += trace[i] + "\n";
  ftruncateSync(fd, 0);
  writeSync(fd, data + `end ${key}\n`, 0);
  return reallyExit(0);
}

(globalThis as any).host = Object.freeze({
  input_len: (): number => inp.length,
  input(i: number): number {
    if (typeof i !== "number" || !isInteger(i) || i < 0 || i >= inp.length) {
      fail(`input(${show(i)}) is out of range (len ${inp.length})`);
    }
    return inp[i];
  },
  output(v: number): void {
    record(`out ${u32(v, "output")}`);
  },
  file_open: fileOpen,
  file_read: (h: number): number => (handles[slot(h, "file_read")] * 3 + 1) >>> 0,
  file_close: (h: number): void => close(h, "file_close"),
  conn_open(id: number): number {
    record(`open ${u32(id, "conn_open")}`);
    return fileOpen(id);
  },
  conn_send(h: number, v: number): void {
    slot(h, "conn_send");
    record(`send ${u32(v, "conn_send")}`);
  },
  conn_close: (h: number): void => close(h, "conn_close"),
});

// Errors in async code fail the run; the results are written once nothing is left to run.
on("uncaughtException", (e: unknown) => fail(describe(e)));
on("unhandledRejection", (e: unknown) => fail(describe(e)));
on("beforeExit", finish);
try {
  await import("./main.ts");
  imported = true;
} catch (e) {
  fail(describe(e));
}