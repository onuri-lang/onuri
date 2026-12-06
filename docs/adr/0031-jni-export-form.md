# ADR-0031: The JNI export form before `extern type` and `std::jni`

- **Status:** Accepted
- **Date:** 2026-12-04
- **Decided by:** the core/Android-lane author under ADR-0007 principles 2, 3 and 6; reported after the fact (ADR-0017). Each decision implements accepted RFC-0011 text, closes a hole the text leaves open, or is an interim form that core steps 4–5 replace.
- **Decides:** how RFC-0011 core step 3 and the JNI half of Android step 3 are built: `#[export(jni = "pkg.Class.method")]`, the generated `JNI_OnLoad` with `RegisterNatives`, the class-loader and declaration checks, the `IsInstanceOf` parameter checks, `jni_export_form` and the other compile-time rules of section 4.5; and how `cg-a64/tests/jni/echo.onu` leaves ADR-0024 decision 3
- **Required by:** RFC-0011 sections 4.3, 4.5, 4.7, 4.10, 4.12 and 8 (core step 3, Android step 3); ADR-0024 decision 3 ("it moves to `#[export(jni = …)]` … when those land")
- **Supersedes:** ADR-0024 decision 3 (hand-written `Java_…` and `JNI_OnLoad`, `u64` handles in the 1c library)

## Context

RFC-0011 section 4.5 fixes the export form. A native is

```
#[export(jni = "dev.onuri.demo.Echo.echo")]
pub fn echo(env: &Env, class: &JClass, s: Option<&JString>) -> Result<Option<&JString>, JniError>
```

The compiler generates the JNI descriptor from the signature and a `JNI_OnLoad` that runs every check first (each class, its loader, static-ness), then registers each method with `RegisterNatives`, and on any failure unregisters, deletes its cached global references and throws. The glue checks every object parameter that is not `JObject` with `IsInstanceOf` and maps `Err` to a pending exception. No `Java_…` symbol is exported; a hand-written one is `jni_export_form`.

Three things the RFC assumes did not exist on `main` (`1f0e5b6`):

- **`extern type`**, so no `&JString` that only borrows the call, and no `Option<&T>` value outside a `#[layout(c)]` struct (RFC-0011 §10.7, C1). The coordinator kept `extern type`, `host.jni` and `std::jni` (core steps 4–5) out of this step.
- **A way to build a `JNINativeMethod { char *name; char *signature; void *fnPtr; }` from source.** Its three words are Onuri addresses, and source has no `ptrtoint` (C1).
- **A reference made from the `JNIEnv*` word `GetEnv` writes** that may be passed on: ADR-0024 decision 1 lets such a pointer be read through and nothing else.

## Decision

### 1. The glue is Onuri source, generated and checked like the program's own

`front::jni::expand` runs first in `lower_items`. It checks each native (decision 7) and appends generated items: the JNI table views, the handle types, `JniError`, one glue function per native (`jnix_glue_k`), the load helpers and `#[export("JNI_OnLoad")]`. They are parsed and lowered with the program, so the borrow checker, the capability and thread rules, `unsafe`, the boundary checks of address-taken functions (a `jboolean` other than 0 or 1 traps `boundary_bool`, a null `JNIEnv*` traps `boundary_null`, narrow integers are extended) and the IR verifier all apply to them. Every raw JNI call is inside `unsafe` with its invariant stated, as RFC-0011 §4.12 asks of `std`.

The one thing source cannot say is the `JNINativeMethod` record. The built-in `jnix_register(env, cls, name, sig, f)` lowers to a stack record of IR type `{ptr<[u8; 512]>, ptr<[u8; 512]>, fnptr<…>}`, three stores and `call_indirect` of the `RegisterNatives` slot, read from the table the way `(*s.f).g` reads (ADR-0024 decision 1). Only generated code calls it: user code that names any `jnix_…` function or `JNIX_…` global is `private_item`, and a program may not define names in those spaces or the handle names (`jni_reserved`).

Generated locals live in the `jnix_v_` space (`hygiene`), so no program function shadows them (`fn_name_shadowed`); the native is called by a placeholder replaced with its name.

To revert: delete `interp/src/front/jni.rs`, `Fx::jni_register` (`boundary.rs`), `jnix_register` in `BUILTIN_FNS`, the `jni_handle` checks in `lower.rs`, the `jni` field of `FnDecl` and the parser's `jni` mode. Natives then wait for `std::jni`.

### 2. Interim handles: `&JString` is a copy of the reference that only `unsafe` reads or makes

