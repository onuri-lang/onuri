# ADR-0011: Cross-target boundary types

- **Status:** Accepted
- **Date:** 2026-12-02
- **Decided by:** agents under ADR-0007 principle 6, after core-domain review with no unresolved veto (ADR-0010 criterion 3a). Decision 6 is a reading of the constitution; Lumina is asked to confirm it together with ADR-0010 decision 10.
- **Decides:** RFC-0011
- **Required by:** RFC-0010 §3.5 item 1; ADR-0010 criterion 3a

## Context

Stage 2 opens Android (JNI, NativeActivity) and Web (Wasm with a JS shim). Both need Onuri values to cross into foreign code, and the v0 frontend has no function pointers, no C layouts and no handle types (RFC-0010 §3.7). RFC-0011 proposes one boundary model for C, JNI and JS.

Review (RFC-0011 §10):
- **Round 1.** Five fresh domain reviewers (android, embedded, server, ai-gpu with veto; web advisory), paper review. Two conditional vetoes: server on S1 (a local reference could outlive its frame) and Android on A7/A4 (`ui_thread` through pointers; lifecycle handles). Both were resolved in the text.
- **Round 2.** Five fresh domain reviewers checked the revised text against their round-1 conditions: all were met. They raised new blocking conditions; a sixth reviewer, for soundness, built counterexamples and found ten holes. Every condition and hole now has a rule in the RFC (§10.3).
- **No veto is open.** Web recorded no "cannot use this".

None of the decisions below is hard to reverse: no code depends on them yet. ADR-0007 principle 6 lets agents decide them.

## Decision

### 1. One boundary model

RFC-0011 is accepted as written at the commit that carries this ADR:
- the closed set of boundary types (§4.1), `#[layout(c)]` with one layout rule on every target, and trust at the declaration, where calling a non-`std` C import is `unsafe`;
- function pointers as one type `fn(T) -> U` (candidate F1), capabilities in the type, coercion by value only, no `no_heap` pointer type in foreign positions (§4.2);
- `extern type` and three handle kinds: scoped (a borrow of the entry context), owned (a resource), raw (§4.3, §4.4); JNI locals through native-method returns and `with_local_frame` only; UI slots for lifecycle handles;
- the import and export forms, with compiler-generated JNI mangling and JS glue (§4.5);
- the C, JNI and JS bindings, with the JS handle tables in Wasm (candidate H2) (§4.6);
- errors as `Result` both ways, with Java exceptions kept pending, and no unwinding (§4.7);
- the thread rules, including concurrent foreign entries under the shared-state check (§4.8);
- text through UTF-16, strict by default, lossy only by name (§4.9).

To revert: a new RFC replaces RFC-0011, and a new ADR decides it. Before the frontend implements it, nothing else changes.

### 2. Core changes (CONSTITUTION 4.5, 6.2)

These are made by RFC-0011 and accepted here:
- **IR:** `func.addr`; `fnptr.null` and `fnptr.is_null`; capabilities in `fnptr<sig, cap(…)>`; `import("lib", "sym")` on `extern fn`; the `inttoptr` note gains "or a host address that foreign code gave".
- **Language:** function pointer types and values; `extern type`; `#[layout(c)]`; `#[import(…)]`; `#[export(jni = …)]`; `c"…"` literals; `#[cap(ui_thread)] global var X: Option<R>` (UI slots), which lifts one v0 limit on resources in globals; foreign entries count as threads for the shared-state rule.

spec/ir-v0.md and spec/syntax-v0.md are updated by the implementing PRs, each citing this ADR.

To revert: remove the addition from the spec in the same PR that removes its implementation. A removal that would reject a program accepted before needs its own ADR (ADR-0007 principle 3).

### 3. RFC-0006 open item 9 is closed

- No Modified UTF-8 encoder in stage 2. Java text goes out through UTF-16 and `NewString`.
- `text::utf16_to_utf8_lossy` is added. Strict stays the default.
- Lone surrogates from Java and JS give `Err(Invalid)`, or U+FFFD only where the source says `_lossy`. This is the behaviour ADR-0010 criterion 2d asks the RFC to define.

To revert: add the encoder by a later RFC if an API needs it. The strict default stays unless a new ADR changes S7's reading.

