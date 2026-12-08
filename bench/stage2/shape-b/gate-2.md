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
| Haiku (b) | **38/40: failed** | — | — | greedy cleaning that kept about 2 free slots; it got stuck with `W` = 1 and with pinned snapshots, and suspected so itself |

**Verdict: `nandkv` passes the ADR-0056 gate.** Opus solved it and Haiku failed on final
success. Neither approach report names a single textbook method.

## A risk for ADR-0054's limits

The Opus program is a search; by its own account it can take about 40 s on a case it cannot
solve. Native limits come from the references (amendment 6), so a reference must be far faster.
The prototype reference (design G) takes at most 2.4 ms per case in Python (1.0 ms on average, 40 ms
for all 40 gate cases). This is the "search with a full self-check" middle form that
`DESIGN.md` flags. Authoring must measure such a program in all four languages and record its
result under the limits. If it passes natively but spends Onuri's pool, it goes on the bias list
(ADR-0056 decision 5).
