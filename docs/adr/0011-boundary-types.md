# ADR-0011: Cross-target boundary types

- **Status:** Accepted
- **Date:** 2026-12-03 (proposed 2026-12-02)
- **Decided by:** Lumina (2026-12-03), recommendation accepted. The recommendation was the one recorded at the stop line (RFC-0011 §10.5, option 2): drop typed JNI member access from the v0 surface and keep the rest (decision 9). The rules in decision 9 that close the remaining holes were decided by the coordinator under ADR-0007 principle 2, and are marked there. The decisions below were prepared by agents under ADR-0007 principle 6 after core-domain review with no unresolved veto (ADR-0010 criterion 3a); decision 7 was prepared by the coordinator under ADR-0007 principle 2. Decision 6 is a reading of the constitution; Lumina confirmed it together with ADR-0010 decision 10 on 2026-12-03 (recorded in ADR-0015). Decisions 11 and 12 (pass-5 and pass-6 rules) are the coordinator's, under ADR-0007 principle 2. **Acceptance after pass 6: Lumina 2026-12-03 (ADR-0016).**
- **Decides:** RFC-0011
- **Required by:** RFC-0010 §3.5 item 1; ADR-0010 criterion 3a

## Context

Stage 2 opens Android (JNI, NativeActivity) and Web (Wasm with a JS shim). Both need Onuri values to cross into foreign code, and the v0 frontend has no function pointers, no C layouts and no handle types (RFC-0010 §3.7). RFC-0011 proposes one boundary model for C, JNI and JS.

Review (RFC-0011 §10):
- **Round 1.** Five fresh domain reviewers (android, embedded, server, ai-gpu with veto; web advisory), paper review. Two conditional vetoes: server on S1 (a local reference could outlive its frame) and Android on A7/A4 (`ui_thread` through pointers; lifecycle handles). Both were resolved in the text.
- **Round 2.** Five fresh domain reviewers checked the revised text against their round-1 conditions: all were met. They raised new blocking conditions; a sixth reviewer, for soundness, built counterexamples and found ten holes. Every condition and hole now has a rule in the RFC (§10.3).
- **Soundness pass 2.** A second fresh soundness reviewer, on the text that first carried this ADR (`e8dc958`), found more holes (N1–N11 and partial items). This ADR was revised before merge; the fixes are RFC-0011 §4.11 (decision 7). It was soundness fix attempt 2 of 3: a third failure goes to Lumina (ADR-0010 stop line "Fix attempts").
- **Soundness pass 3.** A third fresh reviewer read the revised text (`2c567ce`) and found 7 holes, 6 blocking (RFC-0011 §10.5: JNI ids not class-typed, extern types without a binding, nullable JNI results typed `&T`, unsigned integers in JNI descriptors, two missing concurrent entries, an empty `Vm` cell). They were fixed in soundness fix attempt 3 of 3 (decision 7).
- **Soundness pass 4.** A fourth fresh reviewer read the text after attempt 3 (`a883bcb`) and found 3 blocking holes, all in typed JNI member access: multi-descriptor `jni_class` names, unchecked export receiver classes, and ids that ignore access control and `final` (RFC-0011 §10.5). Not fixed by an agent: the stop line was reached, and the case went to Lumina (CONSTITUTION 3.4).
- **Lumina's decision (2026-12-03).** Accept the recommendation: cut typed JNI member access from v0, keep the rest (decision 9). RFC-0011 §10.6 lists every hole of passes 1–4 with its status: each is closed by the cut or by a rule. No hole is open.
- **Soundness pass 5.** A fifth fresh reviewer read the text after the cut (`067f911`) and found 3 blocking holes (JS reaching Wasm memory; natives left registered by a failed `JNI_OnLoad`; `throw_new` strings that are not Modified UTF-8), 4 medium and 9 minor items. Each is closed by a rule in decision 11; RFC-0011 §10.6 lists them.
- **Soundness pass 6.** A sixth reviewer found 2 blocking holes (HotSpot unmapping the library; the address of a `std` C import in safe code), 3 medium and 10 minor items. Each is closed by a rule in decision 12 (RFC-0011 §10.6).
- **Lumina's acceptance (2026-12-03, evening; ADR-0016).** Apply the pass-6 fixes, then accept RFC-0011. Further soundness checking moves to the implementing PRs, each with its own adversarial review and device tests; no more text-only passes.
- **Decided on `main` meanwhile.** RFC-0012 (ADR-0012) refines RFC-0011's N9 for safe global borrows, and RFC-0014 (ADR-0014) is an interim C-callback binding that this ADR must replace (decision 10).
- **No veto is open.** Web recorded no "cannot use this".

