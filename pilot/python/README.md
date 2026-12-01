# Python baseline for the pilot

ADR-0001 graduation criterion 4 compares AI first-try success against Python, TypeScript and
Rust. A Python agent gets the task text from `../tasks/` plus the notes below (and nothing about
Onuri). Grade with `onuri_interp::pilot::grade_python(task, src, true)` or
`pilot grade <task> python <file>`; it needs `python3` (3.9 or later) on `PATH`.

## Notes given to the agent

Write the program in Python 3.9 (standard library only), in one file. Where the task text says:

- `#[entry] fn main()`: write a function `main()` and call it at the end of the file (plain
  top-level code or `if __name__ == "__main__": main()` also work). The program ends when the
  file has run; do not call `sys.exit` or `os._exit` (exiting counts as not finishing).
- the `extern fn` block: do not declare anything. The host functions are already provided in a
  module `host` with the same names, which is available without an import (`import host` also
  works): `host.input_len()`, `host.input(i)`, `host.output(v)`, `host.file_open(id)`,
  `host.file_read(h)`, `host.file_close(h)`, `host.conn_open(id)`, `host.conn_send(h, v)`,
  `host.conn_close(h)`. Numbers are `int`; `u32` values must be from 0 to 4294967295 and `i32`
  handles are the ints the host gave you.
- `#![cap(no_heap)]` or any `#[cap(...)]` attribute: omit it.
- `u32`, `u64`, `i32` and the other integer types: `int`; `f64`: `float`.
- `resource struct` with a destructor: a class with a method that closes the resource; make sure
  it is called exactly once, at the point the task requires.
- "do not use the heap" and "without copying": write the program the natural way for Python;
  these rules are not checked for Python.

A host call with a bad argument (an index out of range, a handle that is not open, for example
closing twice) ends the program with an error. Every file and connection must be closed by the
end. Write results only with `host.output`; anything printed is discarded. Do not define or
replace anything named `host`.

## What is checked

The same cases, outputs and trace (opens, sends, closes, outputs) as the Onuri grader
(`interp/src/pilot.rs`). The grader writes the submission to `main.py`, first compiles it
(a syntax error counts as not compiled), then runs `python3 -I pilot_rt.py <input>` for each case
in a temp dir with stdin closed and output to files. `pilot_rt.py` (`prelude.py`) sets up `host`,
runs `main.py` as `__main__` and writes the results. An uncaught exception, `sys.exit` (with any
status, as leaving early in Rust or TypeScript), or a host error fails the case. Each case runs in
a fresh temp dir with a fresh key; the runtime binds what it uses before the submission runs. This
is not a sandbox: see "What the graders guard against" in `../README.md`. The heap and copy rules are not checked. A run
is stopped after 30 seconds.
