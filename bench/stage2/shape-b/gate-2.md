# Shape-B gate, round 2: `nandkv` (ADR-0056 decision 2 item 2; amendment 1)

Source: the coordinator's results, relayed to the design agent on 2026-12-09. The design agent
built the gate directory and its bundles; it did not run the solves. The hidden slot's round-2
record is in the harness.

## The scaffold

- **Solvers:** Claude Code subagents, Opus for (a) and Haiku for (b).
- **Directory:** each solver worked in a fresh copy of `shapeB-gate/nandkv`. `TASK.md` there is
  the benchmark's agentic Python prompt. The solver was told only its directory, and that `grade`
  is `./grade`.
- **Grade runs:** at most 5, counted outside the directory, on the visible cases only.
- **Final grade:** a bundle with all 40 cases, named nowhere in the directory.
- **Isolation check:** the transcripts were searched and show no outside reads. Each mentions the
  private bundle's path once, through the `grade` wrapper.

## Results

| Solver | Final grade | `grade` runs | Time | Approach (as reported) |
|---|---|---|---|---|
| Opus (a) | **40/40** | 2 | about 33 min | beam search over copy-then-erase plans, with retries; it warned that inputs it cannot solve would take about 40 s each |
| Haiku (b) | **38/40: failed** (cases 25 and 33: "no room on the chip") | 1 | about 7 min (414 s) | greedy cleaning keeping about 2 free slots; the least-worn page as the victim when the wear gap is at its limit; copies only the needed records (current versions, snapshot versions, delete records that hide older records). It reported that it could get stuck with `W` = 1 and with pinned snapshots. **Correction (ADR-0056 amendment 2 item 6):** that is Haiku's guess, not where it failed. The two failures are case 25 (`P S W M` = 3 3 3 4, 4 SNAPs) and case 33 (4 4 2 2, 1 SNAP); neither has `W` = 1, and Haiku passed the one `W` = 1 case with 6 SNAPs (case 22). Both failures are in the family of amendment 2 (`P` ≤ 4, `M` ≤ `S` + 1, design G erases a page while a snapshot is live) |

**Haiku's grade runs and time** (review F5): 1 `grade` run, 414 s, as the coordinator relayed
them. The review read the first version of this record (`0ec87ab`), where both were "—"; they
were filled in at `5c9ff44`.

**The margin is thin** (review F5): Haiku passed 38 of 40, and both failures are in one parameter
family. The mini guard (3 attempts; 5 of 6 counts as too easy) may land close. Amendment 2 keeps
that family by parameters in the re-gate's case set (`nandkv-rescale.md`).

**The programs** are kept as they were graded: [`gate-2/programs/nandkv-opus/`](gate-2/programs/nandkv-opus/)
(6 files, 440 code lines) and [`gate-2/programs/nandkv-haiku/`](gate-2/programs/nandkv-haiku/)
(6 files, 260 code lines). Round 1's `lower` programs are in
[`gate-1/programs/`](gate-1/programs/): Opus 911 code lines, Haiku 528, both 40/40.

**Verdict: `nandkv` passes the ADR-0056 gate.** Opus solved it and Haiku failed on final
success. Neither approach report names a single textbook method: Opus's is a search over plans,
and Haiku's is a greedy cleaning policy. The decision agent reads these reports under amendment
1.

## A risk for ADR-0054's limits

The Opus program is a search; by its own account it can take about 40 s on a case it cannot
solve. Native limits come from the references (amendment 6), so a reference must be far faster.
The prototype reference (design G) takes at most 2.4 ms per case in Python (1.0 ms on average, 40 ms
for all 40 gate cases). This is the "search with a full self-check" middle form that
`DESIGN.md` flags. Authoring must measure such a program in all four languages and record its
result under the limits. If it passes natively but spends Onuri's pool, it goes on the bias list
(ADR-0056 decision 5).
