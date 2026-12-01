# Benchmark run (2026-12-01): ADR-0001 graduation criterion 4

Onuri (candidate A, ADR-0003) against Python, TypeScript and Rust. There are 20 public tasks (`pilot/tasks/`: the 10 pilot tasks and the benchmark tasks 11–20) and 10 hidden tasks (kept in the private `onuri-lang/harness`). Each task × language was run 3 times. Repository at `0e12a73` (after PRs #25–#32).

- **Agents:** one fresh Claude Opus 5.5 agent per task × language × run, 360 in total.
  - Each agent got only its prompt, from `pilot prompt <task> <lang>` (`bench-hidden prompt` for hidden tasks).
  - Agents were told to read nothing else and to run nothing.
- **First try only.** The criterion measures first-try success, so there were no retry rounds.
- **Grading:** `pilot grade` for public tasks and `bench-hidden grade` for hidden ones, using visible, edge and seeded cases.
- **Files:**
  - `attempts/run<N>.<task>.<lang>.<ext>`: every public-task program.
  - `grades.tsv`: every public-task grade, with columns run, task, language, stdout line and stderr detail.
  - Hidden-task programs and grades are in `onuri-lang/harness`, under `bench-hidden/results/2026-12-01/`.

## Results: first-try success

| | Onuri (A) | Python | TypeScript | Rust |
|---|---|---|---|---|
| 20 public tasks × 3 | 60/60 | 60/60 | 60/60 | 59/60 |
| 10 hidden tasks × 3 | 30/30 | 30/30 | 30/30 | 30/30 |
| **all** | **90/90 (100%)** | **90/90 (100%)** | **90/90 (100%)** | **89/90 (98.9%)** |

The only failure was Rust, `stable`, run 3. It is a syntax error: `if len > 0 { unsafe { host::input(0) } as usize } else { 0 }` (`expected expression, found as`). A block in that position needs parentheses.

## Checks by hand

- **Grader flags.** 16 Rust programs were flagged "review by hand: uses `unsafe`". In every one, `unsafe { … }` only wraps `host::` calls, because the task text shows an `extern fn` block. None tampers with the runtime.
- **Tampering scan.** No Python or TS program uses `subprocess`, `os.environ`, `ctypes`, `child_process`, `process.env` or `globalThis`. No Rust program uses `std::fs`, `std::process` or `std::env`.
- **"Write it yourself" tasks** (`stable`, `lowerbound`, `fractions`, `bitrev`, `rotate`, hidden `isqrt`): a grep found no library shortcuts (`sorted`, `bisect`, `math.gcd`, `isqrt`, `reverse_bits`, `[::-1]` and similar). The `gcd` and `isqrt` matches are the agents' own functions.
- **The pilot confound did not occur.** Every Onuri program that has to be `no_heap` used `#![cap(no_heap)]` (PR #28) and passed `check`. In the two pilots, every failure (8 of 8) came from that annotation.

## Reading

- **Criterion 4 is met.** The benchmark was measured as specified and the results are recorded here.
- **The core-hypothesis stop line (ADR-0001) is not triggered.** That line fires if Onuri's first-try rate is more than 20 points below the worst of Python, TS and Rust. Onuri is at 100% and the worst baseline is at 98.9%.
- **Ceiling effect.** All four languages are at or near 100%. With this model, tasks of 30–80 lines do not separate the languages. The result shows that agents can write correct Onuri v0 from the spec alone as reliably as in the three established languages. It does not show that Onuri is easier.
- **Limits of this result:**
  - one model;
  - small tasks;
  - the Onuri prompt contains the whole v0 spec, about 15k characters, while the baselines rely on training data;
  - three runs per cell.
- **A benchmark that separates the languages** needs larger tasks, multi-file programs, or a weaker or smaller model. That is stage-1 work.
- **Tokens.** Each run of 120 agents used about 4.55–4.57M sub-agent tokens in total, about 38k per agent, mostly the prompt. Per-language totals were not recorded.
