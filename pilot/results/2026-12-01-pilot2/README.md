# Pilot run 2 (2026-12-01)

RFC-0001 section 7 step 3, second run. Protocol: `pilot/README.md` (pilot 2 section).
Repository at `b0777f2`, after PRs #20–#23.

- **Why a second run:** run 1 (`../2026-12-01/`) did not separate the candidates; it had no ownership errors at all.
- **What changed for run 2:** the v0 frontend was extended so that each candidate can use its own idiom:
  - resources can be returned and nested (all candidates);
  - functions can return views (A);
  - resources can hold views (A).
- **Tasks:** five tasks were chosen where the natural solution depends on the ownership model.
- **Fairness:** before the run, the tasks and graders were reviewed independently for fairness, and the five problems found were fixed in PR #23.
- **Agents:** one fresh Claude Opus 5.5 sub-agent per task and language, as in run 1.
  - Each got only its prompt (`pilot prompt <task> <lang>`) and was told to read nothing else and run nothing.
  - A failed attempt got only the stdout line of `pilot grade`.
- **Files:** `attempts/` holds every attempt as `<task>.<lang>.<n>.<ext>`, and `grades.tsv` holds every grade. Nothing was excluded.

## Results

| Task | A | B | C | Rust |
|---|---|---|---|---|
| fields | 1 | 1 | 1 | 1 |
| relay | 1 | 1 | 1 | 1 |
| split | 2 | 1 | 2 | 1 |
| budget | 1 | 1 | 1 | 1 |
| cursor | 1 | 1 | 2 | 1 |
| **first-try success** | **4/5** | **5/5** | **3/5** | **5/5** |
| solved within 3 retries | 5/5 | 5/5 | 5/5 | 5/5 |

Cells give the attempt that passed every case.

## What the failures were

Three first attempts failed: split A, split C and cursor C. All failed for the same reason as every failure in run 1:
- `main` was marked `#[cap(no_heap)]`;
- the externs were declared exactly as the task text gives them, without the attribute;
- the capability checker rejected the call.

Each was fixed in one retry.

**No attempt in either run hit an ownership, borrow, move or view error.** That is 0 of 30 first attempts in Onuri and 0 of 38 Onuri attempts in all.

## Hand review: did each candidate use its own idiom?

Yes. The structure requirements were all met.

| Task | A | B | C | Rust |
|---|---|---|---|---|
| fields | `field` returns `&[u32]` | `field` gives start/len through `inout` | same as B | returns `&[u32]` |
| relay | `connect` returns `Conn`; `Session` holds it; `finish(s: Session)` | same, with `sink` | same as B | same with `Drop` |
| split | one `&mut [u32]` plus offsets | one `inout [u32]` plus offsets | same as B | `split_at_mut`, two slices |
| budget | `&mut Client`, `&mut u32` budget per call | `inout` per call | `class Budget` shared by three `class Client`s (rc module) | `&mut` per call |
| cursor | `Reader { data: &[u32], at }`, `next` returns `&[u32]` | `Reader` owns the message, `next` gives start/len | same as B (no classes) | `Reader<'a>`, `next -> &'a [u32]` |

Observations:
- **split:** every Onuri agent avoided the overlapping-views trap on the first try. The v0 spec states the rule explicitly (PR #23). Rust used `split_at_mut`.
- **cursor A:** the agent used the field names of the spec's stored-view example (`data`, `at`). The spec's examples steer agents strongly, so every candidate's section needs equally concrete examples (PR #23 added one sentence for B).
- **budget C:** this is the only task where C's own feature (shared class objects) was used, and it worked on the first try.
- **cursor C:** the agent did not reach for classes; it used the B idiom.

## Tokens per attempt

| | A | B | C | Rust |
|---|---|---|---|---|
| first attempts (5 tasks) | 40.9k–41.8k | 40.2k–41.2k | 40.0k–42.0k | 35.6k–36.1k |
| retries | 41.5k (split) | – | 41.7k (split), 42.8k (cursor) | – |

These are sub-agent totals and are dominated by the prompt: the Onuri spec is about 5k tokens longer than the Rust notes. The differences between candidates are within 2k.

## Reading

- **Rule 2 (first-try success), raw data:**
  - run 2: B 100, A 80, C 60.
  - runs 1+2 (10 tasks): B 9/10 = 90, A 8/10 = 80, C 5/10 = 50, Rust 10/10.
  - B leads A by exactly 10 points. RFC section 7 says the higher one wins "unless the gap is under 10 points", so on the raw data **B** wins.
- **The failures are not ownership failures.** All 8 failures in both runs are the same shared capability mistake. It hit C 5 times, A twice and B once, and it is not part of any candidate's ownership rules. With those set aside, A = B = C = 10/10:
  - rule 3 (litmus expressibility) is a tie;
  - rule 4 (novelty budget) then gives **A**.
  - Section 7 does not say which reading to use. Choosing one is the decision-maker's call.
- **Sample size:** 10 tasks, one attempt per cell. One failure is 10 points, so the B–A gap is one capability slip.
- **What run 2 adds:** even on tasks built to separate the models, agents wrote correct ownership code under every candidate on the first try. The v0 frontend limits are written in the spec, and the agents followed them. On this evidence, the ownership model is not what makes agents fail; the capability annotation is.
- **Separate finding (not RFC-0001):** the `cap(no_heap)` rule on extern calls caused every failure in 38 Onuri attempts (8 of 8). It is a usability problem for the stage-0 capability feature itself. Options include:
  - making extern declarations inherit the caller's capability by default;
  - a clearer error ("mark the extern `#[cap(no_heap)]`");
  - showing the attribute in task texts.
