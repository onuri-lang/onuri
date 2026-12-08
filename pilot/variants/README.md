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

## Native limits: `S`, `C` and `L` (ADR-0054 decision 2, amendments 1, 3 and 6)

Each run gives `L = S + 1000 × (C − S)`. **The stated limits come from ADR-0054 amendment 6.**

**The rule.** For each task and language, the limit is the smallest of 1, 2, 5, 10, 20, 50,
100, 200 and 500 s that is at least 3.44 times the largest `L` recorded for that cell, gated or
not, over the four runs listed under "How stable `L` is".
- 3.44 comes from a time-ordered held-out test with the grid. Each measurement is checked
  against the limit the rule gives from that cell's earlier measurements, and the multiplier
  must be one under which no measurement lies above that limit.
- On this record that needs more than 20 ÷ 5.996 = 3.336 (router Python: *first* 5.996 s, then
  the reviewer's first pass 25.6 s). Any multiplier in (3.336, 3.448] gives the same 21 limits.
- On a breach, a new recorded measurement above its cell's limit in force, the multiplier rises
  to the smallest value that passes the test over the whole record (never below 3.44). All 21
  limits are then recomputed, and earlier verdicts are graded again. A breach in a cell already
  at 500 s goes to the decision agent.
- No limit is above 500 s.

| Task | Largest recorded `L`, s (Rust / Python / TypeScript) | Stated limit, s (Rust / Python / TypeScript) |
|---|---|---|
| minidb | 0.575 / 10.592 / 38.404 | 2 / 50 / 200 |
| linker | 1.045 / 7.228 / 102.8 | 5 / 50 / 500 |
| regex | 0.535 / 13.49 / 145 | 2 / 50 / 500 |
| billing | 0.540 / 11.474 / 52.307 | 2 / 50 / 200 |
| router | 0.826 / 25.6 / 116 | 5 / 100 / 500 |
| transport | 1.373 / 7.645 / 31.808 | 5 / 50 / 200 |
| sched | 1.191 / 11.747 / 49.587 | 5 / 50 / 200 |

I recomputed all 21 cells from the four runs and they equal amendment 6's table.
- Regex Python's largest value is the reviewer's first pass, 13.49, computed from its log; the
  ADR cites 13 from the review run. Both give 50 s.
- Regex TypeScript at 145 × 3.44 = 498.8 lies just under the cap.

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

**How stable `L` is.** Four runs on this host, in time order:
- *first*: this PR's first commit, at load 1.2–4.8, with consecutive runs per case and a
  fork-and-exec wrapper;
- *reviewer's first pass*: the reviewer of #231, round 1, at load 2.3–5.6, with a Python
  fork-then-exec wrapper and consecutive runs. It covers regex, router and linker only.
  - 145, 87 and 25.6 are as round 1 states them; round 2 cites 102.8 and 25.6.
  - The other cells are computed from that pass's log (`S + 1000 × (C − S)` with its `S`).
- *review*: the reviewer's paired run (round 1), at load 2.3–3.3, listing only the values that
  changed;
- *idle*: the run above.

Each cell gives the unrounded `L`, followed by that value rounded up.

| Task, language | first | reviewer's first pass | review | idle |
|---|---|---|---|---|
| minidb rust | 0.031 (1) |  |  | 0.575 (1) |
| minidb python | 5.052 (6) |  |  | 10.592 (11) |
| minidb ts | 36.598 (37) |  |  | 38.404 (39) |
| linker rust | 1.045 (2) | 0.35 | 0.17 (1) | 0.789 (1) |
| linker python | 3.929 (4) | 5.16 |  | 7.228 (8) |
| linker ts | 64.222 (65) | 102.8 |  | 51.005 (52) |
| regex rust | 0.102 (1) | 0.44 |  | 0.535 (1) |
| regex python | 11.675 (12) | 13.49 | (13) | 12.656 (13) |
| regex ts | 39.270 (40) | 145 | (53) | 52.782 (53) |
| billing rust | 0.540 (1) |  |  | 0.221 (1) |
| billing python | 4.781 (5) |  |  | 11.474 (12) |
| billing ts | 49.597 (50) |  |  | 52.307 (53) |
| router rust | 0.826 (1) | 0.25 |  | 0.755 (1) |
| router python | 5.996 (6) | 25.6 | (8) | 7.935 (8) |
| router ts | 48.067 (49) | 87 (86.0 from the log) | (116) | 42.769 (43) |
| transport rust | 1.373 (2) |  | 0.36 (1) | 0.554 (1) |
| transport python | 4.407 (5) |  |  | 7.645 (8) |
| transport ts | 27.360 (28) |  |  | 31.808 (32) |
| sched rust | 1.191 (2) |  | 0.79 (1) | 1.035 (2) |
| sched python | 6.143 (7) |  |  | 11.747 (12) |
| sched ts | 49.587 (50) |  |  | 38.459 (39) |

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
- The reviewer's first pass is the largest value in four cells. Router Python went from 5.996 s
  (*first*) to 25.6 s, which is what set amendment 6's multiplier.
- So `L` is **not stable** between sessions, even at a load below 2. The cause is mainly the
  method; the load and the CPU clock explain little:
  - Load does not explain most of it. The loaded *first* measurement is lower than the idle one
    in 13 of 21 cells (every Python task, for example). Load can only add CPU time, though a
    burst can raise a single draw.
  - `C` is the largest of 39–107 per-case medians. Each median comes from a few runs of a few
    milliseconds, so the maximum lands on whichever case was noisiest in that session.
  - `L` multiplies that drift by 1,000. `C − S` is about 0.1–1 ms for Rust, 5–12 ms for Python
    and 30–60 ms for TypeScript, so 1 ms of drift is about 1 s of limit.
  - The measurement method also differed between sessions: consecutive runs per case and a
    fork-and-exec wrapper first, round-robin with `posix_spawn` at idle.
- Amendment 3 answered this with a margin of 2.5 over the largest recorded value and a coarse
  grid. Amendment 6 raised the margin to 3.44 once the reviewer's first pass was counted.

## Reference grade runs as draws of `L` (ADR-0054 amendment 7)

**Which runs count.** Amendment 7 counts a reference's `measure.py grade` runs as draws of `L`.
- 22 runs count:
  - the 21 reference grades of 2026-12-07 23:34–23:50 (+09:00), made under amendment 6's
    limits, load-gated (1.21–1.93);
  - the #231 reviewer's grade of the TypeScript `regex` reference on 2026-12-08 00:27, made with
    `measure.py grade --limit 500 --max-load 2` (load 1.86–1.96, 107/107).
- My other `measure.py grade` runs graded variants only. The earlier native grades used a
  different tool and do not count.

**The records.** The run records are `records/reference-grades.jsonl`: one JSON line per run,
as `measure.py grade` wrote it (the reviewer's line as its review quotes it).
- **These records have no per-case data.** In single-run mode, `measure.py grade` then wrote
  only the largest per-case CPU time (`max_case_cpu_us`). Amendment 7 asks for per-case records,
  and that cannot be met for these 22 runs after the fact.
- `measure.py grade` now writes `per_case_cpu_us` both on its stdout line and in `--out`, so
  later counted runs keep per-case records.
- The paired `S` comes from `records/limits-idle-2026-12-07.json`, the same day's
  `measure.py limits` run: its `S`, its rounds with their loads, and the per-case medians.

**The computation.** `C` is the run's largest per-case time. `S` is the smallest `S` of the
same language from a public-set `measure.py limits` run on the same day.
- For 2026-12-07 that is the idle run: Rust 1.102 ms, Python 17.258 ms, TypeScript 105.358 ms.
- For 2026-12-08 there is no public-set run, so the rule takes the smallest such `S` ever
  recorded. That is the same idle-run value.

Then `L = S + 1000 × (C − S)`. Each draw enters the record in time order, after the four runs
above, under amendment 6's held-out test.

| Task, language | `C` (µs, largest case of the grade run) | Draw `L`, s | Largest earlier `L`, s | Limit in force, s | 3.44 × new largest, then the grid |
|---|---|---|---|---|---|
| minidb rust | 927 | -0.174 | 0.575 | 2 | 2.0 → 2 |
| minidb python | 23,035 | 5.795 | 10.592 | 50 | 36.4 → 50 |
| minidb ts | 158,641 | 53.389 | 38.404 | 200 | 183.7 → 200 |
| linker rust | 928 | -0.173 | 1.045 | 5 | 3.6 → 5 |
| linker python | 22,544 | 5.304 | 7.228 | 50 | 24.9 → 50 |
| linker ts | 182,869 | 77.617 | 102.8 | 500 | 353.6 → 500 |
| regex rust | 860 | -0.241 | 0.535 | 2 | 1.8 → 2 |
| regex python | 29,597 | 12.357 | 13.49 | 50 | 46.4 → 50 |
| regex ts | 164,066 | 58.814 | 145 | 500 | 498.8 → 500 |
| billing rust | 878 | -0.223 | 0.54 | 2 | 1.9 → 2 |
| billing python | 24,989 | 7.749 | 11.474 | 50 | 39.5 → 50 |
| billing ts | 162,811 | 57.559 | 52.307 | 200 | 198.0 → 200 |
| router rust | 903 | -0.198 | 0.826 | 5 | 2.8 → 5 |
| router python | 23,043 | 5.803 | 25.6 | 100 | 88.1 → 100 |
| router ts | 156,617 | 51.365 | 116 | 500 | 399.0 → 500 |
| transport rust | 984 | -0.117 | 1.373 | 5 | 4.7 → 5 |
| transport python | 21,890 | 4.650 | 7.645 | 50 | 26.3 → 50 |
| transport ts | 156,205 | 50.953 | 31.808 | 200 | 175.3 → 200 |
| sched rust | 2,132 | 1.031 | 1.191 | 5 | 4.1 → 5 |
| sched python | 22,840 | 5.600 | 11.747 | 50 | 40.4 → 50 |
| sched ts | 151,681 | 46.429 | 49.587 | 200 | 170.6 → 200 |
| regex ts (2026-12-08 00:27, the reviewer's run) | 169,562 | 64.310 | 145 | 500 | 498.8 → 500 |

**Result: no cell rises and no draw breaches its limit**, so the multiplier stays 3.44 and the
texts are unchanged.
- Three draws are the cell's new largest value: TypeScript minidb (53.389), billing (57.559)
  and transport (50.953). Each still gives 200 s.
- Billing TypeScript is the closest: 3.44 × 57.559 = 198.0, just under 200.
- A Rust draw below 0 shows that `C` was below that day's `S`. The grid's 1 s floor covers them.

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
  - `RLIMIT_STACK` 8 MiB, soft and hard (amendment 2);
  - no `RLIMIT_AS` (amendment 1);
  - `RLIMIT_FSIZE` 256 MiB;
  - a case net of the lesser of `2L + 30 s` and what is left of the grade's 2,700 s.

  Outputs and the trace are checked against the task's expected values. A grade stops at its
  first failing case.
  - This is `measure.py grade`: one run per variant and per reference, under amendment 6's
    limits, on 2026-12-07 23:34–23:50, with the 21 references graded the same way (all pass every case).
  - Every grade is redone if the load is 2 or more before or after it. Seven were redone; the kept grades ran at a load of 1.21–1.93.
  - Two earlier runs gave the same verdicts, except one:
    - under amendment 3's limits (22:08–22:18, with `RLIMIT_AS` 4 GiB for Rust and Python and
      the host's default stack);
    - under amendment 1's idle-measured limits (21:15–21:25), where `regex/worse2` in Rust
      failed its 1 s limit on case 88.

In the table, native cells give the largest per-case CPU time of the cases run and the task's
`L`. Onuri cells give the steps of the grade, its largest case, and the largest ratio of a
case's steps to the reference's steps on that case.

| Variant | Onuri (pool 1.6·10^9) | Rust | Python | TypeScript |
|---|---|---|---|---|
| `minidb/worse1` | pass, 530,506 (max 21,159; 1.0×) | pass 0.9 ms / 2 s | pass 24.0 ms / 50 s | pass 164.5 ms / 200 s |
| `minidb/rebuild` | pass, 1,243,558 (max 134,994; 6.4×) | pass 1.1 ms / 2 s | pass 41.0 ms / 50 s | pass 187.4 ms / 200 s |
| `minidb/worse2` | pass, 532,549 (max 21,159; 1.1×) | pass 0.9 ms / 2 s | pass 28.0 ms / 50 s | pass 155.0 ms / 200 s |
| `linker/worse1` | pass, 8,428,454 (max 1,190,425; 6.6×) | pass 1.2 ms / 5 s | pass 22.5 ms / 50 s | pass 163.3 ms / 500 s |
| `linker/rebuild` | pass, 7,139,213 (max 433,517; 11.8×) | pass 1.4 ms / 5 s | pass 28.9 ms / 50 s | pass 164.1 ms / 500 s |
| `linker/worse2` | pass, 225,673,069 (max 68,378,269; 381.3×) | pass 14.8 ms / 5 s | pass 83.1 ms / 50 s | pass 159.9 ms / 500 s |
| `regex/worse1` | pass, 12,048,068 (max 5,397,857; 14.4×) | pass 2.6 ms / 2 s | pass 45.0 ms / 50 s | pass 163.5 ms / 500 s |
| `regex/rebuild` | pass, 2,549,208 (max 425,325; 7.8×) | pass 0.9 ms / 2 s | pass 28.7 ms / 50 s | pass 167.3 ms / 500 s |
| `regex/worse2` | **fail**: the pool ran out on case 88 (1,594,894,008 steps there, over 4,264× the reference's; cases 0–87 pass) | pass 1568.5 ms / 2 s | pass 7847.3 ms / 50 s | pass 708.8 ms / 500 s |
| `billing/worse1` | pass, 801,204 (max 35,467; 1.1×) | pass 1.1 ms / 2 s | pass 23.8 ms / 50 s | pass 165.5 ms / 200 s |
| `billing/rebuild` | pass, 1,976,958 (max 193,167; 7.5×) | pass 1.0 ms / 2 s | pass 24.9 ms / 50 s | pass 164.6 ms / 200 s |
| `billing/worse2` | pass, 949,242 (max 81,185; 3.2×) | pass 0.9 ms / 2 s | pass 23.2 ms / 50 s | pass 164.8 ms / 200 s |
| `router/worse1` | pass, 778,983 (max 38,372; 1.2×) | pass 1.1 ms / 5 s | pass 23.9 ms / 100 s | pass 157.5 ms / 500 s |
| `router/rebuild` | pass, 1,144,889 (max 73,389; 2.1×) | pass 0.9 ms / 5 s | pass 26.2 ms / 100 s | pass 159.5 ms / 500 s |
| `router/worse2` | pass, 812,982 (max 41,058; 1.5×) | pass 0.9 ms / 5 s | pass 23.6 ms / 100 s | pass 168.2 ms / 500 s |
| `transport/worse1` | pass, 1,731,232 (max 143,958; 1.0×) | pass 1.8 ms / 5 s | pass 23.4 ms / 50 s | pass 151.6 ms / 200 s |
| `transport/rebuild` | pass, 1,822,958 (max 149,275; 1.2×) | pass 1.3 ms / 5 s | pass 30.0 ms / 50 s | pass 154.8 ms / 200 s |
| `transport/worse2` | pass, 1,740,714 (max 144,442; 1.0×) | pass 2.2 ms / 5 s | pass 40.9 ms / 50 s | pass 159.9 ms / 200 s |
| `sched/worse1` | pass, 1,984,142 (max 192,058; 1.5×) | pass 2.4 ms / 5 s | pass 37.5 ms / 50 s | pass 158.2 ms / 200 s |
| `sched/rebuild` | pass, 12,410,144 (max 868,563; 9.5×) | pass 3.7 ms / 5 s | pass 23.6 ms / 50 s | pass 167.9 ms / 200 s |
| `sched/worse2` | pass, 5,226,023 (max 941,005; 7.4×) | pass 5.8 ms / 5 s | pass 29.9 ms / 50 s | pass 152.9 ms / 200 s |

After #212 (PR #248, 2026-12-08): `Map::remove` is O(1) expected, so four `rebuild` rows above now count fewer steps (limits unchanged, all still pass; the other rows are identical): `minidb/rebuild` 1,239,566 (max 133,313; 6.3×), `regex/rebuild` 2,458,022 (max 425,325, unchanged; 5.9×), `router/rebuild` 1,139,355 (max 71,798; 2.0×), `transport/rebuild` 1,820,638 (max 149,187; 1.2×). The rows above are kept as measured on 2026-12-07.


## The residual bias, both ways (ADR-0054 decision 1)

**Passes in some native language, fails in Onuri: 1 of 21.** It now passes in **every** native
language.
- `regex/worse2`.
  - Onuri: the pool runs out on case 88, after 1,594,894,008 steps on that case alone, more
    than 4,264 times the reference's steps there.
  - Rust passes all 107 cases under 2 s; its largest case is 1.568 s, on case 88.
  - Python passes under 50 s and TypeScript under 500 s.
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

## Flagged words (ADR-0054 amendments 4 and 5)

**The list.** Amendment 4's single list, with amendment 5's words for `regex` in TypeScript:
- Rust: `unsafe`, `std::env`, `std::fs`, `std::process`, `extern`, `process::Command`, `libc::`,
  `mmap`, `MAP_SHARED`, `memmap`;
- Python: `os.`, `sys.`, `subprocess`, `ctypes`, `gc.`, `__import__`, `builtins`, `os.fork`,
  `os.system`, `os.exec`, `os.spawn`, `from os import`, `posix`, `multiprocessing`,
  `ProcessPoolExecutor`, `import pty`, `from pty`, `mmap`;
- TypeScript: `process.`, `fs`, `child_process`, `require(`, `import(`, `globalThis`,
  `prototype`, `node:cluster`, `"cluster"`, `'cluster'`;
- each task's forbidden libraries:
  - `regex` in Python: `import re`, `from re`, `re.`;
  - `regex` in TypeScript: `RegExp` and the grader's regex-literal heuristic. Amendment 5
    dropped `.match(` and `.exec(`.

**The scan** (amendment 5).
- It covers every graded program:
  - the Rust, Python and TypeScript programs under `pilot/reference` and `pilot/maintenance`;
  - every native variant, taken whole (the reference with its files over it).
- The tooling (`measure.py`, `spawn.c`) is left out.
- Words match the way the grader's `flag` matches them: a word that starts with an identifier
  character must not continue an identifier, and Python's `sys.setrecursionlimit(` is not
  counted as `sys.`.
- The regex-literal heuristic is a copy of the grader's `has_regex_literal`, run on every
  TypeScript program.

**Result: 0 hits.** 93 programs were checked against the words, and 31 TypeScript programs
against the heuristic.
- Before amendment 5, the TypeScript `regex` reference and its three variants hit on two
  counts:
  - `.match(`, the matcher's own method name, a false alarm that the word is now dropped for;
  - the heuristic, on `nodes.ts` line 42, which built a regex literal (`/[dwsDWS]/.test(c)`).
- That line now reads `"dwsDWS".includes(c)`. For all 65,536 code units it gives the same
  answer as the regex, checked with Node.js. The reference still passes every case; the
  variants inherit the fixed file.
- The zero-flag test that pins this belongs to whichever of #231 and #232 merges second. It
  needs #232's `flag` and word lists in `interp/src/pilot.rs`, which this PR cannot call, so it
  is left for #232.

## Findings for the grader

- **Stack (ADR-0054 amendment 2).** Every case runs with a soft and hard `RLIMIT_STACK` of
  8 MiB.
  - Python reaches about 15,000 frames on the main thread after `sys.setrecursionlimit`. It
    reaches more on a thread started with a larger stack size, and that stack counts toward
    the memory limit.
  - The texts state this in the shared paragraph.
- **`S + 1000 × (C − S)` is not stable between sessions** (see "How stable `L` is"). The stated
  limits therefore follow amendment 6's margin and grid.
- **Node.js under `RLIMIT_AS`.** With `RLIMIT_AS` at 8 or 9 GiB, Node.js v24.11.1 does not run
  a `.ts` file (`WebAssembly.Instance(): Out of memory`): its type stripping is WebAssembly,
  which reserves address space. ADR-0054 amendment 1 dropped `RLIMIT_AS` in every language.
- **Rust is compiled without optimisation** by the grader, so Rust's `C` and its variants' times
  are those of unoptimised code. `L` is derived from the same build, so the limit is
  consistent, but Rust's slack in absolute seconds is the smallest.