### 4. Backends in maintenance

`cg-x64` and `cg-thumb` do not implement the new IR. They reject `func.addr`, `fnptr.*`, `call_indirect` and `import` with a structured `unsupported_target` error, with one test each, and their oracles stay green (RFC-0010 §3.2).

To revert: when server or embedded reopens, its lane implements the instructions (SysV AMD64 on `cg-x64`) and removes the error.

### 5. Open items

The items in RFC-0011 §9 stay open, except item 12 (decision 6). Where an implementing PR must choose before a later RFC decides, it takes the more conservative option and records the choice in the RFC, as ADR-0005 did. "More conservative" means the option that rejects more programs or traps, never one that accepts more. Examples: keep the `Global<T>` drop trap; leave out `Get…ArrayCritical`; leave out struct-by-value.

To revert: a later RFC decides the item.

### 6. Reading of ADR-0010 decision 10 for the JS shim (to be confirmed by Lumina)

ADR-0010 decision 10 reads CONSTITUTION 2.4 ("a thin, compiler-generated JS shim for web DOM access") as allowing only imports and exports, the text conversion DOM calls need, and scheduling on the event loop. This ADR reads the following as part of that DOM-access glue, because each is a safety check on the same calls:
- **argument checks** of each export (type and range of numbers, exact `BigInt`, strict `boolean`, `null` for a plain handle);
- the **dead-instance flag** after a trap or an escaping exception;
- **`&[u8]` copies** into a new JS array for imports.

The list is closed. Anything else in JS still crosses the "JS shim" stop line (ADR-0010 §6): a registry, a queue, a handle table, program logic or a library. Lumina is asked to confirm this together with decision 10. Work proceeds under it until she answers.

To revert: if Lumina reads decision 10 more narrowly, remove these checks from the shim. The argument checks then move into Wasm entry code, the dead flag becomes a Wasm global, and the byte copies become a code-unit-style copy loop. The language does not change.

## Criterion 3a

ADR-0010 criterion 3a needs three things. This ADR gives the first:
- **The RFC decided by ADR with no unresolved veto, and Web's advisory opinion recorded:** met by this ADR. Web's opinion is in RFC-0011 §10.
- **Implemented in the frontend and interpreter:** not yet. That is RFC-0011 §8, core steps 1–7.
- **Used by 1c and 2d:** not yet. The Android and Web lanes do it.

## Consequences

- RFC-0011 moves to "Decided (ADR-0011)".
- The core lane implements RFC-0011 §8. Each step is one PR with its conformance tests and an independent review. Every soundness counterexample of RFC-0011 §10.3 becomes a test that must be rejected or must trap.
- The Android lane builds on §4.6–4.8 (AAPCS64, ELF imports, JNI glue, NativeActivity table). The Web lane's pre-gate work builds on §4.6 (shim generator, two `externref` tables, the `funcref` table).
- The fixes made after round 2 were not reviewed in a third round. The implementing PRs' independent reviews check them against the text. A hole found there is fixed under ADR-0007 principle 2: blocked before merge if it is a memory-safety hole.
- Waiting on Lumina: confirm decision 6, together with ADR-0010 decision 10.

## Dissent

There is no dissent against the decision. Recorded opinions and preferences:
- **Web (advisory).** It agrees that the shim checks are inside decision 10 only as a closed list (decision 6).
- **Server.** The JNI calls exempt from the pending-exception trap must grow (`DeleteWeakGlobalRef`, `MonitorExit`, `Release*`) when `std` wraps them.
- **Embedded (preference).** Constant tables of function pointers in flash (RFC-0011 §9 item 11), and E10 packing and bit fields (§9 item 10).
- **Android (preference).** Shared types between server and app, built on `#[layout(c)]` (§9 item 8).
- **AI/GPU.** A SPIR-V/PTX layout test when GPU opens (§9 item 15), and `size_t` and `f16`/`bf16`/vector fields for a later GPU host binding (§9 items 3, 13).

## Measurements

None. All reviews were paper reviews. The litmus results come with the implementation: 1c, 2d, the A4 destroy variant, and the RFC-0011 §4.10 conformance tests.
