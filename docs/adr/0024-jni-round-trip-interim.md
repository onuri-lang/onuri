# ADR-0024: The JNI round trip before `std::jni` (criterion 1c, interim)

- **Status:** Accepted; decision 3 superseded by ADR-0031 (the 1c library uses `#[export(jni = …)]`)
- **Date:** 2026-12-03
- **Decided by:** the Android-lane author under ADR-0007 principle 2. Each decision is within RFC-0011's accepted text or is an interim form that RFC-0011's own steps replace, so it is easy to reverse (principle 6).
- **Decides:** how criterion 1c (ADR-0010) is built and tested before RFC-0011's `std::jni` and `#[export(jni = …)]` exist
- **Required by:** ADR-0010 criterion 1c and decision 7; RFC-0011 sections 4.1, 4.9, 4.12, 7, 8 and 10.7 (C9)

## Context

Criterion 1c asks for an exported native in an Onuri `.so` that a JVM loads with `System.loadLibrary`. It reads a `jstring` through the `JNIEnv` function table, converts it with RFC-0006 §4.9, and returns a new `jstring`. The A5 corpus must come back identical, and `JNI_OnLoad` must run.

RFC-0011's full form needs several pieces. Its core steps 3–5 give `#[export(jni = …)]`, the generated `JNI_OnLoad` with `RegisterNatives`, `host.jni` and `std::jni` (`read_str`, `new_str`). Its Android step 3 gives the export glue. None of these exist yet. On `main` (#128, #131) the frontend has function pointer types, `unsafe fn`, `Option<unsafe fn>` and `#[layout(c)]`.

Two gaps stopped even a raw JNI call:

- **No dereference of a foreign pointer.** `JNIEnv*` is a pointer to a pointer to the function table. The frontend could read the first pointer as a `*T` field, but it could not read the table through it. RFC-0011 §10.7, C9, records this gap: v0 has no raw-pointer dereference, and `lower_so` lowers `inttoptr` only to volatile integer pointers (ADR-0014 decision 3).
- **No mutually referential C structs.** `JNIEnv` holds `*JNINativeInterface`. The table's entries take `&JNIEnv`. The frontend laid out a struct only after every type its fields name, including a raw pointer's pointee, so the pair was "`JNIEnv` contains itself".

There is also no arm64 machine. The agents' machine is x86-64. CI has `a64-native`, which runs under `qemu-user` on `ubuntu-latest`. Moving it to an arm64 runner waits on a human (ADR-0010 decision 7; status page 2026-12-03, "Waiting on a human" item 1).

## Decision

### 1. `(*s.f).g`: a field read through a raw-pointer field

A field of the `#[layout(c)]` struct that a raw-pointer field points at may be read by copy, as `(*s.f).g`. The rules:

