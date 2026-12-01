# ADR-0005: Core-language and async RFC decisions

- **Status:** Accepted
- **Date:** 2026-12-01
- **Decided by:** Lumina ("추천대로", as recommended)
- **Decides:** RFC-0003, 0005, 0006, 0007, 0008, 0009

## Context

The four core domains reviewed six draft RFCs for the core-language and server tracks of stage 1 (ADR-0004). None of them vetoed. Their conditions are written into each RFC: the "Debate record" section, plus round-2 revisions in PRs #43 and #48. Each RFC ended with a recommendation that awaited Lumina's decision.

## Decision

All recommendations are accepted, with the conditions recorded in each RFC.

| RFC | Decision |
|---|---|
| 0003 Async | **Candidate a2**, chosen over b. Rust-style stackless futures that the frontend lowers to state machines, with no self-borrows across `await` (use pool slots or `BufView`). It spends no novelty budget. Decisions 8–16 hold: generation-checked wakers, a bounded executor step, closed `call_indirect` sets, rejection under `gpu`, `cap(nonblocking)`, cancellation at every `await` with two-phase graceful cancel, no safe `forget` of resources, and a minimal `BufView`. |
| 0005 Error handling | **P1 + C3 + K1.** `Result` with postfix `?`, conversion through `#[from]`, an unused `Result` is a compile error (S4), and panic is `trap` with no unwinding. |
| 0006 Text | **N1 + X1 + L2.** `str` and bytes are separate types; slicing is by byte offset with a boundary trap; text has no bare `len()`. Includes the no_heap boundary APIs for UTF-16, Modified UTF-8 and `CStr`. |
| 0007 Collections and allocators | **A1 + F3 + R2 + G-b.** `Vec` and `Map` store their allocator; allocation failure traps, with `try_*` variants; a heap type cannot even be named under `no_heap`/`gpu`; only std declares generic types (monomorphized); `Map` is seeded by default (`new_unseeded` exists). |
| 0008 Modules | **F1 + I1 + V1 + U2 + P1.** A file is a module; imports use absolute paths; items are private by default; modules are checked separately against interfaces; packages have no manifest. Adds `#[export("sym")]` with no mangling. One panic strategy per image. |
| 0009 Iteration | **P2 + C2.** `for` works only over a closed list of std types; compound assignment including the wrapping forms; guaranteed bounds-check elision for ranges and views. |

For each RFC, the items under "Open for decision" that the domains agreed on take the agreed answer. The remaining open items are settled in the implementing PR toward the more conservative option, and that PR records the choice in the RFC.

## Consequences

- The core lane implements RFC-0009, 0005, 0006, 0007 and 0008. The server lane implements RFC-0003 and the server L2.
- Each implementation PR passes the conformance tests its RFC lists, plus an independent review.
- RFC statuses move to "Decided (ADR-0005)".