None of the decisions below is hard to reverse: no code depends on them yet, apart from ADR-0014's interim binding, which decision 10 replaces.

## Decision

### 1. One boundary model

RFC-0011 is accepted as written at the commit that carries this ADR:
- the closed set of boundary types (§4.1), `#[layout(c)]` with one layout rule on every target, and trust at the declaration, where calling a non-`std` C import is `unsafe`;
- function pointers as one type `fn(T) -> U` (candidate F1), narrowed by pass 2: a pointer from foreign data is an `unsafe fn`, called only inside `unsafe`; capabilities in the type, coercion by value only, no `no_heap` pointer type in foreign positions (§4.2);
- `extern type` and three handle kinds: scoped (a borrow of the entry context), owned (a resource), raw (§4.3, §4.4); JNI locals through native-method returns and `with_local_frame` only; UI slots for lifecycle handles;
- the import and export forms, with JNI natives registered by `RegisterNatives` from generated descriptors and generated JS glue (§4.5, §4.6); no typed method or field ids (decision 9);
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

The items in RFC-0011 §9 stay open, except item 12 (decision 6) and item 17 (decision 9: deferred to a later RFC, RFC-0011 §11). Where an implementing PR must choose before a later RFC decides, it takes the more conservative option and records the choice in the RFC, as ADR-0005 did. "More conservative" means the option that rejects more programs or traps, never one that accepts more. Examples: keep the `Global<T>` drop trap; leave out `Get…ArrayCritical`; leave out struct-by-value.

To revert: a later RFC decides the item.

### 6. Reading of ADR-0010 decision 10 for the JS shim (confirmed by Lumina, 2026-12-03)

ADR-0010 decision 10 reads CONSTITUTION 2.4 ("a thin, compiler-generated JS shim for web DOM access") as allowing only imports and exports, the text conversion DOM calls need, and scheduling on the event loop. This ADR reads the following as part of that DOM-access glue, because each is a safety check on the same calls:
- **argument checks** of each export (type and range of numbers, exact `BigInt`, strict `boolean`, `null` for a plain handle);
- **result checks** of each import (exact integers in range, strict `boolean`, exact `BigInt`, non-`null` for a plain handle), and unsigned passing of `u32`/`u64` arguments to JS (RFC-0011 §4.11 N7);
- the **dead-instance flag**, set after a trap or an escaping exception, and checked after every import's JS call returns or throws (N6);
- **`&[u8]` copies** into a new JS array for imports;
- **(agent, ADR-0007 principle 2; added after pass 5, m1)** the **argument checks of JS callback closures** (the same checks as export arguments) and the **dead-instance check** before a callback enters Wasm. They are the export checks applied to the one other way JS enters Wasm, so they add no new kind of JS. Lumina's confirmation covered the list before this addition; this item is reported to her with ADR-0015.

The list is closed. Anything else in JS still crosses the "JS shim" stop line (ADR-0010 §6): a registry, a queue, a handle table, program logic or a library. Confirmed by Lumina 2026-12-03, together with ADR-0010 decision 10 (recorded in ADR-0015).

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
- ids typed by class, static-ness and signature (`MethodId<C, Sig>` and the rest); **superseded by decision 9**: there are no ids in v0;
- `throw_new` only for `Throwable` classes; **amended by decision 9**: the class is named by a `&CStr` and checked with `IsAssignableFrom` on every call, since user code declares no classes;
- the generated `JNI_OnLoad` checks static-ness before `RegisterNatives`;
- every `extern type` declares its binding (`#[c_type]`, `#[jni_class("…")]`, `#[js_type]`) and appears only in positions of that binding;
- JNI object results are `Option<&T>`;
- JNI signatures allow only `i8`, `i16`, `u16`, `i32`, `i64`, `f32`, `f64` and `bool`;
- an entry is concurrent with itself, and `#[jni_on_load]` is a concurrent entry;
- the `onCreate` glue stores the VM when `JNI_OnLoad` did not run; `jni::vm()` traps `jni_no_vm` otherwise;
- the E3 bound includes foreign re-entry, and taking an export's address is an error;
- the stage-2 `std::jni` surface is only what criteria 1b and 1c need; **narrowed further by decision 9** to strings both ways, primitive arrays, exceptions, global references, local frames, the VM and threads. Everything else is raw `unsafe` JNI until a later RFC.

