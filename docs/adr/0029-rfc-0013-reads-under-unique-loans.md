# ADR-0029: RFC-0013: a read never conflicts with a live loan (R4, a41 class)

- **Status:** Accepted
- **Date:** 2026-12-04
- **Decided by:** the core-lane author of RFC-0013's R4 items under ADR-0007 principles 3 and 6 (agent); reported after the fact (ADR-0017)
- **Applies to:** RFC-0013 §5.5 (the conflict table) and §14.4; ADR-0023 decision 5 (its first bullet, for reads); syntax-v0 §6's reference rule as the IR check applies it from M3
- **Required by:** RFC-0013 R4 and §10 M1's exit: `interp/tests/borrowck/shadow/a41_read_under_written_mut_view.onu` (borrow fuzzer seed 9130325) was accepted by the old checker, rejected by the IR check, and runs clean

## Context

§5.5 made a read by another pointer conflict with a live unique loan, as Rust's exclusivity does. ADR-0023 decision 5 narrowed this to a unique loan that has been written through and is kept live by something that may write. `a41` reads `G` (`rd(sel(&G))`) while a `&mut` view of `G` that has been written through is used again later. The old checker accepts it, but only by accident: its block value `{ let q3 = 2u32; s2 }` loses that `s4` is a `&mut` borrow, and it then treats `s4` as shared (reads allowed, changes rejected). The same reduction works on locals (`let s4 = { let q = 1u32; s2 }; s4[0] = 9; let x = a[1]; s4[1] = x;`). The plain forms (`let s = &mut a[0..2]; s[0] = 3; let x = a[1]; s[1] = x;`) are rejected by the old checker under syntax-v0 §6 ("while a `&mut` to a place is live, no other reference to it is used"). R4 forbids rejecting a program stage 1 accepts unless a run shows it unsafe (§10), and none does. So the question was: is a read under an active unique loan ever unsafe, and where exactly is the boundary?

## Decision

In the IR check, a **read** through another pointer never conflicts with a live loan, shared or unique, active or reserved. This covers a `load`, the source of `copy.bytes`, a shared (deep-read) call argument, forming a shared loan (`borrow.shared`), and a callee's reads of a global by name at a call (§7.1). What still conflicts is unchanged:

- a **write** (a store, a free, a move, a unique or by-value call argument, forming a unique loan, a callee's write of a global by name) conflicts with every live loan whose paths overlap, shared or unique, unless the loan is in the access's origin (§5.5);
- an **atomic** access may write, so it keeps the old read row (it conflicts with an active unique loan kept live by something that may write; ADR-0023 decision 5). This holds **across calls** too (review of this ADR's PR, B1): a summary records atomic accesses apart from reads, as globals a function may access atomically by name (`atomics`) and parameters it may access atomically through (`atomics_through`, directly or through a callee). At a call, a shared argument bound to such a parameter, and each such global, is checked as an atomic access. Without this, `popp(&q)` (a `Ring` popped through `&Ring`) under a written `let r = &mut q;` that is used later passed as a read, and the debug checks showed a write through a shared view;
- the **arguments of one call** still act at the same time: a shared and a unique argument that overlap conflict (§5.5, "Within one call");
- **rule B across a call** stays: a callee that reads a global by name while it holds a unique argument that reaches the global is a conflict (ADR-0023 decision 4; `a38`–`a40`), because inside the callee the parameter and the global are separate roots and nothing there sees the alias;
- the move rule (E0505), the loans stored under one value, the escape rules and every rule of §8.3.2 are untouched.

## Why it is sound

A read does not change memory, so it cannot invalidate what a live loan points to. Its result is either a plain value, a snapshot of the current memory with no origin (§5.3), or a pointer, which is itself a loan with the read's paths. If that pointer is still live when the unique loan writes, frees, moves, passes itself as a unique argument or is cleared through, that later action is a write against a live shared loan, which §5.5 rejects. So every way a read under a unique loan could lead to a stale or freed access is caught at the write. Within one function the check sees both the read and the write; across a call, the callee cannot see its caller's loans, and that is why rule B keeps "read by name under a unique argument" (decision above). Lengths are numbers: an index is checked against the length at the access, and the only elided bounds checks (RFC-0009 4.4) are over a local array or a view, whose length a `&mut` view cannot change. Backends derive no aliasing facts from `&mut` (§8.5), so nothing relies on the exclusivity Rust has.

Tests (`interp/tests/borrowck/shadow/`): accepted and clean under the debug checks with the old checker off: `a41`, `a42` (a read of `G` between two writes through a `&mut` view), `a49` (the same on a local array), `a52` (`G.len()` under `&mut G`, then `truncate`; the later index traps on the current length). Still rejected: `a56`–`a58` and `a60` (a callee's atomic access through a shared parameter, two calls deep, or of a global by name, under a written `&mut` used later; `a59` is their accepted control), `a43` (a view of `G` formed by the read is in use across a write through the `&mut` view), `a44` (the same across a unique argument), `a45` and `a51` (a view read under `&mut G` / `&mut v` in use after `clear`), `a46` (a shared and a `&mut` view of `G` as arguments of one call), `a47` (a callee that changes `G` by name under the live view), `a48` (the view stored in a holder, in use after the write), and `a38`–`a40` (rule B).

## Consequences

- R4: `a41` is accepted, and the old-accepts / IR-rejects count of the borrow fuzzer for this class is 0. On the corpora, no other verdict changes; `a42`, `a49` and `a52` are `old-rejects-new-accepts` (`precision`) entries in `disagree.txt`.
- From M3, when the IR check decides alone, syntax-v0 §6's reference rule reads: while a `&mut` is live, nothing else changes the place, and nothing borrowed from it is in use when it changes. Plain reads under a live `&mut` compile. This is the second place (after ADR-0023 decision 5) where Onuri's rule is weaker than Rust's exclusivity; it adds no feature (R10) and stays memory safe. A backend that wants `noalias` for `&mut` needs a later RFC, as §8.5 already says.
- Evaluation order matters more for such reads: their value depends on whether they run before or after a write through the `&mut`. Lowering must follow syntax-v0 §6's order, which §11.6 already makes an M3 blocker for every program (the `order` entries of `disagree.txt`), not only for these. `temporaries.rs::reads_through_a_reference_before_a_temporary_come_first` had pinned the IR check's rejection of a read after a write through the reference (`*ra = 5; a + peek(&mkm(ra))`, which the old lowering ran as 30 instead of 20); it now runs both such programs with the old checker off and checks §6's values (20, and 12 then 11).

## Revert

Restore the read row of §5.5 as ADR-0023 decision 5 left it (the atomic summaries may stay; they are only stricter): in `loans::Fa::conflict`, treat `Acc::Read` as `Acc::Atomic` is treated now (a conflict with an active unique loan that something which may write keeps live). `a41` is then rejected by the IR check while the old checker accepts it, which blocks M3 under R4 unless a run shows it unsafe; `a42`, `a49` and `a52` flip to `reject` and leave `disagree.txt`.

Dissent: none recorded.
