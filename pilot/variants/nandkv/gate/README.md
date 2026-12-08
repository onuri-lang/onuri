# `nandkv`: the gate's programs (ADR-0056 decision 2; amendment 2 item 1)

**These are not references.** They are the programs the cold solvers wrote in the gate, kept as
they were graded, so that their times and steps under the limits can be measured and recorded
(amendment 2 item 1: "the two gate programs are kept under `pilot/variants/nandkv/gate/`, and
their real times on the graded cases are recorded"). Unlike the other variants here, each is a
whole program, not files put over the reference: `measure.py grade nandkv gate/<round>-<solver>
<lang>` runs it alone.

| Directory | What it is |
|---|---|
| `round2-opus/python/` | gate round 2, Opus (a): a beam search over copy-then-erase plans with retries; 40/40 on gate 2's cases (`bench/stage2/shape-b/gate-2.md`) |
| `round2-opus/a/` | its faithful Onuri port, made before the re-gate to set the scale (`bench/stage2/shape-b/nandkv-rescale.md` section 1) |
| `round2-haiku/python/` | gate round 2, Haiku (b): greedy cleaning; 38/40, failed |
| `round3-opus/python/` | the re-gate (amendment 2 item 3), Opus: a depth-first search over chip actions with a dead-end memo, restarts with a growing node limit and random jitter, and an 80 s CPU cap |
| `round3-opus/a/` | its faithful Onuri port (amendment 2, "a later breach"): same modules, functions and order of operations; Python's `random.Random` ported exactly (MT19937); the 80 s cap left out (the interpreter has no clock) |
| `round3-haiku/python/` | the re-gate, Haiku |

Since the review of #268 (ADR-0056 decision 5), every program is in all four languages:
`<program>/{python,rust,ts,a}/`. The Rust, TypeScript and the Haiku programs' Onuri versions are
faithful ports, made the same way. All ports give the Python programs' outputs word for word on the 26 graded cases and on 300
more seeded inputs. Their steps and the programs' times are in
`bench/stage2/shape-b/nandkv/RECORD.md`.
