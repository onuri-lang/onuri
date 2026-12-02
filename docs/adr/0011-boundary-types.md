# ADR-0011: Cross-target boundary types

- **Status:** Proposed — blocked. Soundness pass 4 found 3 blocking holes after fix attempt 3 of 3 (RFC-0011 §10.5). The stop line is crossed (ADR-0010 §6, "Fix attempts"); the case is with Lumina (CONSTITUTION 3.4). This ADR must not be merged until a new decision.
- **Date:** 2026-12-02
- **Decided by:** agents under ADR-0007 principle 6, after core-domain review with no unresolved veto (ADR-0010 criterion 3a). Decision 7 (soundness pass 2) was decided by the coordinator under ADR-0007 principle 2. Decision 6 is a reading of the constitution; Lumina is asked to confirm it together with ADR-0010 decision 10.
- **Decides:** RFC-0011
- **Required by:** RFC-0010 §3.5 item 1; ADR-0010 criterion 3a

## Context

Stage 2 opens Android (JNI, NativeActivity) and Web (Wasm with a JS shim). Both need Onuri values to cross into foreign code, and the v0 frontend has no function pointers, no C layouts and no handle types (RFC-0010 §3.7). RFC-0011 proposes one boundary model for C, JNI and JS.

Review (RFC-0011 §10):
- **Round 1.** Five fresh domain reviewers (android, embedded, server, ai-gpu with veto; web advisory), paper review. Two conditional vetoes: server on S1 (a local reference could outlive its frame) and Android on A7/A4 (`ui_thread` through pointers; lifecycle handles). Both were resolved in the text.
- **Round 2.** Five fresh domain reviewers checked the revised text against their round-1 conditions: all were met. They raised new blocking conditions; a sixth reviewer, for soundness, built counterexamples and found ten holes. Every condition and hole now has a rule in the RFC (§10.3).
- **Soundness pass 2.** A second fresh soundness reviewer, on the text that first carried this ADR (`e8dc958`), found more holes (N1–N11 and partial items). This ADR was revised before merge; the fixes are RFC-0011 §4.11 (decision 7). It was soundness fix attempt 2 of 3: a third failure goes to Lumina (ADR-0010 stop line "Fix attempts").
- **Soundness pass 3.** A third fresh reviewer read the revised text (`2c567ce`) and found 7 holes, 6 blocking (RFC-0011 §10.5: JNI ids not class-typed, extern types without a binding, nullable JNI results typed `&T`, unsigned integers in JNI descriptors, two missing concurrent entries, an empty `Vm` cell). They were fixed in soundness fix attempt 3 of 3 (decision 7).
- **Soundness pass 4.** A fourth fresh reviewer read the text after attempt 3 (`a883bcb`) and found 3 blocking holes, all in typed JNI member access: multi-descriptor `jni_class` names, unchecked export receiver classes, and ids that ignore access control and `final` (RFC-0011 §10.5). Not fixed: the stop line was reached.
- **No veto is open.** Web recorded no "cannot use this".

None of the decisions below is hard to reverse: no code depends on them yet. ADR-0007 principle 6 lets agents decide them.

## Decision

### 1. One boundary model

RFC-0011 is accepted as written at the commit that carries this ADR:
- the closed set of boundary types (§4.1), `#[layout(c)]` with one layout rule on every target, and trust at the declaration, where calling a non-`std` C import is `unsafe`;
- function pointers as one type `fn(T) -> U` (candidate F1), narrowed by pass 2: a pointer from foreign data is an `unsafe fn`, called only inside `unsafe`; capabilities in the type, coercion by value only, no `no_heap` pointer type in foreign positions (§4.2);
- `extern type` and three handle kinds: scoped (a borrow of the entry context), owned (a resource), raw (§4.3, §4.4); JNI locals through native-method returns and `with_local_frame` only; UI slots for lifecycle handles;
- the import and export forms, with JNI natives registered by `RegisterNatives` from generated descriptors, typed method and field ids, and generated JS glue (§4.5, §4.6);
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
- **result checks** of each import (exact integers in range, strict `boolean`, exact `BigInt`, non-`null` for a plain handle), and unsigned passing of `u32`/`u64` arguments to JS (RFC-0011 §4.11 N7);
- the **dead-instance flag**, set after a trap or an escaping exception, and checked after every import's JS call returns or throws (N6);
- **`&[u8]` copies** into a new JS array for imports.

The list is closed. Anything else in JS still crosses the "JS shim" stop line (ADR-0010 §6): a registry, a queue, a handle table, program logic or a library. Lumina is asked to confirm this together with decision 10. Work proceeds under it until she answers.

