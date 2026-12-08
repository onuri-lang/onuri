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

The text below is a draft for the reference authors; they may sharpen wording and add the
examples (from `print_visible`) and the shared limits paragraph (ADR-0054 decision 1). It
**must not** gain any hint of the efficient idea: no "round", "cycle", "jump", "skip",
"closed form", "simulate efficiently", and no worked example that spans a long stretch of
ticks in a few lines.

> # Task: fairshare
>
> Write a program with `#[entry] fn main()` that runs one outgoing link shared by flows of
> data. Time is counted in **ticks**, numbered from 0. In each tick the link sends at most one
> **unit** of one flow. The program reads a script of commands and outputs their results, then
> a final report.
>
> **The program is a package of at least 4 files.** One possible split: reading commands,
> flows and classes, the link, the commands and the report.
>
> **Limits per grade:** (the ADR-0054 paragraph, with the measured native limits.)
>
> **Scale.** Ticks are `u32` values (0 to 4,294,967,295). A flow's size is given in two words
> (high, low) and is at most 2^40 − 1 units. Every tick a program outputs is given in two words
> (high, low). The largest hidden cases open 32 flows of up to 2^40 − 1 units each, with weights
> as small as 1, and their arrival ticks spread over the whole `u32` range.
>
> ## Input and output
>
> The input is a list of words (`u32`), at most 256 of them: commands, each an opcode, the
> command's tick, then its operands. Ticks never decrease from one command to the next. Every
> command outputs first its status (`0`, or an error code below), then its results if it
> succeeded.
>
> ## Flows, classes and turns
>
> A flow has an id (any `u32` except 0), a **class** (0 to 3), a **weight** (1 to 65,535) and a
> **size** (1 to 2^40 − 1 units). Each class keeps its waiting flows in a **line**, in order.
>
> In each tick `t`, in this order:
> 1. The commands stamped `t` take effect, in input order. A flow opened in tick `t` joins the
>    back of its class's line.
> 2. If the link is held (`HOLD`), nothing is sent in tick `t`.
> 3. Otherwise the **serving class** is the lowest-numbered class that has a flow holding its
>    turn or a waiting flow. If none, nothing is sent. If no flow of the serving class holds the
>    turn, the flow at the front of its line leaves the line and takes the turn, with a budget
>    equal to its weight.
> 4. The flow holding the turn sends one unit: its remaining size and its budget each go down
>    by 1. If its remaining size is now 0, the flow **finishes at tick `t` + 1** and leaves. Else,
>    if its budget is now 0, its turn ends and it joins the back of its class's line.
>
> A flow of a higher-numbered class that holds its turn when a lower class has data keeps its
> turn and its budget, and goes on from there when its class serves again.
>
> ## Commands
>
> | Opcode | Command | Operands | Results |
> |---|---|---|---|
> | 1 | OPEN | `id class weight size_hi size_lo` | none |
> | 2 | CANCEL | `id` | units sent (hi, lo) |
> | 3 | WEIGHT | `id weight` | none; the new weight sets the budget of the flow's later turns, not the current one |
> | 4 | HOLD | none | none |
> | 5 | RELEASE | none | none |
> | 6 | QUERY | `id` | state (0 waiting or holding a turn, 1 finished, 2 cancelled), units sent before tick `t` (hi, lo), finish tick (hi, lo; 0 0 if not finished) |
>
> Errors, checked in this order per command: 1 a tick below the previous command's;
> 2 an unknown opcode or a truncated command (the script stops: nothing after it runs);
> 3 OPEN with id 0 or an id opened before; 4 class above 3; 5 weight 0 or above 65,535;
> 6 size 0 or `size_hi` above 255; 7 more than 36 OPENs that succeeded; 8 an id never opened
> (CANCEL, WEIGHT, QUERY); 9 a flow already finished or cancelled (CANCEL, WEIGHT);
> 10 HOLD while held, RELEASE while not held. A command that fails changes nothing.
>
> ## The final report
>
> After the last command, the link runs on with no further commands until every flow has
> finished; a link still held at the end stays held. The report gives, for every flow opened,
> in opening order, its finish tick (hi, lo), or `4294967295 4294967295` if it was cancelled or
> never finishes.
>
> (Examples: at least 3, from `print_visible`, all small.)

The reference authors check the draft's open points with a fresh reader, as earlier task
reviews did. Two are already known: whether QUERY reads "before tick `t`" or after step 1 of tick `t`
(the draft: before any unit of tick `t`, after the commands); and how many output words a
case may produce (the cases keep below 256).

### Scale, and why it is the scale

- **Heavy hidden cases:** 32 OPENs (7 words each, 224 words) and up to 10 QUERY, CANCEL or
  WEIGHT commands in the remaining 32 words; sizes 2^39 to 2^40 − 1, weights 1 to 3, arrival
  ticks spread over `u32`. The prototype's heavy cases at this scale (`heavy32-1..3`: 32 flows)
  send **2.6·10^13 to 2.7·10^13 units** each, in at least 1.5·10^13 to 1.8·10^13 turns.
