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

### 6. After a registration, a failed load keeps its cached classes

Section 4.5 deletes the cached global references on failure. But once one class is registered, a thread may already be inside one of its natives (B6-1's own scenario), reading a cached class for `IsInstanceOf`; deleting it there is a use after free in the JVM. So the failure path deletes them only while no class was registered; afterwards it unregisters and keeps them (one global reference per checked class, at most 11, only on a failed load). All checks run before the first registration, so only a failing `RegisterNatives` itself reaches this case.

To revert: delete the `any` test in `jnix_l_fail`.

### 7. The compile-time rules and their limits

`jni_export_form` covers a hand-written `Java_…` symbol (its fix is the demangled `jni =` target), `JNI_OnLoad`, and also `JNI_OnUnload` and the static-library forms `JNI_OnLoad_L`/`JNI_OnUnload_L`, a malformed target, a first parameter that is not `env: &Env`, and the entry, handlers and `async fn`s. `jni_export_platform`, `jni_export_duplicate` (class, method and generated descriptor; overloads differ), `jni_export_receiver`, `jni_nullable_param` and `boundary_type` (only `i8 i16 u16 i32 i64 f32 f64 bool ()` and the handles) are as in the RFC. Interim limits, each a `not_in_v0` error:

- **`#[cap(ui_thread)]` natives.** Their entry check compares with the UI thread the NativeActivity glue records (Android step 4, RFC-0011 §9 item 16). Until then a native runs on any thread.
- **Natives outside the root file** (`lib.onu`): the generated `JNI_OnLoad` names them by their root names.
- **Names over 511 bytes** of Modified UTF-8 (class, method, descriptor, messages): the glue's buffers are 512 bytes.
- **A C library only**: the interpreter has no JNI host until core step 4.

`class` is a keyword in v0, so the static receiver is written `cls: &JClass`.

### 8. One `RegisterNatives` call per method

Each native is registered alone (`nMethods` = 1), after every check, so a failure names the method in its message. `UnregisterNatives` unbinds every native of a class, also natives another library bound to it (Android step 3 note); the one-loader rule and the platform deny list make that unlikely, and `a_failed_registration_unregisters_what_was_bound` states it.

### 9. Minimum SDK for JNI libraries: API 23

Bionic honours `DF_1_NODELETE` from API 23 (I6). Nothing protects API 21–22 from B6-1: there a failed load after a registration, or a collected class loader, may `dlclose` the library. JNI libraries therefore need API 23, the backlog's minimum (ADR-0030); the `.so` writer keeps API 21 for C-only libraries (L1, L2). The writer has no API-level option yet, so this is a stated requirement, not a check; it becomes one when `SoOptions` gains a target API level.

## Evidence

| Layer | Where | What |
|---|---|---|
| Frontend (`interp/tests/jni_export.rs`, `front::jni` unit tests) | `test` job | every compile-time rule above as a must-reject program; descriptors of every type; mangling and demangling against the JNI specification's escapes (`_1`, `_2`, `_3`, `_0xxxx`, `$`, non-BMP); Modified UTF-8; the thread rule |
| Mock JVM on a64-sim (`cg-a64/tests/jni_roundtrip.rs`) | `test` job | the A5 corpus; the registrations by name and descriptor; every check before the first registration; boot, platform, ART boot and second loaders; static-ness, descriptor, missing, non-native and inherited declarations; a failing probe; every JNI call `JNI_OnLoad` makes failing or NULL; the failure path never calls with an exception pending; `IsInstanceOf` refusing an `Integer`; `Err` without a pending exception; `jboolean` 2; a null `JNIEnv*`; instance natives, overloads and a non-BMP method name |
| Static host (`jni/host.rs`) | a64-sim in `test`; `qemu-aarch64` with `ONURI_QEMU_AARCH64=1` | the generated `JNI_OnLoad`, `RegisterNatives` and both natives as one AArch64 process |
| Real JVM (`jvm_round_trip`, `ONURI_JNI_JVM=1`) | `a64-native` on the arm64 runner | HotSpot loads the library, runs `JNI_OnLoad`'s checks and registrations, the corpus on five threads under `-Xcheck:jni`, a library whose Java declaration differs fails with `NoSuchMethodError` and binds nothing, and a library whose class loader was collected loads again in a new loader and runs (B6-1) |

The author ran the real-JVM layer with HotSpot `aarch64` 17.0.21 under `qemu-aarch64`: `onuri jni round trip: PASS 26 cases on aarch64`. ART is modelled by the mock only (`Model::art`); a run on ART waits for a device or emulator in CI (ADR-0010 decision 7). B6-1's other test, a load that fails while another thread is inside one of its natives, needs a native that blocks, which no import gives a C-import-free library yet; it is listed as next.

## Consequences

- `echo.onu` is RFC-0011's form: two natives, no `Java_…` symbol, no hand-written `JNI_OnLoad`; its string calls stay raw JNI (`unsafe`, `.raw`) until `jni::read_str`/`jni::new_str`.
- `libonuri_jni.so` exports only `JNI_OnLoad`.
- **Next (not in this step):** core step 4 (`host.jni` in the interpreter), core step 5 (`std::jni` with `extern type`s replacing the interim handles, `read_str`/`new_str`, `#[jni_on_load]`, the `Vm` cell, `jni_exception_pending`), Android step 4 (NativeActivity glue, the recorded UI thread, then `ui_thread` natives), natives outside the root file, `#[import(…)]` (the other half of core step 3), B6-1's blocked-native unload test, and an ART run.
