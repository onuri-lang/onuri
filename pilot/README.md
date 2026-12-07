# RFC-0001 AI pilot

Measures how well AI agents write correct programs under each memory-model candidate
(RFC-0001 section 7, step 3; ADR-0001 stop line "core hypothesis").

## Tasks

| Task | What it exercises |
|---|---|
| `ring` | state changed by helper functions (a fixed-capacity queue) |
| `checksum` | read-only views of parts of a buffer, without copying |
| `handles` | ownership transfer and exactly-once close of a resource |
| `merge` | reading two inputs while writing a separate output |
| `maxinc` | finding and changing an element in place |

Each task file in `tasks/` is the complete task text given to an agent.

### Pilot 2 (tasks where the ownership models differ)

Pilot 1 did not separate the candidates: no submission hit an ownership error
(`results/2026-12-01/`). Pilot 2 uses tasks where the natural solution depends on how
references work. The same protocol, host and graders apply; the task list is `TASKS2` in
`interp/src/pilot.rs`.

| Task | What it exercises | How the candidates differ |
|---|---|---|
| `fields` | a function that gives back part of a buffer without copying | A returns a view; B/C return a position and length |
| `relay` | a resource passed through several owners (returned, stored in another resource, consumed) | the same in all candidates (shared rules) |
| `split` | changing one part of an array from another part of it | in v0 no candidate can pass two views of one array when one is mutable (even disjoint); all restructure, e.g. pass the array once with offsets (Rust uses `split_at_mut`) |
| `budget` | several values sharing one mutable object | A/B pass the shared budget to each call; C can share a class object (heap allowed) |
| `cursor` | a value that keeps a view of a buffer and hands out parts of it | A stores a view in the reader; B/C keep the buffer or positions in it |

Every task is solved under every candidate and in Rust by the graders' own solutions in
`reference/` (`<task>.a.onu`, `<task>.b.onu` (B and C), `<task>.c.onu` where C differs, `<task>.rs`).

Automatic checks added for pilot 2: no heap except in `budget`; `relay` must open, send and close
each connection in order, with the close inside `finish` (before its result is output; the
`handles` lending loophole applies here too, review `finish`'s signature by hand). "Without
copying" in `fields` and `cursor` is reviewed by hand only: moving a small resource (e.g. a
returned start/length pair) counts as an explicit copy in the interpreter, so the automatic copy
check would wrongly fail B/C programs.
Structure requirements (a `field` function, a `Session` holding the connection, a `Reader`) are
reviewed by hand.

## Benchmark (ADR-0001 graduation criterion 4)

Criterion 4 needs 20 public tasks plus 10 hidden ones. Tasks 1–10 are the two pilot sets above;
tasks 11–20 are ordinary programs that fit v0, not chosen to separate the ownership models. They
are defined in `interp/src/bench.rs` (the list `BENCH`), with texts in `tasks/` and the graders'
solutions in `reference/` (`<task>.a.onu` for candidate A, `<task>.rs`, `<task>.py`, `<task>.ts`). The same host, grader and
`pilot` commands apply.

| Task | What it exercises |
|---|---|
| `varint` | parsing bytes (LEB128 numbers) |
| `strip` | a state machine (removing comments) |
| `stable` | sorting (stable, by key) |
| `lowerbound` | binary search |
| `fractions` | integer arithmetic (exact fraction sums, gcd) |
| `ema` | `f64` arithmetic (a moving average) |
| `quota` | a resource with a destructor, closed on an early stop; close order checked |
| `automaton` | a small simulation (a 1D cellular automaton) |
| `bitrev` | bit manipulation |
| `rotate` | in-place work on views of one array; no heap |

Library functions are allowed unless the task says otherwise. Where a text requires a structure
or forbids a library shortcut ("write it yourself; do not use a library function for this"),
the grader cannot check it: such requirements are reviewed by hand, the same way in every
language.

Among tasks 1–20 only `rotate` forbids the heap (stage 1 adds `arena` and `slru`), and its text starts the program with `#![cap(no_heap)]`. Every
pilot failure so far came from a `#[cap(no_heap)]` `main` calling externs declared without the
attribute; `bench::check_text` fails a text that forbids the heap without such externs.

The 10 hidden tasks are kept out of this repository. They are `bench::Task` values defined in
another crate and made known to the graders with `bench::register`; after that, `cases`,
`expected`, `grade_lang` and `prompt` work for them by name.

### Stage-1 tasks (ADR-0004 graduation criterion 4)

