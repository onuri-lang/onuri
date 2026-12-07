verdict: not refuted
ground: none
model: claude-opus-5-5
prompt: onuri-lang/harness agents/judge/AGENT.md@990e252
ADR: docs/adr/0054-grader-limits-per-language.md (Amendment 7, revised)@03b2496
security: none
re-check of: debates/decisions/ADR-0054/amendment-7/judge.md@791323a

Sources:
- `docs/adr/0054-grader-limits-per-language.md@03b2496` (decision 2; amendments 1, 3, 6 and 7) and `docs/decisions/LOG.md@03b2496`;
- `debates/decisions/ADR-0054/amendment-7/judge.md@791323a` (the first verdict and its cure);
- `pilot/variants/README.md@1f3ff80`, `pilot/variants/measure.py@1f3ff80` (`limits_cmd`, `grade_cmd`, `grade_once`, `Program.run`) and `pilot/variants/spawn.c@1f3ff80`;
- harness PR #20 at `4db4929`: `bench-hidden/stage2/LIMITS.md`, `bench-hidden/stage2/limits/measure.py`, `bench-hidden/stage2/limits/spawn.c`, and the files under `bench-hidden/stage2/limits/sessions/`. No hidden name or figure is quoted here.

## Does the revision answer the first refutation?

Yes. The first judge refuted on ground 3: a draw's `S` could come from another method, so the rule did not fix the public outcome. Each item of its cure is in the revised "How a grade run becomes a draw" (`03b2496`):

| Cure item (`judge.md@791323a`) | Revised text (`03b2496`) |
|---|---|
| Only `measure.py grade` runs count: same `unshare`/`spawn.c` path, probe host, same runtime versions; any other grade is not a draw | "Which runs": the same, and also "load-gated" |
| `C` = the reference's largest per-case CPU time, at µs precision from the run's record | "Its `C`": the same |
| `S` = the smallest `S` of the language among `measure.py limits` runs by the same method on the same day, else the smallest such ever; never another method's `S` | "Its `S`", with the *first* wrapper and the reviewer's runs named as excluded, and the reason (the gap between methods × 999) |
| Per-case records of counted grade runs committed: public under `pilot/variants/` in the follow-up | "Records": public under `pilot/variants/` in the follow-up, hidden in the harness |
| Hidden texts (harness #20) and any public follow-up merge before the probe | "Order": the same |
| The near-grid Rust cell from the session record, not `LIMITS.md`'s rounded figures | Its own bullet |
| Revert: a multiplier raised only by a grade-run draw returns, with its limits | Second "To revert" bullet |

**The counterexample no longer holds.** On 2026-12-07 the only `measure.py limits` run is the idle one (21:03–21:15; `S` Rust 1.102 ms, TypeScript 105.358 ms, `README.md@1f3ff80`). The reviewer's run (89.2–90.2 ms TypeScript) and *first* (fork-and-exec wrapper) are now excluded by name. So the public grade runs of that day each have exactly one `S` per language, and the two public tables of the first verdict reduce to one.

**"Same method" is checkable, not a reading.** `grade_once` and `limits_cmd` both call `Program.run`. That builds the same `unshare --user --pid --fork --mount-proc --kill-child spawn …` argv and reads CPU time from `wait4` in `spawn.c` (`measure.py@1f3ff80`). The rlimits set in the `preexec_fn` differ only by `RLIMIT_CPU`, which does not change the accounting. The harness's `measure.py` at `4db4929` differs from the public one only in paths, task list, case source, and which task's cases `S` runs on. Its `spawn.c` is byte-identical to the public one.

**Load-gating** is now a condition of a draw. That excludes any ungated grade run, for example an earlier public grade run if it was not gated. The README states the gate only for the 23:34–23:50 run, where the kept loads were 1.21–1.93. This only narrows the set of draws, and the rule decides it.

## The grounds, tried again on the revision

1. **Scope.** No human step is treated as done. No constitutional article is amended. No security objection is waived. The author did not approve its own change: #240 is open for review, and this verdict does not merge it. Does not hold.
2. **Principle.** Every draw can only raise a limit (a smaller `S` and a larger `C` both raise `L`). So no false pass is introduced. A looser native limit biases against Onuri, which ADR-0054 accepts throughout. The remaining one-run-per-case and no-interleaved-`S` effects push draws up only, as the text says. Does not hold.
3. **Unsupported.** The claims the decision rests on now hold:
   - "applies amendment 6's rule as written": `C` and `S` now come from one method, so the wrapper's cost cancels as amendment 6's "Why" requires;
   - "three hidden cells rise, no breach, 3.44 stands": reproduced below;
   - "moves limits only in the safe direction": shown under ground 2.

   One wording gap remains, and it does not refute. "Records. The per-case records of every counted grade run are committed" describes a record that `measure.py grade` does not produce.
   - With `--runs 1`, the mode used for every grade here, `grade_once` keeps only `max_case_cpu_us`, not the per-case times (`measure.py@1f3ff80`, and the same in the harness copy).
   - The harness session file at `4db4929` holds exactly that: one line per run, with its maximum in µs and no per-case times.
   - The rule's input, `C` in µs, is in that record, so the computation is unaffected. But the clause, read literally, asks for something neither repository has for the runs already made.
   - Fix it at the next touch, either by committing the run's JSON line and calling that the record, or by having `grade` keep `per_case_us` for single runs. It is not a ground: no counted value or outcome depends on it.
4. **Veto or RFC.** No open veto is touched and no core change is made. Does not hold.
5. **Revert.** "Count only paired `measure.py limits` runs" restores the earlier limits. The added bullet now rolls back a multiplier raised only by a grade-run draw, together with its limits, which was the first verdict's gap. Today no such breach exists, so the revert is exact. Does not hold.
6. **One recommendation.** One rule. The pairing of `S` that left the choice open is now fixed. Does not hold.

**Other attacks tried.**
- *"Smallest `S`": a median or a single run?* `S` is defined as a run's median (decision 2, and amendment 1's "median of 5"). Each session records one `S` per language. "The smallest `S` among the runs" therefore takes the smallest session median, not the lowest single sample. Not ambiguous.
- *Same day across midnight.* The hidden grade runs and both hidden `limits` sessions all lie on 2026-12-08. The public grade runs and the idle run lie on 2026-12-07. No case falls across a date boundary.
- *Ratchet.* It is unchanged from the first verdict and bounded by the breach rule, the nine-point grid and the 500 s hand-off.
- *Leak.* The public text names no hidden task. It states only what earlier public texts on this branch state: the count of cells per language and their grid steps. This verdict adds no hidden name or figure.