To revert: each rule can be relaxed only by an RFC that shows the relaxed form sound (ADR-0007 principle 3), and a new ADR. A later RFC widens the `std::jni` surface entry by entry, each with its own soundness review.

### 8. Reading of criterion 1c (ADR-0007 principle 4)

ADR-0010 criterion 1c says "an exported `Java_…` function". Under decision 7 (N3), no `Java_…` symbol is exported: the method is a native method registered by `RegisterNatives` in the generated `JNI_OnLoad`. Criterion 1c is read as "a native method of the `.so`, bound at `System.loadLibrary`". Everything else in 1c stays: a real JVM, a `jstring` read through the `JNIEnv` table, the A5 corpus, `JNI_OnLoad` runs. Criterion 1d's "exports exactly its `#[export]` symbols" then includes the generated `JNI_OnLoad`.

To revert: also export the `Java_…` symbol, generated from the same descriptor, if a test needs symbol lookup.

### 9. Typed JNI member access is cut from v0 (the cut: Lumina, 2026-12-03; its closure rules: agent, ADR-0007 principle 2)

Every blocking hole of soundness pass 4, and the class-typing holes of pass 3, were in typed JNI member access: method and field ids, user-declared `jni_class` types and the export receivers that relied on them. That part is not needed by criteria 1b or 1c. So:
- **(Lumina, 2026-12-03)** `std::jni` has no method or field ids. Calling a Java method or touching a Java field is raw JNI inside `unsafe { env.raw() }`. A `std` domain extension may wrap one specific Java call behind a safe function with its invariant stated and its own review, as `std` does for C imports (RFC-0011 §4.12).
- **(agent, ADR-0007 principle 2)** Only `std::jni` declares `jni_class` types: `JObject`, `JClass`, `JString`, `JThrowable` and the seven primitive arrays, all bootstrap classes. A user `#[jni_class]` is `jni_class_outside_std` (RFC-0011 §4.3). This closes B1 and the class-identity finding.
- **(agent, ADR-0007 principle 2)** A JNI export's receiver is exactly `this: &JObject` or `class: &JClass` (`jni_export_receiver`, RFC-0011 §4.5). This closes B2.
- **(agent, ADR-0007 principle 2)** `env.throw_new(class: &CStr, msg: &CStr)` checks `IsAssignableFrom(cls, Throwable)` on every call and traps `jni_not_throwable` otherwise (RFC-0011 §4.12).
- **(agent, ADR-0007 principle 2)** The remaining pass-4 findings are closed by rules: the `Vm` cell is stored by compare-and-swap with release/acquire ordering; `#[jni_on_load]` runs inside a local frame and is the third source of `&Env`; result lifetimes of `take_exception`, `new_str`, `new_local_ref` and `read_str` are stated; the wording findings are fixed (RFC-0011 §4.8, §4.9, §4.12).
- What a sound typed member access needs is recorded in RFC-0011 §11. RFC-0011 §10.6 lists every hole of passes 1–4 with its status.

To revert: a new RFC designs typed member access, meets every item of RFC-0011 §11, passes its own adversarial soundness review, and is decided by a new ADR. Until then, re-adding ids, user `jni_class` types or narrower receivers reopens B1–B3 and is not allowed under ADR-0007 principle 2.

### 10. ADR-0014's interim binding is replaced

