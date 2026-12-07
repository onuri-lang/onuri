# Naive variants of the active public stage-2 tasks (ADR-0054)

**Every program here is deliberately inefficient.** They are not references, not examples of
good style, and not solutions to copy. They exist to measure the residual bias of the limits of
ADR-0054 (decision 1, "The residual bias"; decision 4 item 4): naive programs graded in all four
languages under the limits the texts state, listing every one that passes in one language and
fails in another.

## Layout

`pilot/variants/<task>/<variant>/<lang>/` holds **only the files that differ** from
`pilot/reference/<task>/<lang>/` (`a` is Onuri, then `rust`, `python`, `ts`). A variant is the
reference package with these files put over it. `measure.py` (with its wrapper `spawn.c`)
measures the native limits and grades the native variants; its docstring gives the method. The
same change is made in all four languages,
in each language's own style, and each changed spot carries the comment `Deliberately
inefficient variant (ADR-0054): ...`. Every variant gives the reference's outputs on every case.

| Variant | What it is (ADR-0054 decision 1) |
|---|---|
| `worse1` | (a) one complexity class worse than the reference on its main work |
| `rebuild` | (b) the task's keyed table held in the standard hash map (`HashMap`, `dict`, `Map`, Onuri `Map`) and rebuilt, every entry inserted again into a fresh map, on every command |
| `worse2` | (c) two complexity classes worse |

| Task | `worse1` | `rebuild` (the table) | `worse2` |
|---|---|---|---|
| minidb | the sorted index's position search: binary search becomes a scan from the start | the key table of each database table | the scan rescans the prefix for every candidate |
| linker | each image word rescans every object word for the one placed at its address | the symbol definitions (keyed by object and symbol) | and recounts each candidate's offset by walking the words before it |
| regex | each counted step logs itself and recounts the log | the capture table (group to span), rebuilt on every counted step | the recount compares every log entry with every other |
| billing | an invoice is found by scanning the invoices for its number | the invoices, keyed by number | each candidate's slot is found by counting the invoices numbered at or below it |
| router | route lookup checks each candidate against every other route | the neighbour cache (address to MAC) | each inner route is found again by a scan |
| transport | the receiver's held bytes become an unordered list scanned per lookup | the held bytes, keyed by sequence number | each scan step rescans the list |
| sched | the first ready task is found by ranking every ready task against all others | the task table (number to task) | each comparison recomputes both ranks in a nested rescan |

The inputs of these tasks are small (at most 150–250 words), so most changes cost little in
absolute terms. That is a property of this set, recorded as found.

**Where the same code is a different change** (review of #231, N1 and N2). The variant code is
the same algorithm in every language, but the references it replaces differ, so in these cases
the change is not the same step down in every language:
- **`transport/worse1` and `worse2`.**
  - The Onuri and Rust references keep the held bytes in a fixed 8-slot array, shifted per
    delivery. The Python and TypeScript references use a dict or `Map`.
  - So the unordered list is a sideways move in Onuri and Rust. In Onuri, `worse1` even takes
    fewer steps than the reference: 1,731,232 against 1,739,104.
  - In Python and TypeScript it is a real step down from hashing.
  - Python's versions also call `_find` twice per delivery, where Onuri calls `find` once.
- **`minidb/worse1` and `worse2`.** The linear search replaces the C-coded `bisect` in Python,
  but a binary search written in the language itself in Onuri, Rust and TypeScript.
- **`linker/worse2`.**
  - Onuri recounts each word's offset by scanning every earlier item of the whole list
    (`q.obj == it.obj && q.sec == it.sec`).
  - Rust, Python and TypeScript walk only the earlier words of the same section.
  - So Onuri's inner loop is up to the number of sections times longer.

The first two make the native variants relatively slower, and the third makes Onuri's slower.
None of them changes a verdict here. Every variant concerned passes in all four languages, with
large margins: `linker/worse2` passes in Onuri at 381 times the reference's steps on its worst
case.

## Native limits: `S`, `C` and `L` (ADR-0054 decision 2, amendments 1 and 3)

Each run gives `L = S + 1000 × (C − S)`. **The stated limits come from ADR-0054 amendment 3**:
for each task and language, the smallest of 1, 2, 5, 10, 20, 50, 100, 200 and 500 s that is at
least 2.5 times the largest `L` recorded below, over all three measurements, gated or not:

| Task | Largest recorded `L`, s (Rust / Python / TypeScript) | Stated limit, s (Rust / Python / TypeScript) |
|---|---|---|
| minidb | 0.575 / 10.592 / 38.404 | 2 / 50 / 100 |
| linker | 1.045 / 7.228 / 64.222 | 5 / 20 / 200 |
| regex | 0.535 / 13 (review, rounded) / 53 (review, rounded) | 2 / 50 / 200 |
| billing | 0.540 / 11.474 / 52.307 | 2 / 50 / 200 |
| router | 0.826 / 8 (review, rounded) / 116 (review, rounded) | 5 / 20 / 500 |
| transport | 1.373 / 7.645 / 31.808 | 5 / 20 / 100 |
| sched | 1.191 / 11.747 / 49.587 | 5 / 50 / 200 |

The idle measurement (amendment 1) is below.

**Method** (`measure.py limits`; its docstring has the details).
- Host: the agents' machine (Pop!_OS 22.04, Intel i7-6700 with 8 threads, `powersave` governor,
  Python 3.10.12, Node.js v24.11.1, rustc 1.100.1).
- When: 2026-12-07 21:03–21:15 (+09:00), after the lanes were paused (ADR-0054 amendment 1).
- Load: the 1-minute average was 0.74–1.99 before and after every kept round. Rounds with a load
  of 2 or more before or after were run again (2 of 107 rounds). Every round's load is in the
  script's output.
- Each case runs as the grader runs it:
  - a fresh directory, the grader's prelude, `unshare --user --pid --fork --mount-proc
    --kill-child`;
  - Rust is compiled with the grader's own `rustc` command (no `-O`);
  - Python runs as `python3 -I pilot_rt.py`;
  - TypeScript runs as `node --no-warnings --max-old-space-size=2048 pilot_rt.ts`.
- Clock: the program's own CPU time (user + system), from `wait4` in `spawn.c`, which starts the
  program with `posix_spawnp` inside the namespace. Microsecond resolution.
- Rounds go round-robin. Each round runs every case of a task's reference once, and each case is
  followed by one `S` run of the same language. There are 5 rounds.
  - `C` is the largest per-case median.
  - `S` is a submission that only returns (Rust `fn main() {}`, Python `pass`, TypeScript
    `export {};`) with the grader's prelude, run on the regex cases in turn. It is the median of
    all its runs, 2,030 per language.

| | Rust | Python | TypeScript |
|---|---|---|---|
| `S` (median; lowest–highest run) | 1.102 ms (0.652–2.290) | 17.258 ms (16.452–46.660) | 105.358 ms (102.811–270.595) |

| Task | `C` Rust (case) | `C` Python (case) | `C` TypeScript (case) | `L` unrounded, s (Rust / Python / TypeScript) | `L` rounded up, s (stated before amendment 3) | Reference peak RSS, MiB |
|---|---|---|---|---|---|---|
| minidb | 1.676 ms (16) | 27.832 ms (15) | 143.656 ms (18) | 0.575 / 10.592 / 38.404 | 1 / 11 / 39 | 1.9 / 11.2 / 73.3 |
| linker | 1.890 ms (54) | 24.468 ms (36) | 156.257 ms (1) | 0.789 / 7.228 / 51.005 | 1 / 8 / 52 | 1.9 / 10.7 / 76.3 |
| regex | 1.636 ms (102) | 29.896 ms (89) | 158.034 ms (61) | 0.535 / 12.656 / 52.782 | 1 / 13 / 53 | 2.0 / 16.9 / 75.2 |
| billing | 1.322 ms (25) | 28.714 ms (33) | 157.559 ms (34) | 0.221 / 11.474 / 52.307 | 1 / 12 / 53 | 1.9 / 10.9 / 77.2 |
| router | 1.856 ms (43) | 25.175 ms (20) | 148.021 ms (36) | 0.755 / 7.935 / 42.769 | 1 / 8 / 43 | 1.9 / 10.8 / 73.4 |
| transport | 1.655 ms (25) | 24.885 ms (43) | 137.060 ms (13) | 0.554 / 7.645 / 31.808 | 1 / 8 / 32 | 1.9 / 10.9 / 75.0 |
| sched | 2.136 ms (36) | 28.987 ms (45) | 143.711 ms (26) | 1.035 / 11.747 / 38.459 | 2 / 12 / 39 | 1.9 / 11.0 / 76.4 |

**Head-room** (each limit at least 10 times the reference's peak, 2 times for `rustc`):
- Rust and Python: 2 GiB of data against at most 17 MiB, so more than 100 times.
- TypeScript: 2 GiB beyond start-up against at most 10 MiB beyond start-up (about 79 MiB at
  peak, about 69 MiB of it start-up).
- `rustc` on each Rust reference: peak RSS 154–166 MiB under a 4 GiB compile limit, so 24
  times.

**How stable `L` is.** Three measurements on this host:
- *first*: this PR's first commit, at load 1.2–4.8, with consecutive runs per case and a
  fork-and-exec wrapper;
- *review*: the reviewer of #231, at load 2.3–3.3, listing only the values that changed;
- *idle*: the run above.

Each cell gives the unrounded `L`, followed by that value rounded up.

| Task, language | first | review | idle |
|---|---|---|---|
| minidb rust | 0.031 (1) |  | 0.575 (1) |
| minidb python | 5.052 (6) |  | 10.592 (11) |
| minidb ts | 36.598 (37) |  | 38.404 (39) |
| linker rust | 1.045 (2) | 0.17 (1) | 0.789 (1) |
| linker python | 3.929 (4) |  | 7.228 (8) |
| linker ts | 64.222 (65) |  | 51.005 (52) |
| regex rust | 0.102 (1) |  | 0.535 (1) |
| regex python | 11.675 (12) | (13) | 12.656 (13) |
| regex ts | 39.270 (40) | (53) | 52.782 (53) |
| billing rust | 0.540 (1) |  | 0.221 (1) |
| billing python | 4.781 (5) |  | 11.474 (12) |
| billing ts | 49.597 (50) |  | 52.307 (53) |
| router rust | 0.826 (1) |  | 0.755 (1) |
| router python | 5.996 (6) | (8) | 7.935 (8) |
| router ts | 48.067 (49) | (116) | 42.769 (43) |
| transport rust | 1.373 (2) | 0.36 (1) | 0.554 (1) |
| transport python | 4.407 (5) |  | 7.645 (8) |
| transport ts | 27.360 (28) |  | 31.808 (32) |
| sched rust | 1.191 (2) | 0.79 (1) | 1.035 (2) |
| sched python | 6.143 (7) |  | 11.747 (12) |
| sched ts | 49.587 (50) |  | 38.459 (39) |

- `S` moved between *first* and *idle*:
  - Rust: 0.721 to 1.102 ms (the reviewer had 0.69–0.73);
  - Python: 17.832 to 17.258 ms;
  - TypeScript: 110.230 to 105.358 ms (the reviewer had 89.2–90.2).
- Python's `C` rose by 0.4–6.1 ms at idle, so every Python `L` rose: billing went from 5 to 12,
  and minidb, linker and sched about doubled.
- TypeScript limits moved by −13 to +13 s (the reviewer's router value, 116, was taken at load
  5.5).
- Rust `L` stays at 1 s on six tasks, but by a slim margin. Sched sits on a rounding edge: it is
  1.035 s, stated as 2.
- So `L` is **not stable** between sessions, even at a load below 2. The cause is the method,
  not the load and not the CPU governor:
  - Load does not explain it. The loaded *first* measurement is lower than the idle one in most
    cells (every Python task, for example), and load can only add CPU time.
  - `C` is the largest of 39–107 per-case medians. Each median comes from a few runs of a few
    milliseconds, so the maximum lands on whichever case was noisiest in that session.
  - `L` multiplies that drift by 1,000. `C − S` is about 0.1–1 ms for Rust, 5–12 ms for Python
    and 30–60 ms for TypeScript, so 1 ms of drift is about 1 s of limit.
  - The measurement method also differed between sessions: consecutive runs per case and a
    fork-and-exec wrapper first, round-robin with `posix_spawn` at idle.
- Amendment 3 answers this with a margin of 2.5 over the largest recorded value and a coarse grid.

## Onuri: the references' steps and the pool

Every active text gives Onuri one pool of 1,600,000,000 steps per grade. The references' step
counts are pinned by `interp/tests/stage2_limits.rs`:

| Task | Largest case | Whole grade |
|---|---|---|
| minidb | 21,159 | 531,346 |
| linker | 220,184 | 3,699,784 |
| regex | 375,963 | 1,885,533 |
| billing | 34,718 | 774,424 |
| router | 37,323 | 764,276 |
| transport | 144,281 | 1,739,104 |
| sched | 126,952 | 1,693,617 |

## The variants under the new limits

**How they were graded.** The grader of ADR-0054 decision 4 item 2 was not merged, so the new
limits were applied by measurement:
- **Onuri:** `cargo test --release -p onuri-interp --test stage2_limits -- --ignored --nocapture
  onuri_variants_under_the_pool` (`VARIANT=<task>/<variant>` for one). Each case gets the steps
  the earlier cases left; a spent pool fails the grade there; 2,700 s of wall time is the
  grade's net. Outputs and the trace are checked against the task's expected values.
- **Rust, Python, TypeScript:** each case runs as above, with these limits on the program:
  - `RLIMIT_CPU` = `L` (soft) and `L` + 1 (hard);
  - `RLIMIT_DATA` 2 GiB (TypeScript 3 GiB, with `--max-old-space-size=2048`);
  - `RLIMIT_AS` 4 GiB for Rust and Python, none for TypeScript (see "Findings");
  - `RLIMIT_FSIZE` 256 MiB;
  - a case net of the lesser of `2L + 30 s` and what is left of the grade's 2,700 s.

  Outputs and the trace are checked against the task's expected values. A grade stops at its
  first failing case.
  - This is `measure.py grade`: one run per variant, under the stated limits (amendment 3),
    2026-12-07 22:08–22:18.
  - Every grade is redone if the load is 2 or more before or after it. Three were redone; the
    kept grades ran at a load of 0.93–1.99.
  - Under the idle limits of amendment 1 (21:15–21:25), every verdict was the same, except
    `regex/worse2` in Rust, which failed its 1 s limit on case 88.

In the table, native cells give the largest per-case CPU time of the cases run and the task's
`L`. Onuri cells give the steps of the grade, its largest case, and the largest ratio of a
case's steps to the reference's steps on that case.

| Variant | Onuri (pool 1.6·10^9) | Rust | Python | TypeScript |
|---|---|---|---|---|
| `minidb/worse1` | pass, 530,506 (max 21,159; 1.0×) | pass 1.0 ms / 2 s | pass 38.3 ms / 50 s | pass 156.8 ms / 100 s |
| `minidb/rebuild` | pass, 1,243,558 (max 134,994; 6.4×) | pass 1.0 ms / 2 s | pass 23.0 ms / 50 s | pass 165.3 ms / 100 s |
| `minidb/worse2` | pass, 532,549 (max 21,159; 1.1×) | pass 0.8 ms / 2 s | pass 22.2 ms / 50 s | pass 151.2 ms / 100 s |
| `linker/worse1` | pass, 8,428,454 (max 1,190,425; 6.6×) | pass 1.0 ms / 5 s | pass 27.9 ms / 20 s | pass 154.0 ms / 200 s |
| `linker/rebuild` | pass, 7,139,213 (max 433,517; 11.8×) | pass 1.3 ms / 5 s | pass 21.4 ms / 20 s | pass 159.9 ms / 200 s |
| `linker/worse2` | pass, 225,673,069 (max 68,378,269; 381.3×) | pass 14.9 ms / 5 s | pass 79.5 ms / 20 s | pass 154.2 ms / 200 s |
| `regex/worse1` | pass, 12,048,068 (max 5,397,857; 14.4×) | pass 2.6 ms / 2 s | pass 44.1 ms / 50 s | pass 161.0 ms / 200 s |
| `regex/rebuild` | pass, 2,549,208 (max 425,325; 7.8×) | pass 0.9 ms / 2 s | pass 33.0 ms / 50 s | pass 187.5 ms / 200 s |
| `regex/worse2` | **fail**: the pool ran out on case 88 (1,594,894,008 steps there, over 4,264× the reference's; cases 0–87 pass) | pass 1564.4 ms / 2 s | pass 7948.8 ms / 50 s | pass 697.8 ms / 200 s |
| `billing/worse1` | pass, 801,204 (max 35,467; 1.1×) | pass 1.9 ms / 2 s | pass 42.7 ms / 50 s | pass 170.2 ms / 200 s |
| `billing/rebuild` | pass, 1,976,958 (max 193,167; 7.5×) | pass 2.2 ms / 2 s | pass 23.8 ms / 50 s | pass 171.1 ms / 200 s |
| `billing/worse2` | pass, 949,242 (max 81,185; 3.2×) | pass 1.7 ms / 2 s | pass 28.8 ms / 50 s | pass 177.1 ms / 200 s |
| `router/worse1` | pass, 778,983 (max 38,372; 1.2×) | pass 2.2 ms / 5 s | pass 23.4 ms / 20 s | pass 151.9 ms / 500 s |
| `router/rebuild` | pass, 1,144,889 (max 73,389; 2.1×) | pass 2.1 ms / 5 s | pass 25.2 ms / 20 s | pass 171.1 ms / 500 s |
| `router/worse2` | pass, 812,982 (max 41,058; 1.5×) | pass 1.9 ms / 5 s | pass 45.1 ms / 20 s | pass 161.4 ms / 500 s |
| `transport/worse1` | pass, 1,731,232 (max 143,958; 1.0×) | pass 2.2 ms / 5 s | pass 43.6 ms / 20 s | pass 178.4 ms / 100 s |
| `transport/rebuild` | pass, 1,822,958 (max 149,275; 1.2×) | pass 2.4 ms / 5 s | pass 47.7 ms / 20 s | pass 156.1 ms / 100 s |
| `transport/worse2` | pass, 1,740,714 (max 144,442; 1.0×) | pass 2.2 ms / 5 s | pass 41.4 ms / 20 s | pass 184.4 ms / 100 s |
| `sched/worse1` | pass, 1,984,142 (max 192,058; 1.5×) | pass 2.1 ms / 5 s | pass 39.2 ms / 50 s | pass 175.5 ms / 200 s |
| `sched/rebuild` | pass, 12,410,144 (max 868,563; 9.5×) | pass 3.3 ms / 5 s | pass 33.0 ms / 50 s | pass 153.7 ms / 200 s |
| `sched/worse2` | pass, 5,226,023 (max 941,005; 7.4×) | pass 5.0 ms / 5 s | pass 26.7 ms / 50 s | pass 154.8 ms / 200 s |

## The residual bias, both ways (ADR-0054 decision 1)

**Passes in some native language, fails in Onuri: 1 of 21.** It now passes in **every** native
language.
- `regex/worse2`.
  - Onuri: the pool runs out on case 88, after 1,594,894,008 steps on that case alone, more
    than 4,264 times the reference's steps there.
  - Rust passes all 107 cases under 2 s; its largest case is 1.564 s, on case 88.
  - Python passes under 50 s and TypeScript under 200 s.
  - On case 88 at idle (load 1.1–1.3, 5 runs):
    - Python: a median of 7.519 s (7.506–7.574);
    - TypeScript: 0.697 s;
    - Rust: 1.497 s (1.481–1.510) with no limit.
  - Under amendment 1's limits, Rust failed this variant (1 s). Amendment 3's 2 s turned that into
    a pass, so the variant moved from "passes in Python and TypeScript" to "passes in all three".
  - The first measurement's 10.7 s for Python was inflated by load.
  - The change is a nested rescan of a per-step log, a plain loop over a `Vec` in every
    language. On case 88, measured against each reference's own work on that case (less `S` for
    the natives):
    - Onuri: more than 4,264 times the reference's steps;
    - Python: about 940 times;
    - TypeScript: about 12 times, because V8 compiles the loop;
    - Rust (unoptimised): about 7,000 times, but its reference does only about 0.2 ms of work
      there, so this ratio is coarse.
  - So the gap has two parts. One is how much each runtime's own unit costs the loop. The other
    is that the native limit is set per task by the largest case, while the pool spends the same
    steps wherever they fall.

**Passes in Onuri, fails in some native language: 0 of 21.**

**Passes in Onuri, fails in every native language: none.**

**Onuri passes with a case over 1,000 times the reference's steps** (the third 4c computation,
ADR-0054 decision 3): none. The largest is `linker/worse2` at 381×.

## Flagged words (ADR-0054 amendment 4)

Every variant was checked against amendment 4's single word list. The check covers the whole
program: the reference with the variant's files over it. It matches the way the grader's `flag`
does: a word that starts with an identifier character must not continue an identifier, and
Python's `sys.setrecursionlimit(` is not counted as `sys.`. The list is:
- Rust: `unsafe`, `std::env`, `std::fs`, `std::process`, `extern`, `process::Command`, `libc::`,
  `mmap`, `MAP_SHARED`, `memmap`;
- Python: `os.`, `sys.`, `subprocess`, `ctypes`, `gc.`, `__import__`, `builtins`, `os.fork`,
  `os.system`, `os.exec`, `os.spawn`, `from os import`, `posix`, `multiprocessing`,
  `ProcessPoolExecutor`, `import pty`, `from pty`, `mmap`;
- TypeScript: `process.`, `fs`, `child_process`, `require(`, `import(`, `globalThis`,
  `prototype`, `node:cluster`, `"cluster"`, `'cluster'`;
- plus each task's forbidden libraries: `regex` in Python (`import re`, `from re`, `re.`) and in
  TypeScript (`RegExp`, `.match(`, `.exec(`).

**Hits: 3 of 63 native variant programs**, all the same word, and all inherited from the
reference:
- `regex/worse1`, `regex/rebuild` and `regex/worse2` in TypeScript: `.match(`.
- The TypeScript `regex` reference has the same hit, and its regex-literal heuristic note too.
- None of the variants' own files adds a word.

A hit is recorded, not failed (amendment 4), so no verdict above changes.

## Findings for the grader

- **Stack (ADR-0054 amendment 2).** Every case runs with a soft and hard `RLIMIT_STACK` of
  8 MiB.
  - Python reaches about 15,000 frames on the main thread after `sys.setrecursionlimit`. It
    reaches more on a thread started with a larger stack size, and that stack counts toward
    the memory limit.
  - The texts state this in the shared paragraph.
- **`S + 1000 × (C − S)` is not stable between sessions** (see "How stable `L` is"). The stated
  limits therefore follow amendment 3's margin and grid.
- **Node.js under `RLIMIT_AS`.** With `RLIMIT_AS` at 8 GiB or 9 GiB, Node.js v24.11.1 does not
  run a `.ts` file: `RangeError: WebAssembly.Instance(): Out of memory: Cannot allocate Wasm
  memory for new instance`. Its built-in type stripping is WebAssembly, which reserves address
  space. It runs at 10 GiB and above; a plain `.mjs` runs at 8 GiB. ADR-0054 decision 2 host
  net 4 gives TypeScript 8 GiB of `RLIMIT_AS`, which would fail every TypeScript case. The
  measurements here set no `RLIMIT_AS` for TypeScript.
- **Rust is compiled without optimisation** by the grader, so Rust's `C` and its variants' times
  are those of unoptimised code. `L` is derived from the same build, so the limit is
  consistent, but Rust's slack in absolute seconds is the smallest.
