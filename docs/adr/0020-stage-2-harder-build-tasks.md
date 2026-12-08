# ADR-0020: Harder stage-2 build tasks after the ceiling guard (amends ADR-0010 decision 5)

- **Status:** Accepted (decisions 1–4 and 6); decision 4 is done (mini guard 2026-12-07: ceiling, 2/2, both on the first grade); decision 5 is not written: ADR-0053 (the decision agent) replaces the guard with a four-language probe of the active tasks and writes replacement tasks only if that probe gives a ceiling. Revised after review on 2026-12-03 (fuzzing step, size rule, candidates, step accounting).
- **Date:** 2026-12-03
- **Decided by:** the coordinator, under ADR-0007 principle 4 (the measurement lane's design questions settle by the principles: separation must come from fitness for AI authors, not from tricks). The hidden-task side is recorded in `onuri-lang/harness` (`docs/adr/0001-stage-2-harder-tasks.md`), which names what this public record may not.
- **Amends:** ADR-0010 decision 5 (task shape, time limits). ADR-0010's guard, protocol, statistics and budget are unchanged.
- **Corrected by:** #213 (documentation only, 2026-12-08, no charge or count changed): see "Correction (2026-12-08, #213)" after decision 6.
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
| e | Size | at least 600 code lines in Onuri and Rust (no upper bound: size is load, not padding), at least **6** files (ADR-0010 said 4; `interp/tests/stage2.rs` checks 6 for the tasks in `stage2::HARDER`) |
| f | Performance | A limit tight enough that a naive quadratic program fails on the large cases |

Kept from ADR-0010 and ADR-0008: the same text for every language; references in Onuri (A), Rust, Python and TypeScript, written from the text; at least 3 mutations per reference, each failing at least 2 cases; every status code occurring; inputs and outputs within 256 words. Added:
- **Independent agreement** is shown by references written by fresh agents from the text alone (not from the grader's model), which must pass every case; a disagreement is settled by the text, and the text is fixed if it was open.
- **Differential fuzzing is a required authoring step.** Fixed cases cannot cover every interaction of rules this dense: the review of `kvlog` found a grader-model bug (FULL tested with `==`, while all four references used `>=`; they differ only after recovery reads an older superblock) and an open reading (a victim with no live bytes when no segment is active and none is free), neither of which any of the 58 cases reached. So before a task is proposed, all four references run against the grader's model on random cases from a generator written for the task (at least 10,000; every command and status, and the task's hard paths: crashes, recovery, damaged bytes, generated runs), until there are 0 divergences; every divergence is settled by the text (the text is fixed if it was open), and each one found gets a fixed case. The PR records the generator, the count and the result. `bench/stage2/README.md` ("Authoring a task") lists the step.

To revert: drop the table; tasks go back to ADR-0010's shape (4 files). The fuzzing step can be reverted alone (drop it from the README), at the cost of model bugs found late.

### 2. Time limits: stated in the text, scaled per language, enforced everywhere

- A task may state, in a paragraph that starts `**Time limit per case:**`, `Onuri N interpreter steps; Rust X s; Python Y s; TypeScript Z s.` The grader reads it from the text (`bench::limits`), so the agent sees exactly the limit it is graded under.
- **Onuri gets a step budget, not a wall clock.** Onuri runs on the reference interpreter, about 15 times slower than CPython and 300 times slower than debug Rust on the same loop (measured 2026-12-03). A wall clock would test the interpreter. A step budget is deterministic: the same on every machine and build, in-process and in a child process.
- **Each limit is about 10 times that language's own reference on the task's largest case** (at least 0.5 s for the wall-clock ones). The limit then measures the algorithm, not the runtime. For Onuri, the reference that sets the budget is a **natural** one that uses the std `Map` and `Vec` as an author would (decision 6), not a version hand-tuned around the interpreter; the hand-tuned one is kept to check that a naive quadratic program still fails.
- **In-process grading now always has a limit.** Every Onuri run gets a step budget: the task's, or `DEFAULT_ONURI_STEPS` (2,000,000,000) for a task that states none, and a wall-clock deadline that only guards against a stuck run (1,800 s, because the budget is the real limit; a child process of a task without a stated budget keeps its 30 s), checked every 2^20 instructions. This fixes the gap above: a program that never ends now fails its case in-process too. A spent budget or a passed deadline **is a timeout**, in-process and in a child process: the case fails and the remaining cases are not run (as ADR-0008 decision 4 does after a killed child process).
- `bench::limits` rejects a budget of 0 steps.
- Wall-clock limits of the other languages come from the same text; tasks that state none keep 30 s.

To revert: drop the paragraph from the texts; `bench::limits` returns `None` and every task is graded as before (30 s, and the default step budget, which no existing reference comes near).

### 3. The two candidates

- **`kvlog` (public, `pilot/tasks/kvlog.md`).** A log-structured key-value store on a simulated flash device: an exact record layout with CRC-32, a superblock in two slots with versions and generations, atomic batches, compaction that must keep a deletion as long as an older record of its key survives elsewhere, a write budget that makes any write crash part-way, and recovery from the bytes alone (torn logs, sequence ties, counters). 14 commands, 11 statuses; covers a, b, c, d, e. Its time limit is generous (`GEN` runs up to 10,000 commands per case); it is not the performance task.
  - Grader model: `interp/src/stage2/kvlog.rs`. 61 cases (3 visible).
  - References: Onuri 1,748 code lines in 15 files, Rust 1,406 in 15, Python 903 lines in 10, TypeScript 909 in 10. Each was written by a fresh agent from the text alone, and each passes every case; none disputed a case.
  - 24 mutations (6 per language), each failing at least 2 cases. The reference authors found 5 rules the first cases tested weakly; cases were added for them (a forged COMMIT count, batch numbers in compacted copies, the last free segment, PUT's check order, CONFIG at the live count).
  - **Review fixes (2026-12-03).** (1) The model tested FULL with `==` (live keys equal to the capacity); all four references used `>=`. They differ once the live keys exceed the capacity, which happens when a damaged superblock slot makes recovery read an older, smaller capacity. `>=` is right; the model and the text ("the live keys are `cap` or more", for PUT and BATCH) are fixed, and a lost-CONFIG case added. (2) The text left open whether a candidate with no live bytes can be the victim when no segment is active and none is free (after recovery from a torn newest segment with every segment in use). Decided: **a candidate with no live bytes can always be compacted** (it copies nothing, so it needs no space). The Onuri and Rust references did this; the model, Python and TypeScript did not and are fixed; the text says it, and 2 cases were added.
  - **Differential fuzzing** (decision 1): 20,000 random cases (a generator written for the review, separate from the model's `seeded` cases: every command with valid and invalid operands, crash budgets of 1 to 3,000 units, `RECOVER`, `POKE` damage to the superblock slots, segment headers and records, forged valid segment headers, `GEN` runs of up to 5,000 commands; every status occurs, from 1,206 to 457,735 times). After the two fixes, the Rust, Python, TypeScript and Onuri (`a/`) references agree with the model on all 20,000: **0 divergences**. The zero-live victim state was not reached by the random cases; the 2 cases above build it on purpose.
  - Limits: Onuri 600,000,000 steps (decision 6); Rust 1 s, Python 4 s, TypeScript 3 s (references at most 0.08, 0.31 and 0.27 s).
  - **Candidate, not active** (`stage2::CANDIDATES`): registered, tested and gradable, but runs use `stage2::active()`, which leaves it out until the mini guard (decision 4) settles decision 5. The same holds for the hidden candidate.
- **A hidden candidate** in `onuri-lang/harness` (named there only). It is the performance task (f), together with a, b, d and e.

To revert: remove `kvlog` from `stage2::NAMES` and `stage2::CANDIDATES` (and its files).

### 4. Next: a mini guard on the two candidates

Before the other 6 replacements are written, the smaller model runs the guard protocol of ADR-0010 on the two candidates only (Python, one attempt each, up to 5 rounds). It needs the benchmark token, which Lumina pastes into the token file (ADR-0016 decision 5: the one token already issued is reused); it is the next step and has not been run.
- 2/2: the shape is still too easy. Raise the load further (size, performance) before writing more.
- 0/2 or 1/2: the shape stands. Write the other 6, then run the full 8-task guard of ADR-0010.

A difficulty estimate without a model run (by reasoning only) is recorded in the harness ADR. In short: the three independent reference authors (Opus-class agents) each passed `kvlog` on their first full grade, so it is probably still within reach of the primary model; for the smaller model the size (~900 lines of Python, against 282–495 in the guard) and the crash and recovery rules give it a fair chance of failing, but this is a guess.

**Done (2026-12-07).** Mini guard 2026-12-07: ceiling, 2/2, both on the first grade; the shape is still too easy. The per-task record is in `onuri-lang/harness` (PR #17); the public record is the verdict and the count only (ADR-0008 decision 2). ADR-0053 decides what follows: a four-language probe of the 12 active tasks before any new task is written.

To revert: skip the mini guard and run the full guard directly.

### 5. Proposal: the full replacement set (settled after decision 4)

**Not written (ADR-0053 decision 3, 2026-12-07).** No replacement set before the 4b probe; if the probe gives a ceiling, shape A of ADR-0053 replaces this proposal.

- **Retire all 8 build tasks of the first guard, and replace them** (ADR-0008's retire-and-replace rule, applied to a ceiling instead of a leak). Changing a task in place would make the 2026-12-03 results ambiguous; retired tasks stay registered so that past runs can be reproduced, as `prio` was for stage 1.
- **8 new build tasks**: 5 public, 3 hidden. Public: `kvlog`, plus four new themes that upgrade the retired ones — a query engine with a planner and joins under a time limit (from `minidb`), an object linker with real relocation types and a binary image with checksums (from `linker`), a regular-expression engine whose time limit rules out exponential backtracking (from `regex`), and a replicated log with simulated message loss, reordering and partitions (from `transport` and `sched`). Hidden: the candidate of decision 3 and two more, named only in the harness.
- **Maintenance tasks are kept** (the guard does not measure them). A later ADR may harden them.

To revert: keep the retired tasks active and add the new ones beside them.

### 6. What an Onuri step is (decided by the agent under ADR-0007 principles 1 and 4)

The first budget counted every IR instruction the interpreter ran, std code included. The std collections are IR generated by the frontend (`interp/src/front/colls.rs`) and interpreted instruction by instruction: a `Map::get` of a `u32` key ran about 299 instructions (SipHash-1-3, the probe, the moves), and `Vec::insert` about 7.5 per element shifted. Compiled code does a fraction of that (an optimizing backend folds the address arithmetic, `memmove` shifts a cache line at a time). So a natural Onuri program that uses `Map` paid several times the steps of one that hand-rolled its tables, and the step budget measured the interpreter's std, not the author's algorithm. Principle 1 (best in every domain, AI writes it correctly) says the natural program must not be the penalized one; principle 4 says decide and record. Decision:

- **Steps count the program's own code:** one per IR instruction in a frame of a function that is not a std collection function (the text library `@text.*`, `FixedMap`, `Ring` and the `Option`/`Result` helpers count per instruction too). (Amended by ADR-0042: a terminator is still not a step, except in a cycle of blocks that runs no instruction, such as `loop { }`, where each branch past the function's block count is one step, so that every run spends its budget. No count of a program that ends without such a cycle changes.)
- **A std collection function has a fixed per-call cost** modelled on compiled cost (`interp::std_call_cost`, table and derivation in its doc comment): its own instructions are not counted; each call of it, from anywhere, costs the table's amount. `Vec`/`FixedVec`/`FixedString`: 1 (`len` and the like), 2 (`get`/`set`, `new`, `truncate`/`clear`), 3 (`push`/`pop`), 4 (the rest); `Map`: `hash` 90 (SipHash-1-3 of one 64-bit word), `find` 8 (one probe), the others 6, so `Map::get` costs 104.
- **Copies are charged by size:** 1 step per 8 words (`copy.bytes`, how a struct moves, in any frame; every word stored inside a std function), so `Vec::insert` into `n` elements costs 4 + n/8, and a growing buffer pays for its copy. An allocation or free inside std costs 20.
- **A wall-clock deadline** is checked every 2^20 instructions (all frames), since std frames no longer count their instructions: a std loop cannot run unbounded under a fixed cost (decision 2).
- **A spent budget is a timeout** (decision 2): the remaining cases are not run.
- **Budgets are recalibrated** at about 10 times a natural reference: for `kvlog`, `pilot/reference/kvlog/a-map/` (the hand-tuned `a/` with its own hash table and fixed-array pools replaced by `Map` and `Vec`, as an author would write it): `a-map` takes at most 58.0 million steps (the hand-tuned `a/` 25.5 million; counted per instruction, `a/` took 28.2 million), so the budget is **600,000,000** (was 1,000,000,000). A naive variant of `a/` whose index is one scanned list (every key in one probe chain) takes 159 million steps on the largest case and passes: `kvlog` is not the performance task, and its budget only stops runaway programs. The performance task's budget (the hidden candidate) is recalibrated the same way in the harness ADR, where a whole-book scan still has to fail.
- The interpreter's std itself stays as slow as it was (real time); that is tracked as a known hole: issue #136 (ADR-0007 principle 2). The fixed costs only decide what the budget charges.

To revert: in `interp/src/interp.rs`, count every instruction again (`meter` without the `std` branch, `std_call_cost` returning `None`, no `charge_moved`), and set the budgets back from the per-instruction counts of the references (`print_onuri_reference_steps`). The deadline and the timeout rule can stay.

### Correction (2026-12-08, #213)

Documentation only: no charged cost and no step count changed, and no decision is made here. The independent check of 2026-12-07 (`docs/status/step-cost-check-2026-12-07.md`) found that some derived figures in decisions 2 and 6 differ from what the meter charges, which `interp::std_call_cost`'s doc comment now states in full. The decision text above is left as accepted; read it with these corrections:

- **`push`/`try_push` (decision 6, "3"):** a `Vec`'s `push` and `try_push` also call `grow` (4) and store two words, so they are charged 3 + 4 + 2/8 = 7.25. `pop` and a `FixedVec`'s `push` are 3.
- **`Vec::insert` ("4 + n/8"):** a `Vec`'s `insert` also calls `grow`: 4 + 4, and every element shifted stores the element and the loop counter of the generated `range` (a stack slot), (w + 1)/8 step for a w-word element, so 8 + n/4 for a `Vec<u32>`. `remove` has no `grow`: 4 + n/4.
- **`hash` ("1 compression and 3 finalization rounds"):** SipHash-1-3 of one 64-bit word is 5 rounds of 14 ALU operations (the message block, the length block and 3 finalization rounds: 70), plus about 20 of set-up and XORs. 90 stands; the count of rounds in the text was 4.
- **`Map::insert`:** of a new key it hashes twice (`find`, then `place`): about 204 without growth and about 310 to 375 amortised (it depends on where the number of inserts falls between growths). Compiled code hashes once.
- **Deadline (decisions 2 and 6, "every 2^20 instructions"):** since ADR-0042 decision 3 the clock is read every 2^20 units of instructions plus work.

## Consequences

- `pilot/README.md` and `bench/stage2/README.md` describe the time limits, the new shape, the candidates and the fuzzing step; `interp/tests/stage2.rs` checks the limits, that they apply in-process, that a spent budget is a timeout, the 6-file rule for `stage2::HARDER`, and that candidates are not active.
- **CI cost.** The kvlog Onuri cases in-process made `--test stage2` take about 880 s in release. Now: one test per task (`per_task!`, so tasks run in parallel); a mutation is graded cheap cases first and stops at its 2nd failing case; heavy cases (`stage2::heavy`: kvlog's 2 large cases, 10,000 and 15,000 generated commands) run only in the ignored `heavy_cases` tests with `STAGE2_HEAVY=1`. Measured (release, one test thread, on a machine shared with other heavy jobs, load about 50 on 8 cores): the whole default run 702 s, of which `kvlog::references_and_mutations` 230 s and every other task 40–106 s; with the default parallel test threads the run takes about as long as its slowest test. Before: about 880 s, nearly all of it kvlog. The heavy run adds kvlog's 2 large cases in 4 languages and the natural reference `a-map` on every case.
- **A CI job for a human to add** (CI configuration is human-only, CONSTITUTION): `stage2-heavy`, running `STAGE2_HEAVY=1 cargo test --release -p onuri-interp --test stage2 -- --ignored heavy_cases` (nightly or on changes under `interp/src/stage2/`, `pilot/reference/` or `interp/src/interp.rs`). Until it exists, the heavy cases run only when an author runs them; the PR records that they pass.
- ADR-0010 decision 5 carries a note pointing here.
- The record of the first guard (harness PR #13) stays as it is, apart from the corrections of its review.

Dissent: none recorded.

To revert: revert this ADR's PR; ADR-0010 decision 5 applies unamended.
