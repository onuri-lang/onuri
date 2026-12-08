verdict: refuted
ground: 3
model: claude-opus-5-5
prompt: onuri-lang/harness agents/judge/AGENT.md@af7eb6c
ADR: ADR-0055@c9e3f27
security: none
re-check of: debates/decisions/ADR-0055/judge.md@4ec9ea9

# Judge (re-check): ADR-0055 revised

Sources: `docs/adr/0055-probe-ceiling-shape-a.md@c9e3f27`, `docs/decisions/LOG.md@c9e3f27`,
`debates/decisions/ADR-0055/judge.md@4ec9ea9`; on `main` at `19d1a5a`: ADR-0010 (decision 5,
criteria 4a–4c), ADR-0053, ADR-0054 (decisions 1–3, amendments 1–7), `bench/stage2/README.md`.
I did not open the guard record. Nothing below names or locates a hidden task.

## Does the revision answer the first refutation?

| Cure item (`judge.md@4ec9ea9`) | In the revision | Answered? |
|---|---|---|
| 1. Fresh attempts everywhere, no reuse | Decision 3, "No reuse", about USD 1 | Yes |
| 1. Kept tasks chosen by a rule fixed before outcomes, or replaced | Separating tasks not kept; remaining slots by SHA-256 order of names | Partly: see count 2 |
| 1. "Ceiling on one draw per cell" wording | Decision 1, with the 23% figure | Yes |
| 2. Onuri bar per grade, uncapped count | ≥ 5 × `G` = 8·10^9 steps, uncapped | Yes |
| 2. Native bar's size stated; scale meets both | 5 × `L`, about 1.7·10^4 × reference, else the candidate goes back | Yes, as text. Its consequence is not stated: count 1 |
| 2. Half-measure: drop it from the 5× rule, or give it a bar it can meet | Must fail ≥ 2 heavy cases in every language under the stated limits | No. The bar cannot be met: count 1 |
| 3. "To revert" for decision 2 | Present, and following it restores ADR-0053 decision 3 as written | Yes |
| 4. 4b thin-margin line; mini guard's changed reason | Both present | Yes |

The first judge's cure item 2 offered "it fails at least 2 heavy cases in every language" as a
bar the half-measure "can meet". It cannot, and the revision adopted it as a gate. That makes
count 1 a new refutation on the same ground, not a failure to follow the cure.

## The refutation (ground 3)

### Count 1: the half-measure gate cannot be met, and the naive bar excludes ADR-0053's own examples without saying so

**The native limit allows at least 3,440 times the reference per case, capped at 500 s.**
- `L` is the grid value of at least 3.44 × (`S` + 1000 × (`C` − `S`)) (ADR-0054 amendments 3 and 6).
- No cell may be above 500 s (README, ADR-0054 decision 2: "a limit above 600 s is not written").
- So each native language's heaviest reference case may use at most about 500 ÷ 3,440 ≈ 0.145 s
  of its own CPU, and a program passes natively if it is within about 3,440 times the reference
  on every case.
- TypeScript already sits at the cap: its three public cells are 500 s, from unrounded
  `S` + 1000 × (`C` − `S`) values of 103–145 s on the current tasks (README, amendment 6 table).
  So TypeScript's `L` is about 500 s whatever a shape-A task's heavy case does, and
  5 × `L` ≈ 2,500 s of TypeScript CPU per case.

**Worked example: an ADR-0053 shape-A structure at the largest legal scale.** Point updates
and range sums over `n` values, `n` operations (half each), generated from a seed so that the
input stays within the 256-word rule. The reference is a Fenwick tree; the naive variant
transcribes the definition and sums the range. Measured on this machine (CPU time, operation
loop only, one run each, scripts not committed):

| | Python reference | Python naive (slice sum) | Rust reference (`-O`) | Rust naive |
|---|---|---|---|---|
| `n` = 5·10^4 | 0.141 s | about 3.6 s (2.31 s at 4·10^4, quadratic) | 1.26 ms | 66.5 ms |
| `n` = 10^5 | 0.307 s | | | |

