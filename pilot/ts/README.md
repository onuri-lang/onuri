# TypeScript baseline for the pilot

ADR-0001 graduation criterion 4 compares AI first-try success against Python, TypeScript and
Rust. A TypeScript agent gets the task text from `../tasks/` plus the notes below (and nothing
about Onuri). Grade with `onuri_interp::pilot::grade_ts(task, src, true)` or
`pilot grade <task> ts <file>`; it needs `node` (v22.18 or later, which runs TypeScript by
stripping the types) on `PATH`.

## Notes given to the agent

Write the program in TypeScript, in one file, run by Node.js 24 as an ES module (standard library
only, no packages). Node removes the type annotations and does not type-check, so only
TypeScript syntax that can simply be erased is allowed: no `enum`, no `namespace`, no
constructor parameter properties (`constructor(public x: number)`). Where the task text says:

- `#[entry] fn main()`: write a function `main()` and call it at the end of the file. The
  program ends when nothing is left to run (an `async` main is fine); do not call
  `process.exit` (exiting counts as not finishing).
- the `extern fn` block: do not declare or import anything. The host functions are already
  provided in a global object `host` with the same names: `host.input_len()`, `host.input(i)`,
  `host.output(v)`, `host.file_open(id)`, `host.file_read(h)`, `host.file_close(h)`,
  `host.conn_open(id)`, `host.conn_send(h, v)`, `host.conn_close(h)`. All values are `number`;
  `u32` values must be integers from 0 to 4294967295 and `i32` handles are the numbers the host
  gave you.
- `#![cap(no_heap)]` or any `#[cap(...)]` attribute: omit it.
- `u32`, `u64`, `i32` and `f64`: `number` (integers are exact up to 2^53; `bigint` is also
  allowed). The bit operators `& | ^ ~ << >>` work on signed 32-bit integers: `x >>> 0` turns
  the result back into a `u32`, and `>>>` is the unsigned right shift.
- `resource struct` with a destructor: a class with a method that closes the resource; make sure
  it is called exactly once, at the point the task requires.
- "do not use the heap" and "without copying": write the program the natural way for
  TypeScript; these rules are not checked for TypeScript.

A host call with a bad argument (an index out of range, a handle that is not open, for example
closing twice) ends the program with an error. Every file and connection must be closed by the
end. Write results only with `host.output`; anything printed is discarded.

## What is checked

The same cases, outputs and trace (opens, sends, closes, outputs) as the Onuri grader
(`interp/src/pilot.rs`). The grader writes the submission to `main.ts` next to a `package.json`
with `"type": "module"`, first strips its types and checks the syntax (an error, or TypeScript
syntax that cannot be erased, counts as not compiled), then runs `node pilot_rt.ts <input>` for
each case in a temp dir with stdin closed and output to files. `pilot_rt.ts` (`prelude.ts`) sets
up `host`, imports `main.ts` and writes the results. The results are written once the event loop
is empty. An uncaught exception (also in async code or an unhandled promise rejection),
`process.exit`, or a host error fails the case. Each case runs in a fresh temp dir with a fresh
key; the runtime captures what it uses before the submission runs and exits through Node's
internal `process.reallyExit`, so `exit` listeners cannot rewrite the results. This is not a
sandbox: see "What the graders guard against" in `../README.md`. The heap and copy rules are not checked. A run is stopped after 30 seconds.