## Spot-check: the revised `S` rule on harness PR #20 (`4db4929`)

I recomputed from the session files, not from `LIMITS.md`:
- **`S`.** The smallest per-language `S` median of the two same-day `measure.py limits` sessions, both from the same `measure.py`/`spawn.c` path as the grade runs.
- **`C`.** Each reference grade row's `max_case_cpu_us`. There are 15 rows, one per cell. All passed, and every one ran at a load below 2 at both ends.
- **The rule.** Each draw `S + 1000 (C − S)`, then amendment 6's grid point at 3.44 over the cell's session values plus its draw.

The sessions' recorded `L` values match the recomputation in all 15 cells.

The results:
- **Exactly three cells rise one grid step**: the three the amendment names, by language and grid step.
- **No draw exceeds its cell's limit in force.** There is no breach, and 3.44 stands.
- The near-grid Rust cell's maximum comes from a session value. Its grade-run draw lies below that value and does not move it. Computed at µs precision, the cell keeps its limit.
- The near-grid TypeScript cell's draw lies just under its grid threshold at µs precision. Because the smallest `S` was used, it is the largest draw any same-method `S` could give. It does not rise.

## Security

none.

## May #240 merge?

On this re-check, yes: the revision is not refuted and `security: none`. Under `agents/judge/AGENT.md@990e252`, the amendment is accepted and work continues. The ordering it imposes still binds the probe: harness PR #20, and any public follow-up, must merge first. The "per-case records" wording is a fix to make at the next touch, not a condition of merge.
