# ADR-0034: `host.jni`, the interpreter's JVM (RFC-0011 core step 4), and the `JNIEnv` that is never copied

- **Status:** Accepted
- **Date:** 2026-12-06
- **Decided by:** the core/Android-lane author under ADR-0007 principles 2, 3 and 6 (agent); reported after the fact (ADR-0017). Each decision implements accepted RFC-0011 text or closes a gap the text leaves open.
- **Decides:** how RFC-0011 section 8, core step 4 is built for JNI: the interpreter's JVM (`interp::jni_host`), how a program reaches it, what it checks; what of step 4 is not in this step; and the follow-ups of #171's reviews (issue #177) that had to be closed before `std::jni` gives safe code a function that takes `&Env`
- **Required by:** RFC-0011 section 8 (core steps 4, 5 and 6); ADR-0010 criterion 3a ("implemented in the frontend and interpreter"); ADR-0031 Consequences ("Next: core step 4"); issue #177
- **Amends:** ADR-0031 decision 6 (wording of rule 2) and decision 7 (the interpreter now runs a JNI library); ADR-0024 Consequences (the interpreter runs `(*s.f).g`)

## Context

RFC-0011 core step 4 is "Interpreter hosts: `host.jni` (a `JNIEnv` table of host functions reached by `call_indirect`, a local-reference table with frames and JNI's 16-entry guarantee, a pending-exception flag, threads with attach state) and `host.js` …; the A1 callback table in `host.android`". Core step 5 is `std::jni` and `std::js` in Onuri.

On `main` (`2e161c7`) a JNI library ran only as machine code: on `a64-sim` against the mock JVM of `cg-a64/tests/jni_roundtrip.rs`, in a static AArch64 host, and on a real JVM in CI. The interpreter, which is the oracle of every other criterion, stopped at the first `(*env.functions).f` (ADR-0024). So nothing checked the generated glue or a native against a reference run, and core step 5 would have had no place to test a safe `std::jni` function against the things a JVM leaves undefined.

Issue #177 lists what the two reviews of #171 left open. Its item 1 (`let e = *env;` is accepted, and a `JNIEnv` at another address is invalid) blocks every safe function that takes `&Env`.

## Decision

### 1. Scope: `host.jni` now; `host.js`, the A1 table and `std::jni` are separate steps

This step builds the JNI host only. `host.js` belongs to the Web lane's boundary work and shares no code with it; the A1 callback table of `host.android` belongs with Android step 4 (the NativeActivity glue), which `host.native_activity` already covers for criterion 1b. Neither blocks `std::jni`.

Core step 5 is not in this step. It needs `extern type`, `Option<&T>` values, the `Vm` cell with a compare-and-swap, `Global<T>`, `with_local_frame` over function pointers and the text functions; together with a host and its attack list that is not one reviewable PR (RFC-0011 section 8: "each step is one PR with tests"). The 1c library therefore keeps ADR-0031's form in source (raw JNI inside `unsafe` for its three string calls). What this step gives 1c is a second, stricter runner: the library runs on the interpreter, and its native build is compared with that run call by call (decision 6).

To revert: nothing to revert; this states an order.

### 2. A host may map foreign addresses

`(*s.f).g` lowers to `inttoptr` to a non-volatile pointer, `field.addr` and a plain `load` (ADR-0024 decision 1), and a JNI call is a `call_indirect` through the word read. The interpreter's memory is typed slots, so three things were added to `Machine`, all behind the `Host` trait and with a default that keeps every other host's behaviour and error text:

- `Host::foreign_load(addr, ty)`: a plain `load` through a pointer `inttoptr` made. `None` (the default) is the old error.
- `Host::foreign_call(addr, args, mem)`: a `call_indirect` through an address that is no function of the module. `None` is the old error. The result is a C register; the interpreter reads it at the call's static result type as `cg-a64` does after a foreign call (RFC-0011 section 10.7, I3): narrow integers are cut to their width, a `bool` above 1 traps `boundary_bool`, a float is its bits.
- `field.addr` and `elem.addr` on such a pointer step it by packed byte offsets (`Ty::size`), which is the layout `#[layout(c)]` lowers to (C8).

`host.jni` maps one `JNIEnv` word per attach of a thread (`Jvm::env_of(t)`, decision 4), the `JavaVM` word and both function tables with jni.h's layout (`front::jni::ENV_FNS`, `VM_FNS`). Every one of the 234 + 8 slots holds the address of a host function, so a table view with a wrong slot calls another JNI function and is caught by its name, its arity or "which host.jni does not provide". Nothing else is mapped: a read anywhere else is an error.

To revert: delete the two trait methods, `Machine::foreign_call` and the `Loc::Mmio` arms of `load`, `field.addr` and `elem.addr`; `interp::jni_host` goes with them.

### 3. The host is as strict as CheckJNI, and stricter in three places

A JVM does not check most misuse; it corrupts its heap or reads freed memory. An oracle that tolerated the same misuse would pass a `std::jni` function that a JVM then breaks on. So every item below stops the run with an error that names the JNI function (ADR-0007 principle 2: a memory-safety hole is found before merge, not after):

| Misuse | Error |
|---|---|
| The `JNIEnv` argument is a copy in the program's memory, a forged value, another thread's, or the one an earlier attach of the thread gave (decision 4); a read of such a stale `JNIEnv`'s table word | `… a copy or a forged Env`, `the JNIEnv of thread A used on thread B`, `stale JNIEnv …: thread N detached after the JVM gave it` |
| A call on a thread that is not attached | `thread N is not attached to the JVM` |
| A reference that is null, never made by the JVM, deleted, of a popped frame, of a native that returned, of a detached thread, or a local of another thread | `a null reference`, `forged`, `stale reference …: <why>`, `local reference … of thread A used on thread B` |
| A local made when the frame is at its capacity | `local reference table overflow` |
| A call with an exception pending, other than the exempt ones of section 4.7 | `jni_exception_pending: <function> called with an exception pending` |
| A class, string, array kind or `Throwable` where another is passed | `GetStringLength of a non-string`, `ThrowNew of …, not a Throwable`, `… is not a int[]` |
| A buffer of another element type, or a copy of more elements than the buffer the call was given holds (see "The buffer a call was given" below for what that is) | `the buffer holds …`, `<function>: writes N element(s) through a buffer of M: element M is outside the buffer` (`reads` for `NewString` and `Set<P>ArrayRegion`) |
| `NewString(NULL, n)` with `n` above 0 | `NewString: a NULL buffer with length n` |
| A name that is not strict Modified UTF-8 (4-byte forms, truncated, overlong), or not NUL-terminated inside its buffer (the same buffer rule) | `not Modified UTF-8`, `not NUL-terminated inside its buffer` |
| `PopLocalFrame` without a `PushLocalFrame`; a native that returns with a frame pushed | `PopLocalFrame without a frame …`, `returned with N local frame(s) pushed` |
| A native's result that is stale, forged or not of the class in its descriptor | `the result of f: …` |
| `DetachCurrentThread` on a Java thread or inside a native call | `DetachCurrentThread on thread N, which is running Java code` |
| A JNI function the model does not provide (`GetStringChars`, `Call…Method`, …) | `the program called X, which host.jni does not provide` |

**The buffer a call was given** (review of #180, finding B1). A pointer in the interpreter names a slot of a memory object, and the object is the whole variable the pointer was derived from: for `&mut w.a` it is all of `w`. Bounding a copy by the object therefore let `GetStringRegion(s, 0, 8, &mut w.a)` with `a: [u16; 4]` write on into `w.b` without an error. The host now bounds every copy through a pointer (`GetStringRegion`, `NewString`, `Get<P>ArrayRegion`, `Set<P>ArrayRegion`, each C string, the records of `RegisterNatives`), before it copies anything, by both of:

1. the array length in the pointer's type: a `&mut [u16; 4]` is a buffer of 4, wherever it points;
2. the allocation: each memory object remembers the type it was allocated as (a local, a global, a heap block), and `Memory::extent` gives what lies between the pointed element and the end of the innermost array that this element is an element of. A pointer to element 4 of a field `u: [u16; 8]` is a buffer of 4; a pointer to a lone value or to a struct field that is no array is a buffer of 1.

What is **not** checked, exactly: a pointer whose type has no length (`&mut u16`, a view's data pointer) that points at element `i` of an array of `N`, which the program means as a shorter range `a[i..j]`. The copy is bounded by the array's end (`N - i` elements), not by `j`: the length of a view is a separate value, and the pointer does not carry it. The interpreter's debug checks (`enable_debug_checks`) do not help: a borrow tag records the range it covers only to find aliases of a `&mut`, an access through a tagged pointer is not held to that range, and no tag exists in a normal run. `the_stated_limit_of_the_buffer_check` and `run 30` of `buffer_bounds.onu` hold this limit in place, so a change of it is seen. A `std::jni` function that passes a view's data pointer with a length above the view's is therefore caught only when the excess leaves the array; its tests should use buffers that are whole arrays or whole fields. Closing it needs a length on the pointer value (tracked, #179).

Three rules are stricter than HotSpot or ART, on purpose:

- **A frame holds exactly its capacity**: 16 for a native call or an attach (JNI's guarantee, section 4.4), `n` for `PushLocalFrame(n)`, raised by `EnsureLocalCapacity`. Real JVMs grow the table, and CheckJNI only warns. A program that needs the leniency is wrong by the specification, and `with_local_frame`'s `capacity` argument (step 5) would be untestable without the rule.
- **A reference value is never used again.** A JVM reuses slots, so a stale reference there can name a live object of another class. Here a stale one is always recognised and the error says why it died. A `JNIEnv` address is never used again either (decision 4).
- **A buffer argument is a pointer into the program's memory even when nothing is copied.** `GetStringRegion` and the array region functions with a NULL or foreign buffer are errors (`not a pointer to the program's memory`) also for a length of 0, where a JVM copies nothing and returns. The one exception is the one the JNI specification writes down: `NewString(NULL, 0)` is the empty string.

Where the host was stricter than the JNI specification without a reason, it now follows the specification (review of #180, finding N5; the specification as the author reads the Java SE text, not verified against a JVM in this step):

- `PushLocalFrame` may be called with an exception pending. The exempt list (`jni_host::EXEMPT`) is the specification's whole list ("Exception Handling": the four `Exception…` queries, the `Release…` functions, `DeleteLocalRef`, `DeleteGlobalRef`, `DeleteWeakGlobalRef`, `MonitorExit`, `PushLocalFrame`, `PopLocalFrame`), of which RFC-0011 section 4.7 names the ones `std::jni` calls. The functions on it that the model does not provide are still errors when called.
- `ThrowNew(cls, NULL)` raises the throwable without a message (the model keeps it as the empty message).
- `NewString(NULL, 0)` is the empty string.
- `DeleteLocalRef(NULL)` and `DeleteGlobalRef(NULL)` do nothing, `NewGlobalRef(NULL)` and `NewLocalRef(NULL)` are NULL, `IsInstanceOf(NULL, cls)` is true, and `IsSameObject` compares identity with NULL equal to NULL only (these the host already did; the mock JVM of the native tests now does the same, decision 6).

As a C callee the host also leaves junk above every `jint` and `jboolean` result, as the mock JVM of the native tests does.

To revert: the first two strict rules are one line each (`Frame::capacity` unbounded; reuse of `next_ref`). The buffer rule is `Args::room` (drop the `Memory::extent` half to return to the pointer's type alone; `Obj::ty` in the interpreter's memory then has no reader). Weakening any other check lets the matching hole of step 5 through and should not be done without a JVM-level argument.

### 4. Threads: a model, one thread running at a time

A thread is a Java thread (always attached, never detached by native code) or a native thread (attached by `AttachCurrentThread`, which gives it a 16-entry frame, and detached by `DetachCurrentThread`, which ends its references). Each has its own `JNIEnv` address, frames and pending exception. The driver chooses the running thread (`Jvm::set_thread`), so "a `JNIEnv*` cached on one thread and used on another" and "a native thread that uses its `JNIEnv` after it detached" are tests.

Three rules were made exact in the review of #180 (findings N1 to N3):

- **A `JNIEnv` lives from an attach to the detach.** Every attach (and every new Java thread) gets an address no thread had before (`ENV_BASE + ENV_STRIDE * k` for the `k`-th). After `DetachCurrentThread` the old address is stale for good: a JNI call with it and a read of its table word (`(*e).functions`) are errors, also after the thread attached again and also through the table of the new `JNIEnv`. A JVM may give a thread the same address again; then the stale pointer happens to work, which is the case this rule exists to catch.
- **`GetEnv` grants a version only if it is a JNI version constant the JVM has**: `0x10001`, `0x10002`, `0x10004`, `0x10006` for the model's default (`Jvm::max_version`, JNI 1.6), and the later constants of jni.h (1.8, 9, 10, 19, 20, 21) only when `max_version` is raised to them. Everything else (0, 7, `0x10003`, `0x10005`, a negative number, a larger one) is `JNI_EVERSION`. On `JNI_EDETACHED` and on `JNI_EVERSION` `*penv` is set to NULL, as the JNI specification says; the mock JVM of the native tests does the same (it left `*penv` unwritten before). HotSpot and ART are not told apart here.
- **`FindClass` depends on who calls.** With a Java frame under the call (a native method, `JNI_OnLoad`) the model finds a class by its name, whatever its loader; the generated glue then checks the loader of what it got (ADR-0031). A JVM would resolve through the loader of the native's class, so here the host is laxer than a JVM for a class of another app loader (tracked, #179). Without a Java frame (a thread the program attached) the lookup goes through the system class loader. Modelled for HotSpot: that is the application loader (`APP`), which delegates to the platform and boot loaders, so app, platform and `java.lang` classes are found and a class of another loader (`APP2`) is not. Modelled for ART (`Model::art`): the loader such a thread gets sees the boot classes only, so the app's own classes are **not** found and `NoClassDefFoundError` is left pending, which is the Android rule RFC-0011 section 4.12 states ("cannot see app classes").

Not modelled: two threads inside the library at once. The two-thread race of `JNI_OnLoad` (ADR-0031 decision 6, issue #177 item 7) and the `Vm` cell's compare-and-swap (section 4.8) need an interleaving host or a real JVM; that stays open.

To revert: none needed; a scheduler can be added on top.

### 5. The `JNIEnv` is never copied, and generated names are never named (issue #177)

- **Item 1.** `Env` is written `&Env` and nothing else. A bare `Env` type in any position (a local, a parameter, a field, a result, inside `Option<…>` or an array), `&mut Env` and `*Env` are `boundary_type` in a package with a native, as a bare handle type already was. `*env` as a value (`let e = *env;`, an array element, the value of a block or an `if`) is `boundary_type`, **also inside `unsafe`**: no JVM accepts a moved `JNIEnv`, so there is nothing for `unsafe` to promise. `&*env` is the same reference and stays legal (principle 3). What `unsafe` code can still do is build an `Env` field by field; the host refuses that one at run time (decision 3). This is RFC-0011 section 4.3's rule for an `extern type` ("`*r`, a field access, a copy … are errors") applied to the interim `Env` struct; core step 5 replaces the struct and keeps the rule.
- **Items 2 and 6.** A file of a package with a native names no `JniX…`, `jnix_…` or `JNIX_…` item and no `JNI_OnLoad`, in any position. The check runs on the file's tokens, so a type position, a struct literal, a nested module or a path cannot be missed, and the line is the user's: a definition is `jni_reserved`, any other use `private_item`. (`forge_vm.onu` and `forge_null_vm.onu` of the corpus are now refused for naming `JniXVm`, before the `unsafe_required` they were refused with.)
- **Item 3.** `fc` and `tn` join the hygiene list of the generated glue.
- **Item 4.** A second `#[export("sym")]` on one function is a parse error.
- **Item 5.** ADR-0031 decision 6, rule 2 now says "never deleted". The compare-and-swap that would remove the one-time leak of a racing first load needs `Atomic::compare_exchange`, which v0's `Atomic` does not have; it stays open in #177.
- **Item 7** (not verified: ART, a two-thread `JNI_OnLoad`, one file under two names on a real JVM) stays open.

To revert: the parser's `Env` rule (`parse.rs`, two places), the `Deref` arm of `move_into` (`lower.rs`), `jni::check_user_tokens`, and the duplicate-export error. Item 1 must not be reverted once any safe function takes `&Env`.

### 6. Two models of the Java side, tied by a differential test

`interp::jni_host::Model` repeats the Java model of `cg-a64/tests/jni_roundtrip.rs` (classes with loaders, superclasses and declared methods; HotSpot's and ART's loaders; `RegisterNatives` as HotSpot does it).

The review of #180 (finding N4) found the two apart where the 1c library never goes, and both now follow the JNI specification there: `IsSameObject` is identity in both (the mock compared values, so two strings of one text were "the same object"); `IsInstanceOf(NULL, cls)` is true; `DeleteLocalRef(NULL)`, `DeleteGlobalRef(NULL)` do nothing and `NewGlobalRef(NULL)` is NULL; `ThrowNew(cls, NULL)` and `NewString(NULL, 0)` are accepted; `GetEnv` grants the same versions and writes NULL when it refuses; the mock holds a native call's frame to 16 locals (more after `EnsureLocalCapacity`), counting the argument references as the host does. `the_two_java_models_agree_at_the_edges_of_the_specification` runs `tests/adversarial/jni_host/spec_edges.onu` as a native library on `a64-sim` and on the interpreter and compares result, pending exception and JNI calls for each of these. Still only in the host: frames (`PushLocalFrame`, `PopLocalFrame`), threads with attach state, primitive arrays and the stale-reference bookkeeping; the mock stops a library that calls what it lacks. Moving the native mock onto the shared model, as `native_activity::World` is shared, would rewrite a 2,000-line test file that two reviews just went through; it is tracked instead (#179). Until then `the_interpreter_on_host_jni_agrees_with_a64_sim` holds the two together: for the load and for every input of the 1c corpus (the A5 strings, the buffer limits, lone surrogates, a string past the buffer, null, NULs) the native library on `a64-sim` and the interpreter make the same JNI calls in the same order, return the same string and leave the same exception.

To revert: delete the test; the two runs then stand alone.

### 7. JNI libraries of the adversarial corpus run on `host.jni`

A `// lib` program with a native used to be recorded as `interp [] error runtime` (a library has no entry). It now runs: `JNI_OnLoad` against a HotSpot model that declares each native, then one Java call per `// jni: method args…` line (`docs/process/adversarial-corpus.md`). `expect.txt` changes for the three accepted programs of #171 (they now load, and two of them are called) and for the two `forge_vm` programs (item 2 above).

To revert: remove `jni_run` from `tests/adversarial/lib.rs` and re-bless.

## Evidence

| Layer | Where | What |
|---|---|---|
| The 1c library on the interpreter (`interp/tests/jni_host.rs`) | `test` job | `JNI_OnLoad` binds exactly the two natives and leaves no local; the A5 corpus and the buffer limits round-trip with three locals per call and no `EnsureLocalCapacity`; lone surrogates, a string past the buffer, an `Integer` and null; a lying `GetStringLength`; each of `echo`'s JNI calls failing or missing; a failed load, a second and a third load; a JVM below JNI 1.6, a NULL `JNIEnv`, no `GetEnv`; ART's loaders |
| The attack library on the interpreter (same file; `tests/adversarial/jni_host/raw_attacks.onu`) | `test` job | every row of decision 3's table, each as raw JNI that the host must stop and name, with the legal form next to it where there is one |
| The buffer a call was given (`a_copy_past_a_struct_field_is_named`, `a_copy_past_a_row_of_an_array_is_named`, `a_copy_past_the_array_of_an_element_pointer_is_named`, `a_c_string_ends_inside_its_buffer`, `the_stated_limit_of_the_buffer_check`; `tests/adversarial/jni_host/buffer_bounds.onu`) | `test` job | review of #180, B1: `GetStringRegion`, `NewString`, `GetIntArrayRegion` and `SetIntArrayRegion` each past a struct field, past a row of `[[T; 4]; 2]` and past the array of an element pointer, with the legal call next to each; a class name without a NUL in its field; the one case that is not checked |
| The JNI specification at its edges (`get_env_grants_only_the_jni_versions_the_jvm_has`, `the_jnienv_of_an_earlier_attach_is_stale`, `find_class_without_a_java_frame_uses_the_system_loader`, `the_host_follows_the_jni_specification_at_its_edges`; `tests/adversarial/jni_host/spec_edges.onu`; `the_two_java_models_agree_at_the_edges_of_the_specification` in `cg-a64/tests/jni_roundtrip.rs`) | `test` job | review of #180, N1 to N5 |
| Issue #177 (`a_copied_or_forged_env_is_refused_twice`, `issue_177_generated_names_and_duplicate_exports`; `tests/adversarial/jni_host/`) | `test` job | 13 spellings of a copied or by-value `Env` in the test (15 corpus programs), 3 legal re-borrows, 10 uses and definitions of generated names with their lines, `fc`/`tn`, the duplicate export |
| Native against interpreter (`cg-a64/tests/jni_roundtrip.rs`) | `test` job | decision 6 |
| Real JVM (`jvm_round_trip`, `ONURI_JNI_JVM=1`) | `a64-native` on the arm64 runner | unchanged by this step: the library's source is the same and the generated glue differs only in two local names. Not run by the author (no arm64 JVM on the machine) |

## Consequences

- Criterion 3a: core step 4's JNI half is done; the interpreter runs the boundary forms of steps 1–3 for JNI. Still missing for 3a: core step 5 (`extern type`, `std::jni`, `#[jni_on_load]`, the `Vm` cell, `text::utf16_to_utf8_lossy`), the `host.js` half of step 4 with `std::js` (2d), the conformance list of step 6, and step 7.
- Criterion 1c: the library is unchanged in source and now has the interpreter as its reference run. It "goes through the boundary types" only when `jni::read_str` and `jni::new_str` replace its three raw calls (core step 5); the host of this step is where those functions get their attack tests: a stale local after a frame pops, a call with an exception pending, a `JNIEnv` on the wrong thread, a wrong-class or null handle and the 17th local are all errors here already.
- `host.jni` provides the whole stage-2 surface of section 4.12 that needs a JVM (strings by region, the seven primitive-array families, exceptions, global and local references, frames, `GetJavaVM`, `GetEnv`, attach and detach) so step 5 should need no new JNI function in the host, only `std` code and its tests.
- Tracked (#179): the two Java models (decision 6); interleaved threads (decision 4); `[*env; 1]` is refused with a diagnostic that has no rule id; a copy through a pointer into the middle of an array is bounded by the array's end, not by the range meant (decision 3); `FindClass` with a Java frame finds a class of any loader (decision 4).
- The interpreter's memory objects remember their allocation type (`Obj::ty`, one clone of the type per allocation). Only `Memory::extent` reads it, and only a host calls that; no other host's behaviour changes.
