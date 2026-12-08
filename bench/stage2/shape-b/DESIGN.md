# Shape B: the design agent's drafts (ADR-0056 decisions 1, 2 and 6)

**Status: pending the ADR-0056 gate.** Nothing here is authored: no reference in four languages,
no Rust checker, no grader mode. This is the design agent's record (ADR-0056 decision 2 item 1):
the ideas considered, the public candidate `lower`, its text draft, a prototype checker in
Python, a brute-force decider, a prototype reference, the differential fuzz, the plausible
middle forms and mistakes, and the gate directory for the cold solves.

**The hidden slot.** One hidden candidate exists. Its design, text, checker, cases and fuzz are
only in the harness (`bench-hidden/stage2/shape-b/`), per ADR-0008 decision 2.

## 1. What a candidate had to meet

From ADR-0056 (decisions 1, 2, 6) and its two judge files:

- **Contract-graded.** The text states properties of every valid output; the program chooses
  its own construction; the grader checks a relation `R(input, output)`. Certificates where an
  optimum is asked for; consistency relations between commands or parts.
- **No method or complexity cue** in the text. Any scale is the input format's only.
- **Correctness, not speed.** Every reference design and every plausible middle form at least
  10× under Onuri's pool (1.6·10^9 steps per grade) and within the native limits.
- **Bounded output first.** The text states the output's maximum length as a function of the
  input's length; the checker rejects anything longer before it looks at anything else.
