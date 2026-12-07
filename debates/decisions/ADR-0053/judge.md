verdict: not refuted
ground: none
model: claude-opus-5-5
prompt: onuri-lang/harness agents/judge/AGENT.md@fa7333a
ADR: ADR-0053@662c148
security: none
re-check of: none

# Judge: ADR-0053 (stage-2 build tasks after the second ceiling)

Sources: `docs/adr/0053-stage-2-build-tasks-after-the-second-ceiling.md@662c148`, the notes in
ADR-0010 and ADR-0020 at `662c148`; `CONSTITUTION.md`, ADR-0007, ADR-0008, ADR-0010, ADR-0016,
ADR-0020, ADR-0042, ADR-0044, ADR-0048 at `8af2ec4`; `interp/src/stage2/mod.rs@8af2ec4`,
`interp/src/pilot.rs@8af2ec4`; issue #209 (body and the decision agent's comment); harness
PR #17 (ADR-0002, mini-guard record) and the 2026-12-03 guard record (`guard.json`, harness PR #13).

## Facts checked

1. `stage2::active()@8af2ec4` is `NAMES` without `CANDIDATES` = `minidb, linker, regex, billing,
   router, transport, sched`: 5 public build tasks and 2 public maintenance tasks. With the
   hidden active set this is 8 build + 4 maintenance = 12. **The 8 active build tasks are exactly
   the 8 tasks of the 2026-12-03 ceiling (8/8).** No task was ever retired: ADR-0020 decision 5
   ("retire all 8") was a proposal, never accepted (ADR-0020 status line at `8af2ec4`). The ADR
   says this only implicitly ("the 8 Python build attempts of 2026-12-03 are reused").
2. The 2026-12-03 record: verdict "ceiling", `final_success` 8/8, every attempt first try. Matches.
3. ADR-0010 4b: final success, primary vs smaller model, pooled across languages, paired by task,
   two-sided permutation test, p < 0.05; "Power": at least 6 differing tasks, 2/64 ≈ 0.031.
   Matches decision 1 and "Criterion 4 after this decision".
4. The harness estimate "perhaps 20–40%" for 2/2 and the public candidate's 721 vs 752 lines:
   match the harness record. "No model has run a maintenance task": matches.
