# Decisions log

The decision agent's decisions, one line each (ADR-0044 decision 6). Nothing here is pushed to anyone: it is read when Lumina asks how much is done. Newest first.

Lumina can revert any line; each ADR has a "To revert" section.

## Waiting on Lumina's hand

Only what a human must physically do (ADR-0044 decision 5). A closed list; an empty list means nothing waits.

- None recorded yet.

## Readings for Lumina to confirm or revert

Readings of her words that a decision rests on. Each stands until she reverts it; nothing here is pushed to her. Her word to any agent is enough to revert one (CONSTITUTION 6.7).

1. "The decision agent is simply me" (answer 7) covers CI and amending the constitution. The coordinator's reading (ADR-0044, RFC-0017 §2.1).
2. "Almost the same authority" (answer 4) leaves the agent's own bounds (CONSTITUTION 6.6, 6.7, 7.3, 7.4, Article 9) with her. The decision agent's reading (ADR-0044, RFC-0017 §3.1).
3. Any agent may write CI changes; a reviewer and the decision agent approve (CONSTITUTION 7.4; RFC-0017 §2.1, third reading of answer 7).
4. The decision agent may amend the rest of the constitution, and may overrule a core-domain veto and a security objection that has no reproducer, never for cost (CONSTITUTION 6.7).

## Decisions

| Date | Decision | ADR | PR |
|---|---|---|---|
| 2026-12-07 | Constitution v0.3: one decision agent stands for Lumina; CI, `CODEOWNERS` and security settings by two approvals; the decision procedure, the closed list for Lumina, this log | [ADR-0044](../adr/0044-decision-agent.md), [RFC-0017](../../rfcs/0017-decision-agent.md) | (this pull request) |