- **I/O.** At most 256 input and 256 output words (the runtimes' limit; still in force).
- **Size.** Onuri and Rust references of at least 500 code lines and 6 files, without padding.
- **Checker.** Deterministic, stateless, checked or 64-bit arithmetic, never panics; fuzzed
  against a brute force that decides by enumeration and never trusts a certificate; corrupted
  outputs of the listed kinds; 0 disagreements.

## 2. Ideas considered

| # | Idea | Why it might separate | Verdict |
|---|---|---|---|
| 1 | **`lower`**: translate a program of values (blocks with parameters, loops, calls) into code for a machine with `k` registers and no memory; valid iff every read finds the right value on every path | No procedure is given, only what registers must hold. The author has to design an allocation and keep it consistent across blocks, loops, calls and edge moves at once; every input is made so that a valid output exists but there is no slack (`k` is the least the reference design needs) | **Chosen** (public) |
| 2 | (the hidden candidate) | — | **Chosen** (hidden); described only in the harness |
| 3 | `lower` with memory slots for spills | — | **Rejected:** "keep every value in its own memory slot" is valid, simple and robust. Any length bound that forbids it either fails honest allocators or has to be computed from a reference, which turns the contract into a speed target. Idea 1 removes memory and guarantees feasibility instead |
| 4 | A configuration solver: 2-clauses of several kinds and pins; outputs a model or a refutation (implication chains), and the lexicographically least model with a forcing chain per true variable | Two-sided certificates | **Rejected:** while designing it I found that one breadth-first search per variable, from the fixed prefix to the variable, both decides and certifies every answer. One short idea solves it; the rest is rule kinds, which is the transcribable load that has failed four times |
| 5 | A preemptive deadline planner minimising the largest lateness, with an (interval start, deadline) pair as the lower-bound certificate | The tight pair comes from an argument about the schedule, not from a textbook | **Rejected:** the certificate is found by trying all O(n²) pairs and keeping the best bound; no reasoning is needed |
| 6 | A schedule of tasks under difference constraints (lags, deadlines): the earliest schedule, a chain of tight constraints as its certificate, a contradiction cycle when there is none | Self-consistency of chains | **Rejected:** shortest paths with predecessor recovery; standard recall |
| 7 | An encoder: any byte encoding (back-references with defined semantics) that decodes to the input and is no longer than a stated bound | Free construction | **Rejected:** a bound stated from the input either names the method (a greedy parse) or is loose enough that a trivial encoder passes |
| 8 | A perfect-hash table builder: parameters of a stated hash family plus displacements, all keys in distinct slots | Free construction | **Rejected:** random search over parameters passes; nothing to keep consistent |

Ideas 3–8 each fail one of: a trivial valid construction exists (3, 7, 8), or one known algorithm
decides and certifies everything (4, 5, 6). The harness record lists three more ideas that only
make sense next to the hidden candidate.

## 3. `lower`

### The text draft

**The exact draft is a separate file: [`lower-text.md`](lower-text.md).** It is the whole text a
model gets (less the examples, which the reference authors add from `print_visible`, and the
shared limits paragraph). The gate's copy (section 8) has the three visible examples filled in
from the prototype reference, each decoded in one line.

**Forbidden in the text, and in any later edit:** "liveness", "live", "interference", "coloring",
"dominator", "SSA", "phi", "spill", "parallel move", "permutation", "cycle", "linear scan",
"chordal", "register allocation", and any example whose output is explained by a method. The
well-formedness guarantee ("every path from the start of block 0 to the use passes the
definition") is the one structural statement allowed: without it some inputs have no valid
output.

### The contract in one paragraph

Each register holds one value or nothing. The text defines the effect of each machine
instruction on what registers hold (COMPUTE, COPY, SWAP, CALL), what a block's start does (its
parameters' registers receive the arguments; registers holding the block's own values stop
holding them, so a value from an earlier pass round a loop never counts as the current one),
and the requirements: every COMPUTE reads its operands from registers that hold them, a CALL
finds its arguments in `r0…`, a BRANCH reads its value, every way into a block delivers its
arguments in the registers the output chose for that block, and RETURN finds its values in
`r0…`. **The code is valid if every requirement holds on every path.** The output also chooses
each block's parameter registers: these are the consistency relation between blocks, since
every way into a block must agree with them.

### Why it should separate the models, honestly

It is a bet, as ADR-0056 says. The argument:
- **No procedure to transcribe.** The text gives semantics and requirements only. What a program
  must work out for itself: which values are still needed at each point (a fixpoint, because of
  loops); a register for each value that never collides with a value still needed, with exactly
  `k` registers and no memory, and `k` set to the least the reference design needs; how to
  reorder register contents on each way into a block when the same registers must swap
  contents (no free register: SWAP is the only way); how to keep values needed after a CALL out
  of `r0…r(c−1)` while placing the arguments in `r0…`, including an argument that is also
  needed after the call; one value passed as two parameters (two copies); a block reached from
  both ways of one BRANCH with different arguments.
- **Each part is easy alone; the difficulty is that every choice constrains the others.** A
  register chosen for a value in one block fixes what the moves on three edges must do; a
  parameter register fixes what every predecessor must deliver.
- **What the visible cases show.** Of the five plausible mistakes below, only one fails on a
  visible case; the others fail only on hidden cases (19–27 of 37). In fix rounds the smaller
  model sees only the visible cases' first violated property. Opus has to get the design right
  from the text; so does the smaller model, without the hidden cases' feedback.
- **What could make it too easy.** The smaller model may know the textbook design (allocation
  per value in a dominance-respecting order with parallel copies on edges) and write it
  correctly. The prototype reference is about 250 lines of Python. The gate decides.
- **What could make it too hard (a floor).** The contract is long and exact; a cold Opus solve
  that misreads one rule (the block-start rule, for example) fails hidden cases. The gate (a)
  decides; the text is written to be read once, rule by rule.

### Two designs (ADR-0056 decision 6)

- **Design L (the prototype, `design/lower_ref.py`): per-block allocation with edge permutations.**
  Liveness by fixpoint; blocks in reverse postorder; a block's entry registers taken from its
  first processed predecessor's exit; within a block, each value gets any register whose content
  is not needed afterwards (an operand that dies may be reused); before a CALL one parallel copy
  places the arguments and moves values needed after it to `r(c)` and up; on every edge, one
  parallel copy from the predecessor's exit to the target's entry, sequenced with COPY first and
  SWAPs for what is left (pure cycles).
- **Design G: one register per value, chosen in a dominance-respecting order** (each value gets a
  register no value still needed at its definition has), with the values needed across a CALL
  split into a second register at the call. Edges then only move arguments into parameter
  registers. Materially different: no per-block state is carried, and a value's register changes
  only at calls.

### Scale, limits and middle forms

- **The input:** at most 256 words, 32 blocks, 200 values, `k` ≤ 15. The generator keeps
  `2N + 32` ≤ 256, so N ≤ 112. The gate's 40 cases have 10–107 words, up to 11 blocks and 24
  values, and `k` from 2 to 12 (mostly 2–6).
- **The reference's work** is tiny: the prototype reference and the checker together take 11 ms
  in Python on all 40 gate cases. At the generator's sizes (V ≤ about 60 values, I ≤ about 40
  instructions, B ≤ 32), even the slowest middle form below is about 10^5 basic operations per
  case; at a pessimistic 10 Onuri steps each, a 40-case grade is about 4·10^7 steps, 40× under
  the pool. Authoring measures it.
