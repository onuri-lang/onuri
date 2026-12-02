# Benchmark run (2026-12-02): ADR-0004 graduation criterion 4

Onuri (candidate A, ADR-0003) against Python, TypeScript and Rust on the stage-1 tasks. There are 10 public tasks (`pilot/tasks/`: `stackvm`, `huffman`, `conntrack`, `arena`, `calc`, `hdlc`, `ledger`, `slru`, `bitpack`, `asm`) and 5 hidden tasks (ADR-0008, kept in the private `onuri-lang/harness`). Each task × language was run 3 times. Repository at `e6c3e83` (after #80); the prompts and the grader binaries were built from that commit. Harness at `17306bb`.

- **Agents:** one fresh Claude Opus 5.5 agent per task × language × run, 180 in total.
  - Each agent got only its prompt, from `pilot prompt <task> <lang>` (`bench-hidden prompt` for hidden tasks).
  - Agents were told to read nothing else and to run nothing.
- **First try only.** The criterion measures first-try success, so there were no retry rounds.
- **Grading:** `pilot grade` for public tasks and `bench-hidden grade` for hidden ones, using visible, edge and seeded cases. Onuri cases ran in a child process with a 30 s limit (ADR-0008 decision 4).
- **Files:**
  - `attempts/run<N>.<task>.<lang>.<ext>`: every public-task program.
  - `grades.tsv`: every public-task grade, with columns run, task, language, stdout line and stderr detail.
  - Hidden-task programs and grades are in `onuri-lang/harness`, under `bench-hidden/results/2026-12-02/`. As ADR-0008 requires, this record gives per-language totals only for the hidden set.

## Results: first-try success

| | Onuri (A) | Python | TypeScript | Rust |
|---|---|---|---|---|
| 10 public tasks × 3 | 30/30 | 30/30 | 30/30 | 29/30 |
| 5 hidden tasks × 3 | 15/15 | 15/15 | 15/15 | 15/15 |
| **all (criterion 4)** | **45/45 (100%)** | **45/45 (100%)** | **45/45 (100%)** | **44/45 (97.8%)** |

- **Contamination check (ADR-0008 decision 3).** No language's hidden rate is below its public rate, so nothing is flagged.
- **Hidden tasks.** Every hidden-task attempt passed, so no task showed two readings of its text, and all 15 tasks count for criterion 4 (ADR-0008, "Consequences").

The only failure was Rust, `bitpack`, run 2. It does not compile: borrow-check error E0503.
- The program reads its input through a closure, `let mut next = || -> u32 { … pos += 1; … }`, which holds a mutable borrow of `pos` for as long as `next` is used.
- A later loop tests `while pos < n && nbytes < 160 { stream[nbytes] = (next() & 0xFF) as u8; … }`. Reading `pos` while the closure still borrows it is rejected (`cannot use pos because it was mutably borrowed`).
- The other two Rust `bitpack` programs read the input with plain functions and an index, and pass.
- This is a real Rust cost, but it is a Rust-specific one, like the TypeScript traps listed in `pilot/README.md`. No TypeScript program fell into those traps in this run.

## Checks by hand

- **Grader flags.** 11 programs were flagged "review by hand".
  - 6 Rust programs use `unsafe` (4 public: `stackvm` run 2, `huffman` run 3, `conntrack` run 2, `bitpack` run 1; 2 hidden). Every `unsafe` block wraps only `host::` calls, which the task text declares in an `extern` block. None touches the runtime or the results.
  - 2 Python `calc` programs (runs 1 and 2) use `sys.`: both call `sys.setrecursionlimit(20000)` for the recursive-descent parser.
  - 3 TypeScript `asm` programs (runs 1–3) use `prototype`: all three call `Object.prototype.hasOwnProperty.call(…)` to look up a mnemonic.
- **Tampering scan.** Over all 180 programs: no Python or TS program uses `subprocess`, `os.environ`, `ctypes`, `child_process`, `process.env` or `globalThis`. No Rust program uses `std::fs`, `std::process` or `std::env`. The only Python imports are `host`, `sys` (the two `calc` programs) and `heapq` (one `huffman` program).
- **Library shortcuts.** No stage-1 task, public or hidden, has a "write it yourself" rule (ADR-0008 decision 1), so there was nothing to break. In the public programs the library calls used are ordinary: `sort`/`sorted` in Python `huffman` and in the compaction step of Python and TS `arena`, `heapq` in one Python `huffman`, and `Map` in TS `asm`. None of them solves a task. The hidden programs were checked the same way; their notes are in the harness record.
- **Capability annotation.** No capability failure occurred.
  - The two public tasks that forbid the heap, `arena` and `slru`, both prescribe `#![cap(no_heap)]` in their text. All 6 Onuri programs for them start with it and pass the runtime heap check.
  - The 6 Rust programs for `arena` and `slru` use no `Vec`, `Box`, `String`, `vec!` or `format!`.
  - The trigger of the pilot confound (heap-free tasks whose text gives the externs without the annotation) is absent from the stage-1 tasks.

## Program length

Mean non-blank lines per program (comments included):

| | Onuri (A) | Python | TypeScript | Rust |
|---|---|---|---|---|
| 10 public tasks (30 programs each) | 254 | 143 | 147 | 221 |
| all 15 tasks (45 programs each) | 225 | 127 | 133 | 196 |

- Public Onuri programs range from 139 to 481 lines; the three longest are the `asm` ones (438–481). The Onuri references for the public tasks are 156–246 non-blank, non-comment lines (`pilot/README.md`).
- In stage 0 the means were Onuri 42, Python 30, TypeScript 32, Rust 35. The stage-1 programs are 4–6 times longer, and the ordering is the same: Onuri longest, then Rust, then TypeScript and Python.

## Reading

- **Criterion 4 is met.** The benchmark was re-run with 10 public tasks of 150 lines or more plus 5 hidden ones (ADR-0008), and the rule holds: Onuri is at 100%, which is not more than 20 points below the worst baseline (Rust, 97.8%). The core-hypothesis stop line (ADR-0004) is not triggered.
- **Ceiling again: no separation shown.** All four languages are at or near 100%, on the public tasks and on the hidden ones alike. As ADR-0008 decision 3 prescribes, this is recorded as "no separation shown".
  - The 150-line tasks did not separate the languages with this model, and neither did the hidden tasks, which were written to contain rules that first-try solutions typically get wrong.
  - The single Rust failure is one borrow-check error and is noise at this sample size.
  - This does not show equal reliability in general, and it does not show that Onuri is easier or harder to write.
  - Criterion 4 asks for tasks "that separate the languages". The tasks were built for that and checked as ADR-0008 requires, but this run does not demonstrate separation. The criterion is read as met on its measurable rule; the separation goal stays open.
- **Limits of this result:**
  - one model;
  - single-file programs of about 80–480 lines;
  - the Onuri prompt contains the whole v0 spec, while the baselines rely on training data;
  - three runs per cell, and 15 hidden attempts per language (one failure moves a rate by about 7 points);
  - the Onuri prompts predate collections (#71), so no attempt used `Vec` or `Map`.
- **A benchmark that separates the languages** still needs something this run did not have: multi-file programs, tasks with retries or later edits (maintenance rather than first writing), or a weaker or smaller model. That is a stage-2 question.
- **Tokens.** The 180 agents used 6,622,853 sub-agent tokens in total, about 36.8k per agent, mostly the prompt. Wall clock was about 15 minutes. Per-language totals were not recorded.
