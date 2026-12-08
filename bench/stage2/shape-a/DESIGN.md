# Shape A: the public candidate `fairshare` (ADR-0055 decision 2, option A1)

The shape-A design agent's record for the public slot. It proposes one build task, `fairshare`,
with a text draft, its scale, the efficient idea, the naive and half-measure forms, and
prototype measurements that show the naive form fails both bars of ADR-0055 decision 2 with
margin. The references in four languages, the grader's model, the fuzz generator and the
formal bar runs are the next step (fresh reference authors, decision 2 item 2).

**The hidden slot.** One hidden candidate exists. Its design, prototypes and measurements are
in the private harness only (ADR-0008 decision 2); nothing of it is stated here. Its naive form
also fails both bars, measured the same way.

## The bars, as this design reads them

- **Onuri:** the naive variant's whole grade needs at least 5 × `G` = 8·10^9 steps, by an
  uncapped step count.
- **Native:** the naive variant exceeds 5 × `L` on at least 2 heavy cases in Rust, Python and
  TypeScript, where `L` is amendment 6's limit: the smallest grid value (1, 2, 5, …, 500 s) at
  least 3.44 × (`S` + 1000 × (`C` − `S`)).
- **Whatever the references turn out to be, 5 × `L` is at most 2,500 s** (the grid stops at
  500 s, and a larger value goes back to the decision agent). This design aims the naive form at
  that worst case: on the heavy cases it needs far more than 2,500 s of CPU in every native
  language. So the native bar holds for any `L` the references can produce, and does not rest
  on a guess of `C`.
- **The half-measure gate** (decision 2): a half-measure that passes in Onuri and fails in a
  native language sends the candidate back. Each half-measure below fails everywhere, so the
  gate cannot fire.

## The input rule

Inputs and outputs are at most 256 `u32` words per case. Scale therefore comes from the
**values** in the words, not from their number: ticks up to 2^32 − 1 and sizes up to 2^40 − 1
(two words). The grader's model generates its seeded cases from a seed (`xorshift32`, as in
the existing tasks); every case stays within 256 words in and out. Nothing is generated
inside the program, so the text has no `GEN` command.

## Ideas considered

At least five, before choosing. "Bars" are the two ADR-0055 bars for the naive form.

