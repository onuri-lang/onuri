# ADR-0014: Interim C callback addresses for stage 2

- **Status:** Accepted
- **Date:** 2026-12-02
- **Decided by:** agents under ADR-0007 principle 6. The coordinator decided the resolutions of the review, after core-domain review and one adversarial soundness pass (RFC-0014 §8).
- **Decides:** RFC-0014
- **Required by:** CONSTITUTION 6.2 (core changes go through an RFC)

## Context

ADR-0010 criterion 1b needs an Onuri `.so` that fills NativeActivity's C callback table. v0 has no function pointers, no `#[layout(c)]` and no raw-pointer dereference. RFC-0011, which designs them, is blocked at the soundness stop line and waits for Lumina. RFC-0014 proposes the smallest interim binding.

Review (RFC-0014 §8): five fresh domain reviewers and one adversarial soundness reviewer.
- Android cast a conditional veto on A4. AI/GPU cast a conditional veto on G1/G2. Embedded and server cast no veto. Web had no objection.
- Security vetoed one hole: an extern call with only integer arguments was safe, so safe code could hand C a forged code address or handle.
- Every condition is met in the RFC text and in PR #104. The coordinator decided the resolutions, and added requirements from the code review of PR #104.
- A later adversarial re-review of PR #104 approved with one must-fix: a pointer-sized export result could reach C from safe code. It is fixed by decision 2.

Nothing here is hard to reverse. It is meant to be removed when RFC-0011 is decided, it has one user (the L1 litmus), and no stored data depends on it. Principle 6 lets agents decide it.

## Decision

### 1. `func.addr` / `export_addr` (RFC-0014 §3.1)

IR `func.addr @f : u64` of an exported function only (verifier rule), with the safe built-in `export_addr(f)` as its source form. It is a prune edge. `cg-a64` lowers it to a PC-relative `ADR`. Every other backend rejects it, as does `cap(gpu)`. The interpreter gives exact, scattered tokens.

To revert: delete the instruction, the built-in and their tests. The L1 litmus then has no callback table, and 1b waits for RFC-0011.

### 2. C libraries (RFC-0014 §3.2)

`front::compile_library` marks the IR `c_library`. In such a module, every extern call and every `Volatile` read and write must be inside `unsafe`. So must every pointer-sized result (64-bit integer or raw pointer) that an export returns to C (re-review of PR #104, experiment G, option (a)). `lower_so` requires the mark. The mark is not in the IR text format, so a parsed module fails closed. Because the host may call back into any export during an extern call, the global-loan rules (#100) treat an extern call in a C library as touching every global that any export or `export_addr` target touches. Other modules are unaffected: Web, embedded E7, server.

**Amendment (2026-12-03, PR #109):** the sentence "Other modules are unaffected" no longer holds for re-entry: it is superseded by ADR-0012 B3 (RFC-0012 §4.7.3) as implemented in PR #109, where every export and `export_addr` target is an enterable root on every target and a borrow of a global across a foreign-reaching call is `foreign_call_under_global_borrow` in every module (a Web host can re-enter an export during an import, too); the C-library rule above is that one mechanism. The `unsafe` and `Volatile` rules still apply to C libraries only. To revert: restrict the enterable roots in `global_touches` to C libraries (`c_library()`), which reopens re-entry through Web and other hosts and needs its own ADR naming why that is sound.

To revert: drop the mark and the two checks. This is not recommended while `lower_so` exists, because the security veto would reopen.

### 3. C memory in `lower_so` (RFC-0014 §3.2)

Only in a shared library, `inttoptr` to a volatile integer pointer and `volatile.load`/`volatile.store` through it are one access of the integer's width. A plain access through a volatile pointer is rejected. Executables still reject `inttoptr` and `volatile.*`. The interpreter's store hook carries the width (`Host::mmio_store`, which defaults to `mmio_write`).

To revert: make `lower_so` reject them again, as executables do.

### 4. Replacement by RFC-0011

When RFC-0011 is decided, its ADR removes decisions 1–3 and migrates the litmus as RFC-0014 §5 describes. Embedded (E3) and AI/GPU (G1) review its `fnptr` then.

To revert: not applicable. This records an intent.

## Consequences

- Criteria 1b, 1d and 1e can be built and checked on a64-sim now (PR #104). The arm64 CI job adds a real `dlopen`.
- A1 has an implementation. A4 is checked on both runs, including access to freed C memory.
- This does not count toward L2 or A7.

## Dissent

Embedded and AI/GPU preferred option (a): keep v0's rule for `Volatile` access. Android, server and security preferred (b). Option (b), scoped to C libraries, satisfies both groups' stated conditions: embedded's E7 and the GPU code are untouched. No reviewer asked for anything that remains open.