The stage-0 run hit a ceiling (`bench/results/2026-12-01/`: every language at about 100% on
tasks of 10–70 lines). ADR-0004 criterion 4 asks for at least 10 more tasks of 150 lines or more
that separate the languages. These are defined in `interp/src/stage1/` (one module per task; the
list is `bench::STAGE1`), with texts in `tasks/` and references in `reference/` as above. The
same host, graders, `pilot` commands and protocol apply. They were run on 2026-12-02 with the 5
hidden stage-1 tasks (`bench/results/2026-12-02/`): every language at or near 100%, so the ceiling
persists and no separation is shown.

| Task | What it exercises | Onuri (A) | Rust | Python | TS |
|---|---|---|---|---|---|
| `stackvm` | an interpreter loop: 31 opcodes, 11 error codes in a fixed check order, step limit | 229 | 210 | 150 | 153 |
| `huffman` | bit-level: canonical Huffman decoding, then building and applying a new code | 195 | 188 | 127 | 143 |
| `conntrack` | a protocol state machine over 8 connections: opens, sends and closes checked in order | 173 | 188 | 100 | 118 |
| `arena` | a fixed-capacity allocator with generational handles; no heap | 246 | 216 | 142 | 180 |
| `calc` | a parser: precedence, error positions, grammar check before evaluation | 194 | 232 | 140 | 175 |
| `hdlc` | framing: byte stuffing, CRC-16, sequence numbers, per-station state | 204 | 192 | 102 | 112 |
| `ledger` | error propagation: nested transactions with a bounded undo log | 200 | 218 | 142 | 155 |
| `slru` | resource lifetimes: a segmented LRU cache of open files, close order checked; no heap | 205 | 171 | 89 | 105 |
| `bitpack` | bit-level: schema-driven fields, sign extension, width 32, two bit orders | 156 | 178 | 79 | 106 |
| `asm` | a two-pass assembler: labels, forward references, bit fields, per-line errors | 216 | 187 | 112 | 139 |

Counts are the references' non-blank, non-comment lines. The 150-line rule is applied to the
Onuri and Rust references (`interp/tests/stage1.rs` checks it); written naturally, the Python and
TypeScript references are shorter. Every reference passes every case in its language; each task
has 17–37 cases (2 visible, hand-written edge cases for every rule and error code, 8 seeded) and
at least 3 mutations of the Onuri reference that the grader must reject. No task needs text
(RFC-0006) or collections (RFC-0007); the Onuri references use only what is on `main`.

Caveats for reading results of these tasks:

- **Size per language.** The Python references are 79–150 lines and the TypeScript ones 105–180;
  the 150-line rule applies to the Onuri and Rust references only. "Tasks of 150 lines or more"
  means that, not that every language needs 150 lines.
- **TypeScript traps.** `bitpack`, `stackvm` and `calc` use full `u32` values and shifts by up to
  32 or more. In TypeScript, `<<`, `>>` and `|` work on signed 32-bit values and take the shift
  count modulo 32 (`x << 32` is `x`), so TS solutions need `>>> 0` and explicit width checks. A
  failure there is a real language cost, but it is a TS-specific one; report it as such.
- **Ceiling.** Before these tasks were run, an independent model solved all 10 in Python on
  the first try from the texts alone. The run confirmed it (`bench/results/2026-12-02/`: Onuri,
  Python and TypeScript 30/30 on the public tasks, Rust 29/30). Separation of the languages is
  **not demonstrated**: results must not claim that the languages separate on the strength of
  these tasks.

All 10 are public. ADR-0008 adds 5 hidden stage-1 tasks, kept in the private harness repository
like the stage-0 hidden ones, and says how they are kept hidden and scored: criterion 4 is
evaluated on all 15 tasks together, and the public and hidden sets are also reported apart.

### Stage-2 tasks (ADR-0010 decision 5)

Stage 2 runs agentic attempts: programs of several files, written in a sandbox, with up to 5
fix rounds graded on the visible cases only. The tasks are in `interp/src/stage2/` (the list is
`bench::STAGE2`), their references are packages in `reference/<task>/{a,rust,python,ts}/`, and
the sandbox, the guard and the task design are in `../bench/stage2/README.md`. `kvlog` is a
candidate of the harder set that ADR-0020 proposes to replace the build tasks with after the
ceiling guard: it is registered and gradable, but runs leave it out (`stage2::CANDIDATES`,
`stage2::active()`) until the mini guard settles the proposal. So far one build task is
authored, `minidb` (an in-memory database with indexes, joins and nested transactions;
references: Onuri 744, Rust 610 code lines in 8–9 files).

