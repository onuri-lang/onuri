# ADR-0012: Core ergonomics from stage-2 friction

- **Status:** Accepted
- **Date:** 2026-12-02
- **Decided by:** agents under ADR-0007 principle 6 (the fixes of soundness passes 2 and 3 decided by the coordinator under the same principle), after core-domain review with no unresolved veto and four soundness passes, the last with no blocking finding (RFC-0012 §10)
- **Decides:** RFC-0012
- **Required by:** CONSTITUTION 6.2 (core changes go through an RFC), 6.5

## Context

In stage 2, agents wrote two real programs in Onuri: the Thumb-2 encoder and assembler (PR #88) and the Web L1 and L2 litmus programs (PR #89). Both worked with no hack, and both listed the same friction: long forms that the v0 frontend forces (spec/syntax-v0.md §5, "Not in the v0 frontend"), checkers that reject safe code (global collections, `critical` without interrupt handlers), and no removal of unused code, which blocks the size criteria 1d and 2e (ADR-0010).

RFC-0012 decides all ten items. Review (RFC-0012 §10):
- **Before round 1.** The core-domain review of PR #89 sent three conditions (E8 relaxation whole-program; A6 const-evaluated global initializers; size-over-speed per target). They were in the first draft.
- **Round 1.** Five fresh domain reviewers (Android, embedded, server, AI/GPU with veto; Web advisory), each reading only its `AGENT.md`, its `VALUES.md` and the RFC. Four conditional vetoes: Android A7, embedded E10, server S1, AI/GPU G5–G7. Each was resolved in the text.
- **Round 2.** The four core reviewers confirmed their conditions are met and lifted their vetoes.
- **Soundness pass 1.** A fresh adversarial reviewer cast a security veto (CONSTITUTION 6.6) on four holes in the global-state rules and asked for three more fixes. All are resolved in the text and the reviewer lifted the veto (§10.4).
- **Soundness pass 2.** A second independent pass found five blocking holes (moves out of globals, export threading, foreign-reaching calls vs RFC-0011 N9, views of text consts, task pools) and five must-fix points. The coordinator decided the fixes (fix attempt 2 of 3); all are in the text (§10.5).
- **Soundness pass 3.** A third independent pass found three blocking holes (`resize` with a movable value, borrows lost inside view-holding values, queued Web events holding scoped handles) and eight minor points. Fixed in attempt 3 of 3 (§10.6).
- **Soundness pass 4.** A fourth independent pass found every earlier fix closed and **no blocking hole: no security veto**. Its eight minor points are in the text (§10.7). The three-attempt stop line (ADR-0010 decision 6) was not crossed.
- **No veto is open.** Web recorded no "cannot use this".

Nothing here is hard to reverse: no code depends on it yet. ADR-0007 principle 6 lets agents decide it.

## Decision

### 1. The forms (RFC-0012 §4.1–§4.6, §4.8)

Accepted as written at the commit that carries this ADR:
- `const` items, usable as lengths and capacities; trap-free compile-time evaluation; no code addresses in consts.
- Array list literals `[a, b, c]`; `vec![a, b]`, `vec![x; n]`; `v.resize(n, x)`.
- `if` and `match` as expressions, with Rust block values and `P => e,` arms. The statement forms are unchanged.
- Tuples, without reference elements in stage 2; not boundary or kernel types.
- Borrowing a temporary (`&f(x)`) under Rust's rules (statement end, `let` extension, conditions, scrutinees, drop flags); not on a type that holds a view in stage 2.
- `v.resize(n, x)` with a copyable `x`; `mem::take` and `mem::replace`, not on view-holding types in stage 2.
- Integer bit built-ins with Rust names, defined for every input.
- `as_ptr()` on views, never trapping on empty ones.

No novelty budget is used (RFC-0012 §8).

To revert: remove a form from the spec and the frontend in one PR. If programs that use it already exist, that removal rejects accepted programs and needs its own ADR (ADR-0007 principle 3).

### 2. State between calls and the precise E8 rule (RFC-0012 §4.7)

- A `global var` may be a `Vec` or `Map` where the heap is allowed, initialized at compile time to empty, never dropped, never holding a resource. `Map::new()` reads its seed at first allocation.
- Task state may hold `Vec` and `Map`.
- Contexts (main, interrupt *n*, any thread, kernel) are computed on the whole program over every call edge, implicit drops and task operations included. `critical` is needed only for a global that two contexts share; any-thread globals must be `Atomic<T>`; kernels name no `global var`. E8 keeps failing whenever an interrupt handler shares a global.
- Exports are main-context only when `#[cap(ui_thread)]` or on a one-thread target (Wasm); otherwise, like every address-taken function on native targets, any-thread (RFC-0011 §4.8).
- A movable `global var` is never moved from (`move_out_of_global`); `mem::take` and `mem::replace` are added.
- Task pool operations touch the pool global; any-thread use is `global_thread_shared`.
- The native heap is a shared global (RFC-0012 §10.12, implementation review of PR #109): code reachable from the any-thread context may not allocate or free (`thread_shared_global`, global `heap`) until a thread-safe allocator exists. To revert: ship a thread-safe allocator in every native runtime, then remove the rule from `check::threads`.
- Rule B: a borrow of a non-shared global is not live across a call that can touch it, and does not escape its function. A borrow across a foreign-reaching call (imports, `std::jni`/`std::js`, calls through pointers from foreign data, callees that reach these) is `foreign_call_under_global_borrow` when an enterable root touches the global. This keeps RFC-0011 N9 and supersedes only its "borrow a global only inside `unsafe` on hosted targets". Accesses to a global collection are checked as borrows for their whole statement part, with evaluation order as for locals.
- On Wasm, event roots defer: generated Wasm code queues an event that arrives during another entry and delivers it later to listeners still live. A precise entry guard is a backstop for entries the compiler cannot see.
- Consts of text are read only by index; tuples and list literals hold no references.

To revert: restore "`critical` for every borrow of every `global var`" and "heap types cannot be globals" in the frontend. That rejects programs accepted under this decision, so it needs its own ADR naming the unsafe case it closes.

### 3. Guaranteed removal of unused items (RFC-0012 §4.9)

`ir::prune` is one IR pass after checking and before the interpreter and every backend. Roots: `#[entry]`, every handler, every export, every function whose address reaches foreign code, the panic hook, symbols that a backend or the shim references, and the runtime's symbols. It fails hard if a survivor refers to a removed item. This is a core guarantee. Choices that trade size against speed stay per-target code-generation settings.

To revert: none expected. Pruning changes no program's computed results. It does change loading: an import that no kept code calls is not emitted, so a library that only it needed is not in `DT_NEEDED`, and a load that used to fail for that missing library now succeeds. If a backend is found to need an unlisted root, add the root; do not drop the pass.

### 4. IR changes (CONSTITUTION 4.5)

Accepted: `popcnt clz ctz bswap bitrev rotl rotr`; typed `rodata` arrays with natural alignment; pointer fields of a `global` literal start unset; the `ir::prune` pass. spec/ir-v0.md and spec/syntax-v0.md are updated by the implementing PRs, each citing this ADR.

To revert: remove the change from the spec in the PR that removes its implementation.

### 5. Out of scope

Views into `Vec` sub-ranges stay with criterion 3c. That work must keep rule B for views into a global's buffer and treat a view from an `if`/`match` as borrowing every branch's place (RFC-0012 §4.10).

To revert: not applicable.

### 6. Implementation order

Each step is one PR with tests, in this order (RFC-0012 §11):
1. **`ir::prune` first.** It gates ADR-0010 1d (Android L1 `.so` ≤ 16 KiB) and 2e (Web L1 `.wasm` ≤ 8 KiB). PR #89's `unused_text_library_is_linked` flips to assert absence.
2. Contexts, rule S, rule B, `foreign_call_under_global_borrow`, the Wasm event queue and the precise guard; global `Vec`/`Map`, no moves out of globals, `mem::take`/`mem::replace`; the `Map` seed; task state. Web L2 rewrite.
3. `if`/`match` expressions; diverging expressions after moves.
4. `const` and typed `rodata`; consts of text read by index; array list literals.
5. **Migration PR: immutable `global` → `const`.** Immutable non-`Atomic` `global` becomes an error with a `const` fix (RFC-0012 §4.1). This PR converts every existing `.onu` source in the repository (litmus, oracle programs, `interp/src/front/text.onu`, `selfhost/` once PR #88 is merged) in the same change, so `main` never has a program the frontend rejects. It runs after step 4 and before any later step that relies on the error.
6. Tuples and temporaries (Rust's condition, scrutinee and drop-flag rules).
7. IR bit operations at operand width on the interpreter and every backend on `main`; `as_ptr()`.
8. `vec!` and `resize`. Thumb-2 encoder rewrite, which must stay byte-identical (criterion 3b).

This is the same order as RFC-0012 §11.

The lane that needs a step first may take it, through the core lane (RFC-0010 §3.7).

To revert: reorder by a status note. Only step 1's priority is tied to a criterion.

## Consequences

- RFC-0012's status is Decided.
- spec/syntax-v0.md §5 "Not in the v0 frontend" shrinks as each step lands.
- ADR-0010 criteria 1d and 2e become reachable once step 1 lands.
- The stage-2 benchmark (ADR-0010 decision 5) reports compile errors that name these forms as a separate line.
- Open items stay open (RFC-0012 §9): literal and or-patterns, `overflowing_*`, `static` with an address, per-instruction rule B on IR, an interrupt-safe heap, foreign callbacks declared as interrupt context.

## Dissent

- **Web (advisory):** wants RFC-0011's typed JS imports to replace `as_ptr()` in the litmus programs soon. Recorded; not blocking.
- **Embedded (round 2 note):** a callback handed to a vendor C HAL is now any-thread, so its shared globals must be `Atomic<T>`, which on Cortex-M0+ fits only word-sized values. Recorded as RFC-0012 §9 item 6.
- **Server (round 2 note):** `let r = id(&G); reset(); use(r);` must stay rejected through elision. Added as a test.
- No reviewer recorded an objection to the decision as a whole.

To revert this ADR: mark it superseded and set RFC-0012 back to Draft. Nothing is implemented yet, so nothing else changes.
