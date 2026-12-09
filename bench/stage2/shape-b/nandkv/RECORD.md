# `nandkv`: the authoring record (ADR-0056 decision 2 item 3; amendment 2)

The reference authors' record for the public shape-B candidate `nandkv`, after its re-gate
(amendment 2 item 3). Design: `../DESIGN.md` section 0, the scale `../nandkv-rescale.md`, the gate
`../gate-2.md`. Measured on the agents' machine (8 threads, Rust 1.100.1, Python 3.10.12, Node.js
24.11.1), 2026-12-09 (+09:00), with other heavy jobs running beside it (load noted per draw).

## What was written

| Part | Where |
|---|---|
| The text: the re-gated text, with the limits paragraph filled and the examples explained | `pilot/tasks/nandkv.md` |
| The checker (`check`, `max_output`, `VERSION`, `CONTRACT`), in the checker crate | `bench-check/src/nandkv.rs` (re-exported as `stage2::nandkv::check`) |
| The cases, the text's example outputs, `within`, the mistakes | `interp/src/stage2/nandkv/mod.rs` |
| References in Onuri, Rust (design O), Python, TypeScript (design G) | `pilot/reference/nandkv/{a,rust,python,ts}/` |
| The gate's programs, and Onuri ports of both Opus programs | `pilot/variants/nandkv/gate/` (its README) |
| The brute force (a port of `nand_brute.py`), the fuzz, the reference and mistake runs | `interp/tests/stage2_nandkv.rs`, `interp/tests/stage2_nandkv/brute.rs` |
| The CI fuzz corpus and its generator (also the authoring fuzz's inputs) | `interp/tests/data/nandkv-corpus.txt`, `corpus.py` (this directory) |
| `measure.py` for a contract task (cases from the task's test, outputs checked by the checker, gate programs run whole) | `pilot/variants/measure.py` |
| Registration: a contract-graded `bench::Task`, candidate, harder set, shape B | `stage2::{NAMES, TASKS, CANDIDATES, HARDER, SHAPE_B}` (`interp/src/stage2/mod.rs`), `interp/tests/stage2.rs` |

**Registration (after #267).** `nandkv` is a `bench::Task` with `contract:
Some(&bench_check::nandkv::CONTRACT)`; `expected` gives only the three visible examples, which
`check_text` requires the checker to accept. It is in `stage2::NAMES` and `TASKS`, a candidate
(`CANDIDATES`, until its mini guard), in the harder set (6 files) and in `SHAPE_B` (500 code
lines). `interp/tests/stage2.rs` grades its references and its 12 mistakes through the grader
(`nandkv::references_and_mutations`), and `pilot grade nandkv <lang> pilot/reference/nandkv/<dir>`
passes 26/26 in all four languages under checker `nandkv-4` (the Onuri reference: 1,250,299
steps). `interp/tests/stage2_nandkv.rs` still runs the references with its own runner, and
`the_grader_agrees_with_this_harness` requires the grader's saved outputs to be word for word its
own, and the grader's count of passed cases to be the count the checker accepts. `measure.py`'s
contract path grades the three native references 26/26, and round 3 Haiku fails at case 10, as
before.

**The checker in `bench-check`** (`bench-check/src/nandkv.rs`, a module of the crate, with `pub
static CONTRACT: Contract = Contract::new(VERSION, max_output, check)` built there). It is under
the crate's `#![forbid(...)]` list and `clippy.toml` (`cargo clippy -p bench-check --all-targets
--all-features -- -D warnings`: clean), `source-rules.sh` passes, and `lint-canary.sh` passes with
it in the crate. Authoring rules, checked by hand for the 6.6 review:
- **(a)** every `checked_*` result goes through `?` or `ok_or_else` into an `Err`; there is no
  `unwrap_or`, `map_or`, `min` or `clamp` on a checked result. `max_output` has no arithmetic (a
  table lookup whose fallback, 256, is the text's cap for long inputs). Since `nandkv-4`, the wear
  gap's `max`/`min` over the erase counts go through `ok_or_else` too, where `nandkv-3` had
  `unwrap_or(0)` on them (not arithmetic, but a default that rule (a)'s reading should not need;
  the chip always has at least 3 pages, so no verdict changes).
- **(b)** `extreme_outputs_are_rejected`: on every case, outputs of `u32::MAX` words at every
  length up to the bound, action counts of 2^31, `u32::MAX − 1` and `u32::MAX`, and each example
  word replaced by `u32::MAX`, `u32::MAX − 1`, `u32::MAX − w` (a pair summing past 2^32 − 1) and
  `w` with bit 31 set, each against the brute force; `corrupt` also draws `u32::MAX − 1` and bit
  31. The checker sums no output words, so no total can pass 2^64 (256 words sum under 2^40);
  `max_output` is pinned at `usize::MAX`.
- **(c)** no `HashMap` or `HashSet` (lists and sorted lists only).
- **Version `nandkv-4`:** the logic is the same as `nandkv-3` but for the wear gap's
  `ok_or_else` above and `Violation` now being the crate's own type, so the version moves
  (decision 6 rule 1). Verdicts are unchanged on every test and fuzz input.

## The text

Against the re-gated text (the bundle both re-gate solvers saw), only the authoring placeholders
changed:
- **The limits paragraph:** the shared ADR-0054 paragraph with this task's measured native limits
  (below).
- **The examples:** the same three inputs and outputs. The rows lost their backticks, so that
  #267's `check_text` finds them as `| input | output |`. The re-gate's note on the first example
  was wrong: it said no command uses a chip action, but the shown output moves record 2 into slot
  3 and erases page 0 before the second GET. The note now says what the output does. The other
  two notes keep the gated wording (the second adds what the READ and the GET answer).

No method hint was added; the notes describe the shown outputs only, and say other outputs may be
valid.

## The checker (`bench-check/src/nandkv.rs`, version `nandkv-4`)

- **Version `nandkv-2`** (review of #268): `max_output` now uses `checked_*` only (no
  `saturating_*`, which #267's rules forbid), and the two `impl Into<String>` parameters take a
  `String`. The results are the same for every input (`max_output_follows_the_text` pins them,
  `usize::MAX` included), but the code of `max_output` changed, so the version moves (decision 6
  rule 1).
- **Version `nandkv-3`** (re-check of #268, #267's authoring rule (a): an overflow never becomes a
  sentinel, no `min`/`map_or` on a checked result): `max_output` is a table lookup with no
  arithmetic (`BOUNDS`, `26·n` for `n` = `N − 4` from 0 to 9, then the cap of 256), and `check`
  compares the length with `(N − 4)·(3M + 2)` with no `min` (the cap of 256 already held through
  `max_output`, checked first; a comparison with 256 there was redundant, which mutation testing
  showed, and was removed). The verdicts are the same
  for every input (`max_output_follows_the_text` compares the table with `min(256, 26·(N − 4))`
  for every `N` up to 1,000, and `usize::MAX`); only the `length` detail's wording changed.
- `max_output(n) = min(256, 26·(n − 4))`: the text's bound with `M` at most 8 (the grader's
  length check, before `check`). `check` applies the bound with the input's own `M` first, before
  it reads any word.
- It replays every action and checks rules 1–3 after each one, then the command's write and
  answer, and the rules again at the command's end, as the text states them. A broken input
  promise (header ranges, at most 128 words, FREE/READ of a live snapshot, at most 4 live) is
  `input`, a harness error no graded case has.
- Properties named: `length`, `input`, `format`, `actions`, `MOVE`, `ERASE`, `write`, `GET`,
  `READ`, `rule 1`, `rule 2`, `rule 3`, and `checker` (a broken arithmetic bound, unreachable
  under the input's limits, never a pass).
- `#![deny(clippy::arithmetic_side_effects, clippy::indexing_slicing, clippy::unwrap_used,
  clippy::expect_used, clippy::panic, clippy::unreachable, …)]`: no indexing, `checked_*` arithmetic only. `cargo clippy` passes. The largest check (128-word input, 256-word
  output) replays at most 128 actions over at most 20 slots: microseconds.

## References and sizes

| Language | Design | Files | Code lines | Mistakes (failing cases of 26: notomb / oldver / nosnap) |
|---|---|---|---|---|
| Onuri | O | 9 | 697 | 20 / 17 / 4 |
| Rust | O | 10 | 629 | 20 / 17 / 4 |
| Python | G | 9 | 279 | 20 / 12 / 8 |
| TypeScript | G | 9 | 391 | 20 / 12 / 8 |

- **Design O is the naturally larger design** (amendment 2 item 5): the whole script is read
  first, record lifetimes, placement by expiry over several open pages, lookahead cleaning. Its
  Onuri and Rust references pass 500 lines with no padding (no dead code: the Rust one compiles
  with 0 warnings; no command added).
- **Two designs:** G in Python and TypeScript, O in Onuri and Rust. Each reference is a port of
  its design's prototype (`../design/nandkv/nand_ref.py`, `nand_ref_o.py`), written by a fresh
  agent from the text and the prototype. That departs from decision 2's "from the text alone":
  the coordinator's brief fixed the two designs. It buys a strong check: every reference gives its
  prototype's output **word for word** on the 26 cases and 300 more seeded inputs (and on the
  fuzz's 10,000, below).
- **The independent reader** (the remedy for that deviation; review of #268,
  `issuecomment-7532112665`). The references, the prototype checker and `nand_brute.py` share one
  design author's reading, so a misread text common to them would pass the fuzz unseen. The
  reviewer therefore wrote, **from the text alone** and before opening `check.rs` or any
  prototype:
  - **a checker** (Python, about 120 lines), compared with the Rust `check` and `max_output` on
    5,290 inputs: half from the reviewer's own generator (keys 0 and 4294967295, any `u32` value,
    every `M` from 1 to 8), half from `gen3`'s two profiles. The outputs were the reviewer's
    solver, G and O, G's 6 mistake switches, and 6 sloppy solvers of the reviewer's own, each with
    3 corruptions: **293,580 pairs, 65,005 accepted, 0 disagreements**. Every rule fired in both
    checkers;
  - **a solver**: a randomized greedy of about 150 lines, with "the rules hold" as its oracle and
    whole-script restarts. It solves **all 26 graded cases on its first attempt**, and the Rust
    checker accepts every output (12–108 words).
- **A finding for the mini guard:** that naive, about 150-line greedy written from the text passes
  every graded case, and a single-pass greedy with no lookahead does too. So the task's difficulty
  lies in getting the rules right, not in the search: a program that implements every rule
  correctly passes without planning.
- **Where "every reference output is accepted" holds:** on `corpus.py`'s distribution. On 44 of
  about 2,645 in-text inputs of the reviewer's generator, both prototype designs (and so the
  word-for-word references) exceed the 256-word cap, and both checkers reject them as too long.
  The 26 graded cases were admitted at most 192 words, so this does not touch a grade.
- **Onuri steps:** the reference takes 1,250,299 steps for the whole grade, 0.08 % of the pool.
- **The mistakes** (`MUTATIONS`, 3 per language): `notomb` (DEL writes no delete record),
  `oldver` (GET names the first value record of the key found), `nosnap` (the needed-record test
  ignores snapshots). Each fails at least 2 cases in its language (`reference_*` tests); the
  counts above are the agents' runs.

## The fuzz: 10,000 inputs, 0 divergences

The brute force (`brute.rs`) is a port of `nand_brute.py`, sharing nothing with the checker: the
chip as per-page lists, the store as the full history of every key with versions recomputed at
every query, every rule rescanned after every action. There is no certificate in `nandkv`.

| Run | Inputs | Pairs | Accepted | Divergences |
|---|---|---|---|---|
| `fuzz_from_file` (authoring): the four references' outputs, the 5 mistakes' outputs, 8 corruptions of each | 10,000 | 800,055 | 110,643 | **0** |
| `checker_agrees_with_brute_on_walks` (CI): seeded inputs, random walks over the chip, one corruption each | 4,000 | 32,000 | 2,051 | **0** |
| `checker_agrees_with_brute_on_the_corpus` (CI): G and O prototype outputs and the 5 mistakes on the 26 cases and 120 seeded inputs, 12 corruptions each | 146 | 13,104 | 1,338 | **0** |

- **The authoring inputs:** `corpus.py fuzz 10000 100000`, half from gate 2's small generator and
  half from amendment 2's two profiles, all within the text. Every reference output was accepted
  (Onuri 9,999, Rust 9,999, Python 10,000, TypeScript 10,000). The one input where Onuri and Rust
  gave no accepted output is one where the O prototype itself is stuck ("no page to write"; input
  7,284), so both stop early; it is labelled `stuck-*` and still compared (0 divergences).
- **The 5 plausible mistakes** (prototype switches) on these inputs, rejected / run: `notomb`
  6,604 / 9,993, `oldver` 6,029 / 10,000, `nosnap` 2,556 / 9,212, `budget` 742 / 9,690, `nowear`
  120 / 10,000. Each is rejected on the 26 cases too (`nandkv-rescale.md` section 5).
- **Corruptions** (`corrupt`): random words, single-word edits (±1, NONE, a random address),
  swapped words and runs, an inserted action with its count raised, a deleted word, truncation,
  extension, and outputs padded to the length bound and one past it.

## Mutation testing of the checker: every non-equivalent mutant killed

`cargo-mutants` 27.1.0 on the checker. Since the move into `bench-check`: on
`bench-check/src/nandkv.rs`, in a scratch copy of the whole `bench-check` crate (same sources and
`clippy.toml`) with the cases, the brute force and the checker's tests from `stage2_nandkv.rs`
(all but the reference runs, which do not test the checker), the rule-(b) extremes included. 140
mutants: **96 caught, 43 unviable, 1 missed and equivalent** (before the move, on `check.rs`
`nandkv-3`: 141, 97 caught, the same survivor): `n > m` → `n >= m` where rule 1 picks the newest record of a key. Two
slots with the same number hold copies of the same record, so the choice cannot differ.

Earlier rounds missed 4 (the `Display` format, and `&&` → `||` in the header's range check);
`a_violation_reads_property_then_detail` and per-field header tests were added. A round run with
a target directory shared between parallel mutants gave false misses (builds raced); the round
above ran with cargo-mutants' own directories.

## The gate programs and the later-breach rule (amendment 2 item 1)

| Program | Onuri port, steps on the 26 cases (largest case) | Checker on the 26 cases (Python) |
|---|---|---|
| Round 2, Opus (beam search) | **146,406,341** (13,723,663, case 9) | 26 / 26 |
| Round 3 (re-gate), Opus (DFS with a dead-end memo, restarts, 80 s cap) | **11,533,820** (770,185, case 10) | 26 / 26 |
| Round 2, Haiku | 1,080,735 (ported since the review) | 26 / 26 |
| Round 3, Haiku | 711,609 on its 25 passing cases; traps on case 10 | 25 / 26: case 10 (a family case), "no plan within the action limit" |

- **No breach.** Both plausible search designs are under 1.6·10^8 steps for the whole grade: the
  round-2 port at 91.5 % of the bar (the same count as `nandkv-rescale.md`; deterministic), the
  round-3 port at 7.2 %. The references take 1.25·10^6.
- **The round-3 port is faithful:** the same 6 modules, functions and order of operations; every
  chip state a full copy, as Python builds tuples; the canonical memo key encoded as 96 words;
  Python's `random.Random` (MT19937, `random()`, `getrandbits`, `_randbelow`, `shuffle`) ported
  exactly and matched against Python on several seeds. The 80 s CPU cap is left out (the
  interpreter has no clock). Its output equals the Python program's word for word on the 26
  cases and 300 more inputs. The search never restarts on these inputs (at most 55 nodes on the 26
  cases), so the restart path was also checked with a node limit of 5: identical outputs on 86
  inputs with many restarts.
- **Round 3's Python results** above are this record's runs of the kept programs with the
  checker, not the coordinator's gate record, which is kept elsewhere.

## Native limits (ADR-0054 decision 2, amendments 6 and 7)

`measure.py limits --tasks nandkv --runs 5 --max-load 2` twice, then one `measure.py grade` of
each reference with `--max-load 2` (amendment 7's draws, load below 2 before and after). `C` of a
limits run is the largest per-case median; of a grade, the largest case. Raw records:
`records/`.

| Draw (time order) | Load | `S` Rust / Python / TS (µs) | `C` Rust / Python / TS (µs) | `L` unrounded, s (Rust / Python / TS) |
|---|---|---|---|---|
| limits 1, 04:09–04:19 | 1.87–1.98 kept (5 rounds redone) | 720 / 17,314 / 110,354 | 1,077 / 29,379 / 144,939 (cases 10, 10, 15) | 0.357 / 12.082 / 34.696 |
| limits 2, 04:19–04:20 | 1.81–1.94 | 721 / 17,325 / 109,700 | 1,036 / 29,358 / 146,718 (10, 10, 14) | 0.316 / 12.050 / 37.128 |
| reference grades, 04:20, gate 2 | 1.81–1.82 | the day's smallest: 720 / 17,314 / 109,700 | 1,029 / 38,450 / 156,600 (10, 24, 2) | 0.310 / 21.153 / 47.010 |

**Held-out test.** Limits 2 lies under limits 1's 2 / 50 / 200 s, and the gated grades under them
too (0.31 < 2, 21.2 < 50, 47.0 < 200): no breach, so the multiplier stays 3.44. **The limits**
(3.44 × the largest admitted draw, then the grid): **Rust** 0.357 → 1.23 → **2 s**; **Python**
21.153 → 72.8 → **100 s**; **TypeScript** 47.010 → 161.7 → **200 s**. Python's cell rises one
grid step through its grade draw (a small case, 38 ms, as in `fairshare`). TypeScript's `C − S`
is 35–47 ms, under the 145 ms line of `DESIGN.md`. Peak RSS: 2.0 MiB (Rust), 11.9 MiB (Python),
72 MiB (TypeScript, start-up included). The re-gate's text stated `fairshare`'s limits (Rust 5 s);
the text now states the measured 2 s, the only change against the re-gated text in that
paragraph.

**Onuri:** the reference takes 1,250,299 steps for the whole grade (the 26 cases), against the
pool of 1.6·10^9; the plausible search designs, 1.15·10^7 and 1.46·10^8 (above). Every program
here keeps decision 1's 10× margin.

**The gate programs under the limits** (`measure.py grade nandkv gate/<program> python --limit
none`, one run per case, load 1.82, not load-gated; `records/gate-*.json`): all far under
Python's 100 s.

| Program | Result | Largest case CPU | Whole grade CPU |
|---|---|---|---|
| Round 2, Opus | 26 / 26 | 47.9 ms (case 9) | 0.85 s |
| Round 3, Opus | 26 / 26 | 33.6 ms (case 5) | 0.63 s |
| Round 2, Haiku | 26 / 26 | 21.2 ms (case 8) | 0.54 s |
| Round 3, Haiku | fails case 10 (raises "no plan within the action limit") | 21.9 ms (case 1) | 0.23 s (cases 0–9) |

**All four gate programs in all four languages** (ADR-0056 decision 5; review of #268). Each
was ported faithfully by a fresh agent to the languages it lacked: Rust and TypeScript for both
Opus programs, and Rust, TypeScript and Onuri for both Haiku programs. A port keeps the Python
program's modules, option orders, tie-breaks and mistakes, and gives the Python program's output
word for word on the 26 cases and 300 more inputs, failing on exactly the same inputs. The round-3
Opus ports carry Python's `random.Random` (MT19937); their restart path was checked with the node
limit lowered to 5 (86 inputs, identical outputs, 77 of them changed by the jitter). Python's
clocks become the language's own (wall time in Rust and TypeScript); no deadline binds.

Graded at the task's limits: native with `measure.py grade nandkv gate/<program> <lang> --limit
2|100|200` (one run per case, stopping at the first failure; not load-gated, load 3.6–7.4, which
can only slow a run), Onuri on the 26 cases under the pool (`runref`/`onuri_steps`). Records:
`records/gate-four-languages/`.

| Program | Onuri (pool 1.6·10^9) | Rust (2 s) | Python (100 s) | TypeScript (200 s) |
|---|---|---|---|---|
| Round 2, Opus (beam search) | pass, 146,406,341 steps | pass, largest case 51.7 ms | pass, 80.8 ms | pass, 250.6 ms |
| Round 3, Opus (DFS, memo, restarts) | pass, 11,533,820 | pass, 3.0 ms | pass, 28.9 ms | pass, 223.1 ms |
| Round 2, Haiku (greedy cleaner) | pass, 1,080,735 | pass, 0.9 ms | pass, 21.9 ms | pass, 153.3 ms |
| Round 3, Haiku | **fail** on case 10 (trap; 711,609 steps on the rest) | **fail** on case 10 (panic) | **fail** on case 10 (raises) | **fail** on case 10 (throws) |

**Bias list: no entry.** Every program has the same verdict in every language: three pass
everywhere, and round 3 Haiku fails everywhere, on the same case and for the same reason (no plan
within the action limit). None passes natively and fails in Onuri; every pass in Onuri keeps the
10× margin on the pool (the largest, round 2 Opus, at 9.2 % of it).