- **Visible and ordinary cases:** small sizes, so every rule is checkable by hand and a
  naive program passes them. That is the point of shape A: the fix rounds run only the
  visible cases, which the naive program passes, and the heavy hidden cases fail it.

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
the passes; the prototype checks it against the tick-by-tick form on 23,000 random cases
(0 divergences; below).

### The naive and half-measure forms

| Form | What it does | Work on a heavy case |
|---|---|---|
| **naive** (the text transcribed) | one tick at a time, every tick from 0 | ≥ the units sent: 2.6–2.7·10^13 loop turns |
| **half** (the natural improvement) | one turn at a time (a turn's units at once), idle stretches skipped | ≥ the turns: 1.5–1.8·10^13 loop turns |
| **efficient** | whole passes at once | about 10^4 operations |

Other half-measures a model may write, all as slow as one of the two above: one pass at a
time (O(k) per pass, as many passes as units ÷ `W`); ticks skipped only while the link is idle.
A form that jumps to the next finish assuming equal weights gives wrong output when weights
differ, which the cases contain.

### Prototype numbers

Measured on the agents' machine (8 cores; Rust 1.100.1, Python 3.10.12, Node.js 24.11.1),
2026-12-08, one process per run, single-threaded, CPU = user + system from `wait4`. The load
average was 8–14 throughout (other agents' fuzzers), so the times are if anything high.

**Correctness of the efficient form.** `ref`, `half` and `naive` agree on 20,000 small seeded
cases and on 3,000 random cases of up to 60 flows (`ref` against `half`; 300 of them against
`naive` too): 0 divergences. Python, Rust and TypeScript give identical output on every
measured case (output digests in the record). **Teeth:** three one-edit mutants of the jump
(`⌊r/w⌋` for `⌊(r−1)/w⌋`; a rounded-up pass count; a turn that ends early treated as a full
turn) diverge on 2,625, 3,465 and 3,142 of 5,000 small cases.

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

### Risks and open points for the next step

1. **The 600-code-line rule** (`README.md`, "Task design") applies to build tasks. The draft's
   commands (classes, HOLD, WEIGHT, CANCEL, QUERY, ten errors in order, the report) are meant
   to reach it without padding; if the authors' Onuri or Rust reference stays below 600 lines,
   they add commands that carry no scale (per-class statistics, a report of the order of
   finishes) rather than pad, or the case goes to the decision agent.
2. **TypeScript's `L` near the cap.** The prototype's TypeScript `C − S` is 76 ms, mostly the
   start-up and type-stripping cost of a non-empty file (a one-flow case costs about the same);
   × 1000 × 3.44 that is 262 s, so `L` = 500 s.
   A reference whose `C − S` passes 145 ms has no grid value and goes back to the decision agent
   (ADR-0054). The authors should keep the TypeScript reference's start-up lean and measure it
   early. The naive bar holds even at 500 s (above).
3. **64-bit values in every language.** Finish ticks reach about 2^46; Onuri has `u64`,
   TypeScript's numbers are exact below 2^53 (the prototype relies on that), Python is exact.
   The text gives every tick as two words, so the I/O stays `u32`.
4. **Floor side.** The efficient idea must be found by the primary model. Evidence so far: this
   design agent (an Opus run) wrote the jump form in one pass, and it matched the tick-by-tick
   form on 23,000 random cases first time. Whether the smaller model falls into the naive or the
   half form is what the mini guard measures (ADR-0055 decision 2 item 3).
5. **Wrong output as well as time.** A model that does try to skip whole passes may get the
   order of the line after a jump, or a turn kept across a class switch, wrong. That is a
   correctness failure on hidden cases, which separates the models just as well; the cases must
   include short heavy-shaped cases (few flows, large sizes, mixed weights and classes) so that a
   wrong jump is caught by output, not only by time.
6. **Grade time.** The naive form spends Onuri's pool on its first heavy case (about 2,400 s
   of wall time at 1.5 µs per step, under the 2,700 s net); native naive programs end at their
   CPU limits. The references need well under a second per grade in every language.

## Files

- `design/fairshare.py`, `design/fairshare-rs/` (Rust, `cargo build --release -j4`),
  `design/fairshare.ts`: the core (flows with arrival, weight and size; one class; no
  commands) in three forms each: `ref`, `half`, `naive`. Input: `n`, then `n` times
  `(arrival, weight, size_hi, size_lo)`; output: each flow's finish tick (hi, lo).
  `fairshare.py gen SEED heavy|medium|small` writes a case.
- `design/cases/`: the measured cases (seeds 1–3 heavy, seed 1 medium).
- `design/measure.py` with `design/fairshare-measure.json`: CPU time (user + system, from
  `wait4`) of each form and language, one process at a time, under `RLIMIT_CPU` where given.
  `design/results-fairshare.json` (medium rates, 60-flow heavy cases; its TypeScript `S` used
  `node -e ""` and is not used) and `design/results-fairshare-heavy32.json` (the text's scale,
  and the `S` used) are the record; `design/work_fairshare.py` computes each case's loop turns
  exactly, and `design/summarize.py` the table (`design/summary-fairshare.md`).