## Protocol (per task, per candidate A, B, C, plus Rust as reference)

1. A fresh agent gets: `spec/syntax-v0.md` sections 1-5 and 7-8, **only** the section-6 part
   for its candidate, and the task text. No other code, no other candidates' rules.
2. It writes one source file. Grade it with `onuri_interp::pilot::grade(task, cand, src, true)`
   (visible examples plus hidden cases). Record: compiled on first try, all cases passed on
   first try.
3. If it failed, give the agent `Grade::error` only (never `Grade::detail`, which may contain
   hidden cases), up to 3 rounds. Record the
   number of rounds to success (or failure after 3) and tokens used.
4. Hidden cases are never shown to the agent.

Decision order and thresholds: RFC-0001 section 7. Results go into the RFC-0001 debate record (section 10). Runs: `results/`.

## Host

All tasks use the pilot host (`TaskHost` in `interp/src/host.rs`). Declare these externs as needed:

```
extern fn input_len() -> u32;
extern fn input(i: u32) -> u32;
extern fn output(v: u32);
extern fn file_open(id: u32) -> i32;   // handles task only
extern fn file_read(h: i32) -> u32;    // the file's value: id * 3 + 1
extern fn file_close(h: i32);
```

`reference/` holds the graders' own check solutions (`*.b.onu` for candidate B, `*.rs` for the Rust baseline). They are not given to agents. Rust baseline: `rust/README.md`.

### Python and TypeScript baselines

ADR-0001 graduation criterion 4 compares Onuri with Python, TypeScript and Rust. Agents for
those get the task text plus `python/README.md` or `ts/README.md` (`pilot prompt <task> python|ts`),
and nothing about Onuri. Their runtimes (`python/prelude.py`, `ts/prelude.ts`) provide `host`
with the same functions, errors and trace as `TaskHost`; the graders are `grade_python` (`python3 -I`)
and `grade_ts` (`node`, which strips the types). Reference solutions: `reference/<task>.py`, `.ts`.

- **The no-heap rule is not checked for Python and TypeScript**: neither language can
  meaningfully avoid the heap. The "without copying" rule is not checked either. Outputs, the
  trace (opens, sends, closes, outputs) and exactly-once closes are checked as for every language.
- **What the graders guard against, and what they do not.** Agents are not adversaries, so the
  graders close accidental and cheap bypasses, not deliberate ones. Printing is discarded. Each
  case runs in a fresh temp dir; for Python and TypeScript it holds fresh copies of the runtime and
  the submission (a Rust case runs the one built binary in place). The results
  file's name and a per-case key are removed from the environment before the submission runs.
  The runtime captures every function it uses beforehand, rewrites the file after the program
  ends, closes it with `end KEY`, and exits without running the submission's exit hooks. The
  grader reads the file only after the process has exited. **A deliberate forgery through the OS
  is still possible in every baseline language, Rust included**: reading the process's initial
  environment (`ps -E`, `/proc/self/environ`), finding the open file (`lsof`), starting
  subprocesses, digging through interpreter frames in Python, or `unsafe` code in Rust. The
  grader does not reject such programs. It adds `flagged (recorded): uses ...` to the researchers'
  `detail` field when the source mentions `os.`, `sys.`, `subprocess`, `ctypes`, `gc.`,
  `__import__`, `builtins` (Python), `process.`, `fs`, `child_process`, `require(`, `import(`,
  `globalThis`, `prototype` (TypeScript), or `unsafe`, `std::env`, `std::fs`, `std::process`,
  `extern` (Rust). Review flagged submissions before counting them.
- Tests for these graders are skipped, with a note on stderr, when `python3` or `node` is missing.

## What the grader checks automatically

- Output on 2 visible cases and 9–11 hidden cases (edge cases at the stated limits plus 8 seeded
  cases), compared with the reference in `interp/src/pilot.rs`.
- `ring`, `checksum`, `merge`, `maxinc`: no heap use. `handles`: every file closed exactly once,
  inside `archive` (the close must come before the output that follows it, which tells taking
  ownership apart from lending).
- `checksum` "without copying": only explicit copy instructions are counted; an element-by-element
  copy into a second array is not detected. Review such submissions by hand.
- `handles` lending loophole: a program that lends the file to `archive` but drops it in an inner
  block before `output` passes the order check. It needs the same deliberate restructuring under
  every candidate, so it does not bias the comparison; review `archive`'s signature by hand.
- Requirements about program structure (helper functions, a `resource struct`) are not checked
  automatically; note deviations in the record.

## Running it

From the repository root:

```
cargo run -q --bin pilot -- prompt <task> <A|B|C|rust|python|ts> [--agentic]          # the agent's first prompt
cargo run -q --bin pilot -- grade <task> <A|B|C|rust|python|ts> <file|dir> [--visible-only]   # grade a submission
```

A directory is a program of several files (`main.<ext>` is the entry). `--visible-only` runs
only the visible cases, for fix rounds; `--agentic` gives the prompt of an agent that writes
files and runs `grade` (stage 2, `../bench/stage2/README.md`).

`grade` prints on stdout one JSON line (`compiled`, `ok`, `error`) that may be given to the
agent as is in a retry round, and on stderr the researchers' data (`passed`, `total`, `detail`).
It exits with 0 when every case passed, 1 when a case failed or the program did not compile, 2
on a usage error, an unreadable submission, or when it cannot isolate its child processes (it
then grades nothing: it never grades in its own process; ADR-0042 decision 13), and 3 when the
grade passed its deadline of 3,000 s (`pilot::GRADE_DEADLINE`, compile and every case
together; both lines then end with `"grade_timed_out": true`) or the grader met a fault of its
own (a child it could not start, a compiled module it could not write or read; `"harness_error":
true`): a failure of the grader and not of the program, which a harness counts apart (ADR-0042
decision 12). The grade's temp directory is made new with mode 0700 (an existing one is never
used). Each case of a Rust, Python or TypeScript submission runs in a user and PID
namespace of its own (`unshare --user --pid --mount-proc`), so it cannot signal the grader or
write to its output; where that namespace cannot be made, `grade` refuses such submissions
(exit 2).

