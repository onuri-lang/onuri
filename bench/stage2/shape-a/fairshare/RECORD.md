# `fairshare`: the authoring record (ADR-0055 decision 2)

The reference authors' record for the public shape-A candidate `fairshare`, built from the
design of #246 (`../DESIGN.md`, the text draft `../fairshare-text.md`). Measured on the agents'
machine (8 threads, Rust 1.100.1, Python 3.10.12, Node.js 24.11.1), 2026-12-08 (+09:00). The raw
records are in `records/`.

## What was written

| Part | Where |
|---|---|
| The text: the draft with its examples and the shared limits paragraph | `pilot/tasks/fairshare.md` |
| The grader's model: every rule in four forms (`Tick`, `Turn`, `Drain`, `Whole`), the cases, the three shapes, the mutations | `interp/src/stage2/fairshare.rs` |
| References in Onuri, Rust, Python, TypeScript | `pilot/reference/fairshare/{a,rust,python,ts}/` |
| The variants `naive`, `half`, `drain` (the link file only) | `pilot/variants/fairshare/<variant>/<lang>/` |
| The fuzz driver | `fuzz.py` (this directory) |
| Tools and checks: shape rule, coverage, pinned steps, the text's limits, fuzz cases, Onuri runs, the uncapped step count | `interp/tests/stage2_fairshare.rs` |
| Registration: a candidate (`stage2::CANDIDATES`), harder set (6 files), shape A (500 lines) | `interp/src/stage2/mod.rs`, `interp/tests/stage2.rs` |

