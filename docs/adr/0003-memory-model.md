# ADR-0003: Memory model: candidate A (provisional)

- **Status:** Accepted (provisional)
- **Date:** 2026-12-01
- **Decided by:** Lumina (ADR-0001 debate stop line: "Lumina decides directly")
- **Decides:** RFC-0001 (memory model)

## Context

RFC-0001 put three ownership candidates up for decision: A, references with lifetimes (the Rust model); B, parameter modes and second-class views; C, B plus reference counting per module. Its section 7 decision order needs vetoes (rule 1), agent first-try success (rule 2), litmus expressibility (rule 3) and the novelty budget (rule 4).

Two AI pilots (RFC-0001 section 10, `pilot/results/`) did not separate the candidates:
- 0 ownership errors in 30 first attempts;
- every failure (8 of 8) came from the shared capability annotation, not from any ownership rule.

The Rust baseline, which is close to full candidate A including lifetime annotations, succeeded 10 of 10 on the first try. That includes a reader that stores a view with an explicit lifetime, which is A's main stated risk.

## Decision

Candidate **A** (ownership with borrowing and lifetimes) is the memory model, provisionally. The fixed decisions of RFC-0001 section 4 stay as written.

Reasons:
- Agents did as well under A as under B and C.
- A spends no novelty budget. CONSTITUTION 3.2 allows one novel feature at a time, and stage 0's is the capability check.
- A is the most proven model at scale and is the closest to what agents have seen in training.

## Conditions

- **Provisional until IR v1.** It is reopened if L2 litmus programs (stage-0 tracking, stage-1 work) show a hard-constraint failure under A. The first places to look are borrows across `await` (S2, S3) and zero-copy views across `await` (N2).
- **Async.** The async RFC must handle borrows across `await`. A handle-based buffer view (`BufView`, RFC-0001 section 8) may come in as a standard-library type without reopening this ADR.
- **Rule 1 (vetoes).** Core-domain reviews of candidate A are recorded below. An unresolved veto would block graduation criterion 1 of ADR-0001.
- **Frontend.** The v0 frontend keeps B and C as recorded experiments. New language work targets A only.

## Consequences

- RFC-0001 status: Decided (A, provisional).
- `spec/syntax-v0.md` section 6 keeps all three candidates for the record; new examples and litmus programs are written for A.
- Next stage-0 work: the capability annotation usability (the cause of every pilot failure), the remaining graduation criteria (capability rejections per domain, the benchmark), and L2 litmus programs under A.

## Core-domain review

(Recorded below as the reviews come in.)

## References

- RFC-0001 sections 4, 5, 7, 10
- `pilot/results/2026-12-01/`, `pilot/results/2026-12-01-pilot2/`
- ADR-0001 graduation criterion 1 and stop lines
