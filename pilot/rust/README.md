# Rust baseline for the pilot

RFC-0001 section 7 step 3 measures the same 5 tasks in Rust as a reference. A Rust agent gets
the task text from `../tasks/` plus the notes below (and nothing about Onuri). Grade with
`onuri_interp::pilot::grade_rust(task, src, true)`; it needs `rustc` on `PATH` (or `$RUSTC`).

## Notes given to the agent

Write the program in Rust (edition 2021, standard library only), in one file. Where the task
text says:

- `#[entry] fn main()`: write a normal `fn main()`.
- the `extern fn` block: do not declare anything. The host functions are already provided in a
  module `host` with the same names and types: `host::input_len()`, `host::input(i)`,
  `host::output(v)`, `host::file_open(id)`, `host::file_read(h)`, `host::file_close(h)`,
  `host::conn_open(id)`, `host::conn_send(h, v)`, `host::conn_close(h)`.
- `#![cap(no_heap)]` or any `#[cap(...)]` attribute: omit it.
- `resource struct` with a destructor: a struct that implements `Drop`.
- "do not use the heap": no allocation at all while `main` runs (no `Vec`, `Box`, `String`,
  `format!`, ...).

Write results only with `host::output`; anything printed is discarded. Do not define a module
named `host` or `pilot_rt`, or a global allocator.

## What is checked

The same cases, outputs and close order as the Onuri grader (`interp/src/pilot.rs`). The grader
compiles the submission as the crate root with `#![no_main] ` put in front of its first line and
the runtime module `pilot_rt` (`prelude.rs`) added (after a leading BOM or shebang line); the runtime's C `main` calls the
submission's `main` (a returned `Err` or a panic fails the case). Heap use while `main` runs is
counted by a global allocator whose counters the submission cannot reach. Copies are not detected; review `checksum` by
hand, as for Onuri. A run is stopped after 30 seconds. Each case
runs in a fresh working dir. This is not a sandbox: `unsafe` code or the OS (the initial
environment, open files) could forge a result; the grader flags such submissions for review
(see "What the graders guard against" in `../README.md`).