5. #209 items 2 and 3 are described correctly; items 1 and 4 are covered as the ADR says
   (`--die-with-parent`, bwrap's private `/tmp`), per #209's own text.
6. 40 new attempts = 8 × 3 (TS, Rust, Onuri) + 4 × 4. Correct.

## Grounds tried

**1. Out of scope.** Not refuted. The token is listed under "Waiting on Lumina's hand", not
treated as done. No protected section is amended. The decision commit (`662c148`) touches only
`docs/adr/` and `docs/decisions/`; the `bench/stage2/README.md` lines were written in `049d375`,
not by the decision agent. No veto is open on the benchmark.

**2. Against a principle.** Not refuted. The strongest attack: the probe re-admits the tasks the
old guard ruled too easy, with their 8 Python passes built in, so for build tasks only TypeScript,
Rust or Onuri failures can avoid a ceiling. Worked outcomes:
- *Stands* is reached if any 6 of 12 tasks have one failed smaller-model attempt. It can be
  reached by Onuri alone (e.g. the smaller model fails Onuri on 6 tasks and passes all else).
- In the full run, if the primary model then passes everything, 4b passes on as little as
  6 smaller-model failures out of 144 attempts (p = 2/64 = 0.031, whatever their size), and
  4c becomes "Onuri ≥ 80% for the primary model" against baselines near 100%: strict, not
  vacuous. Secondary language comparisons lose most of their power at a ceiling.
- If the primary model also fails Onuri on those tasks, 4b loses those tasks and 4c is broken:
  an honest negative result, not a hidden one.
- *Ceiling* (< 6 tasks with a failure) sends the case to shape A; *floor* (0/40) cannot hide
  the 8 reused passes, which are outside its count.
None of these produces a silently wrong result: the ADR states the Onuri-only path in its
dissent ("a risk this decision accepts") and requires a per-language breakdown (decision 2).
Changing a criterion with an ADR and a revert is within ADR-0007 principle 4 and ADR-0044
decision 2 rule 5. That the change makes the old tasks easier to keep is a preference argument,
not a refutation.

**3. Unsupported.** Not refuted; two statements are overstated but not load-bearing:
- "Ceiling: … 4b cannot pass on this set." One attempt per cell does not show that; 12 attempts
  per task in the full run could still find a failure. The error is in the conservative
  direction (it triggers hardening). Cure: "4b is unlikely to pass on this set".
- "Python (the smaller model's strongest)" / "A Python failure is the hardest kind of failure"
  is asserted without evidence. It only supports keeping the shape-A candidate guard in Python,
  which the design agent proposed anyway.

**4. Veto or RFC bypassed.** Not refuted. Benchmark criteria are ADR matters; no veto is open.

**5. No usable revert.** Not refuted. Each decision has one; restoring ADR-0010 decision 5's
text and dropping the notes restores the earlier state. Probe data, once run, stays as data,
which the note says.

**6. Not one recommendation.** Not refuted. The branches (stands / ceiling / floor) are one
rule with stated outcomes.

## Required before merge (not refutations)

- **Hidden-task rule (ADR-0008 decision 2: "no per-task results").** "Measurements and cost"
  says "357 s and 304 s, about USD 0.06 each, 0 of 19 designed mistakes made". With the public
  candidate's "about six minutes" and "10 designed mistakes" in "Context", this publishes the
  hidden candidate's wall time and its count of designed mistakes. Replace with:
  "Mini guard of 2026-12-07: 2/2, both on the first grade; the public candidate in 357 s, about
  USD 0.06, none of its 10 designed mistakes made (the hidden candidate's record is in the
  harness, harness ADR-0002 at `496ea0d`)."
- **`bench/stage2/README.md`** (lines added in `049d375`) says ADR-0053 "proposes to retire both
  candidates and to raise the load" and "ADR-0053 proposes the raise". The decision does neither
  now. Replace with "ADR-0053 keeps both candidates out of runs and replaces the guard by a 4b
  probe of the active tasks; shape A follows only a probe ceiling." (The decision agent may not
  write `bench/`; another agent makes this edit in this pull request.)

## Advised (not refutations)

- **Amends line:** add "ADR-0016 decision 4 (redesign the build tasks after the ceiling; its own
  revert note anticipates this) and ADR-0020 decision 4's 2/2 branch ('raise the load before
  writing more')", which decision 1 overrides in fact.
- **ADR-0010 note:** say "on the 12 active tasks (the 8 build tasks of the 2026-12-03 ceiling and
  the 4 maintenance tasks)", so a reader of ADR-0010 sees that the ceilinged tasks are re-admitted.
- **#209, what else can turn a harness effect into an Onuri result** (none shown by a reproducer):
  - #209 item 2 also says the 30 s Onuri compile limit is wall clock and load-dependent; decision 4
    does not mention it. Compile-once reduces it to one compile per grade; honest programs compile
    in well under a second, so this matters only near the limit. Run graded attempts sequentially
    or record the load.
  - None of the active tasks states a time limit (only `kvlog`, a candidate, does), so Onuri
    cases are cut by the 30 s wall clock (`onuri_wall_limit`, `pilot.rs@8af2ec4`), on an interpreter
    ADR-0020 decision 2 measured at about 15× CPython: the bias ADR-0020 decision 2 removed for the
    new shape. References run in milliseconds, so only a near-exponential program is affected.
    Record per-case timeouts by language in the probe so this shows if it happens.
  - ADR-0042 known limit: stack objects of returned calls are kept until the run ends, so an
    honest program with large locals in a hot callee can hit the memory limit in the interpreter
    only. Record memory-limit failures by language too.
