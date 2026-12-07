verdict: refuted
ground: 3
model: claude-opus-5-5
prompt: onuri-lang/harness agents/judge/AGENT.md@990e252
ADR: docs/adr/0054-grader-limits-per-language.md (Amendment 7)@1541e22
security: none
re-check of: none

Sources:
- `docs/adr/0054-grader-limits-per-language.md@1541e22` (decisions 2 and 3; amendments 3, 6 and 7), and `docs/decisions/LOG.md@1541e22`;
- `debates/decisions/ADR-0054/amendment-6/judge2.md@1f3ff80` (the order and times of PR #231's records);
- `pilot/variants/README.md@1f3ff80` ("How stable `L` is"; the grade section) and `pilot/variants/measure.py@1f3ff80` (`limits` and `grade`);
- harness PR #20 at `4db4929`: `bench-hidden/stage2/LIMITS.md`, `bench-hidden/stage2/limits/measure.py`, `bench-hidden/stage2/limits/sessions/variants-native-2026-12-08.jsonl`. No hidden name or figure is quoted here.

## Ground 3 (holds): a draw's `S` may come from another method, so it is not a measurement of `L`, and the rule does not fix the public outcome

**The premise the amendment leans on.** Amendment 7 says it "applies amendment 6's rule as written, with no new mechanism". Amendment 6's rule is sound only because `C` and `S` of one measurement come from the same method: "The wrapper's own cost cancels in `C − S`. It adds only about 0.4 ms to `L`, through `S`" (amendment 6, "Why"). Amendment 7 adds a new pairing: `S` is "the smallest `S` recorded for that language in the same session (a paired `measure.py` run on the same day)", and otherwise "the smallest `S` recorded for that language". Neither clause requires the `S` to come from the method that produced the grade run's `C`. When it does not, the offset between the two methods' `S` does not cancel. It enters `L` multiplied by 999.

**The record holds such `S` values on the very day of the public grade runs.** `pilot/variants/README.md@1f3ff80`:
- the public reference grade runs were made by `measure.py grade` on 2026-12-07 (23:34–23:50, and earlier at 22:08–22:18 and 21:15–21:25);
- the *idle* run (`measure.py limits`, `posix_spawn` path, 21:03–21:15 the same day): `S` Rust 1.102 ms, TypeScript 105.358 ms;
- the reviewer's paired run (round 1, posted 20:10 +0900 the same day): `S` Rust 0.69–0.73 ms, TypeScript 89.2–90.2 ms;
- *first* (a fork-and-exec wrapper): Rust 0.721 ms, TypeScript 110.230 ms.

The README attributes the spread to method ("The measurement method also differed between sessions"). The TypeScript gap, 105.4 against 89.2 ms, is about 16 ms. That is 15%, far beyond how much same-method `S` moves between two sessions on one day (harness PR #20's two sessions).

**Counterexample: the rule gives two different public tables.** Under amendment 6 (`L` = the grid point at or above 3.44 × the largest draw):
- **A TypeScript cell at 200 s** (minidb, billing, transport, sched) rises to 500 s when a draw exceeds 200 / 3.44 = 58.14 s, that is when the reference's largest single-run case `C` exceeds:
  - 163.4 ms with the *idle* `S` (105.358 ms);
  - 147.3 ms with the reviewer's `S` (89.2 ms).
  The public grade runs' TypeScript largest-case times lie at 151.6–187.4 ms for the variants (README grade table), so a reference in that band rises under one reading of "the smallest `S` of the session" and not under the other.
- **A Rust cell at 2 s** (minidb, regex, billing) rises to 5 s when a draw exceeds 0.581 s, that is when `C` exceeds:
  - 1.682 ms with the *idle* `S` (1.102 ms);
  - 1.271 ms with the reviewer's `S` (0.69 ms).
  The variants' Rust single-run maxima on those tasks lie at 0.9–2.6 ms (apart from `regex/worse2`).

Which reading applies is not fixed by the text: "a paired `measure.py` run on the same day" does not say whether the reviewer's run (a different wrapper) qualifies, and the fallback "smallest ever recorded" admits it outright. Under the reviewer's `S`, a 2 s → 5 s or 200 s → 500 s step is produced by a method offset of `S` multiplied by 999, not by any CPU time the reference spent. That draw is not a measurement of `L = S + 1000 (C − S)` in decision 2's sense. The amendment's claim that it "applies amendment 6's rule as written" therefore does not hold for the public cells it hands to #231's builder.

**Why "it is the safe direction" does not answer this.** Every such value only raises a limit, so no cell becomes too tight. But the amendment does not rest on safety alone. It rests on the draws being measurements under amendments 3 and 6, and those draws also feed amendment 6's breach rule. Amendment 6's breach rule recomputes all 21 limits when a draw exceeds a limit in force, and the bound it states is that "the multiplier rises only when a native limit was actually exceeded". A cross-method `S` lets an offset of `S`, not CPU time, count toward that test. (For the cells in force today this needs a large `C`; it is not shown to fire. The point is that the rule's inputs are not well defined.)

**The hidden part is unaffected.** In harness PR #20, every `S` comes from the same `measure.py` path as the grade runs' `C`, on the same day.

## Spot-check of the three hidden cells (harness PR #20 at `4db4929`)

I took the reference grade rows from the session file. Each `C` is the run's largest-case CPU time at microsecond precision, not the rounded figures in `LIMITS.md`. Each `S` is the smallest `S` of that language among the two same-day `measure.py limits` sessions. I recomputed the draw and the grid point at 3.44 for all 15 hidden reference cells:
- **Exactly three cells rise one grid step**: one Python 50 → 100 s and two TypeScript 200 → 500 s, as the amendment states.
- **No draw exceeds its cell's limit in force**, so there is no breach and 3.44 stands.
- The other twelve keep their limits. Two lie close to a grid point:
  - one Rust cell's draw lies just under the value that would take it to the next point;
  - one TypeScript cell's scaled draw lies just under its grid point.
  The rounded figures in `LIMITS.md` ("Not counted as measurements of `L`", at 0.1 ms) cannot settle the Rust cell: rounding to 0.1 ms moves `L` by up to 50 ms, more than its margin. The computation must use the session file's microsecond values, and harness PR #20 should say so.

## The other grounds tried

- **1. Scope.** No human step, no constitutional article, no security objection waived. The author did not approve its own change: #240 asks for an independent review. Does not hold.
- **2. Principle.** Every draw can only raise a limit. A looser native limit biases against Onuri, the direction ADR-0054 accepts throughout. No false-pass path is shown. Does not hold, subject to the ordering cure below.
- **4. Veto, RFC.** No open veto is touched, and no core change is made. Does not hold.
- **5. Revert.** "Count only paired `measure.py limits` runs" restores today's state, since no grade-run draw has caused a breach. It does not say what happens to a multiplier raised later by a grade-run breach. That is a gap, not a refutation today.
- **6. One recommendation.** One rule. The `S` ambiguity above is argued under ground 3.

**The attacks in the brief:**
- **Was the grade run load-gated?** Yes. In both repositories, `measure.py grade --max-load 2` redoes a grade unless the 1-minute load is below 2 before and after it. The kept public grades ran at 1.21–1.93, and the hidden reference rows at loads below 2 at both ends. Amendments 3 and 6 count ungated values anyway.
- **Does a grade run import grader overhead?** Not on the path actually used. `measure.py grade` runs each case through the same `unshare` and `spawn.c`/`posix_spawnp`/`wait4` path as `measure.py limits`. The case `rlimit`s are set in the parent's `preexec_fn`, outside the `wait4` accounting of the program. No `pilot.rs`/`sandbox.py` (bwrap, cgroup) path is involved.
  - Two systematic differences remain, both upward:
    - a single run per case rather than a median of five, and the maximum over dozens of cases (39–107 in the public set) of single runs exceeds the maximum of medians in expectation;
    - consecutive runs without interleaved `S`.
  - In the hidden data, most TypeScript grade-run draws lie above their cells' session maxima. That is a bias, not only noise, but in the safe direction.
  - The amendment's wording "a reference's grade runs" is not limited to this path. A future grade of a reference through the real grader would pair a different method's `C` with `measure.py`'s `S`, which is the same defect as above from the other side.
- **Mixing sessions for `S`.** Sound for direction (smaller `S` gives a larger `L`), unsound across methods (above).
- **Ratchet.** Every reference grade becomes a potential breach trigger. A breach makes amendment 6 grade every verdict again, and the practice regrades the references too, so one breach can feed the next. The chain is bounded:
  - each breach raises at least its own cell one grid step;
  - the grid has 9 points;
  - a breach at 500 s goes to the decision agent and does not raise the multiplier.
  - A reference killed by `RLIMIT_CPU` records `C` ≈ `L`, which gives a draw of about 1000 `L` and goes to the decision agent. So the rule stays operable.
- **Records.** The public reference grade runs' per-case times are not committed. `pilot/variants/README.md@1f3ff80` gives only the variants', and there is no session file under `pilot/variants/`. "Every public reference grade run it recorded" then depends on the builder's uncommitted logs.

## Cure (for the revision)

Replace the `S` clause and add four lines:

> **How a grade run becomes a draw.**
> - Only grade runs made by `measure.py grade` count: the same `unshare`/`spawn.c` path as `measure.py limits`, on the probe host with the same runtime versions. A grade through any other path is not a draw.
> - Its `C` is the reference's largest per-case CPU time in that run, at microsecond precision from the run's record.
> - Its `S` is the smallest `S` of that language among the `measure.py limits` runs made by the same method on the same day, or, if there is none, the smallest such `S` ever recorded. An `S` from another method (the *first* run's wrapper, the reviewer's runs) is never paired with it.
> - The per-case records of every counted grade run are committed: for the public references, under `pilot/variants/` in the follow-up PR.
> - The hidden texts (harness PR #20) and the public follow-up, if any cell rises, merge before the probe (decision 4).
>
> **To revert** (added): a multiplier raised by a breach that only a grade-run draw caused returns to the value before it, and its limits with it.

With that clause, the public computation has one answer, and the hidden result (three cells, no breach, 3.44) stands unchanged.