- **Python.** At `n` = 10^5 the reference gives 3.44 × 307 ≈ 1,056 s, above the 500 s cap, so
  the task is not writable at that scale. At `n` = 5·10^4, `L` = 500 s. The naive variant takes
  about 3.6 s. It **passes** `L` itself, and misses 5 × `L` = 2,500 s by a factor of about 700.
  A pure-Python loop instead of a slice is about 10 times slower and still misses by about 70.
- **Rust.** `L` is the grid value above 3.44 × 1.3 ≈ 4.5 s, that is 5 s. The naive variant takes
  0.07 s: it passes, and misses 5 × `L` = 25 s by a factor of about 375.
- **TypeScript.** Not measured here (no Node.js on this machine). ADR-0054 Context item 7 already
  records a variant two classes worse passing in TypeScript in 17.9 s, against a 2,500 s bar.
- **Onuri.** About `n`²/6 ≈ 4·10^8 iterations per heavy case, several steps each, so a grade with
  a handful of heavy cases passes 8·10^9 steps. Onuri's bar is met; the native bar is missed.

The ratio such a structure buys is about `n` ÷ log `n` divided by constant factors: here 26
(Python) and 53 (Rust), against the 1.7·10^4 required. The 500 s cap bounds `n` through Python's
reference, so no scale closes the gap. The same holds for every structure ADR-0053's shape-A row
lists whose naive form is one polynomial degree worse per operation (lazy segment or Fenwick tree,
union-find with rollback, incremental topological order, indexed heap, piece table). For them the
naive transcription passes the native limits outright and fails only in Onuri.