- `s.f` is a field declared `*S` or `*mut S`, and `S` is a `#[layout(c)]` struct.
- The read is written inside `unsafe`, because the address is whatever foreign code wrote. Otherwise the error is `unsafe_required`.
- It is allowed only in a C library (`compile_library`). Otherwise the error is `not_in_v0`, because an executable has no foreign C memory.
- The place is read one field at a time. It is never written (`cannot assign`) and never copied whole or borrowed (`*` of a raw pointer reads one field at a time, `(*p).f`). An `Option` field is copied out (`let f = (*p).g;`), as RFC-0011 §4.1 requires of every `Option` field. An `Option<&T>` field stays `not_in_v0`.
- No reference into it is made either, even where v0 passes a shared scalar reference by value (`&(*p).f` as an argument, a `let` borrow, a view of an array field): the error says it is never borrowed (review of #151, F1).
- IR: `inttoptr` of the field's `u64` to a non-volatile `private` pointer to `S`, then `field.addr` and `load`. RFC-0011 §7 adds exactly this meaning to `inttoptr`: "or a host address that foreign code gave". `lower_so` now accepts `inttoptr` to such a pointer to a struct as well as to a volatile integer. It accepts that pointer, and every `field.addr` or `elem.addr` from it, only as the pointer of `field.addr`, `elem.addr` and `load`; a store, an atomic, `copy.bytes`, `heap.free`, a call argument, a return or a block argument that takes one is a lowering error, so hand-made IR cannot use the relaxation for more than the read (review of #151, F2).
- The interpreter still has no foreign C memory for it. A plain access through an `inttoptr` pointer stops it with an error, so it fails closed. RFC-0011 core step 4 (`host.jni`) is where the interpreter gains a JNI host.
- A function pointer read this way is an `unsafe fn`, called only inside `unsafe` (N2a). ADR-0022's checks apply unchanged. A plain pointer whose address lies outside the class table is foreign code. A `cap(ui_thread)` field holding a C function traps `fnptr_class` (C10).

This is the read half of the raw dereference that C9 asks for. NativeActivity's callback table (the L1 migration, C9) also needs the write half; that step adds it.

To revert: delete `raw_deref_struct` and `raw_deref_place` (`interp/src/front/boundary.rs`) and their three call sites in `lower.rs`. Restore `lower_so`'s `inttoptr` rule to volatile integers only. Criterion 1c then waits for `std::jni`.

### 2. `#[layout(c)]` structs may point at each other through raw-pointer fields

A raw-pointer field is an address (`u64`, C1), so its pointee need not be laid out first. The frontend now ignores a raw-pointer field's pointee when it orders `#[layout(c)]` structs for layout. A cycle by value is still "contains itself". So is a cycle through a reference in a function pointer type with no raw pointer between: an `Option<unsafe fn(&A)>` field in `A`.

To revert: remove the `TyExpr::Ptr` case from the readiness test in `lower.rs` (the loop above "contains itself").

### 3. Interim JNI names and handles in the 1c test library

`cg-a64/tests/jni/echo.onu` writes its JNI names by hand: `#[export("Java_dev_onuri_jni_Echo_echo")]`, `…_loaded` and `#[export("JNI_OnLoad")]`. A Java object is a raw `u64` handle, as `ANativeWindow*` is in the L1 litmus (ADR-0014). RFC-0011 §4.5 rejects hand-written JNI names (`jni_export_form`). That rule belongs to core step 3, which is not implemented, and the rule's reason does not apply to this library. The library has three natives, its names need no escapes, and the JVM test binds every one of them.

The library follows the rest of RFC-0011:
- it reads strings only as UTF-16 (`GetStringLength`, `GetStringRegion`) and makes them only with `NewString`, never Modified UTF-8 (§4.9);
- it decodes strictly, so a lone surrogate throws `IllegalArgumentException`;
- it leaves a pending exception for Java and makes no other call (§4.7);
- it touches no plain global (§4.8);
- it takes no function's address (ADR-0022).

When core steps 3 and 5 and Android step 3 land, the test library moves to `#[export(jni = …)]` and `jni::read_str` / `jni::new_str`, and `jni_export_form` starts rejecting the interim names. The JNI tables declared in `echo.onu` then move into `std::jni`.

To revert: delete `cg-a64/tests/jni/` and `cg-a64/tests/jni_roundtrip.rs`. Criterion 1c then waits for `std::jni`.

### 4. Three layers of evidence for 1c

| Layer | Where it runs | What it shows |
|---|---|---|
| a64-sim with a mock JVM (`jni_roundtrip.rs`) | the `test` job | The A5 corpus and the attack list. The JNI tables are laid out as in jni.h, and the indices are checked against the installed JDK's jni.h. The mock checks what CheckJNI checks for these calls and acts as a hostile AAPCS64 callee. |
| A static AArch64 host (`jni/host.rs`) with the same library and corpus | a64-sim in the `test` job; `qemu-aarch64` with `ONURI_QEMU_AARCH64=1` | The library's machine code on a second AArch64 implementation, with no toolchain or JDK |
| A real JVM (`jni/java/dev/onuri/jni/Echo.java`) | only with `ONURI_JNI_JVM=1`: `System.loadLibrary`, `JNI_OnLoad`, the corpus, five threads, `-Xcheck:jni` | 1c itself |

This ADR does not decide that 1c is met. The real-JVM layer needs an arm64 JVM in CI. That is the human decision of ADR-0010 decision 7 (the CI step is in the description of the PR that adds this ADR). The author ran it locally with HotSpot `aarch64` (Temurin 17.0.21.1+2) under `qemu-aarch64` 6.2 user mode, with an Ubuntu `libc6:arm64` sysroot: `onuri jni round trip: PASS 26 cases on aarch64`. Whether a run like that counts for 1c, as `qemu-aarch64` counts for 1a, is for the coordinator or a human to decide.

To revert: none needed; this records where the evidence comes from.

## Consequences

- 1c has an implementation and its full test, and the test is ready for an arm64 runner.
- `JNIEnv` is used the way RFC-0011 §4.12 describes raw JNI: a `#[layout(c)]` table of `Option<unsafe fn>` entries reached inside `unsafe`, with each `unsafe` block stating its invariant.
- **Still missing for RFC-0011's full 1c:**
  - `#[export(jni = …)]` with generated descriptors and `RegisterNatives`;
  - the load-order and class-loader checks;
  - `IsInstanceOf` on object parameters;
  - the `jni_exception_pending` trap;
  - `std::jni`.
- The interpreter did not run `(*s.f).g`; the native layers were the only runners of the 1c library until `host.jni` (RFC-0011 core step 4, ADR-0034), which runs it and is compared with them.
- The library is `libonuri_jni.so`, 25,456 bytes. Most of that is the RFC-0006 text library. 1d's 16 KiB limit is set for L1, not for this library.
