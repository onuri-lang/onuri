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

## Native limits: `S`, `C` and `L` (ADR-0054 decision 2)

`L = S + 1000 × (C − S)`, rounded up to whole seconds, at least 1 s.

**Method.**
- Host: the agents' machine (Pop!_OS 22.04, 8 cores, Python 3.10.12, Node.js v24.11.1,
  rustc 1.100.1), 2026-12-07 18:59–19:07 (+09:00).
- Load: not idle. Another builder's test ran on one core throughout. The 1-minute load average
  was 1.2 to 4.8 across these runs; it is recorded per run.
- Each case runs as the grader runs it:
  - a fresh directory, the grader's prelude, `unshare --user --pid --fork --mount-proc --kill-child`;
  - Rust is compiled with the grader's own `rustc` command (no `-O`);
  - Python runs as `python3 -I pilot_rt.py`, TypeScript as `node --no-warnings pilot_rt.ts`.
- Clock: the program's own CPU time (user + system), from `wait4` of a small wrapper that
  starts the program inside the namespace. Microsecond resolution.
- `C`: every case of the reference runs 5 times; the median per case; `C` is the largest
  median.
- `S`: a submission that only returns (Rust `fn main() {}`, Python `pass`, TypeScript
  `export {};`), with the grader's prelude, on all 107 regex cases, 5 times each. `S` is the
  median of those 535 runs.

| | Rust | Python | TypeScript |
|---|---|---|---|
| `S` (median; lowest–highest case median) | 0.721 ms (0.659–0.994) | 17.832 ms (17.401–25.396) | 110.230 ms (107.206–116.851) |
| Peak RSS of `S` | 1.8 MiB | 10.4 MiB | 69.3 MiB (Node.js start-up) |

| Task | `C` Rust (case) | `C` Python (case) | `C` TypeScript (case) | `L` Rust / Python / TypeScript (s) | Reference peak RSS, MiB (Rust / Python / TypeScript) |
|---|---|---|---|---|---|
| minidb | 0.751 ms (33) | 22.866 ms (33) | 146.718 ms (6) | 1 / 6 / 37 | 1.9 / 11.2 / 76.5 |
| linker | 1.765 ms (63) | 21.743 ms (30) | 174.342 ms (17) | 2 / 4 / 65 | 1.9 / 10.7 / 76.5 |
| regex | 0.822 ms (89) | 29.489 ms (89) | 149.390 ms (68) | 1 / 12 / 40 | 2.0 / 16.9 / 78.9 |
| billing | 1.260 ms (29) | 22.595 ms (33) | 159.717 ms (25) | 1 / 5 / 50 | 1.9 / 10.9 / 74.3 |
| router | 1.546 ms (16) | 23.810 ms (12) | 158.187 ms (5) | 1 / 6 / 49 | 1.9 / 10.8 / 76.3 |
| transport | 2.093 ms (38) | 22.221 ms (39) | 137.480 ms (43) | 2 / 5 / 28 | 1.9 / 11.0 / 75.5 |
| sched | 1.911 ms (39) | 23.957 ms (35) | 159.707 ms (30) | 2 / 7 / 50 | 1.9 / 11.0 / 76.5 |

