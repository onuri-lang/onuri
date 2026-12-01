# RFC-0001: Memory model

- **Status:** Decided: candidate A, provisional (ADR-0003, 2026-12-01)
- **Author:** `core-runtime` (drafted for Lumina)
- **Reviewers:** core domains (embedded, server, Android, AI/GPU) with veto; advisory domains with opinion: network (N1–N6) and the other advisory groups once defined (major decision, CONSTITUTION 6.3)
- **Decides:** how memory is owned, freed, shared, and accessed concurrently

## 1. Summary

This RFC fixes the parts of the memory model that every core domain already agrees on (section 4), and puts three candidates for ownership and lifetime up for debate (section 5). Tracing GC is excluded up front (section 6).

## 2. Motivation

The memory model is the decision that is hardest to change later and that affects every domain (design note section 9). Each core domain's `VALUES.md` already contains hard constraints that rule options in or out. This RFC turns them into concrete candidates that can be tested on the IR reference interpreter.

## 3. Requirements from core domains

| Requirement | Source constraints |
|---|---|
| Programs that never allocate need no allocator and no GC | E1, A6, G1 |
| Every allocation is visible in source | E2, G1 |
| Stack and static memory can be bounded | E3 |
| No pauses the programmer cannot bound | E5, A2, S6 |
| Resources are released deterministically at scope end | S5, A4 |
| Safe code has no use-after-free, out-of-bounds or data races | S1 |
| Shared state between threads/interrupts is checked | E8, A7, S1 |
| Volatile device access, exact layout | E7, E10, G5 |
| Address spaces in reference types on GPU | G2 |
| Atomics with device scopes | G7 |

Advisory (no veto, recorded as dissent): zero-copy buffer views through a handler and across one `await` (N1, N2), allocation-free buffer pools (N3), explicit byte order (N5).

Plus two project rules: the novelty budget (CONSTITUTION 4.2) and AI-first authorship (CONSTITUTION 4.4). An ownership model that agents get wrong on the first try fails the core hypothesis (ADR-0001 stop line).

## 4. Fixed decisions (not up for debate)

These follow directly from section 3 and are proven designs. Reviewers may challenge them only with a hard-constraint violation.

1. **Scope-based destruction.** Every owned value is destroyed exactly once, at a point the compiler knows statically (end of scope or move). Destructors release resources. *(S5, A4)*
2. **Explicit allocation.** Heap allocation happens only through standard-library types that take an allocator (default allocator available). No language construct allocates implicitly. *(E1, E2)*
3. **Capabilities gate memory features.** `no_heap` rejects allocating types; `gpu` additionally rejects recursion, unwinding and dynamic dispatch. *(E1–E3, G1)* — this is stage 0's novel feature (ADR-0001).
4. **No null.** Absence is an `Option`-style type.
5. **Bounds-checked access by default.** Unchecked access only inside `unsafe`.
6. **`unsafe` boundary.** Raw pointers, unchecked access, FFI calls and volatile MMIO live behind `unsafe` blocks, kept small. *(E7, A1)*
7. **Data-race freedom in safe code.** Types carry thread-safety properties (send to another thread / share between threads), checked by the compiler. Interrupt handlers count as another thread. *(S1, E8, A7)*
8. **Atomics follow the C++11 / Rust model:** `relaxed`, `acquire`, `release`, `acq_rel`, `seq_cst`, plus a **scope** parameter (`workgroup`, `device`, `system`). *(G7)*
9. **Volatile is a type, not a qualifier on arbitrary accesses.** `Volatile<T>` reads and writes are never reordered, merged or removed. *(E7)*
10. **Layout control.** Default layout is unspecified; `layout(C)` / `layout(packed)` / explicit bit fields fix it exactly. *(E10, G5)*
11. **GPU references carry an address space** (`global`, `shared`, `private`) in their type. *(G2)*

## 5. Candidates for ownership and lifetime

All three satisfy section 4. They differ in how references work.

### Candidate A — Ownership with borrowing and lifetimes (Rust model)

