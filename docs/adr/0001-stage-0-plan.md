# ADR-0001: Stage 0 plan, budget and stop lines

- **Status:** Accepted
- **Date:** 2026-11-30
- **Required by:** CONSTITUTION 3.3

## Context

Constitution 3.3 requires every stage to have a resource budget, graduation criteria and stop lines before it starts. Stage 0 has no domain backend: it builds the minimal core, the IR reference interpreter, and the AI success-rate benchmark.

The project has no money budget. The only resource is one Claude Max (20x) subscription. Agents run through Claude Code on that subscription, not through paid API keys.

## Decision

### Scope

| Track | Owner | Deliverable |
|---|---|---|
| Core | `core-runtime`, `core-language` | Memory model ADR; IR spec v0; minimal core semantics (integers, functions, structs, control flow, errors) |
| Interpreter | builder (Rust, see ADR-0002) | IR reference interpreter that runs the 4 core litmus programs |
| Feature | `core-language` | Target capability check (the one novel feature of stage 0, CONSTITUTION 3.2) |
| Measurement | measurement agent | 20 fixed benchmark tasks + 10 hidden tasks; first-try success harness for Onuri vs Python, TypeScript, Rust |

Core domains review every core RFC (embedded, server, Android, AI/GPU). Advisory groups review the memory model RFC only.

### Budget

| Item | Value |
|---|---|
| Deadline | None |
| Human effort | Not fixed. Lumina reviews and decides when available |
| Money | USD 0. No paid API, no paid services |
| Compute | One Claude Max (20x) subscription; its session and weekly usage limits are the budget |
| Parallel agents | Max 3 at once (keeps one session window from being burned by parallel work). **Amended 2026-12-01 by Lumina:** no fixed cap during the rest of stage 0; limits will be set again when per-domain backend work starts |
| CI | GitHub Actions on public repositories (free minutes); self-hosted runner on Lumina's machine when needed |

### Graduation criteria (all required)

1. Memory model ADR accepted with no unresolved core-domain veto.
2. Interpreter runs the L1 litmus program of each of the 4 core domains (`domains/*/VALUES.md`) and meets its stage-0 pass criteria, checked by tests. L2 programs are tracked but not required.
3. Target capability check rejects at least one program per core domain that violates its declared capability (e.g. heap allocation in embedded code), and accepts the 4 litmus programs.
4. Benchmark measured: 20 tasks × 4 languages × 3 runs, results recorded in the repository.

### Stop lines (measured in work, not calendar time)

| Signal | Threshold | Action |
|---|---|---|
| Usage | Weekly limit reached before the week is half over, 2 weeks in a row | Drop to 1 parallel agent; review which track burns the most |
| Interpreter | 15 agent work sessions and fewer than 2 litmus programs run | Cut scope: move AI/GPU litmus to stage 1 |
| Any track | 30 agent work sessions with no graduation criterion met | Stop; new ADR to cut scope or re-plan |
| Debate | Memory model RFC not decided after 3 rounds | Lumina decides directly |
| Core hypothesis | Onuri first-try success rate more than 20 points below the worst of Python/TS/Rust | No stage 1 until a design review ADR explains why and what changes |
| Harness | An agent hits `needs-human` 3 times in one week | Review that agent's AGENT.md before continuing |

A "work session" is one agent run on one issue, as logged in its PROGRESS.md.

## Consequences

- Stage 1 cannot start until all graduation criteria are met (CONSTITUTION 3.1).
- The stage 1 domain is chosen after stage 0 results, not now.
- Repositories are public so CI is free. This also means work is visible from day one.
- Any agent run in CI must authenticate with the subscription, not an API key. If that is not possible, CI runs tests only and agents run locally.
- The benchmark measures a very small language. A low score at stage 0 is a signal, not a verdict on the full design.

## Dissent

None recorded yet.

## References

- CONSTITUTION 3.1–3.4, 5.1–5.2
- Design note section 13 (staged growth), section 9 (litmus programs)
- Court trial 2026-11-30 (conditions for acquittal 1 and 3)
