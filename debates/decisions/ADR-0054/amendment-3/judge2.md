verdict: refuted
ground: 3
model: claude-opus-5-5
prompt: onuri-lang/harness agents/judge/AGENT.md@a535a51
ADR: ADR-0054 amendment 3@c0aa56a
security: none
re-check of: debates/decisions/ADR-0054/amendment-3/judge.md@d2dc5dd

# Judge (re-check): ADR-0054 amendment 3, revised (gated measurements, a 1.5 margin, a grid)

Sources: `docs/adr/0054-grader-limits-per-language.md@c0aa56a` (section "Amendment 3"),
`docs/decisions/LOG.md@c0aa56a`; `docs/adr/0054-grader-limits-per-language.md@2316f2f` (main:
decisions 1 and 3, Context item 8, amendment 1); `pilot/variants/README.md@c8ee4a1` (PR #231: the
idle table, "How stable `L` is", the variant table, the residual bias);
`debates/decisions/ADR-0054/amendment-3/judge.md@d2dc5dd`.

## Does the revision answer the first refutation?

Mostly, yes.
- **(a) Loaded measurements.** Answered. The maximum is now taken only over measurements that pass
  amendment 1's gate, later ones only under the same gate, and a limit above 500 s comes back. The
  router TypeScript value taken at load 5.5 no longer sets a limit.
- **(b) The stated table.** Answered. I recomputed every cell from the idle unrounded values of
  `README.md@c8ee4a1`: 1.5 × each value, then the smallest grid value at or above it, gives exactly
  the stated table (Rust 1 s, linker, router and sched 2 s; Python 20 s on every task; TypeScript
  100 s, transport 50 s). The figures in parentheses are correct to the digit shown. The closest
  cells are regex Python (18.98 against 20 s) and transport TypeScript (47.71 against 50 s), so the
  smallest effective margin over the idle measurement is about 1.57.
