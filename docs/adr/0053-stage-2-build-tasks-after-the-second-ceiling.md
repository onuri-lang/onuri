# ADR-0053: Stage-2 build tasks after the second ceiling

- **Status:** Proposed — for the decision agent (ADR-0044). Nothing here takes effect until it confirms, changes or rejects it.
- **Date:** 2026-12-07
- **Proposed by:** a benchmark-design agent for the coordinator, after the mini guard of ADR-0020 decision 4. The hidden side (per-task analysis, hidden themes) is harness ADR-0002 in `onuri-lang/harness` (PR #17); this record carries no hidden name or content (ADR-0008 decision 2).
- **Would amend:** ADR-0020 decisions 1 (the shape) and 5 (the replacement set). ADR-0010's guard, protocol and statistics are unchanged, except the mini guard's attempt count (decision 4 below).

## Context

- **First guard (2026-12-03):** ceiling, 8/8. ADR-0020 set a harder shape (interacting rules, interleavings, binary formats, resource limits, size, performance) and a mini guard on two candidates.
- **Mini guard (2026-12-07):** ceiling, 2/2, both on the first grade. ADR-0020 decision 4: the shape is still too easy; raise the load before writing more.

What the public candidate (`kvlog`) shows (the hidden candidate is discussed in harness ADR-0002 only):
- **Size was not load.** The smaller model's program was about as long as the Python reference (721 against 752 non-blank lines), written in one pass, in about six minutes. Making references longer (ADR-0020 load e) does not make the task harder for a model that writes 700 correct lines at once.
- **The texts are transcribable, by design.** ADR-0020 requires references written from the text alone that pass every case. So every rule is written out exactly, and in practice as a procedure ("candidates are ordered by …, fewest first, then …; the victim is the first that …"). Each "why first tries fail" rule is one explicit sentence; a careful reader does not make the mistake. None of its 10 designed mistakes was made, and 1,500 random scripts found no divergence from the Python reference.
- **The examples explain the hard rules** in the paragraph under them.
- **The fix rounds were never used.** No guard attempt so far (2026-12-03 and 2026-12-07) sent a second program to `grade`; this follows from the verdicts above, every attempt passing on its first grade.
- **Cost is not the constraint.** About USD 0.06 per smaller-model attempt. Authoring (four references per task) and the human step of pasting the token are.
- **No maintenance task has been run by any model**, so there is no evidence on them either way.

So more rules of the same kind will not do. The difficulty has to sit where a text cannot be transcribed, and stay fair: stated, checkable, solvable by the primary model, and the same for every language.

## Options considered

Each must keep the task rules (`bench/stage2/README.md` "Task design"):
- references pass in all four languages;
- every hidden case is within the text's limits;
- no baseline std routine solves the task;
- `u32` words, at most 256 in and out;
- Onuri references within v0 and the interpreter's bounds (ADR-0042);
- one Onuri grade within 3,600 s. A grade recompiles per case (#209), so this means about 60 cases at most, few of them heavy, until #209 compiles once.

| | Option | Effect on the smaller model | Primary model | Authoring cost | Unfairness risk | Check without tokens |
|---|---|---|---|---|---|---|
| A | **Unnamed algorithm under stated scale.** The text defines each query by what its answer is, and states the scale and the limits. It never names a data structure and gives no hint about one. Transcribing the definition gives the naive algorithm, which fails the limit. A known but non-obvious structure passes it (lazy segment or Fenwick tree, union-find with rollback, incremental topological order, indexed heap, piece table), and no std provides it. | Likely to bite: a transcription passes the small visible cases and fails the heavy hidden ones. A guess: 30–60% final success per task. | Must find the algorithm. The reference authors (its class) measure this by their first-pass rate. | About one candidate's work per task, plus naive and half-measure variants in 4 languages. | Low–medium: a limit could test a runtime instead of an algorithm. Guarded by "naive fails by ≥5× in every language". | The grader's plainly-correct model is the naive variant: ported, it must fail ≥2 heavy cases by ≥5× in every language. A half-measure variant fails too. Authors' first full grade is recorded. Performance mutations (a scan for the structure) fail. |
| B | **Contract-graded design.** The text states properties (a durability contract under crashes at every write, an allocation guarantee) and leaves layout and policy to the author. The grader checks a relation (the set of allowed outputs), not one expected output. | Likely the strongest: it has to design, and its own decisions must stay consistent. | Solvable. | High: a relation-grading mode in `bench`/`pilot` first (its own PR), then the tasks. | Medium: a checker bug rejects a valid design. Guarded by two references with different designs per task. | Two-design rule, mutation survival, differential fuzz of the checker. |
| C | **More of the same, larger:** 2–3 times the rules, the spec across several files, 2,000-line references. | Weak: no spelled-out hard rule has been missed in any guard attempt so far. | Solvable. | Highest. | Low, but ambiguity grows with length. | Mutation survival. |
| D | **Maintenance-heavy:** cross-cutting change requests on a 2,000–3,000-line given program. | Unmeasured. | Solvable. | Very high (4 starting programs per task). It changes ADR-0010's 8 + 4 mix. | Low. | Run the 4 existing maintenance tasks in the next mini guard first: no authoring needed. |

Rejected:
- **Revealing the spec in phases** after visible cases pass. This is a protocol change to `sandbox.py` and a different measure.
- **Difficulty by debugging alone.** Rounds show visible cases only (ADR-0010), and a first try that passes them never enters the loop. Option A brings debugging load with it: a self-made stress test times out.

## Proposal

1. **Adopt A** as the main load of the replacement build tasks: at least half of the 8, and both candidates of the next mini guard. ADR-0020's shape (a–e) stays as secondary load. A text states the scale and the per-language limits (ADR-0020 decision 2) and never names the structure. A new authoring step, recorded in the PR: the naive variant and one half-measure variant must fail at least 2 heavy cases by at least 5 times the limit **in every language**.
2. **Fallback: B**, if the next mini guard is "too easy" again.
3. **Retire both candidates** (kept registered and gradable, out of runs), as ADR-0008 retires tasks. New candidates take new names, so that no result mixes two versions of a task.
4. **Next mini guard:** two new candidates (one public, one hidden), **3 attempts each**, Python, the smaller model. "Too easy" if 5 or 6 of the 6 pass; otherwise the shape stands, and the other 6 are written. Optional diagnostics in the same run, outside the verdict:
   - the 4 maintenance tasks, 1 attempt each;
   - one primary-model attempt per candidate, to check the floor side before 8 tasks are written.

   It needs the benchmark token, which Lumina pastes into the token file again: it was emptied after the 2026-12-07 run (ADR-0016 decision 5).
5. **Grade time:** each candidate's authoring PR measures one full Onuri grade under 3,600 s, or the candidate waits for #209.

To revert: reject this ADR. ADR-0020 decision 5's set is then written as it stands, both candidates included, and the full 8-task guard runs. The mini guard predicts that guard will be a ceiling again.

## Consequences

- If confirmed: `bench/stage2/README.md` ("Harder build tasks", "Authoring a task") gets the A shape and the naive-variant step. ADR-0020 decisions 1 and 5 get notes pointing here. The candidates move out of `stage2::CANDIDATES` into a retired list. The hidden side follows harness ADR-0002.
- No code changes in this PR.

Dissent: none recorded.