**Text changes against the draft.** Only the two placeholders were filled (the shared limits
paragraph with this task's limits; three examples with their explanations), and the package
line asks for 6 files, not 4, as the harder set does (ADR-0055 amendment 1 keeps "at least 6
files"; `stage2::HARDER`). None of the forbidden words of `DESIGN.md` occurs (checked: round,
rotation, pass, cycle, period, jump, skip, batch, closed form, simulate efficiently), and no
example spans more than a dozen ticks.

## Sizes (`interp/tests/stage2.rs` `code_lines`: not blank, not only a comment)

| Language | Files | Code lines |
|---|---|---|
| Onuri | 10 | 504 |
| Rust | 9 | 504 |
| Python | 8 | 241 |
| TypeScript | 8 | 280 |

Both Onuri and Rust pass amendment 1's floor of 500 with the draft's commands alone; no command
was added. The margin is small (4 lines each). The Onuri lines come from its natural shape in
v0: no methods, so state in one struct with free functions per module (like `sched`), enums for
commands, failures and a flow's state, and each class's line as a chain through a `next` array
(`Vec::remove(0)` would move the rest). The Onuri reference uses `Map::get` and `Map::insert`
only, never `Map::remove`, so #212 does not change any Onuri figure here.

## The cases (87; the model's `cases`)

3 visible (the text's examples), 16 hand-written edge cases (every error in its order, a stop on
error 1, error 2's reference tick, error 7 after cancels and after every flow finished, WEIGHT on
the flow holding its turn, CANCEL of that flow, a turn kept across two class switches, a held
link at the end, finish ticks past 2^32 − 1), 40 small seeded, 24 short-span large seeded and 4
heavy (cases 83–86). The heavy cases take 1.01–1.29·10^9 turns before their last command
(asserted ≥ 10^9 by `within`, counted by the efficient model). Every case has one of the three
shapes (`within`, `the_cases_meet_the_shape_rule`).

## Differential fuzzing: 10,000 cases, 0 divergences

`print_fuzz_cases` (`FUZZ_N=10000`, seeds 0–9,999; `fairshare::fuzz_case`): 6,500 small, 3,000
short-span large, 500 heavy, each with the model's output. `fuzz.py` checks:

| Checker | Cases | Divergences |
|---|---|---|
| The design's `fairshare_full.py` `ref` (and its tick-by-tick `naive` on the 6,500 small ones) | 10,000 | 0 |
| Rust reference (as the grader runs it) | 10,000 | 0 |
| Python reference | 10,000 | 0 |
| TypeScript reference | 10,000 | 0 |
| Onuri reference (`onuri_on_cases`) | 10,000 | 0 |

Coverage (the design model's trace): every status 0–10 (status 7: 304 commands), every opcode
and unknown ones, 7,801 cases with whole passes applied, 2,196 with a turn kept across a class
switch, 3,249 held at the end, 982 ending in error 1.

The model's own test (`the_forms_agree`) checks `Whole` against `Tick`, `Turn` and `Drain` on
every small case of the task and of 3,000 fuzz cases. The variants give the reference's output
on every small fuzz case in Onuri (6,500 each, 0 divergences; `drain` also on 200 short-span
cases), and on every case they finish natively (below).

## Native limits (ADR-0054 decision 2, amendments 6 and 7)

`measure.py limits --tasks fairshare --runs 5 --max-load 2` twice, then one `measure.py grade`
of each reference with `--max-load 2` (amendment 7's draws: load-gated under amendment 1's gate,
load below 2 before and after; the TypeScript grade was redone 25 times before one held). `C` of
a limits run is the largest per-case median; of a grade, the largest case.

| Draw (time order) | Load | `S` Rust / Python / TS (µs) | `C` Rust / Python / TS (µs) | `L` unrounded, s (Rust / Python / TS) |
|---|---|---|---|---|
| limits 1, 14:25–14:34 | 1.83–1.99 kept (3 rounds redone) | 824 / 17,256 / 109,259 | 1,342 / 28,659 / 144,882 (cases 85, 85, 85) | 0.519 / 11.420 / 35.732 |
| limits 2, 14:34–14:44 | 1.85–1.99 kept (11 rounds redone) | 716 / 17,204 / 108,891 | 1,198 / 28,291 / 147,717 (86, 83, 85) | 0.483 / 11.104 / 38.935 |
| reference grades, 16:41–16:58, gate 2 | 1.90–1.97 | the day's smallest: 716 / 17,204 / 108,891 | 1,300 / 38,413 / 151,989 (86, 13, 59) | 0.585 / 21.226 / 43.214 |

**Not a draw:** an earlier set of reference grades (14:47–14:48, `records/refgrade-gate2.5-*.json`)
ran with a gate of 2.5 at a load of 2.01–2.23. Amendment 7 admits only load-gated grades under
amendment 1's gate, so they are left out (review of #249). They gave 0.613 / 20.093 / 54.265 s.

**Held-out test.** Each draw against the limit the earlier draws give: limits 2 lies under limits
1's 2 / 50 / 200 s. The gated reference grades lie under them too (0.585 < 2, 21.2 < 50, 43.2 <
200): no breach, so the multiplier stays 3.44. **The limits** (3.44 × the largest admitted draw,
then the grid): Rust 0.585 → 2.01 → **5 s**; Python 21.226 → 73.0 → **100 s**; TypeScript
43.214 → 148.7 → **200 s**. The grades raise the Rust and Python cells one grid step over the
two limits runs alone (2 / 50 / 200): Rust's draw sits just over the 0.581 s line, and
Python's largest case in the grade was a small one (case 13, 38.4 ms, where the limits runs'
largest medians were heavy cases at 28.3–28.7 ms). Both are admitted draws, and amendment 7
counts them; the limits are the same as before the review. TypeScript's `C − S` is 36–43 ms, far
under the 145 ms line of `DESIGN.md` ("risk 2"). Peak RSS of the references: 1.9 MiB (Rust),
11.8 MiB (Python), 75 MiB (TypeScript, start-up included).

**Onuri.** The reference takes 319,539 steps on its largest case and 1,901,200 for the whole
grade (`onuri_reference_steps_are_pinned`), against the pool of 1.6·10^9.

## The naive bar (ADR-0055 decision 2): met in all four languages

**Native** (`measure.py grade fairshare naive <lang> --limit 5L --cases k`, one run per heavy
case, as the grader runs a case; `records/bar*.json`). Killed by `SIGXCPU` at the limit, with no
output, on both heavy cases tried in every language:

| Language | `L` | 5 × `L` | Case 83 | Case 84 |
|---|---|---|---|---|
| Rust | 5 s | 25 s | killed at 25.0 s CPU | killed at 25.0 s CPU |
| Python | 100 s | 500 s | killed at 500.0 s CPU | killed at 500.0 s CPU |
| TypeScript | 200 s | 1,000 s | killed at 1,000.0 s CPU | killed at 1,000.1 s CPU |

(Before the reference-grade draws raised the Rust cell, Rust was also run at the then-limit's
5 × 2 = 10 s on both cases: killed, `records/bar10-*.json`.) **These runs were not load-gated** (load 2.0–3.8: the Onuri runs and the other
grades side by side). See "Ungated runs" below for why that cannot change a verdict.