- **Plausible middle forms,** each polynomial and far under the pool:
  1. liveness as a set per instruction, recomputed over all blocks until nothing changes
     (O(I · V · passes));
  2. an interference graph over all values, coloured greedily (O(V²));
  3. re-deriving the register contents by simulating from the block start before each
     instruction (O(I²) per block);
  4. a per-edge parallel copy found by trying moves one at a time until none is blocked (O(k²)).
- **One form is not bounded and is flagged:** a backtracking search over register assignments
  (when greedy choice fails). It is exponential in the worst case. With `k` = the least the
  reference design needs, greedy choice in a dominance-respecting order never fails, so a
  correct program needs no search; a search over a non-dominance order could run long. Authoring
  must write it and measure it in four languages; if it fails only in Onuri it goes on the bias
  list (ADR-0056 decision 5).
- **Native limits** follow amendment 6's rule from the references once authored; nothing here is
  near any limit.

### The output bound

`2·N + 32` words, `N` the input's length. Over the 2,761 generated cases of the generator test,
the reference's output is at most 0.70·N (at most 28% of the bound); the hand cases are smaller.
The bound is loose on purpose: it must never fail an honest design (designs that move more than
needed, such as moving every value back to a fixed register on every edge), and the runtime
caps output at 256 words anyway.

### Size (500 code lines, 6 files)

The prototype reference is about 250 non-blank lines of dense Python, plus the 80-line input
reader it shares with the checker. A natural Rust or Onuri reference: input reading and the program model (≈130),
the facts about the program (needed values by fixpoint, reverse postorder: ≈110), the
allocator with calls (≈170), parallel copies (≈50), edges and output encoding (≈90): about 550.
No command or rule needs to be added to reach 500.

## 4. The prototype checker (`design/lower_check.py`)

- **Length first:** more than `2N + 32` words is rejected before anything is read.
- **Parse:** every field range, every COMPUTE/CALL of a value of its own block and of the right
  kind, distinct parameter registers, counts within the output, no trailing words.
- **Semantics: a must-analysis.** The state at a point is, per register, the value it holds on
  every path reaching the point (or nothing). Block entry states are met over all incoming
  ways, to a fixpoint; then each block is checked once from its fixpoint state.
  **Why it is exact:** every transfer is per register (COPY reads one register, SWAP two,
  COMPUTE/CALL/block start set constants and clear registers holding one value), so it
  distributes over the meet; a requirement holds on every path iff it holds in the fixpoint.
  The fuzz below tests that claim against path enumeration.
- **Deterministic and stateless;** no arithmetic beyond indices below 256, so overflow cannot
  arise (the Rust port uses `u8`/`usize` indices and checked decoding).
- **Never panics:** every malformed output is a `Bad` reason; any unexpected exception is a
  rejection with a reason (in Rust: `Result::Err`, no `unwrap` on output data).
- **Its reasons** name the first violated property, for example `block 3 way 2: going to block 5,
  r1 must hold 17 (parameter 2); it holds 12`.

## 5. The brute force and the fuzz

**The brute force** (`design/lower_brute.py`) is written apart from the checker (its own input
and output decoding). It enumerates every reachable (block, register contents) pair from the
start, along every path, with no merging, and checks every requirement in every reached state.
There is no certificate in `lower` to trust; the declared parameter registers are part of the
output's semantics, and the brute force applies them as the text says.

**The fuzz** (`design/lower_fuzz.py 0 25000 4`, 4 workers, 15 s): for each generated input
(sizes up to 112 words, 20% with one spare register), the reference's output, the five mistakes'
outputs, and corruptions. **23,628 inputs, 685,956 pairs, 0 divergences**
(`design/lower-fuzz-25000.json`).