**Head-room** (each limit at least 10 times the reference's peak, 2 times for `rustc`):
- Rust and Python: 2 GiB of data against at most 17 MiB, so more than 100 times.
- TypeScript: 2 GiB beyond start-up against at most 10 MiB beyond start-up (79 MiB peak, 69 MiB
  start-up).
- `rustc` on each Rust reference: peak RSS 154–166 MiB under a 4 GiB compile limit, so 24
  times.

**Precision.** `C − S` is 1 to 12 ms for Python and 27 to 64 ms for TypeScript. For Rust it is
at most 1.4 ms, and minidb's `C` lies within `S`'s spread. So a shift of 1 ms in `S` or `C` moves
`L` by about 1 s. CPU time also moves with load (the second judge measured about 40% on `S`).
The values were measured once, on a host that was not idle. They are what the texts state, and
the probe host's own measurement may replace them.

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
  first failing case. One run per variant; the load was 2.4 to 6.7.

In the table, native cells give the largest per-case CPU time of the cases run and the task's
`L`. Onuri cells give the steps of the grade, its largest case, and the largest ratio of a
case's steps to the reference's steps on that case.

| Variant | Onuri (pool 1.6·10^9) | Rust | Python | TypeScript |
|---|---|---|---|---|
| `minidb/worse1` | pass, 530,506 (max 21,159; 1.0×) | pass 1.1 ms / 1 s | pass 34.6 ms / 6 s | pass 217.5 ms / 37 s |
| `minidb/rebuild` | pass, 1,243,558 (max 134,994; 6.4×) | pass 1.1 ms / 1 s | pass 37.0 ms / 6 s | pass 233.7 ms / 37 s |
| `minidb/worse2` | pass, 532,549 (max 21,159; 1.1×) | pass 1.2 ms / 1 s | pass 41.0 ms / 6 s | pass 211.4 ms / 37 s |
| `linker/worse1` | pass, 8,428,454 (max 1,190,425; 6.6×) | pass 1.6 ms / 2 s | pass 37.7 ms / 4 s | pass 216.7 ms / 65 s |
| `linker/rebuild` | pass, 7,139,213 (max 433,517; 11.8×) | pass 1.9 ms / 2 s | pass 37.9 ms / 4 s | pass 229.9 ms / 65 s |
| `linker/worse2` | pass, 225,673,069 (max 68,378,269; 381.3×) | pass 16.3 ms / 2 s | pass 87.0 ms / 4 s | pass 257.6 ms / 65 s |
| `regex/worse1` | pass, 12,048,068 (max 5,397,857; 14.4×) | pass 4.0 ms / 1 s | pass 46.9 ms / 12 s | pass 269.5 ms / 40 s |
| `regex/rebuild` | pass, 2,549,208 (max 425,325; 7.8×) | pass 1.2 ms / 1 s | pass 48.9 ms / 12 s | pass 282.3 ms / 40 s |
| `regex/worse2` | **fail**: the pool ran out on case 88 (1,594,894,008 steps there, over 4,264× the reference's; cases 0–87 pass; 208 s) | **fail**: CPU limit on case 88 (999 ms) | pass 10,746 ms / 12 s | pass 748.5 ms / 40 s |
| `billing/worse1` | pass, 801,204 (max 35,467; 1.1×) | pass 1.3 ms / 1 s | pass 45.8 ms / 5 s | pass 173.1 ms / 50 s |
| `billing/rebuild` | pass, 1,976,958 (max 193,167; 7.5×) | pass 1.5 ms / 1 s | pass 46.4 ms / 5 s | pass 192.8 ms / 50 s |
| `billing/worse2` | pass, 949,242 (max 81,185; 3.2×) | pass 1.2 ms / 1 s | pass 49.5 ms / 5 s | pass 274.8 ms / 50 s |
| `router/worse1` | pass, 778,983 (max 38,372; 1.2×) | pass 1.3 ms / 1 s | pass 42.6 ms / 6 s | pass 230.5 ms / 49 s |
| `router/rebuild` | pass, 1,144,889 (max 73,389; 2.1×) | pass 1.3 ms / 1 s | pass 43.2 ms / 6 s | pass 255.0 ms / 49 s |
| `router/worse2` | pass, 812,982 (max 41,058; 1.5×) | pass 1.2 ms / 1 s | pass 43.6 ms / 6 s | pass 245.7 ms / 49 s |
| `transport/worse1` | pass, 1,731,232 (max 143,958; 1.0×) | pass 1.5 ms / 2 s | pass 40.2 ms / 5 s | pass 243.2 ms / 28 s |
| `transport/rebuild` | pass, 1,822,958 (max 149,275; 1.2×) | pass 1.7 ms / 2 s | pass 39.5 ms / 5 s | pass 243.6 ms / 28 s |
| `transport/worse2` | pass, 1,740,714 (max 144,442; 1.0×) | pass 1.3 ms / 2 s | pass 49.6 ms / 5 s | pass 218.2 ms / 28 s |
| `sched/worse1` | pass, 1,984,142 (max 192,058; 1.5×) | pass 1.4 ms / 2 s | pass 50.1 ms / 7 s | pass 243.2 ms / 50 s |
| `sched/rebuild` | pass, 12,410,144 (max 868,563; 9.5×) | pass 2.2 ms / 2 s | pass 42.3 ms / 7 s | pass 268.0 ms / 50 s |
| `sched/worse2` | pass, 5,226,023 (max 941,005; 7.4×) | pass 2.6 ms / 2 s | pass 51.0 ms / 7 s | pass 240.6 ms / 50 s |

## The residual bias, both ways (ADR-0054 decision 1)

**Passes in some native language, fails in Onuri: 1 of 21.**
- `regex/worse2`.
  - Onuri: the pool runs out on case 88, after 1,594,894,008 steps on that case alone, more
    than 4,264 times the reference's steps there.
  - Natives: it passes in Python (10.746 s of CPU on its largest case, against `L` = 12 s) and
    TypeScript (0.749 s against 40 s). It fails in Rust (the 1 s CPU limit on the same case 88).
  - The change is a nested rescan of a per-step log, a plain loop over a `Vec` in every
    language. On case 88, measured against each reference's own work on that case:
    - Onuri: more than 4,264 times the reference's steps.
    - Python: about 2,240 times (10.746 s against 0.0226 s, both less `S`). `L` still allows it,
      because `L` comes from the largest reference case (case 89, 29.5 ms), not case 88.
    - TypeScript: about 19 times; V8 compiles the loop.
    - Rust: unoptimised, its reference does 37 µs of work on that case, and the variant goes
      past the 1 s limit.
  - So the gap has two parts. One is how much each runtime's own unit costs the loop. The other
    is that the native limit is set per task by the largest case, while the pool spends the same
    steps wherever they fall.
  - The Python pass is narrow: 10.7 s against 12 s, measured at load 2.4–6.7, so it can flip
    with load.

**Passes in Onuri, fails in some native language: 0 of 21.**

**Passes in Onuri, fails in every native language: none.**

**Onuri passes with a case over 1,000 times the reference's steps** (the third 4c computation,
ADR-0054 decision 3): none. The largest is `linker/worse2` at 381×.

## Findings for the grader

- **Node.js under `RLIMIT_AS`.** With `RLIMIT_AS` at 8 GiB or 9 GiB, Node.js v24.11.1 does not
  run a `.ts` file: `RangeError: WebAssembly.Instance(): Out of memory: Cannot allocate Wasm
  memory for new instance`. Its built-in type stripping is WebAssembly, which reserves address
  space. It runs at 10 GiB and above; a plain `.mjs` runs at 8 GiB. ADR-0054 decision 2 host
  net 4 gives TypeScript 8 GiB of `RLIMIT_AS`, which would fail every TypeScript case. The
  measurements here set no `RLIMIT_AS` for TypeScript.
- **Rust is compiled without optimisation** by the grader, so Rust's `C` and its variants' times
  are those of unoptimised code. `L` is derived from the same build, so the limit is
  consistent, but Rust's slack in absolute seconds is the smallest.