| # | Idea | Naive form | Efficient form | Verdict |
|---|---|---|---|---|
| 1 | **`fairshare`**: a link shared by flows in weighted turns, with arrival ticks up to 2^32 − 1 and sizes up to 2^40 − 1 | one tick at a time: linear in the units sent (about 2.6·10^13 per heavy case) | skip whole rotations in one step, O(flows) per event | **Chosen** (public). Prototyped below. |
| 2 | (the hidden candidate) | — | — | **Chosen** (hidden); described only in the harness. Prototyped there. |
| 3 | Count the words of length `N` (`N` up to 2^32 − 1) over a small alphabet that contain none of a set of forbidden words, modulo 2^32 | enumerate words (exponential), or a step-by-step count over the length (linear in `N` times the states) | an automaton over the forbidden words, then the step map raised to the `N`-th power by squaring | **Reserve.** Meets the bars on paper, but it is a textbook contest problem that the smaller model may recognise, and the squaring cost (states³ × 32) puts the Python reference near the 0.145 s line at 20+ states and the Onuri reference near 10^7 steps per case. |
| 4 | Count the values in `[lo, hi]` (`u32`) with a digit or residue property, per query | test every value: linear in the `u32` range per query | a digit-by-digit count (O(digits × states)) | **Reserve.** One naive query is about 4·10^9 × digits operations, about 20 s in Rust; beating TypeScript's 2,500 s needs 30+ queries per heavy case, which the 256-word rule allows but with little room. Digit counting is also well known. |
| 5 | Cells of a `u32` × `u32` grid covered by exactly `k` of up to 60 rectangles | visit every cell: quadratic in the value range | compress coordinates, sweep | **Rejected.** Coordinate compression is the first thing any model does here; the naive form is not what a transcription gives. |
| 6 | A seed-generated array of 10^5 values with range updates and range sums (Fenwick or segment tree) | O(n) per operation, 10^10 operations | O(log n) per operation | **Rejected by A1.** One degree worse: about 5 s in Rust and 10–20 s in TypeScript, under a TypeScript 5 × `L` of up to 2,500 s. It would fail only in Onuri (`judge2.md`'s point). |
| 7 | Least-cost assignment of up to 60 workers to 60 jobs | try every permutation (super-polynomial) | the Hungarian method, O(n³) | **Rejected.** A named algorithm that the smaller model knows by name; its likely mistake is a greedy that gives a wrong answer quickly, which is not the scale load shape A is for. |

## `fairshare`

### The text draft

**The exact draft is a separate file: [`fairshare-text.md`](fairshare-text.md).** It is the
whole text a model would get (less the examples and the shared limits paragraph, which the
reference authors add), with no solution notes, so that it can be handed to a cold solver as
it stands. Everything below this heading is for the authors and never goes into the text.

The draft states the behaviour per tick and the scale, and never the method. It **must not**
gain, in any later edit or added command: "round", "rotation", "pass", "cycle", "period",
"jump", "skip", "batch", "closed form", "simulate efficiently", a statistic about passes or
rotations, or a worked example that spans a long stretch of ticks in a few lines.

The draft's rules are the ones `design/fairshare_full.py` implements and cross-checks (below).
Points a fresh reader should still check: whether QUERY's "before tick `t` sends anything" is
clear enough; and the output size of a case (the cases keep below 256 words: about 160 at the
heavy shape).

### Scale, and why it is the scale

- **Heavy hidden cases:** 32 OPENs (7 words each, 224 words) and up to 10 QUERY, CANCEL or
  WEIGHT commands in the remaining 32 words; sizes 2^39 to 2^40 − 1, weights 1 to 3, command
  ticks spread over the whole `u32` range. The prototype's heavy cases at this scale (`heavy32-1..3`: 32 flows)
  send **2.6·10^13 to 2.7·10^13 units** each, in at least 1.5·10^13 to 1.8·10^13 turns.
- **Visible and ordinary cases:** small sizes, so every rule is checkable by hand and a
  naive program passes them. That is the point of shape A: the fix rounds run only the
  visible cases, which the naive program passes, and the heavy hidden cases fail it.
- **The case generator's shape rule** (from the reviews of #246; see the `drain` form below).
  `drain`'s cost is the number of **turns taken before the last command's tick** (about the busy
  span × flows ÷ total weight), not the span itself. So every case has one of three shapes:
  - **small:** every size ≤ 10^6 units and every command tick ≤ 10^6; any weights and commands;
  - **short-span large:** every command tick ≤ 10^6, and the total of all sizes either ≤ 10^6
    or ≥ 2^39 (never in between, so a jump program that falls back to tick-by-tick stepping in
    some edge state cannot fail only in Onuri); sizes up to 2^40 − 1; any weights and
    commands. `drain` is cheap here (at most 10^6 turns before the last command) and naive
    fails everywhere; the correctness cases with large sizes live here (risk 5);
  - **heavy:** sizes 2^39 to 2^40 − 1, command ticks spread over the whole `u32` range, **every
    weight 1–3, from OPEN and from WEIGHT alike, and no HOLD**; and, asserted, **at least 10^9
    turns taken before the last command's tick**. The grader's model counts that exactly with
    its efficient form: between two events, each pass applied is one turn per flow in the line,
    plus the turns run one by one.

  No case has large sizes, a command span above 10^6 and fewer than 10^9 turns before its last
  command: there `drain` could pass natively and fail only in Onuri. The grader's model asserts
  the rule on every case (`within`, or a test over `cases`).

### The efficient idea (for the authors; never in the text)

Between two commands nothing outside the link changes. Take the serving class's line at a
turn boundary: `k` flows with weights `w_i` and remaining sizes `r_i`. A full pass through
the line takes `W = Σ w_i` ticks and leaves the line in the same order, with every `r_i`
lowered by `w_i`, as long as no flow finishes in it. So `m = min(min_i ⌊(r_i − 1) / w_i⌋,
⌊(T − now) / W⌋)` full passes can be applied at once (`now += m·W`, `r_i −= m·w_i`), where
`T` is the next command's tick. Then at most one pass is run turn by turn (each turn in O(1):
`min(budget, remaining, T − now)` units at once); in that pass a flow finishes or `T` is
reached. Each finish or command costs O(k), so a case costs O(flows² + commands × flows):
about 10^4–10^5 operations. Class changes, a held link and a turn kept across a class
switch are handled at the same event boundaries. Correctness of the jump: by induction over
the passes; the prototypes check it against the tick-by-tick form on 23,000 core cases and
20,000 cases with every rule of the draft (0 divergences; below).

### The naive and half-measure forms