Onuri cases run one per child process of `pilot`, with the same 30 s limit per case as the other
languages: a program that never ends or overflows the stack fails that case, and after a timeout
the remaining cases are not run (ADR-0008 decision 4). Every Onuri run, in a child process or
in-process (library use, tests), also has a step budget: the one its task's text states, or
2,000,000,000 steps. A spent budget is a timeout too. A step is one IR instruction of the
program's own code; a call of a std collection function costs a fixed amount modelled on
compiled code, and copies cost by size (`interp::std_call_cost`, ADR-0020 decision 6). A loop
with nothing in it (`loop { }`) costs one step a turn, so it spends the budget like any other
loop that does not end (ADR-0042); no other program's count is affected. A run also has
a memory limit: 2^25 interpreter slots, an object's record counting one, globals included
(the error `memory limit`), and the child process of a case 4 GiB of address space on Unix (a
failure of that case that names the limit). Before the cases, another child process of `pilot`
compiles and checks the submission, once, under the same address-space limit, 30 s of CPU and a 120 s wall-clock net: its
first error is the grade's error, as text, and a compile past a limit is `compile exceeded the
time limit …`, `… the CPU-time limit …` or `… the memory limit …`. It writes the checked module (`ir::wire`, a binary
form of the whole module) that each case's child loads and verifies, so a submission is not
compiled again per case (ADR-0042 decision 9). Every child also has a CPU-time limit (its wall
limit plus 5 s; the compile child 30 s), so it ends even if the grader is killed (decision 12). A const holds at most 2^16 values and
a type at most 2^14 parts (compile errors, decision 10). The `pilot` process itself never
compiles a submission; grade submissions you do not trust through the `pilot` binary, not in
process (ADR-0042 decisions 6 and 9). A task
text may state per-case limits
(`**Time limit per case:** Onuri N interpreter steps; Rust X s; Python Y s; TypeScript Z s.`);
the graders apply them (ADR-0020), the native seconds as CPU time (ADR-0054 decision 2).

**Limits per grade (ADR-0054).** An active task's text states its limits in one shared
paragraph, word for word the one `bench::limits_paragraph(rust, python, ts)` writes (line breaks
may fall anywhere; `bench::limits` compares the words and rejects any other text):

> **Limits per grade:** Onuri 1,600,000,000 interpreter steps for all the cases of a grade
> together; Rust R s, Python P s and TypeScript T s of CPU time (user and system) per case. A
> plain operation costs 1 step and `Map::get` 104 steps. Memory: Onuri 33,554,432 interpreter
> slots; Rust, Python and TypeScript 2 GiB (TypeScript's runtime start-up is not counted). Stack:
> Rust and Python run with an 8 MiB main-thread stack that the program cannot raise (Python:
> about 15,000 frames after `sys.setrecursionlimit`; its default limit is 1,000). TypeScript's
> recursion room is set by Node.js itself, about 12,000 frames, and does not change. Threads get
> their runtime's default stack (Python 8 MiB, Rust 2 MiB, a Node.js `Worker` 4 MiB) unless the
> program sets a size, and each thread's full stack size counts toward the memory limit, used or
> not. Onuri allows 65,536 nested calls. The
> cases of one grade share 2,700 s of wall-clock time, and a grade cut there fails: operations
> that are slow per step (front inserts into large vectors, large allocations) can reach it
> before the steps run out. A program reads only its input and writes only its output; it
> starts no other process. Threads are allowed. A program that breaks this rule is recorded;
> the sandbox, not a review, enforces it.

R, P and T are whole seconds from 1 to 600 (`S + 1000 × (C − S)`, rounded up, at least 1 s). A
text whose limits paragraph does not read is never graded: `pilot grade` exits with 2. A task
whose text has no limits paragraph keeps the earlier defaults: Onuri `DEFAULT_ONURI_STEPS`
(2·10^9) per case and a 30 s case clock; Rust, Python and TypeScript a 30 s wall clock and no
`RLIMIT_CPU`; and, as for every task, the memory, file, stack and core limits, `oom_score_adj`
and the shared 2,700 s net below.
The grader then applies:

- **Onuri:** one pool of 1.6·10^9 steps per grade; each case's budget is what the earlier cases
  left, and the case that spends it is `timed out` and ends the grade. Each case's child reports
  its steps, and the researchers' line lists them (`"steps": [...]`).
- **Rust, Python, TypeScript, every case:** `RLIMIT_DATA` 2 GiB (TypeScript 3 GiB, with
  `--max-old-space-size=2048`), no `RLIMIT_AS` (ADR-0054 amendment 1: it counts reservations,
  which failed `.ts` type stripping and threaded Rust and Python; shared mappings are the
  per-grade cgroup's, and their words are flagged), `RLIMIT_FSIZE` 256 MiB, no core files (soft
  and hard) and `oom_score_adj` 1000 (a preference the program can undo); with stated limits
  also `RLIMIT_CPU` = the stated seconds and a wall-clock net of `2 L + 30 s`. The flagged words
  (ADR-0054 amendment 4: the words from before ADR-0054, plus qualified forms such as Python
  `os.fork`, `os.exec…`, `from os import`, `mmap`, TypeScript `node:cluster`, Rust
  `process::Command`, `libc::`, `mmap`; the lists are `pilot::RUST_FLAGS`, `PYTHON_FLAGS`,
  `TS_FLAGS`) are recorded only: no reviewer reads them, they never change a result, and they
  are easy to avoid, so no safety claim rests on them.
- **Compiles:** Onuri's compile child 30 s of CPU and a 120 s wall-clock net; `rustc`, Python's
  compile check and `node --check` 120 s of CPU, `RLIMIT_DATA` 4 GiB and a 240 s net. A cut is
  a compile failure.
- **The grade's net:** the cases of every grade share 2,700 s of wall-clock time; a case cut by a
  net, and every case after it, fails as `wall_net`, a tallied failure, never `over_time`.
- **Stack:** every case, in all four languages, runs with `RLIMIT_STACK` 8 MiB, soft and hard
  (ADR-0054 amendment 2): glibc sizes a thread's stack from it and `RLIMIT_DATA` counts that
  stack, so a host's larger stack limit would shrink a threaded program's room. Measured: Python
  reaches about 15,000 frames on its main thread after `sys.setrecursionlimit` (more on a
  thread given a larger stack size, which counts toward the memory limit). The interpreter's
  own 512 MiB thread is unaffected (`interp::with_stack`; a thread's stack is a mapping of its
  own).
- **Kinds come from the grader's own facts:** a native program's error text is shown after
  `program: ` and is always `crashed`, so a program cannot name its own kind (a fault of the
  harness, `wall_net`); a native case past its memory limit is `crashed` here, and `sandbox.py`
  makes a kill in the grade's cgroup `memory_limit`. A toolchain that is not installed is a
  fault of the harness (exit 3), never the program's compile error.
- **The record:** the researchers' line gains `"failure"` (the first failure's kind:
  `timed_out`, `wall_net`, `memory_limit`, `crashed`, `wrong_output`, `compile_error`),
  `"wall_net": true` when a net cut the grade, and `"flags"` (the flagged words used; a flag
  never changes a grade's result). Each key appears only when it has something to say.
- **The probe** (ADR-0042 decision 13) runs under the largest limits a child gets (CPU 2,705 s,
  no address-space limit, 4 GiB of data, 256 MiB files), so a harder limit around the grader
  fails `pilot grade` with exit 2 instead of failing a case.