- Values have one owner; moves transfer ownership.
- References (`&T`, `&mut T`) can be stored in structs and returned, with lifetimes checked by the compiler (inferred in most cases, annotated when ambiguous).
- Aliasing XOR mutability.
- Shared ownership through library types (`Rc`, `Arc`).

**Strengths:** proven at scale; zero-cost; meets every constraint; agents have seen a lot of Rust in training data.
**Risks:** lifetime errors are the most common failure for humans and agents writing Rust; borrows across `await` points are complex (S2, S3).

### Candidate B — Mutable value semantics, second-class references

- Values have one owner; moves transfer ownership (same as A).
- References exist **only as function parameters and local projections** (`let`, `inout`, `sink` parameter modes). They cannot be stored in structs or returned. No lifetime annotations exist in the language.
- Long-lived sharing uses explicit handles: `Rc`/`Arc`, or arenas with index handles.
- Zero-copy views (e.g. a slice into a receive buffer) are allowed as projections within a call.

**Strengths:** no lifetime annotations; far fewer error kinds for agents; borrows never cross `await` by construction; meets every constraint.
**Risks:** less proven at scale (Swift's `inout`/noncopyable types and Hylo are the closest precedents) → may spend novelty budget; patterns that store references (parsers keeping slices, graphs, self-referential structs) must be rewritten with indices or handles; zero-copy that outlives one call is harder.

### Candidate C — Ownership by default, opt-in automatic reference counting per module

- Same ownership core as B (no stored references).
- A module may declare `memory: rc`; inside it, class-like types are automatically reference-counted and freely shareable, with cycles handled by weak references.
- `no_heap` and `gpu` modules cannot declare `rc`. The compiler checks boundaries between `rc` and non-`rc` modules.
- This is the design note's "per-module memory model" feature candidate.

**Strengths:** easiest app/UI code; matches Swift/Kotlin habits for Android and server developers.
**Risks:** two dialects in one language; refcount traffic is hidden work (tension with E2/E5 outside `no_heap`); atomic refcounts cost on servers; cycles leak if weak references are missed; boundary checking is a second novel feature (CONSTITUTION 3.2 allows one at a time).

### Author's expectations (to be confirmed by litmus results, not by argument)

| | A | B | C |
|---|---|---|---|
| Hard constraints (all domains) | expected pass | expected pass | pass only inside `no_heap`/`gpu`; E5/S6/A2 need measurement in `rc` modules |
| Zero-copy parsing (server L1, network L1/N1) | natural | within one call only | within one call only |
| Zero-copy view across `await` (network N2) | hard | not allowed — needs a handle-based buffer view | not allowed — needs a handle-based buffer view |
| Async with borrows (server L2) | hard | natural | natural |
| Lifecycle callbacks (Android L1) | moderate | natural with handles | most natural |
| Novelty budget | 0 new | likely 1 | 1–2 new |
| Agent first-try success | unknown — measure | unknown — measure | unknown — measure |

## 6. Excluded up front: tracing garbage collection

A tracing GC as the default or as an opt-in mode is excluded. It conflicts with E1 and E5 (embedded), and A2 (UI pause budget) can only be met by a concurrent low-pause collector, which is a large runtime in conflict with A6 and the zero-dependency goal. It can be reopened only by a new RFC that shows passing results for E1, E5, A2 and A6.

## 7. How this RFC is decided

1. `core-runtime` implements each candidate's checks in an interpreter branch (`rfc-0001/a`, `/b`, `/c`).
2. Each core expert writes its L1 and L2 litmus programs in each candidate and runs them (EXPERT-BASE "How to work a debate round").
3. The measurement agent runs a **pilot of 5 benchmark tasks** per candidate: agents write the program from a task description and the candidate's spec only; record first-try compile success and test pass rate. Same 5 tasks in Rust as a reference.
4. Independent opinions → one rebuttal round → moderator summary → Lumina decides (ADR-0001: decided within 3 rounds or Lumina decides directly).

**Decision order:**
1. Any candidate with an unresolved hard-constraint veto is out.
2. Among the rest: higher agent first-try success wins, unless the gap is under 10 points.
3. Then: fewer litmus programs that are not expressible.
4. Then: smaller novelty-budget spend.

## 8. Open questions

- **Interior mutability:** which cell types exist in safe code, and how they interact with thread-safety properties.
- **Arenas:** standard-library arena + index handle type in 1.0? (Needed by B and C for graph-like data.)
- **Async:** the async model is a separate RFC, but this RFC must not make it impossible. Server and Android experts should test one `await` in L2.
- **Panics in destructors:** abort, or defined behavior?
- **Escape hatch for stored references in B/C:** allow `unsafe` raw views, or nothing?
- **Buffer views in B/C (network N1, N2):** a standard `BufView` handle (buffer handle + range, refcounted or pool-owned) could give zero-copy across calls and `await` without stored references. Should it be part of this RFC or the standard library?

## 9. References

- `domains/embedded/VALUES.md` E1–E10 · `domains/network/VALUES.md` N1–N6 (advisory) · `domains/server/VALUES.md` S1–S8 · `domains/android/VALUES.md` A1–A7 · `domains/ai-gpu/VALUES.md` G1–G7
- CONSTITUTION 3.2, 4.2, 4.4, 6.3–6.4
- ADR-0001 (stage 0 graduation criteria and stop lines)
- Prior art (for `ref/` and `history`): Rust ownership and Rustonomicon; Swift ownership manifesto, `inout` and noncopyable types; Hylo (Val) mutable value semantics; C++11 memory model; Vulkan/SPIR-V memory model scopes; CUDA memory model

## 10. Pilot results

Run 1 (2026-12-01, `pilot/results/2026-12-01/`). First-try success: **A 4/5, B 4/5, C 2/5, Rust 5/5**. Every task was solved within one retry under every candidate.

- **First-try failures.** All five failures had one cause: `#[cap(no_heap)]` on `main` conflicted with extern declarations written without it.
  - The spec shows the correct form, so these are real failures of the shared capability rule.
  - They are not ownership failures: they hit C three times and A and B once each (n = 1 per cell).
  - No submission hit an ownership, borrow or view error.
- **Rule 2 (first-try success).**
  - On the raw data, C is 40 points behind A and B.
  - With the capability failures set aside, A = B = C = 5/5. Section 7 does not provide for that adjustment; that is for the decision-maker.
  - With 5 tasks, one task is 20 points.
- **Ceiling effect.** The tasks do not separate the candidates on ownership. A second pilot needs tasks where ownership matters: stored views into buffers, shared or graph data, returned references, resources passed through several owners.

Run 2 (2026-12-01, `pilot/results/2026-12-01-pilot2/`): five tasks where the ownership models differ, with the v0 frontend extended so each candidate can use its own idiom (PRs #20–#23). First-try success: **A 4/5, B 5/5, C 3/5, Rust 5/5**. Every task was solved within one retry.

- **Failures.** All three failures had the same cause as in run 1 (`#[cap(no_heap)]` on `main` with externs declared without it). No attempt in either run hit an ownership, borrow, move or view error: 0 of 30 first attempts, 0 of 38 attempts.
- **Idioms.** By hand review, each candidate used its own idiom:
  - A returned views and stored one in a reader.
  - B and C gave back positions.
  - C shared class objects for `budget`.
- **Confound left in.** All 8 failures in both runs are the capability annotation. Run 1 had recommended fixing the task texts that provoke it, and that fix was not applied before run 2.
- **Rule 1 (vetoes)** has not been run.
- **Rule 2.**
  - Raw data, run 2: B 100, A 80, C 60. Run 1: A = B = 80, C 40. Pooled (the record's choice; section 7 describes one pilot): B 9/10, A 8/10, C 5/10, Rust 10/10.
  - Rule 2 alone would favour B, but B's whole lead is the confound: one capability slip.
  - With capability failures set aside, A = B = C.
- **Rule 3** (litmus expressibility) is not measured yet. Step 2 is not done: no C or L2 litmus programs exist.
- **Rule 4** rests on the author's expectations in section 5.
- **What the pilot shows.** No ownership failure was observed in 30 first attempts. The pilot does not separate the candidates.
- **Separate finding.** Every failure (8 of 8) was the capability annotation on extern calls, which is a usability problem of the stage-0 capability feature, not of any ownership candidate.