To revert: if Lumina reads decision 10 more narrowly, remove these checks from the shim. The argument checks then move into Wasm entry code, the dead flag becomes a Wasm global, and the byte copies become a code-unit-style copy loop. The language does not change.

### 7. Soundness rules of passes 2 and 3

RFC-0011 §4.11 is part of the decision: N1–N11 and the partial items. Each is a must-reject or must-trap conformance test (RFC-0011 §8, core step 6). They were decided by the coordinator under ADR-0007 principle 2: memory unsafety and silently wrong values block a merge. The main points:
- foreign function pointers are `unsafe fn`;
- foreign results are normalized, and a bad `bool` traps;
- JNI natives are registered from generated descriptors, method ids are typed, and `jvalue` is hidden;
- C structs with references have lifetimes;
- the Web shim checks import results and the dead flag;
- pending exceptions are checked on every exit;
- no foreign call while a global is borrowed, and no `critical` on hosted targets;
- the Web UI thread is defined, and listeners are resources.

**Attempt 3 (after pass 3).** The coordinator decided, as the last fix attempt before the stop line, to apply every pass-3 fix and to shrink the stage-2 `std::jni` surface (RFC-0011 §4.3, §4.8, §4.12):
- ids are typed by class, static-ness and signature (`MethodId<C, Sig>`, `StaticMethodId<C, Sig>`, `FieldId<C, T>`, `StaticFieldId<C, T>`); they hold a global reference to their class;
- `throw_new` only for classes declared `throwable`, checked once at run time;
- the generated `JNI_OnLoad` checks static-ness before `RegisterNatives`;
- every `extern type` declares its binding (`#[c_type]`, `#[jni_class("…")]`, `#[js_type]`) and appears only in positions of that binding;
- JNI object results are `Option<&T>`;
- JNI signatures allow only `i8`, `i16`, `u16`, `i32`, `i64`, `f32`, `f64` and `bool`;
- an entry is concurrent with itself, and `#[jni_on_load]` is a concurrent entry;
- the `onCreate` glue stores the VM when `JNI_OnLoad` did not run; `jni::vm()` traps `jni_no_vm` otherwise;
- the E3 bound includes foreign re-entry, and taking an export's address is an error;
- the stage-2 `std::jni` surface is only what criteria 1b and 1c need: strings both ways, primitive arrays, typed calls and fields on declared classes, exceptions, global references and local frames. Everything else is raw `unsafe` JNI until a later RFC.

To revert: each rule can be relaxed only by an RFC that shows the relaxed form sound (ADR-0007 principle 3), and a new ADR. A later RFC widens the `std::jni` surface entry by entry, each with its own soundness review.

### 8. Reading of criterion 1c (ADR-0007 principle 4)

ADR-0010 criterion 1c says "an exported `Java_…` function". Under decision 7 (N3), no `Java_…` symbol is exported: the method is a native method registered by `RegisterNatives` in the generated `JNI_OnLoad`. Criterion 1c is read as "a native method of the `.so`, bound at `System.loadLibrary`". Everything else in 1c stays: a real JVM, a `jstring` read through the `JNIEnv` table, the A5 corpus, `JNI_OnLoad` runs. Criterion 1d's "exports exactly its `#[export]` symbols" then includes the generated `JNI_OnLoad`.

To revert: also export the `Java_…` symbol, generated from the same descriptor, if a test needs symbol lookup.

## Criterion 3a

ADR-0010 criterion 3a needs three things. This ADR gives the first:
- **The RFC decided by ADR with no unresolved veto, and Web's advisory opinion recorded:** met by this ADR. Web's opinion is in RFC-0011 §10.
- **Implemented in the frontend and interpreter:** not yet. That is RFC-0011 §8, core steps 1–7.
- **Used by 1c and 2d:** not yet. The Android and Web lanes do it.

## Consequences

- RFC-0011 moves to "Decided (ADR-0011)".
- The core lane implements RFC-0011 §8. Each step is one PR with its conformance tests and an independent review. Every soundness counterexample of RFC-0011 §10.3 becomes a test that must be rejected or must trap.
- The Android lane builds on §4.6–4.8 (AAPCS64, ELF imports, JNI glue, NativeActivity table). The Web lane's pre-gate work builds on §4.6 (shim generator, two `externref` tables, the `funcref` table).
- Soundness review ran three times (RFC-0011 §10.3, §10.5). The implementing PRs' independent reviews check the rules again against the text. A hole found there is fixed under ADR-0007 principle 2: blocked before merge if it is a memory-safety hole or gives a silently wrong value.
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