ADR-0014 decision 4 says that the ADR deciding RFC-0011 replaces RFC-0014. This is that ADR. ADR-0014 decisions 1–3 (`export_addr`, `func.addr` of an export, the `c_library` mark's extern and `Volatile` rules, `inttoptr` in `lower_so`) stay in force until the implementing PRs land RFC-0011's function pointers and `#[layout(c)]` on `cg-a64` (RFC-0011 §8, core steps 1–2 and Android step 1). The PR that lands them removes `export_addr` and `func.addr`-of-an-export, changes the verifier rule to "must not be an export" (RFC-0011 §4.2, `export_address`) and migrates `litmus/android/l1-activity.onu` as RFC-0014 §5 describes, with the trace tests unchanged. Embedded (E3) and AI/GPU (G1) review `fnptr` in that PR, as ADR-0014 decision 4 asks.

To revert: keep ADR-0014's interim binding beside RFC-0011's forms. That needs a new ADR, because RFC-0011's `export_address` rule and ADR-0014's `export_addr` contradict each other (RFC-0014 §5).

### 11. Soundness rules of pass 5 (agent, ADR-0007 principle 2)

The coordinator decided these rules after soundness pass 5, under ADR-0007 principle 2 (memory unsafety and silently wrong values block). None changes Lumina's cut (decision 9). Each is a must-reject or must-trap test (RFC-0011 §10.6):
- **(agent, ADR-0007 principle 2) B5-1.** JS import paths and members come only from the W9 allowlist; `eval`, `Function`, `Reflect`, `Proxy`, `Object.defineProperty` and other code-running or built-in-changing names are never importable. The shim captures every intrinsic it uses at load, calls only captured copies, uses no species-sensitive methods and never exposes the memory, the instance, the tables or raw exports. JS that ran before the shim loads is trusted. #98's shim already has the allowlist and part of the capture; the Web lane finishes it (RFC-0011 §4.5, §4.6).
- **(agent, ADR-0007 principle 2) B5-2.** The generated `JNI_OnLoad` checks everything, then registers, then runs `#[jni_on_load]`; after any failure past a registration it unregisters every class it registered before returning `JNI_ERR`. Tested on HotSpot and ART (RFC-0011 §4.5).
- **(agent, ADR-0007 principle 2) B5-3.** `throw_new` checks both strings as strict Modified UTF-8 and the class as a JNI binary name before any JNI call, and traps `jni_bad_name` otherwise. This reopens and closes pass 3's H1 (RFC-0011 §4.12).
- **(agent, ADR-0007 principle 2) M5-1.** No `jni =` target in a JDK or platform package; no duplicate targets; the target class's loader must be the library's (RFC-0011 §4.5).
- **(agent, ADR-0007 principle 2) M5-2.** `bool` crosses a boundary only by value, never as a pointee or array element (RFC-0011 §4.1).
- **(agent, ADR-0007 principle 2) M5-3.** A foreign `unsafe fn` needs `unsafe` in `std` too; a C import declared in `std` is private to its module and `unsafe` to call everywhere, inside it too; in `std`, names that reach `FindClass` or `Get…ID` are compile-time constants; `std` is only the toolchain's package (RFC-0011 §4.1, §4.12).
- **(agent, ADR-0007 principle 2) U5-1.** JNI export glue checks each object parameter that is not `JObject` with `IsInstanceOf`; the HotSpot loader argument stays as a note (RFC-0011 §4.3, §4.5).
- **(agent, ADR-0007 principle 2) m1–m9.** JS callback argument and dead checks (added to decision 6's list); a write-once UI thread id with `ui_thread_changed`; class-name syntax (with B5-3); a `pthread` key destructor that detaches at thread exit; foreign unwinding across Onuri frames is a trust-point violation; E3 re-entry counted for `throw_new`, `attach_current_thread` and raw JNI among `std::jni` calls; JNI names emitted in Modified UTF-8; `undefined` treated like `null`; JSPI and stack switching recorded as a constraint on the scoped table (RFC-0011 §4.2, §4.6–§4.8).

To revert: each rule can be relaxed only by an RFC that shows the relaxed form sound and a new ADR (ADR-0007 principle 3). The m1 addition to decision 6's list is reverted by moving those checks into Wasm entry code, as decision 6's own revert note describes.

### 12. Soundness rules of pass 6 (agent, ADR-0007 principle 2)

The coordinator decided these after soundness pass 6, under ADR-0007 principle 2. The acceptance of RFC-0011 that follows them is Lumina's (ADR-0016). Each has its row and test in RFC-0011 §10.6:
- **(agent, ADR-0007 principle 2) B6-1.** The generated `.so` sets `DF_1_NODELETE` in `DT_FLAGS_1`, so `dlclose` never unmaps it: neither after a failed `JNI_OnLoad` with a thread already inside a native, nor when HotSpot unloads its class loader (RFC-0011 §4.5). The implementing PR tests both routes on HotSpot and checks the flag.
- **(agent, ADR-0007 principle 2) B6-2.** The address of any C import, in `std` or not, is `unsafe fn` and is taken only inside `unsafe` (RFC-0011 N1, §4.2).
- **(agent, ADR-0007 principle 2) M6-1.** `JNI_OnLoad`'s failure path is `ExceptionOccurred` → `ExceptionClear` → `UnregisterNatives` → `Throw` the kept exception, or `IllegalStateException` naming the variant if none was pending → return `JNI_ERR`; `IsInstanceOf` parameter checks stop at the first mismatch (RFC-0011 §4.5).
- **(agent, ADR-0007 principle 2) M6-2.** Each target's loader is neither the boot nor the platform loader, and all targets share one loader (`IsSameObject`); the platform deny list gains `com.sun.`, `org.w3c.`, `org.xml.`, `org.ietf.`, `org.json.`, `org.apache.http.` and `org.apache.harmony.` (RFC-0011 §4.5).
- **(agent, ADR-0007 principle 2) M6-3.** `throw_new`'s run-time class name is the one named exemption from the constant-name rule, guarded by the B5-3 check; generic-dependent constants are not constants; `std` macro expansions count as `std` code (RFC-0011 §4.12).
- **(agent, ADR-0007 principle 2) Minor items 1–10.** The `js_path` row names the W9 allowlist; a null non-`Option` `&T` result traps `boundary_null`; the class cache is published with release/acquire and deleted on a failed load; overloads are distinct targets; the `pthread` key is made with `pthread_once` and its destructor order is stated; child modules count as outside a `std` module; notes on `ui_thread_changed` and `throw_new`'s bound; RFC-0011 §9 item 9 is decided; the duplicate sentence in Consequences is removed.
- **(agent, ADR-0007 principle 2) Engine limit.** V8's `CallSite.getThis()` on a Wasm frame is recorded in RFC-0011 §4.6 as a known engine limit, partly mitigated by #120; the two routes left open are reachable only by page code.

To revert: as for decision 11, each rule is relaxed only by an RFC that shows the relaxed form sound and a new ADR (ADR-0007 principle 3). `DF_1_NODELETE` could be dropped only together with a design that makes unmapping safe on HotSpot.

## Criterion 3a

ADR-0010 criterion 3a needs three things. This ADR gives the first:
- **The RFC decided by ADR with no unresolved veto, and Web's advisory opinion recorded:** met by this ADR, accepted by Lumina on 2026-12-03. Web's opinion is in RFC-0011 §10.
- **Implemented in the frontend and interpreter:** not yet. That is RFC-0011 §8, core steps 1–7.
- **Used by 1c and 2d:** not yet. The Android and Web lanes do it.

## Consequences

- RFC-0011 moves to "Decided (ADR-0011)".
- The core lane implements RFC-0011 §8. Each step is one PR with its conformance tests and an independent review. Every soundness hole of RFC-0011 §10.6 that has a test there becomes a test that must be rejected or must trap.
- The Android lane builds on §4.6–4.8 (AAPCS64, ELF imports, JNI glue, NativeActivity table). The Web lane's pre-gate work builds on §4.6 (shim generator, two `externref` tables, the `funcref` table).
- Soundness review ran six times (RFC-0011 §10.3, §10.5); passes 5 and 6 read the v0 surface after decision 9, and their rules are decisions 11 and 12. By Lumina's decision (ADR-0016) there are no more text-only passes: each implementing PR has its own adversarial review and device tests, which check the rules against the text. A hole found there is fixed under ADR-0007 principle 2: blocked before merge if it is a memory-safety hole or gives a silently wrong value.
- Android code that needs a Java call (an IME or View call, for example) writes raw `unsafe` JNI or waits for a `std::android` wrapper (RFC-0011 §9 item 14) until typed member access is designed (RFC-0011 §11).
- Decision 6 was confirmed by Lumina on 2026-12-03, together with ADR-0010 decision 10 (recorded in ADR-0015). Nothing in this ADR waits on Lumina.

## Dissent

There is no dissent against the decision. Recorded opinions and preferences:
- **Web (advisory).** It agrees that the shim checks are inside decision 10 only as a closed list (decision 6).
- **Server.** The JNI calls exempt from the pending-exception trap must grow (`DeleteWeakGlobalRef`, `MonitorExit`, `Release*`) when `std` wraps them.
- **Embedded (preference).** Constant tables of function pointers in flash (RFC-0011 §9 item 11), and E10 packing and bit fields (§9 item 10).
- **Android (preference).** Shared types between server and app, built on `#[layout(c)]` (§9 item 8).
- **AI/GPU.** A SPIR-V/PTX layout test when GPU opens (§9 item 15), and `size_t` and `f16`/`bf16`/vector fields for a later GPU host binding (§9 items 3, 13).

## Measurements

None. All reviews were paper reviews. The litmus results come with the implementation: 1c, 2d, the A4 destroy variant, and the RFC-0011 §4.10 conformance tests.