In a package with a native (`front::jni::uses_jni` over every file), the parser reads `&JString` (and the other ten handle types of §4.12) as the generated struct `JString { raw: u64 }`. A bare `JString` type and `&mut JString` are `boundary_type`. A handle literal and every access to `raw` need `unsafe` (`unsafe_required`), so safe code can neither forge a handle nor read its bits. `Env` is the generated `#[layout(c)] struct Env { functions: *… }`, so raw JNI stays `unsafe` field reads, as in ADR-0024. `JniError` is the enum of §4.7.

What the borrow of `env` gives in the RFC (no handle outlives its call) holds here by the thread rule instead: every native is an any-thread root (its glue's address is in a C library), so it may touch no plain global, start no task and use no heap (`thread_shared_global`); an `Atomic` holds only scalars; and a C call needs `.raw`, which is `unsafe`. So safe code has nowhere to keep a handle past the call.

Programs without a native keep `&JString`, `Env` and the rest as ordinary names (tested).

Core steps 4–5 replace the structs with RFC-0011's `extern type`s; source written in this form keeps compiling, except code that uses `.raw` or builds a handle, which `std::jni`'s `read_str`/`new_str` replace.

To revert: the parser's `&Handle` rule and the `jni_handle` checks go with decision 1.

### 3. `JNI_OnLoad` holds the `JNIEnv*` as a `u64`; `#[jni_on_load]` and the `Vm` cell wait for `std::jni`

IR has no reference made from an integer that may be passed to a call (ADR-0024 decision 1, review of #151 F2). So the load code takes the `JNIEnv*` `GetEnv` wrote as a `u64` and reads the table through a second `#[layout(c)]` view whose entries take `u64`. A native receives its `JNIEnv*` as a parameter, so its glue uses `&Env`.

`#[jni_on_load] fn f(env: &Env)` needs an `&Env` at load, and the `Vm` cell is `std::jni`'s (`jni::vm()`). Both come with core step 5; `#[jni_on_load]` is `not_in_v0` until then. Nothing reads a `Vm` before `std::jni` exists, so storing none loses nothing.

To revert: give `lower_so` a narrow rule that lets such a pointer be a direct-call argument, and build `&Env` from the word.

### 4. The target class must declare the method itself

`GetStaticMethodID`, `GetMethodID` and HotSpot's `RegisterNatives` all find a method in a superclass. A target `app.Sub.f` whose `f` is a native of a superclass would bind a method of a class whose loader the checks never looked at (attack: class-loader confusion through inheritance). The load therefore checks, for each method, `ToReflectedMethod(…).getDeclaringClass()` against the target class (`IsSameObject`), before any registration, and fails otherwise ("is inherited"). Two JNI calls and one Java call per native, at load only.

To revert: delete `jnix_l_declared` and its calls; an inherited native then binds.

### 5. Which loaders are refused, and failing closed

A target class's loader (`Class.getClassLoader()`) is refused when it is `null` (boot), when it is `IsSameObject` with `ClassLoader.getPlatformClassLoader()` (HotSpot), or when it is an instance of `java.lang.BootClassLoader` (ART). Each probe may legitimately find nothing (no `getPlatformClassLoader` on ART: `NoSuchMethodError`; no `BootClassLoader` on HotSpot: `NoClassDefFoundError`); that exception is cleared only when it is an instance of the expected class, and any other one (an `OutOfMemoryError`) fails the load. Every target shares the first one's loader. A `jboolean` from the JVM counts as true only when it is 1; a NULL table entry gives a value that fails every check.

To revert: replace the probes with whatever the next step's `std::jni` caches.

### 6. A published cached class is never deleted; `JNI_OnLoad` may run again on one image

Section 4.5 deletes the cached global references on failure. Two things make that unsound as written.

- Once one class is registered, a thread may already be inside one of its natives (B6-1's own scenario), reading a cached class for `IsInstanceOf`; deleting it there is a use after free in the JVM.
- `JNI_OnLoad` is not called once per image. HotSpot calls it again on the image already mapped when the same file is loaded under a second name (`System.load` of a hard link, seen on HotSpot 17 in the review of #171) or by a second class loader; `dlopen` gives the same mapping, so the `JNIX_CLS_k` globals are shared with every native the earlier loads bound. The first form of this decision looked only at what the current call had registered: a second load that failed before its first registration deleted the classes under the natives of the first (review of #171, B1), and every further successful load replaced the references without deleting the old ones (N4).

The rule is therefore about the reference, not about the call:

1. **Publish once.** A load makes a global reference only for a slot `JNIX_CLS_k` that is empty, keeps it in its own frame (`own`), and stores it in the slot only after every check and every `NewGlobalRef` succeeded, just before the first `RegisterNatives`. A slot that is already full is used as it is: the load makes no reference for it and never writes it.
2. **A published reference is never deleted**, by any path of any load. (It may be replaced once, when two first loads race, as the cost paragraph below says: the reference it replaces stays allocated, so whatever a native read stays valid. Wording corrected by ADR-0034, issue #177 item 5.) The glue reads the slot once per check; whatever it read stays valid for the life of the process.
3. **A failed load deletes only `own`**: references it made and has not published, which no other code has seen. After the publish step `own` is empty, so a failing `RegisterNatives` unregisters and deletes nothing.
4. **A later load registers again.** It runs every check and every `RegisterNatives` with the same glue addresses. A second class loader's target class is another class and needs its own binding, so returning early when the slots are full would be wrong.

Why this is sound with other threads in the glue: a native can only be called after its `RegisterNatives`, which comes after the publish step of the load that bound it, so the slot it reads is full; rule 2 says the reference it read is never deleted. The cached classes are the eleven classes of the handle types (`java.lang.String`, `Class`, `Throwable`, the primitive arrays): boot classes, the same object for every class loader, so a reference published by one load is the right class for the natives of every other.

What this costs, stated: a load that fails at `RegisterNatives` leaves its published references (at most 11 per image, used again by the next load, so the number does not grow). Onuri's `Atomic<u64>` has `load` and `store` only, so the publish step is a test and a store, not a compare-and-swap: two first loads of one image that run `JNI_OnLoad` at the same moment on two threads can both find a slot empty and both store; the slot keeps one reference and the other stays allocated (a leak of at most 11 references, once; neither is deleted, so rule 2 holds). A load that sees the slot full at the publish step deletes its own unpublished reference instead. A failing later load that reaches `RegisterNatives` unregisters its target classes, which also unbinds what an earlier load bound to the same classes (decision 8); Java then gets `UnsatisfiedLinkError`, and a thread already inside a native finishes with its class alive.

To revert: store each new reference in `jnix_load` as it is made and delete the slots in `jnix_l_fail` (the B1 bug comes back with it).

### 7. The compile-time rules and their limits

`jni_export_form` covers a hand-written `Java_…` symbol (its fix is the demangled `jni =` target), `JNI_OnLoad`, and also `JNI_OnUnload` and the static-library forms `JNI_OnLoad_L`/`JNI_OnUnload_L`, a malformed target, a first parameter that is not `env: &Env`, and the entry, handlers and `async fn`s. `jni_export_platform`, `jni_export_duplicate` (class, method and generated descriptor; overloads differ), `jni_export_receiver`, `jni_nullable_param` and `boundary_type` (only `i8 i16 u16 i32 i64 f32 f64 bool ()` and the handles) are as in the RFC. Interim limits, each a `not_in_v0` error:

- **`#[cap(ui_thread)]` natives.** Their entry check compares with the UI thread the NativeActivity glue records (Android step 4, RFC-0011 §9 item 16). Until then a native runs on any thread.
- **Natives outside the root file** (`lib.onu`): the generated `JNI_OnLoad` names them by their root names.
- **Names over 511 bytes** of Modified UTF-8 (class, method, descriptor, messages): the glue's buffers are 512 bytes.
- **A C library only**: the interpreter had no JNI host until core step 4 (`host.jni`, ADR-0034, which runs such a library).

`class` is a keyword in v0, so the static receiver is written `cls: &JClass`.

Added in the review of #171:

- **One `#[export(jni = …)]` per function.** A second one is a parse error; the first used to be dropped silently.
- **Only `unsafe` code makes an `Env` or a `JniXVm`.** `Env { functions: 0 }` and `JniXVm { functions: 0 }` in safe code are `unsafe_required`, like a handle literal: a native reads through its `&Env` and the generated `JNI_OnLoad` through its `&JniXVm`, and a null one made by safe code was a null-page read (a non-null one was already refused as a raw-pointer value).
- **The glue's locals never take a type's name.** The numbered locals of the generated source are renamed into `jnix_v_…`; that rule took `f32` and `f64` for the locals `f32`, `f64`, so no native with a `jfloat` or `jdouble` compiled. The function-pointer local is now `w{k}`.
- **Two name buffers per load**, not two per native: `jnix_load` copies each method name and descriptor into the same two 512-byte buffers, so its frame does not grow by 1 KB per native.

### 8. One `RegisterNatives` call per method

Each native is registered alone (`nMethods` = 1), after every check, so a failure names the method in its message. `UnregisterNatives` unbinds every native of a class, also natives another library bound to it (Android step 3 note); the one-loader rule and the platform deny list make that unlikely, and `a_failed_registration_unregisters_what_was_bound` states it.

### 9. Minimum SDK for JNI libraries: API 23

Bionic honours `DF_1_NODELETE` from API 23 (I6). Nothing protects API 21–22 from B6-1: there a failed load after a registration, or a collected class loader, may `dlclose` the library. JNI libraries therefore need API 23, the backlog's minimum (ADR-0030); the `.so` writer keeps API 21 for C-only libraries (L1, L2). The writer has no API-level option yet, so this is a stated requirement, not a check; it becomes one when `SoOptions` gains a target API level.

## Evidence

| Layer | Where | What |
|---|---|---|
| Frontend (`interp/tests/jni_export.rs`, `front::jni` unit tests) | `test` job | every compile-time rule above as a must-reject program; descriptors of every type; mangling and demangling against the JNI specification's escapes (`_1`, `_2`, `_3`, `_0xxxx`, `$`, non-BMP); Modified UTF-8; the thread rule |
| Mock JVM on a64-sim (`cg-a64/tests/jni_roundtrip.rs`) | `test` job | the A5 corpus; the registrations by name and descriptor; every check before the first registration; boot, platform, ART boot and second loaders; static-ness, descriptor, missing, non-native and inherited declarations; a failing probe; every JNI call `JNI_OnLoad` makes failing or NULL; the failure path never calls with an exception pending; `IsInstanceOf` refusing an `Integer`; `Err` without a pending exception; `jboolean` 2; a null `JNIEnv*`; instance natives, overloads and a non-BMP method name; `jfloat`/`jdouble` parameters and results through the glue (kept across a JNI call, `Result`, NaN and -0.0); a second `JNI_OnLoad` on one image, succeeding or failing at each stage, with the first load's natives still checked against a live class; a failed load deleting only the references it made |
| Static host (`jni/host.rs`) | a64-sim in `test`; `qemu-aarch64` with `ONURI_QEMU_AARCH64=1` | the generated `JNI_OnLoad`, `RegisterNatives` and both natives as one AArch64 process |
| Real JVM (`jvm_round_trip`, `ONURI_JNI_JVM=1`) | `a64-native` on the arm64 runner | HotSpot loads the library, runs `JNI_OnLoad`'s checks and registrations, the corpus on five threads under `-Xcheck:jni`, a library whose Java declaration differs fails with `NoSuchMethodError` and binds nothing, and a library whose class loader was collected loads again in a new loader and runs (B6-1) |

The author ran the real-JVM layer with HotSpot `aarch64` 17.0.21 under `qemu-aarch64`: `onuri jni round trip: PASS 26 cases on aarch64`. **ART is not verified.** It is modelled by the mock only (`Model::art`: no `getPlatformClassLoader`, `java.lang.BootClassLoader`); nothing here was run on ART, so this ADR makes no claim about ART's behaviour: how often it calls `JNI_OnLoad` on one image, what its `RegisterNatives` and `UnregisterNatives` do with an inherited or already bound method, and whether its CheckJNI accepts the load's calls are all open until a run on a device or emulator in CI (ADR-0010 decision 7). The repeated-load case (decision 6) was seen on HotSpot 17 by the reviewer and is tested on the mock; the real-JVM test does not yet load one file under two names. B6-1's other test, a load that fails while another thread is inside one of its natives, needs a native that blocks, which no import gives a C-import-free library yet; it is listed as next.

## Consequences

- `echo.onu` is RFC-0011's form: two natives, no `Java_…` symbol, no hand-written `JNI_OnLoad`; its string calls stay raw JNI (`unsafe`, `.raw`) until `jni::read_str`/`jni::new_str`.
- `libonuri_jni.so` exports only `JNI_OnLoad`.
- **Next (not in this step):** core step 4 (`host.jni` in the interpreter), core step 5 (`std::jni` with `extern type`s replacing the interim handles, `read_str`/`new_str`, `#[jni_on_load]`, the `Vm` cell, `jni_exception_pending`), Android step 4 (NativeActivity glue, the recorded UI thread, then `ui_thread` natives), natives outside the root file, `#[import(…)]` (the other half of core step 3), B6-1's blocked-native unload test, and an ART run.