- **Cure item 3 (do Rust's 1 s limits absorb session drift?).** Answered with a claim, "The margin
  of 1.5 is the answer ... It does". That claim is the refutation below.

## Refutation: ground 3

The revision depends on two claims about drift between sessions that its cited evidence does not
show, and in part contradicts.

### (a) "The ungated measurements are not used, because load is what moved them", and "Above all, the load"

Load can only add CPU time. But in the cited table the loaded *first* measurement is **lower**
than the idle one in 13 of 21 cells:
- Python, every task: minidb 5.052 against 10.592, linker 3.929 against 7.228, billing 4.781
  against 11.474, sched 6.143 against 11.747 (and regex, router, transport);
- Rust minidb 0.031 against 0.575 and regex 0.102 against 0.535;
- TypeScript minidb, regex, billing and transport (regex 39.270 against 52.782).

The reviewer's TypeScript `S` (89.2–90.2 ms, at load 2.3–3.3) is also below the idle `S`
(105.358 ms). So what moved these values is not load. PR #231 names other causes: the *first*
measurement used a different method (consecutive runs per case, a fork-and-exec wrapper), `C` is
a maximum over 39–107 noisy medians, and `L` multiplies a drift of `C − S` by 1,000. PR #231's
own conclusion is "`L` is **not stable** between sessions, even at a load below 2". The record's
stated cause and its reason for discarding the other sessions are contradicted by its evidence.

### (b) "Every limit is at least 1.5 times its gated measurement. That covers ... [the drift]"

- **No data sets 1.5.** Only one gated measurement exists, so the session-to-session spread at
  idle has not been measured. The judge's ~10% figure (`judge.md@d2dc5dd`) is chunk-to-chunk
  variance of fixed work within one session. It is not the spread of a maximum of per-case
  medians, times 1,000, across sessions. "The noise of a maximum over many per-case medians" is
  asserted, not measured.
- **The only cross-session data exceed 1.5.** Between *first* and *idle*, the larger value over
  the smaller one is 2.40 (billing Python), 2.10 (minidb Python), 2.48 (transport Rust), 2.44
  (billing Rust), and more on the millisecond Rust cells. By (a), these spreads cannot be put down
  to load.
- **Counterexample: transport, Rust.** A recorded measurement on this host gives 1.373 s. The
  revised limit is 1 s (1.5 × 0.554 = 0.83). If that session's 1.373 s is closer to the truth than
  0.554 s, the 1 s limit holds a Rust program to about 730 times the reference's work instead of
  1,000. That is a failure made by the limit and charged to the native language. Amendment 1
  (`@2316f2f`) names this direction: it "moves 4c toward a false pass for Onuri". The third 4c
  computation (Onuri steps over 1,000 times the reference) does not catch it, because it applies
  the nominal 1,000 to Onuri, not the native limit's real effect.

The decision says 1.5 answers the drift question. On its evidence, 1.5 is a chosen number, and the
one measured spread exceeds it. The ratchet ("a gated measurement can only raise a limit") would
correct this, but nothing orders a second gated measurement before the probe.

## Other grounds tried

**1. Out of scope.** Not met. No root step: the governor is left alone. Nothing needs Lumina's
hand.

**2. Against a principle.** Not met.
- **The variant verdicts under the new table.** No verdict changes. Every native variant cell in
  `README.md@c8ee4a1` other than `regex/worse2` uses at most 181.7 ms against limits of 1 s or
  more, so raising limits changes nothing there. `regex/worse2`: Rust takes 1.497 s on case 88
  against a regex Rust limit that stays 1 s (1.5 × 0.535 = 0.80), so it still fails. Python
  (7.5 s against 20 s, was 13 s) and TypeScript (0.697 s against 100 s) still pass. The bias list
  stays 1 against Onuri, 0 toward, and "passes in Onuri, fails in every native language" stays
  none.
- **Can a looser native limit (up to ~3.75 × the idle `L`) create an Onuri pass where every
  native fails?** No. A looser native limit only turns native failures into passes. A native
  program that now clears its per-case CPU limit but runs past the 2,700 s grade net fails, as it
  did before by its CPU limit (`wall_net` is a failure after the idle regrade). The third 4c
  computation becomes stricter than the native rule, which is against Onuri. The danger direction
  is a native limit set too **low**, which is (b) above, not the loosening.
- **The ratchet.** Bounded enough in direction: a gated raise only loosens native limits, which
  moves 4c against Onuri; above 500 s it comes back; the case net (the lesser of `2L + 30 s` and
  what is left of 2,700 s) still bounds a grade. Its cost is that a noisy high reading can never be
  lowered, which is the accepted direction.

**4. Bypasses a veto or an RFC.** Not met.

**5. No usable revert.** Not met. "The idle measurement rounded up to whole seconds" restores PR
#231's round-2 state.

**6. Not one recommendation.** Not met. One rule, one constant, one table.

## Cure

Either of these answers the refutation; neither needs a root step.
1. **Measure the spread.** Before #231 merges, run `measure.py limits` once more, under the same
   gate, in a separate session (about 12 minutes of CPU, no model). Under the rule already decided,
   the maximum of the two sets each `L`. State the per-cell ratio between the two gated sessions.
   If any ratio exceeds 1.5, raise the margin to at least that ratio, or state the cell and the
   reason it is left.
2. **Or drop the claim.** Replace "The margin of 1.5 is the answer ... It does" with: 1.5 is a
   chosen constant; the spread between idle sessions is not measured; the only cross-session data
   (ungated, another method) show spreads up to about 2.5 and transport Rust at 1.373 s against a
   1 s limit; a limit set too low biases toward a false Onuri pass; this is an accepted risk until a
   second gated measurement exists. Then the record states the risk instead of claiming it away.

In both: restate the cause. Load does not explain the movement (the loaded values were lower in
13 of 21 cells); method, the maximum over per-case medians, and the 1,000 multiplier do. Reword
"The ungated measurements are not used, because load is what moved them" to "... because they
fail amendment 1's gate".

## Security

None.