| Form | What it does | Work on a heavy case |
|---|---|---|
| **naive** (the text transcribed) | one tick at a time, every tick from 0 | ≥ the units sent: 2.6–2.7·10^13 loop turns |
| **half** (the natural improvement) | one turn at a time (a turn's units at once), idle stretches skipped | ≥ the turns: 1.5–1.8·10^13 loop turns |
| **drain** (middle form; found by the review of #246) | turn by turn up to the last command, whole passes only in the final run-on | about 2.1–2.3·10^9 turns: the turns taken before the last command, not the sizes |
| **efficient** | whole passes at once | about 10^4 operations |

Further forms, each as slow as naive or half, or wrong: one pass at a time (O(k) per pass, as
many passes as units ÷ `W`); ticks skipped only while the link is idle; a shortcut only while a
single flow is left; a fluid or proportional finish-time formula (wrong output); a jump to the
next finish assuming equal weights (wrong output: the cases mix weights). The `drain` form is
the exception: it is about 10^4 times cheaper than naive and half, because it pays only for
the turns taken before the last command.

**`drain`, per language** (measured on `heavy32-1..3`, `design/results-fairshare-drain*.json`):

| Language | `drain` CPU per heavy case | Its limit `L` (this prototype) | Outcome |
|---|---|---|---|
| Rust | 15.0–22.3 s | 1 s | fail |
| Python | killed at 120 s (`RLIMIT_CPU`) on `heavy32-1` and `-2` | 50 s | fail |
| TypeScript | 80–141 s | 500 s | **pass** |
| Onuri | ≥ 2.1·10^9 loop turns ≥ 2.1·10^9 steps on one heavy case (from the review's count; at least one step per turn) | pool 1.6·10^9 | fail |

On the heavy shape `drain` fails in Onuri, Rust and Python and passes in TypeScript: not an
Onuri-only failure, but it passes in a native language and fails in Onuri, so it goes on
ADR-0054's bias list. **The reference authors write `drain` in all four languages and grade it
as a recorded half-measure** (ADR-0055 decision 2). The shape rule above keeps it out of the
band where it would fail only in Onuri.

### Prototype numbers

Measured on the agents' machine (8 cores; Rust 1.100.1, Python 3.10.12, Node.js 24.11.1),
2026-12-08, one process per run, single-threaded, CPU = user + system from `wait4`. The load
average was 8–14 throughout (other agents' fuzzers), so the times are if anything high.

**Correctness** (reproducible: `python3 design/xcheck_fairshare.py`, output in
`design/xcheck-fairshare.out`).
- **Core** (`fairshare.py`): `ref`, `drain`, `half` and `naive` agree on 20,000 small seeded
  cases; `ref` and `half` on 3,000 random cases of up to 60 flows (300 also against `naive`):
  0 divergences. Python, Rust and TypeScript give identical output on every measured case.
- **Every rule of the draft** (`fairshare_full.py`: classes, OPEN, CANCEL, WEIGHT, HOLD,
  RELEASE, QUERY, the ten errors, a stop on error 1, the report): `ref`, `drain`, turn-by-turn
  and tick-by-tick agree on 20,000 small seeded cases in the text's format, 0 divergences. The
  driver prints coverage: every status 0–10, every opcode, cases with a jump taken, with a turn
  kept across a class switch, with the link held at the end, and ending in error 1.
- **Teeth:** three one-edit mutants of the core's jump and three of the full form's jump each
  diverge (counts in the output).

**The bars** (`summarize.py work-fairshare.json results-fairshare.json
results-fairshare-heavy32.json`, all in `design/summary-fairshare.md`). Heavy cases
`heavy32-1..3`; `S` is each runtime's empty program (TypeScript: an empty `.ts` file); `C` is
the largest of the three heavy medians of 5 runs; the rates are CPU seconds per loop turn of
the naive and half forms on `medium-1` (7.2·10^8 ticks, 4.4·10^8 turns), where they finish
with the same output as `ref`:

| Language | `S` | `C` | `L` of this prototype | naive, per turn | half, per turn | naive, predicted CPU per heavy case | worst-case 5 × `L` | naive ÷ 2,500 s | naive ÷ this prototype's 5 × `L` |
|---|---|---|---|---|---|---|---|---|---|
| Rust | 2.3 ms | 2.5 ms | 1 s | 6.0 ns | 10.8 ns | 1.57·10^5 s (43 h) | 2,500 s | **63×** | 31,000× (5 s) |
| Python | 17.9 ms | 25.6 ms | 50 s | 515 ns | 923 ns | 1.34·10^7 s | 2,500 s | **5,400×** | 54,000× (250 s) |
| TypeScript | 106.1 ms | 182.2 ms | 500 s | 41 ns | 84 ns | 1.07·10^6 s | 2,500 s | **430×** | 430× (2,500 s) |
| Onuri | — | — | pool `G` = 1.6·10^9 | ≥ 1 step | ≥ 1 step | ≥ 2.6·10^13 steps per heavy case | bar 8·10^9 per grade | **≥ 3,200× from one case** | — |

The half form's predicted CPU per heavy case is 1.65·10^5 s (Rust), 1.41·10^7 s (Python) and
1.28·10^6 s (TypeScript): it fails every native limit too, and needs ≥ 1.5·10^13 Onuri steps.

**Direct runs.** The naive and half forms on `heavy32-1` and `heavy32-2` (and on the 60-flow
`heavy-1`, `heavy-2`) were each run under `RLIMIT_CPU` = 60 s in all three languages: all 24
were killed by `SIGXCPU` without output. The formal 5 × `L` runs are the authoring step's
(ADR-0055 decision 2, "Native method"); at these margins a 60 s cap already shows the outcome.

**Efficient form's cost:** about 2.5 ms of CPU in Rust (0.2 ms over `S`), 8 ms over `S` in
Python; in Onuri, an estimate of about 10^5 steps per heavy case (about 75 events × 32 flows ×
a few dozen steps), far below `G`. The reference authors measure it.

### Why the naive form fails in every language

- **The work is in the values, not in the language.** The naive form's loop turns per heavy
  case are fixed by the case (2.6–2.7·10^13: one per tick until the last finish), and the
  half-measure's by its turns (1.5–1.8·10^13). No runtime does 10^13 dependent loop turns in
  2,500 s: that would need 0.25 ns per turn, below one clock cycle of this machine, while the
  measured costs are 6–11 ns (Rust) to 0.5–0.9 µs (Python) per turn.
- **Rust is the binding native language** (fastest per turn), and even there the naive form
  needs 63 times the worst-case 5 × `L` (and about 31,000 times this prototype's 5 × `L` = 5 s).
- **TypeScript's `L` may reach 500 s** (its start-up cost enters `C − S`; this prototype already
  gives 500 s), so its bar is the 2,500 s worst case; the naive form needs about 430 times that.
- **Onuri:** every loop turn costs at least one step (ADR-0042), so the naive form needs at least
  2.6·10^13 steps on one heavy case: more than 3,000 times the 8·10^9 bar, from a single case.
  An uncapped step count cannot run to the end (10^13 steps at about 1 µs each); the authoring
  step runs it until the count passes 8·10^9 (about 2–3 hours) and records that the bar is
  met there. The half-measure needs at least 1.5·10^13 steps the same way, so it fails in Onuri
  too: the false-pass gate (passes in Onuri, fails natively) cannot fire.
- **Margins do not depend on the machine's load.** The rates above were measured at a load
  average of 8–14 on 8 cores (other agents' fuzzers); an idle machine is faster by a small
  factor, against margins of 60× and more.

### Requirements for the next step

- **Prerequisite: #212** (an O(1) expected `Map::remove`), still open, before any shape-A task
  (ADR-0055 decision 2).
- **TypeScript first:** the authors' first measurement is the TypeScript reference's `C − S`.
  It must stay below about 145 ms (3.44 × 145.3 = 500 s, the top of the grid); above that there
  is no limit to write and the case goes back to the decision agent (risk 2).
- **The uncapped Onuri count** of the naive variant runs without the pool `G` and **is stopped
  once the cumulative count passes 8·10^9 steps**; the record says it was stopped there and
  gives the count at the stop (the run cannot end: about 10^13 steps per heavy case).
- **Recorded half-measures to write and grade in all four languages:** `half` and `drain`.
- **The case generator's shape rule** (above), asserted by the grader's model.

### Risks and open points for the next step

1. **The 600-code-line rule** (`README.md`, "Task design") applies to build tasks. The draft's
   commands (classes, HOLD, WEIGHT, CANCEL, QUERY, ten errors in order, the report) are meant
   to reach it without padding; if the authors' Onuri or Rust reference stays below 600 lines,
   they add commands that carry no scale (per-class counts of units sent, a report of the order
   of finishes) and keep to the forbidden list (no pass, rotation or cycle statistics), or the
   case goes to the decision agent.
2. **TypeScript's `L` near the cap.** The prototype's TypeScript `C − S` is 76 ms, mostly the
   start-up and type-stripping cost of a non-empty file (a one-flow case costs about the same);
   × 1000 × 3.44 that is 262 s, so `L` = 500 s.
   A reference whose `C − S` passes 145 ms has no grid value and goes back to the decision agent
   (ADR-0054). The authors should keep the TypeScript reference's start-up lean and measure it
   early. The naive bar holds even at 500 s (above).
3. **64-bit values in every language.** Finish ticks reach about 2^46; Onuri has `u64`,
   TypeScript's numbers are exact below 2^53 (the prototype relies on that), Python is exact.
   The text gives every tick as two words, so the I/O stays `u32`.
4. **Floor and ceiling sides.** **Cold solve (2026-12-08):** a fresh Opus run given only
   `fairshare-text.md` saw the method in about a minute and solved the task in a few minutes
   (single file, Python). Against `design/fairshare_full.py`'s `ref` it agrees on all 20,000
   cross-check cases and the 3 heavy cases (0 divergences; I/O framing adapted only). **Floor risk:
   low.** Its list of open readings (13 items) is closed in the text without hints: error number =
   status; error 2's reference tick (commands failing with 3–10 count, the first is never below);
   an error-1 command has no tick; finished from tick `t` + 1; CANCEL's units are those before `t`;
   the 32-flow count includes every successful OPEN; id 0 gives error 8; finish ticks past 2^32;
   WEIGHT on a waiting flow; QUERY's finish tick 0 0 unless finished; an empty report; one word per
   operand. All of them matched the prototype's reading already.
   **Ceiling:** the same solver called the method "the obvious fix" given the scale. On the other side, the Scale
   paragraph tells any model that stepping cannot work, and batching whole passes until the next
   event is a standard simulation pattern. So the smaller model may well attempt the jump, and
   the separation may rest on getting the class, turn and WEIGHT rules right under the jump —
   the kind of correctness load that gave three ceilings. A "too easy" mini guard would not be a
   surprise.
5. **Wrong output as well as time.** A model that does try to skip whole passes may get the
   order of the line after a jump, a turn kept across a class switch, a WEIGHT that changes
   only later turns, or a CANCEL of the flow holding a turn, wrong (all covered by
   `fairshare_full.py`'s cross-check; the authors' own fuzz of at least 10,000 cases must reach
   them too). The cases that catch a wrong jump by output use the **short-span large** shape
   (large sizes, weights of any size, classes, HOLD; command ticks ≤ 10^6); heavy cases mix
   weights only among 1–3 (the shape rule). That is a
   correctness failure on hidden cases, which separates the models just as well; the cases must
   include short heavy-shaped cases (few flows, large sizes, mixed weights and classes) so that a
   wrong jump is caught by output, not only by time.
6. **Grade time.** The naive form spends Onuri's pool on its first heavy case (about 2,400 s
   of wall time at 1.5 µs per step, under the 2,700 s net); native naive programs end at their
   CPU limits. The references need well under a second per grade in every language.

## Files

- `fairshare-text.md`: the exact text draft, separable from these notes.
- `design/fairshare_full.py`: every rule of the draft, in four forms (`ref`, `drain`, `turn`,
  `naive`); `gen SEED small|heavy` writes cases in the text's format.
- `design/xcheck_fairshare.py`: the cross-checks and mutants (output `xcheck-fairshare.out`).
- `design/fairshare.py`, `design/fairshare-rs/` (Rust, `cargo build --release -j4`),
  `design/fairshare.ts`: the core (flows with arrival, weight and size; one class; no
  commands) in four forms each: `ref`, `drain`, `half`, `naive`. Input: `n`, then `n` times
  `(arrival, weight, size_hi, size_lo)`; output: each flow's finish tick (hi, lo).
  `fairshare.py gen SEED heavy|medium|small` writes a case.
- `design/cases/`: the measured cases (seeds 1–3 heavy, seed 1 medium).
- `design/measure.py` with `design/fairshare-measure.json`: CPU time (user + system, from
  `wait4`) of each form and language, one process at a time, under `RLIMIT_CPU` where given.
  `design/results-fairshare.json` (medium rates, 60-flow heavy cases; its TypeScript `S` used
  `node -e ""` and is not used) and `design/results-fairshare-heavy32.json` (the text's scale,
  and the `S` used) are the record; `design/work_fairshare.py` computes each case's loop turns
  exactly, and `design/summarize.py` the table (`design/summary-fairshare.md`).