**What can meet the naive bar.** A naive form that is super-polynomial (exhaustive search), at
least two polynomial degrees worse (`n`³ against `n` log `n` at `n` ≈ 10^4), or linear in a `u32`
value range rather than in the data (up to about 250 queries × `N` ≈ 4·10^9 is about 10^12
operations, borderline against TypeScript's 2,500 s). So the naive bar is meetable, but only by
a sub-shape of A. The ADR does not say this, and its cost line ("one to two sessions before the
mini guard") and its reliance on ADR-0053's shape assume the listed structures.

**The half-measure gate cannot be met.**
- A half-measure is by design between the naive variant and the reference. In the example,
  square-root decomposition is about √`n` ÷ log `n` ≈ 14 times the reference: about 2 s in
  Python against `L` = 500 s.
- In the value-range sub-shape, an O(√`N`) half-measure is about 2·10^3 times the reference's
  operations: a fraction of a second in TypeScript against `L` ≈ 500 s.
- To fail in TypeScript, a "half-measure" must be about 10^3–10^4 times the reference, which is
  naive class. So decision 2's "must fail at least 2 heavy cases in every language" is either
  never met, or met only by calling a near-naive program a half-measure (a vacuous check).
- The ADR gives no route when the half-measure misses (only the naive variant "goes back"). Its
  next sentence ("one that fails only in Onuri goes on the bias list") contradicts the "must".
- The ADR depends on this gate being passable: shape A reaches the mini guard only through it,
  and shape B starts only on a "too easy" mini guard. As written, the path stalls before either.

### Count 2: the hash rule was fixed after the outcomes, and it leaves one free parameter

- Decision 3's heading says "a rule fixed before outcomes". The rule was written after the probe,
  by an author whose sources include the guard record with its names. Public names are public,
  and SHA-256 is computable. So the author could know which current tasks the order takes first.
  What the ADR can claim is "a rule that does not use outcomes", not "fixed before" them.
- **The free parameter.** The number taken from the order is 8 minus "at least 4" shape-A tasks,
  "as many as are authored". It is fixed later, by the people who can see where the separating
  tasks fall in the order. Taking 4, 3 or 2 includes or drops a prefix at will. Including tasks
  where a native language failed is the false-pass direction for 4c (ADR-0054 amendment 3).
- This does not show a bias. It shows that the rule is not outcome-free by construction, which
  is what the revision claims. The cure is cheap: a seed nobody knows while writing it, and a
  fixed count.

## The other grounds and attacks tried

- **False-pass direction (attack 3).**
  - No reuse, and no outcome-chosen tasks: the first judge's 4c tilt is gone.
  - A naive variant that passes natively and fails in Onuri is rejected, never kept, so the
    variant bars can only err against Onuri.
  - The one open opening is count 2's free count, and it is cured there.
  - A half-measure that passes in Onuri and fails in some native language would be the
    false-pass direction. That is unlikely under the per-grade pool (an honest half-measure is
    well within 3,440×), but nothing checks it. Cure item 1 makes it the half-measure's one gate.
- **Ground 1:** no human step is treated as done; the token paste is Lumina's. No protected
  article is amended. The author did not approve its own change. **Ground 2:** no silently wrong
  result; count 1 errs against Onuri, which ADR-0054 publishes. **Ground 4:** no open veto, no
  core change. **Ground 5:** each decision now has a revert line, and following them restores
  ADR-0053 decision 3 and its proposal's set. **Ground 6:** one recommendation.
- **4b and the mini guard:** the thin-margin line (p = 2/64 at 6; 0.125 with one against) and the
  changed-reason line are correct against ADR-0010's exact sign-flip test and the public table.
- **Text (attack 4).**
  - Leak check: I compared every hidden task and directory name in `onuri-lang/harness` at
    `af7eb6c` with the ADR and the LOG line. The only matches are generic words and dates.
  - No per-task figure is given. The totals agree (45/48; Python 10/12 = 83.3%; Onuri 11/12 =
    91.7% under the steps rule). The extra cost (16 cells × USD 0.06 ≈ USD 1) is right.
  - Missing: the machine time of the variant bars. An uncapped Onuri count to 8·10^9 steps takes
    0.5–3.3 h at 0.21–1.5 µs per step. Showing 5 × `L` natively needs up to 2,500 s of CPU per
    case per language, since a grade stops at `L`. The ADR states no native method.
  - Missing: ADR-0054 decision 1 says #212 (`Map::remove` charged O(len); open) "is fixed before
    any task whose maps can be larger than the active set's (shape A)". ADR-0055 says the
    machinery applies unchanged and does not list it as a prerequisite.

## What the revision must do (cure)

1. **Half-measure.** Replace the gate with this:
   - the half-measure is graded in all four languages, and its per-language result is recorded;
   - one that fails only in Onuri goes on ADR-0054's bias list (published);
   - the only gate is the false-pass direction: a half-measure that passes in Onuri and fails in
     some native language sends the candidate back.
2. **Naive bar: keep both bars, and state what they imply.**
   - Add the worked example's conclusion. Under ADR-0054's 1000× rule and the 500 s cap, no naive
     bar that makes the naive variant fail in every language admits a structure whose naive form
     is one polynomial degree worse. That needs at least about 3,440 times the reference, and
     5 × `L` needs about 1.7·10^4.
   - So shape A's candidates have a super-polynomial naive form, a naive form at least two
     degrees worse, or a naive form linear in a `u32` value range.
   - Add a stop: if the design agent finds no such candidate for both slots, the case comes back
     to the decision agent, instead of candidates going back without end.
   - State the native method: each heavy case runs outside the grade under `RLIMIT_CPU` = 5 × `L`
     in each native language. Being killed meets the bar.
   - Add both bars' machine time to the cost: up to about 4 h natively and 0.5–3.3 h in Onuri per
     candidate.
3. **Hash rule.**
   - Order the current 8 build tasks by SHA-256 of (name ‖ the merge commit id of #243), which
     nobody knows while writing.
   - Fix the count now: exactly 4 current build tasks and exactly 4 shape-A build tasks in the
     full run. Extra shape-A tasks may be authored but do not enter it.
   - Reword the heading: "a rule that uses no outcome".
4. **Prerequisite.** List #212's fix as a prerequisite of shape-A tasks, as ADR-0054 decision 1
   requires.

## Routing

This is the second refutation of ADR-0055. Per `agents/judge/AGENT.md@af7eb6c`, the decision agent
runs an idea round and takes the most revertible option among those the two refutations leave
standing. Neither refutation is on ground 1 (bullets 2–4) or on ground 2 with a reproducer, so a
further re-check is not required before it takes effect. #243 should not merge as it stands. It
merges with the idea round's revision, which should carry cure items 1–4.

## Security

None.
