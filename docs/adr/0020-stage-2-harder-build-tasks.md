# ADR-0020: Harder stage-2 build tasks after the ceiling guard (amends ADR-0010 decision 5)

- **Status:** Accepted (decisions 1–4); decision 5 is a proposal that the mini guard (decision 4) settles
- **Date:** 2026-12-03
- **Decided by:** the coordinator, under ADR-0007 principle 4 (the measurement lane's design questions settle by the principles: separation must come from fitness for AI authors, not from tricks). The hidden-task side is recorded in `onuri-lang/harness` (`docs/adr/0001-stage-2-harder-tasks.md`), which names what this public record may not.
- **Amends:** ADR-0010 decision 5 (task shape, time limits). ADR-0010's guard, protocol, statistics and budget are unchanged.
- **Implements:** ADR-0016 decision 4 (redesign the build tasks after the ceiling).

## Context

The stage-2 ceiling and floor guard ran on 2026-12-03 (`claude-haiku-5-5`, Python, the 8 build tasks; record in `onuri-lang/harness` PR #13). Verdict: **ceiling, 8/8**, every attempt passing on its first `grade` call in 1–4 minutes with 282–495 lines of Python. ADR-0010 then requires harder tasks and a new guard.

The 8 tasks were rule-dense (11–13 status codes, fixed check orders, many "why first tries fail" rules), yet a small model read them correctly at once. More rules of the same kind would likely not change that. The difficulty has to come from engineering load that an AI author actually meets in real programs, without obscurity or tricks, so that a failure reflects how well a language lets an AI write a large correct program.

ADR-0010 also left one gap. A grader run in-process (library use, the unit tests) had **no time limit** for Onuri: only the child-process path of the `pilot` and `bench-hidden` binaries stopped a case after 30 s. A task with a performance requirement needs a limit everywhere, and one that does not depend on which language's runtime is fast.

## Decision

### 1. What makes a stage-2 build task hard (the shape)

Each new build task combines several of these, and the set as a whole covers all of them:

| | Load | What it asks of the author |
|---|---|---|
| a | A large spec with interacting rules | One misread rule fails at least 2 cases; rules meet in the same code path (e.g. compaction × tombstones × recovery) |
| b | Ordering and interleaving | Deterministic, simulated: crashes at any write, stop cascades, auctions; the state after an interruption must be exactly right |
| c | Binary formats | Exact byte layouts, checksums (CRC-32), versions and generations, read back by the program itself |
| d | Resource limits | Bounded memory or capacity, exact error precedence, what is kept when a limit is hit |
| e | Size | 600–1,200 code lines in Onuri and Rust, at least **6** files (ADR-0010 said 4) |
| f | Performance | A limit tight enough that a naive quadratic program fails on the large cases |

Kept from ADR-0010 and ADR-0008: the same text for every language; references in Onuri (A), Rust, Python and TypeScript, written from the text; at least 3 mutations per reference, each failing at least 2 cases; every status code occurring; inputs and outputs within 256 words. Added: **independent agreement** is shown by references written by fresh agents from the text alone (not from the grader's model), which must pass every case; a disagreement is settled by the text, and the text is fixed if it was open.

To revert: drop the table; tasks go back to ADR-0010's shape (4 files).

### 2. Time limits: stated in the text, scaled per language, enforced everywhere

- A task may state, in a paragraph that starts `**Time limit per case:**`, `Onuri N interpreter steps; Rust X s; Python Y s; TypeScript Z s.` The grader reads it from the text (`bench::limits`), so the agent sees exactly the limit it is graded under.
- **Onuri gets a step budget, not a wall clock.** Onuri runs on the reference interpreter, about 15 times slower than CPython and 300 times slower than debug Rust on the same loop (measured 2026-12-03). A wall clock would test the interpreter. A step budget is deterministic: the same on every machine and build, in-process and in a child process.
- **Each limit is about 10 times that language's own reference on the task's largest case** (at least 0.5 s for the wall-clock ones). The limit then measures the algorithm, not the runtime.
- **In-process grading now always has a limit.** Every Onuri run gets a step budget: the task's, or `DEFAULT_ONURI_STEPS` (2,000,000,000) for a task that states none. This fixes the gap above: a program that never ends now fails its case in-process too. A task with a step budget gets at least 1,800 s of wall clock in a child process, because its budget is the real limit.
- Wall-clock limits of the other languages come from the same text; tasks that state none keep 30 s.

To revert: drop the paragraph from the texts; `bench::limits` returns `None` and every task is graded as before (30 s, and the default step budget, which no existing reference comes near).

### 3. The two candidates

- **`kvlog` (public, `pilot/tasks/kvlog.md`).** A log-structured key-value store on a simulated flash device: an exact record layout with CRC-32, a superblock in two slots with versions and generations, atomic batches, compaction that must keep a deletion as long as an older record of its key survives elsewhere, a write budget that makes any write crash part-way, and recovery from the bytes alone (torn logs, sequence ties, counters). 14 commands, 11 statuses; covers a, b, c, d, e. Its time limit is generous (`GEN` runs up to 10,000 commands per case); it is not the performance task.
  - Grader model: `interp/src/stage2/kvlog.rs`. 58 cases (3 visible).
  - References: Onuri 1,748 code lines in 15 files, Rust 1,406 in 15, Python 903 lines in 10, TypeScript 909 in 10. Each was written by a fresh agent from the text alone, and each passes all 58 cases; none disputed a case.
  - 24 mutations (6 per language), each failing at least 2 cases. The reference authors found 5 rules the first cases tested weakly; cases were added for them (a forged COMMIT count, batch numbers in compacted copies, the last free segment, PUT's check order, CONFIG at the live count).
  - Limits: Onuri 1,000,000,000 steps (its reference needs at most 28.2 million); Rust 1 s, Python 4 s, TypeScript 3 s (references at most 0.08, 0.31 and 0.27 s).
  - **A finding for Onuri itself:** the std `Map` is slow in the interpreter (about 45 µs per `get`, against about 1 µs per plain loop step), so the Onuri reference had to replace it with its own hash table over fixed arrays to stay fast. On a task with a tight limit, an Onuri author who uses `Map` naturally pays for it. The kvlog step budget is therefore set about 35 times its (hand-tuned) reference, not 10 times; and the performance task's Onuri budget must be calibrated against a reference that uses `Map`, or `Map` must get faster first. Tracked as a known hole (ADR-0007 principle 2).
- **A hidden candidate** in `onuri-lang/harness` (named there only). It is the performance task (f), together with a, b, d and e.

To revert: remove `kvlog` from `stage2::NAMES` (and its files).

### 4. Next: a mini guard on the two candidates

Before the other 6 replacements are written, the smaller model runs the guard protocol of ADR-0010 on the two candidates only (Python, one attempt each, up to 5 rounds). It needs the benchmark token, which Lumina pastes into the token file (ADR-0016 decision 5: the one token already issued is reused); it is the next step and has not been run.
- 2/2: the shape is still too easy. Raise the load further (size, performance) before writing more.
- 0/2 or 1/2: the shape stands. Write the other 6, then run the full 8-task guard of ADR-0010.

A difficulty estimate without a model run (by reasoning only) is recorded in the harness ADR. In short: the three independent reference authors (Opus-class agents) each passed `kvlog` on their first full grade, so it is probably still within reach of the primary model; for the smaller model the size (~900 lines of Python, against 282–495 in the guard) and the crash and recovery rules give it a fair chance of failing, but this is a guess.

To revert: skip the mini guard and run the full guard directly.

### 5. Proposal: the full replacement set (settled after decision 4)

- **Retire all 8 build tasks of the first guard, and replace them** (ADR-0008's retire-and-replace rule, applied to a ceiling instead of a leak). Changing a task in place would make the 2026-12-03 results ambiguous; retired tasks stay registered so that past runs can be reproduced, as `prio` was for stage 1.
- **8 new build tasks**: 5 public, 3 hidden. Public: `kvlog`, plus four new themes that upgrade the retired ones — a query engine with a planner and joins under a time limit (from `minidb`), an object linker with real relocation types and a binary image with checksums (from `linker`), a regular-expression engine whose time limit rules out exponential backtracking (from `regex`), and a replicated log with simulated message loss, reordering and partitions (from `transport` and `sched`). Hidden: the candidate of decision 3 and two more, named only in the harness.
- **Maintenance tasks are kept** (the guard does not measure them). A later ADR may harden them.

To revert: keep the retired tasks active and add the new ones beside them.

## Consequences

- `pilot/README.md` and `bench/stage2/README.md` describe the time limits and the new shape; `interp/tests/stage2.rs` checks the limits and that they apply in-process.
- ADR-0010 decision 5 carries a note pointing here.
- The record of the first guard (harness PR #13) stays as it is, apart from the corrections of its review.

Dissent: none recorded.

To revert: revert this ADR's PR; ADR-0010 decision 5 applies unamended.
