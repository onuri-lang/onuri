# Pilot run 1 (2026-12-01)

RFC-0001 section 7 step 3. Protocol: `pilot/README.md`. Repository at `56332c3` (spec after PR #18).

- **Agents:** one fresh Claude Opus 5.5 sub-agent per task and language. Each got only its prompt from `pilot prompt <task> <lang>` and was told not to read other files or run commands. Failed attempts got only the stdout line of `pilot grade` (`error`, no hidden data).
- **Graded with:** `pilot grade` (visible + hidden cases).
- **Files:** `attempts/` holds every attempt as `<task>.<lang>.<n>.<ext>`. `grades.tsv` holds every grade.
- **Excluded:** `excluded/` holds three first ring attempts (A, B, C) from before PR #18. All three used `Option`/`None`, which the spec documented but the frontend did not implement. That was a harness defect, so the spec was corrected and ring was rerun for A, B and C.

## Results

| Task | A | B | C | Rust |
|---|---|---|---|---|
| ring | 1 | 1 | 2 | 1 |
| checksum | 1 | 2 | 2 | 1 |
| handles | 1 | 1 | 1 | 1 |
| merge | 1 | 1 | 1 | 1 |
| maxinc | 2 | 1 | 2 | 1 |
| **first-try success** | **4/5** | **4/5** | **2/5** | **5/5** |
| solved within 3 retries | 5/5 | 5/5 | 5/5 | 5/5 |

Cells give the attempt that passed every case. Every task passed in the end, so there is no failure column.

## What the failures were

Five first attempts failed: ring C, checksum B, checksum C, maxinc A and maxinc C. All five failed for the **same reason**, and none of them was about ownership.

- The agent marked `main` `#[cap(no_heap)]` because the task says "do not use the heap".
- But it also declared the host functions exactly as the task text prescribes, which is without `#[cap(no_heap)]`.
- The capability checker then rejected the calls (`calls extern `@input`, which is not `cap(no_heap)``).
- Every one of these was fixed in one retry.

The spec the agents got shows the correct form (`#[cap(no_heap)] extern fn …`, section 3), so these are real first-try failures of the shared language core (the capability rule), not a harness defect like the excluded `None` case. They are not about the memory model, though: they hit C three times and A and B once each, which at one run per cell is noise. Rust has no capability annotation to get wrong (its grader checks heap use at run time). With these set aside, A, B and C each have 5/5 first-try success; the raw numbers above stay the result of record.

**No submission under any candidate hit an ownership, borrow, move or view error.**

## Hand review (pilot/README.md "checked by hand")

- **checksum:** every submission passes views of one array (`&buf[a..b]` in A, `buf[a..b]` in B/C, `&buf[..]` in Rust). None copies.
- **handles:** `archive` takes ownership in every submission (`f: File` in A and Rust, `sink f: File` in B and C).
- **ring, maxinc:** every submission has the required helper functions.
  - In maxinc, every helper returns an index, A included. No agent used A's reference return.
- **merge:** every submission writes into a separate output array; none uses the heap.
  - A passes whole fixed arrays plus counts, `merge(a: &[u32; 30], na: u32, …)`.
  - B, C and Rust pass slices.
  - merge C.1 also put `#[cap(no_heap)]` on its helper. That compiles because the helper calls no externs, but it shows the same habit as the failures.
- **Shape:** the programs differ in how they hold state, but no difference comes from a candidate's ownership rules.
  - ring keeps its state in an array in A and B, and in three separate `inout` scalars in C.
  - ring B's `pop` takes the queue read-only.

## Tokens

Sub-agent tokens per task and language, cumulative over all of that agent's attempts. About 35k (Rust) to 40k (Onuri) of each is the fixed cost of the agent and its prompt, so these numbers say little about difficulty. A retry added about 500.

| Task | A | B | C | Rust |
|---|---|---|---|---|
| ring | 40756 | 40408 | 41554 | 35887 |
| checksum | 40306 | 40656 | 41448 | 35631 |
| handles | 40096 | 39969 | 40693 | 35622 |
| merge | 40435 | 40005 | 41322 | 35647 |
| maxinc | 40741 | 39805 | 41113 | 35524 |

## Reading

- **Ceiling effect.** The five tasks were too easy to separate the candidates on ownership.
- **Rule 2 on the raw data.** RFC-0001 rule 2 (first-try success) gives A = B = 80% and C = 40%, so C is 40 points behind A and B.
- **Rule 2 with the confound set aside.** A = B = C = 100%. RFC-0001 section 7 does not provide for that adjustment; whether to apply it is for the decision-maker.
- **Threshold.** With 5 tasks, one task is 20 points, so the 10-point threshold only treats exactly equal scores as a tie.
- **The data is thin:** one run per cell, one model.
- **What would discriminate:** tasks where ownership matters, such as:
  - a value kept across calls that refers into a buffer (a parser keeping slices),
  - a graph or shared structure,
  - returning a reference into a container,
  - a resource handed through several owners.
- **Task-text fix for a rerun:** declare the externs in the task texts with `#[cap(no_heap)]`, or drop the "do not use the heap" wording and rely on the grader's heap check.
