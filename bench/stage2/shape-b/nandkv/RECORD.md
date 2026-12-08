# `nandkv`: the authoring record (ADR-0056 decision 2 item 3; amendment 2)

The reference authors' record for the public shape-B candidate `nandkv`, after its re-gate
(amendment 2 item 3). Design: `../DESIGN.md` section 0, the scale `../nandkv-rescale.md`, the gate
`../gate-2.md`. Measured on the agents' machine (8 threads, Rust 1.100.1, Python 3.10.12, Node.js
24.11.1), 2026-12-09 (+09:00), with other heavy jobs running beside it (load noted per draw).

## What was written

| Part | Where |
|---|---|
| The text: the re-gated text, with the limits paragraph filled and the examples explained | `pilot/tasks/nandkv.md` |
| The checker (`check`, `max_output`, `VERSION`), self-contained for the checker crate | `interp/src/stage2/nandkv/check.rs` |
| The cases, the text's example outputs, `within`, the mistakes | `interp/src/stage2/nandkv/mod.rs` |
| References in Onuri, Rust (design O), Python, TypeScript (design G) | `pilot/reference/nandkv/{a,rust,python,ts}/` |
| The gate's programs, and Onuri ports of both Opus programs | `pilot/variants/nandkv/gate/` (its README) |
| The brute force (a port of `nand_brute.py`), the fuzz, the reference and mistake runs | `interp/tests/stage2_nandkv.rs`, `interp/tests/stage2_nandkv/brute.rs` |
| The CI fuzz corpus and its generator (also the authoring fuzz's inputs) | `interp/tests/data/nandkv-corpus.txt`, `corpus.py` (this directory) |
| `measure.py` for a contract task (cases from the task's test, outputs checked by the checker, gate programs run whole) | `pilot/variants/measure.py` |
| Registration: a shape-B candidate | `stage2::SHAPE_B` (`interp/src/stage2/mod.rs`) |

**Registration before the contract-grader mode.** `bench::Task` has no `contract` field until
#267 lands, so `nandkv` is not in `stage2::NAMES` or `TASKS`: a byte-match task cannot carry it.
It is registered in `stage2::SHAPE_B`, and `interp/tests/stage2_nandkv.rs` runs the four
references itself, as the grader runs them (Onuri as a candidate-A package on the interpreter
under the grade's pool, Rust with the grader's `rustc` command and prelude, Python and TypeScript
through their preludes), and grades every output with the checker. When #267 lands: `TASK =
Task { cases, expected: example, contract: Some(&Contract { version: check::VERSION, max_output:
check::max_output, check: check::check }), .. }`, `nandkv` joins `NAMES`, `TASKS` and
`CANDIDATES`, and `check.rs` moves into the checker crate unchanged (it uses only `std`; its
`Violation` has the grader's two fields).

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

## The checker (`check.rs`, version `nandkv-1`)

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
  clippy::expect_used, clippy::panic, clippy::unreachable, …)]`: no indexing, only checked or
  saturating arithmetic. `cargo clippy` passes. The largest check (128-word input, 256-word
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

`cargo-mutants` 27.1.0 on `check.rs`, in a scratch crate holding an identical copy of `check.rs`
(same SHA-256), the cases, the brute force and the checker's tests from `stage2_nandkv.rs` (all
but the reference runs, which do not test the checker). 141 mutants: **97 caught, 43 unviable, 1
missed and equivalent**: `n > m` → `n >= m` where rule 1 picks the newest record of a key. Two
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
| Round 2, Haiku | (not ported) | 26 / 26 |
| Round 3, Haiku | (not ported) | 25 / 26: case 10 (a family case), "no plan within the action limit" |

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

LIMITS_SECTION

## Commands

- Tests: `cargo test --release -p onuri-interp --test stage2_nandkv` (Python and Node.js on
  `PATH` for their references).
- The authoring fuzz: `python3 bench/stage2/shape-b/nandkv/corpus.py fuzz 10000 100000 >
  inputs.txt`, the four references run on it (outputs as `label|input|output` lines), then
  `FUZZ_FILE=… cargo test --release -p onuri-interp --test stage2_nandkv -- --ignored --exact
  fuzz_from_file --nocapture`.
- Onuri steps of any package: `PKG=dir cargo test --release -p onuri-interp --test
  stage2_nandkv -- --ignored --exact onuri_steps --nocapture`.
- Limits: `pilot/variants/measure.py limits --tasks nandkv --runs 5 --max-load 2`, and `grade
  nandkv reference|gate/<program> <lang>`.