| Kind | Pairs | Valid (by the brute force) |
|---|---|---|
| reference | 23,628 | 23,628 |
| mistake (5 kinds) | 118,140 | 83,561 |
| edit (a random word, ±1, one bit, a small number, COPY↔SWAP, a random instruction) | 141,768 | 4,483 |
| swap-words | 70,884 | 5,210 |
| swap-parts (two equal slices) | 21,560 | 571 |
| small-off-by-one (a count or register ±1) | 47,256 | 0 |
| insert-move (with its count raised) | 18,424 | 4,011 |
| drop-move (with its count lowered) | 18,424 | 0 |
| insert-/drop-move keeping the count | 36,848 | 0 |
| random, random-small, random-plausible | 70,884 | 77 |
| truncate, extend, empty | 70,884 | 0 |
| at-bound, over-bound | 47,256 | 0 |

`lower` has no optimisation and so no certificate kinds; "invalid certificates" map to the
output's own choices (parameter registers, by edits and swaps) and "bound misses by 1" to
counts and registers off by one and to lengths at and over the bound.

## 6. Plausible mistakes and what catches them

Implemented as switches of the prototype reference (`design/lower_ref.py`), graded on the gate's
40 cases (3 visible, 37 hidden):

| Mistake | Fails on (visible / hidden) |
|---|---|
| `seqmoves`: the moves on an edge, before a call or at a return written one by one in list order (no ordering, no SWAP for cycles) | 0 / 21 |
| `nosave`: a CALL does not move values needed after it out of `r0…r(c−1)` | 1 / 18 |
| `noloop`: needed values found in one backward pass, no fixpoint round loops | 0 / 20 |
| `dupparam`: a parameter's register is its argument's register, even if another parameter or a needed value already uses it | 0 / 27 |
| `nocopydead`: arguments of parameters that are never used are not moved into their registers | 0 / 20 |

Each fails on at least 2 cases (ADR-0008 decision 1). Further plausible mistakes the checker
catches by construction (each is a violated requirement on some path), to be implemented in
authoring: computing a value of a block before its operands in a reordered body; reading a value
from an earlier pass round a loop (the block-start rule); RETURN of one value twice; the branch
value also passed as an argument and overwritten by the moves of the other way. Which of these
a hidden case exercises is part of authoring's case design.

## 7. Risks

1. **Floor (gate a).** The contract is long. If the cold Opus solve fails, the likeliest reason
   is a misread rule, not the design; the next draft would shorten the rule list (for example,
   drop CALL), not add hints.
2. **Ceiling (gate b).** The smaller model may write design L correctly. Then the slot goes back
   with the direction "too easy" (ADR-0056 decision 2).
3. **Reasons as hints.** The checker's reason names the register and value at fault. On visible
   cases that is the feedback ADR-0056 gives; it is not given for hidden cases.
4. **Middle form (section 3):** the backtracking search is unmeasured.
5. **The prototype checker is Python;** the Rust checker of authoring is a port, fuzzed again
   (ADR-0056 decision 2 item 3).

## 8. The gate directory

- **Built by** `design/gate/build_gate.py` from the text draft, the prototype checker and the case
  set (`design/lower_cases.py` → `design/lower-cases.json`: 3 visible cases = the text's examples,
  9 hand edge cases, 28 generated cases chosen for coverage: SWAP needed, calls, many blocks, both
  ways to one block, loops). The reference passes all 40, and so does the brute force on each.
- **The solver's directory** holds only `TASK.md` (the benchmark's Python notes, the text with its
  examples, and the agentic ending with `./grade`), `grade` (three lines: it runs a bundle by
  absolute path), and an empty `solution/`.
- **The bundle** the `grade` script runs (`design/gate/gaterun.py` with the checker, compiled to
  bytecode, no source) holds the **visible cases only**. The final grade uses a second bundle with
  every case, in a directory no file in the solver's directory names.
- **Rounds:** `grade` counts 5 rounds per solver directory (state kept outside it); the 6th
  call says "no rounds left". It runs each case as the pilot runs Python (a `host` module,
  `solution/main.py`, 256 output words, 10 s per case) and prints each visible case's result
  and the checker's reason.
- **What is not isolated.** A Claude Code subagent runs as the same user: it could read the
  bundle by its path, or the design files in a checkout. Bytecode is not readable source, and the
  hidden cases are not in the bundle the solver's `grade` names, but nothing stops a solver
  that goes looking. The record of each solve should state that the transcript was searched for
  reads outside the solver's directory (for example, any path under the design worktrees or the
  private bundle directory, `unzip`, or `dis`).
