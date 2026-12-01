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
| fields | `field` returns `&[u32]` | `field` gives start/len through `inout` (and returns a found flag) | same as B | returns `Option<&[u32]>` |
| relay | `connect` returns `Conn`; `Session` holds it; `finish(s: Session)` | same, with `sink` | same as B | same with `Drop` |
| split | one `&mut [u32]` plus offsets | one `inout [u32]` plus offsets | same as B (passes `&a[0..n]`) | `split_at_mut`, two slices |
| budget | `&mut Client`, `&mut u32` budget per call | `inout` per call | `class Budget` shared by three `class Client`s (rc module) | `&mut` per call |
| cursor | `Reader { data: &[u32], at }`, `next` returns `&[u32]` | `Reader` owns the message, `next` gives start/len | same as B (no classes) | `Reader<'a>`, `next -> &'a [u32]` |

Observations:
- **The spec gives each candidate a near-template for its idiom.** A has a stored-view example (`Scan { data: &[u8], at: u32 }`, renamed from the pilot names in PR #23); the cursor A agent used its field names (`data`, `at`). B has "give back its position and length (for example through `inout` parameters…)", and every B/C `fields` and `cursor` program did exactly that. So "each used its own idiom" says the specs were followed; it is weak evidence about the models themselves.
- **split:** every Onuri agent avoided passing two views of one array; the v0 spec states that rule explicitly (PR #23). Rust used `split_at_mut`.
- **C's classes:** they could be used only in `budget`, the one task that allows the heap (an `rc` module cannot contain `no_heap` code), and were used there on the first try. `cursor` C using the B idiom was forced by the rules, not a choice.

## Tokens per agent run

Total tokens the harness reported for each sub-agent run. They are dominated by the prompt (the Onuri spec is about 5k tokens longer than the Rust notes). A retry is a separate run of the same agent; whether its figure includes the first run's context is not known.

| Task | A | B | C | Rust |
|---|---|---|---|---|
| fields | 41,174 | 40,915 | 39,988 | 35,841 |
| relay | 41,702 | 41,111 | 42,049 | 36,067 |
| split | 40,880 + retry 41,467 | 40,192 | 41,008 + retry 41,713 | 35,590 |
| budget | 41,283 | 40,626 | 41,701 | 35,996 |
| cursor | 41,804 | 41,177 | 41,582 + retry 42,823 | 35,947 |

## Reading

- **A known confound was left in.** Run 1's record recommended fixing the task texts so that they stop provoking the capability mistake, either by declaring the externs with `#[cap(no_heap)]` or by dropping "do not use the heap". That fix was **not** applied before run 2:
  - `fields`, `relay`, `split` and `cursor` still say "do not use the heap" and give the externs without the attribute;
  - `budget`, the only task allowing the heap, had no failures.
  - All 8 failures in both runs are this artifact. It is a defect of the task texts and of the shared capability rule, not of any ownership candidate.
- **Rule 1 (vetoes)** has not been run: the core-domain experts have not reviewed the candidates.
- **Rule 2 (first-try success):**
  - Run 2 alone: B 100, A 80, C 60.
  - Run 1 alone: A = B = 80, C 40.
  - Section 7 describes one 5-task pilot. Pooling the two runs is this record's choice; pooled, B is 9/10, A 8/10, C 5/10, Rust 10/10.
  - **On the raw data, rule 2 alone would favour B.** But B's whole lead is the confound above: one capability slip, and one task is 20 points per run or 10 pooled.
  - With the capability failures set aside, A = B = C.
  - Which reading applies is not settled by section 7.
- **Rule 3 (litmus expressibility) has not been measured.** Section 7 step 2 (each core expert writes L1 and L2 litmus programs per candidate) is not done: `litmus/` has only L1 programs, mostly A/B, with no C versions and no L2.
- **Rule 4 (novelty budget)** rests on the author's expectations in section 5 (A 0, B likely 1, C 1–2), which the RFC itself says are "to be confirmed by litmus results".
- **What the pilot does show.** No ownership failure was observed in 30 first attempts (one model, n = 1 per cell). That held on tasks chosen so the models differ, with specs that give each candidate a near-template for its idiom. The pilot does not separate the candidates; the decision rests on rules 1, 3 and 4, which still need the steps above, or on Lumina's call.
- **Separate finding (not RFC-0001).** The `cap(no_heap)` rule on extern calls caused every failure (8 of 8) in 38 Onuri attempts. It is a usability problem for the stage-0 capability feature itself. Options:
  - extern declarations inherit the caller's capability by default;
  - a clearer error ("mark the extern `#[cap(no_heap)]`");
  - task texts that show the attribute.