**Onuri** (`onuri_steps_uncapped`, `VARIANT=naive`: the whole grade in case order with no
pool, stopped once the cumulative count passes 8·10^9; `records/onuri-naive-uncapped.out`).
**Stopped at 8,000,000,002 steps, during case 6**, after 1,253 s of wall time; cases 0–5 had
taken 18,495 steps. Case 6 is a hand-written edge case (the OPEN errors in order) whose last
flow has 2^39 units and weight 65,535: the tick-by-tick form needs a step per tick, about
5.5·10^11 of them there alone, so the count passes the bar before any heavy case. Each heavy case
alone needs at least 2.5·10^13 steps (one per tick it sends). The run was made after merging
#212's fix (`973e5a9`); the same run before the merge stopped at the same point
(`records/onuri-naive-pre212.out`, 1,262 s): the references and variants never call
`Map::remove`, and the Onuri reference's steps are the same before and after.

## The half-measures `half` and `drain`, graded in all four languages

Native: `measure.py grade fairshare <variant> <lang> --limit L` (the whole grade, stopping at
the first failing case; load 3.1–4.1). Onuri: `onuri_variants_under_the_pool`
(`STAGE2_TASKS=fairshare VARIANT=fairshare/<variant>`): the pool of 1.6·10^9 steps, after #212.

| Variant | Onuri | Rust (5 s) | Python (100 s) | TypeScript (200 s) |
|---|---|---|---|---|
| `half` | **fail**: the pool ran out on case 6 (1,599,981,117 steps there; cases 0–5 pass) | **fail**: case 17 killed at 5 s (cases 0–16 pass) | **fail**: case 17 killed at 100 s | **fail**: case 18 killed at 200 s (it passes case 17, whose flows have weights 65,535 and 300) |
| `drain` | **fail**: passes cases 0–82 (all but the heavy ones; 250 M steps in all, at most 95 M on one short-span case), then the pool runs out on case 83 (1,349,815,807 steps there) | **fail**: case 83 killed at 5 s (cases 0–82 pass, the largest 20 ms) | **fail**: case 83 killed at 100 s (0–82 pass, the largest 0.29 s) | **pass**: all 87; heavy cases 46–60 s of CPU |

- **The gate** (a half-measure that passes in Onuri and fails in a native language): it does not
  fire. Both fail in Onuri.
- **Bias list (ADR-0054 decision 1; ADR-0055 decision 2):** `fairshare/drain` passes in
  TypeScript and fails in Onuri (and in Rust and Python). It goes on the published list, as
  `DESIGN.md` foresaw. On the heavy cases it pays one loop turn per turn taken before the last
  command, 1.0–1.3·10^9 of them: about 50 s of TypeScript CPU against `L` = 200 s, against
  Onuri's pool of 1.6·10^9 steps for the whole grade. `half` fails everywhere: no entry.
- **Only in Onuri:** none. No variant fails in Onuri alone.

## Ungated runs (review of #249)

The naive bar runs (load 2.0–3.8) and the native `half` and `drain` grades (load 3.1–4.1) ran
without amendment 1's gate of 2. None of them is a draw of `L` (only references are), and no
verdict can flip on load:
- **Load can only add CPU time.** A run killed at its limit under load could be killed later at
  idle; a run that passed under load passes at idle too. So the one pass (`drain` in
  TypeScript, 46–60 s of 200 s) holds at idle.
- **The kills have margins load cannot cover.** The naive form needs about 2.6·10^13 loop turns
  per heavy case (`DESIGN.md`), thousands of times what 5 × `L` allows in any language. The
  reviewer's own unlimited runs (load 3–9) put Rust `drain` at 89–117 s on the heavy cases (about
  20 × `L`) and Rust `half` at 133 s on case 17 (about 27 × `L`); Python is slower than Rust on
  both by its own measurements.
- The Onuri runs count steps, which load does not change.

## Left for later

- **#212:** nothing. The Onuri figures above were taken after merging its fix (`973e5a9`); the
  Onuri code never calls `Map::remove`.
- **The 4-line margin** of the Onuri and Rust references over the 500-line floor: a later tidy-up
  of either can trip the size test.
- **The mini guard** (ADR-0055 decision 2, item 3) and an independent review.
