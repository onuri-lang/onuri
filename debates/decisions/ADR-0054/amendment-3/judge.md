verdict: refuted
ground: 3
model: claude-opus-5-5
prompt: onuri-lang/harness agents/judge/AGENT.md@a535a51
ADR: ADR-0054 amendment 3@62dad31
security: none
re-check of: none

# Judge: ADR-0054 amendment 3 (native limits from the largest recorded measurement, on a grid)

This is the first verdict on amendment 3, a new decision record. It does not re-check ADR-0054's
main text, amendment 1 or amendment 2.

Sources: `docs/adr/0054-grader-limits-per-language.md@62dad31` (section "Amendment 3"),
`docs/decisions/LOG.md@62dad31`; `docs/adr/0054-grader-limits-per-language.md@2316f2f` (main,
amendment 1, "Idle re-measure before the probe"); `pilot/variants/README.md@c8ee4a1` (PR #231's
three measurements, "How stable `L` is", and the variant table); `debates/decisions/ADR-0054/**@2316f2f`.

## Refutation: ground 3

The decision depends on two claims that its cited evidence contradicts.

### (a) The rule pulls in measurements that amendment 1 excludes, and the claim that this is harmless is false

Amendment 1 (`@2316f2f`) decided that every `S` and `C` that sets a stated `L` is measured at a
1-minute load below 2, and that a measurement whose load rose above 2 is run again. Amendment 3
takes the largest value "among all recorded measurements", including *first* (load 1.2–4.8) and
*review* (load 2.3–3.3; the reviewer's router TypeScript value was taken at load 5.5,
`README.md@c8ee4a1`). It justifies this with "Measurements taken under load are only higher, so
including them never lowers a limit". That is true, and it is the defect: it lets load set limits,
which amendment 1 forbade and amendment 3 does not amend.

Counterexample from the cited table: **router, TypeScript.** Idle 42.769 s, first 48.067 s, review
116 (stated, load 5.5). The rule gives 200 s, 4.7 times the idle value and two grid steps above
what idle drift covers (idle-only gives 50 s). The "covers drift between sessions" argument does
not reach this: the 116 is load, not session drift.

The same holds for "a new measurement can only raise a limit". With no load gate, the ratchet is
bounded only by the grid's top (500 s) and the main text's 600 s rule, and any one measurement
under load raises a limit for good.

### (b) The resulting limits stated in the decision are wrong

The decision states "Python: 20 s; TypeScript: 50 or 100 s". The rule applied to the cited table
gives (largest unrounded value, then the grid value; review values that are given only rounded are
bounded by their rounding):

| Task | Rust | Python | TypeScript |
|---|---|---|---|
| minidb | 0.575 → 1 | 10.592 → 20 | 38.404 → 50 |
| linker | 1.045 → 2 | 7.228 → **10** | 64.222 → 100 |
| regex | 0.535 → 1 | ≤13 (review) → 20 | ≤53 (review) → 100 |
| billing | 0.540 → 1 | 11.474 → 20 | 52.307 → 100 |
| router | 0.826 → 1 | ≤8 (review) → **10** | ≤116 (review, load 5.5) → **200** |
| transport | 1.373 → 2 | 7.645 → **10** | 31.808 → 50 |
| sched | 1.191 → 2 | 11.747 → 20 | 49.587 → 50 |

Three Python limits are 10 s, not 20 s, and router TypeScript is 200 s, not 50 or 100 s. The rule
binds, not the summary, but the record states figures its own evidence contradicts, and the 200 s
case is the one that shows (a).

## Other grounds tried

**1. Out of scope.** Not met. Not changing the governor avoids a root step; nothing else needs
Lumina's hand.

**2. Against a principle.** Not met.
- **Bias direction.** A looser native `L` only lets native programs pass more, so it moves 4c
  against Onuri, never toward a false Onuri pass. I found no path the other way. A slower native
  program that now hits the 2,700 s grade net instead of its CPU limit fails either way
  (`wall_net` is tallied and regraded). The third 4c computation (Onuri steps over 1,000 times the
  reference) becomes stricter than the native rule it mirrors, which is again against Onuri. The
  decision states and accepts this direction.
- **Spot-check of the bias list.** `regex/worse2` in Rust takes 1.497 s on case 88 against a grid
  limit of 1 s (largest recorded 0.535), so it still fails in Rust and passes in Python
  (7.5 s against 20 s) and TypeScript. The list stays 1 against Onuri and 0 toward. The regrade the
  decision orders is still needed for the others.

**4. Bypasses a veto or an RFC.** Not met.

**5. No usable revert.** Not met. "The latest idle measurement rounded up to whole seconds"
restores PR #231's round-2 state.

**6. Not one recommendation.** Not met.

**The governor (tried under ground 3; not met).** Measured by the judge on this host
(`intel_pstate` active, HWP, `powersave`, turbo on), load 1.1–1.5, one pinned thread: fixed work of
about 3 ms took 2.995 ms in its first chunk and 2.87–3.15 ms in the 350 chunks after the
fiftieth, and the core ran at 3.77–3.80 GHz. So HWP reaches full clock within milliseconds, and "a
program near its limit runs at full clock" holds. Two notes for the revision, neither a
refutation:
- The same figure weakens the stated cause "a run of a few milliseconds is timed while the clock
  may still be rising": the first 3 ms are within about 4% of steady, so the ramp explains little
  of the millisecond drift; load and per-case noise explain more.
- At full clock, CPU time still moves about 10% between chunks (turbo bins with the number of busy
  cores, cache sharing). That is within the grid's margin; the accepted risk states it.

## Cure

- Restrict the maximum to measurements that meet amendment 1's load gate (1-minute load below 2
  before and after every round, by `measure.py`). Today that is the idle measurement of
  2026-12-07 21:03–21:15. Later measurements count only under the same gate, and a limit the rule
  would put above 500 s comes back to the decision agent. If the decision agent wants the loaded
  measurements in, it must say that it amends amendment 1's gate, and state router TypeScript's
  200 s.
- Replace "Python: 20 s; TypeScript: 50 or 100 s" with the per-task table the rule actually gives.
  With the idle measurement alone: Rust 1 s (sched 2 s); Python 20 s (linker, router, transport
  10 s); TypeScript 50 s (linker, regex, billing 100 s).
- State whether Rust's 1 s limits (idle 0.535–0.789 s, first up to 1.373 s) are meant to absorb
  the measured session drift. Under an idle-only maximum, linker and transport Rust drop from 2 s
  to 1 s.

## Security

None.
