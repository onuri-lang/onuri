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

`host.jni` maps one `JNIEnv` word per thread (`env_addr(t)`), the `JavaVM` word and both function tables with jni.h's layout (`front::jni::ENV_FNS`, `VM_FNS`). Every one of the 234 + 8 slots holds the address of a host function, so a table view with a wrong slot calls another JNI function and is caught by its name, its arity or "which host.jni does not provide". Nothing else is mapped: a read anywhere else is an error.

To revert: delete the two trait methods, `Machine::foreign_call` and the `Loc::Mmio` arms of `load`, `field.addr` and `elem.addr`; `interp::jni_host` goes with them.

### 3. The host is as strict as CheckJNI, and stricter in two places

A JVM does not check most misuse; it corrupts its heap or reads freed memory. An oracle that tolerated the same misuse would pass a `std::jni` function that a JVM then breaks on. So every item below stops the run with an error that names the JNI function (ADR-0007 principle 2: a memory-safety hole is found before merge, not after):

| Misuse | Error |
|---|---|
| The `JNIEnv` argument is a copy in the program's memory, a forged value, or another thread's | `… a copy or a forged Env`, `the JNIEnv of thread A used on thread B` |
| A call on a thread that is not attached | `thread N is not attached to the JVM` |
| A reference that is null, never made by the JVM, deleted, of a popped frame, of a native that returned, of a detached thread, or a local of another thread | `a null reference`, `forged`, `stale reference …: <why>`, `local reference … of thread A used on thread B` |
| A local made when the frame is at its capacity | `local reference table overflow` |
| A call with an exception pending, other than the exempt ones of section 4.7 | `jni_exception_pending: <function> called with an exception pending` |
| A class, string, array kind or `Throwable` where another is passed | `GetStringLength of a non-string`, `ThrowNew of …, not a Throwable`, `… is not a int[]` |
| A buffer of another element type, or shorter than the copy | `the buffer holds …`, `… outside the buffer` |
| A name that is not strict Modified UTF-8 (4-byte forms, truncated, overlong), or not NUL-terminated inside its buffer | `not Modified UTF-8`, `not NUL-terminated inside its buffer` |
| `PopLocalFrame` without a `PushLocalFrame`; a native that returns with a frame pushed | `PopLocalFrame without a frame …`, `returned with N local frame(s) pushed` |
| A native's result that is stale, forged or not of the class in its descriptor | `the result of f: …` |
| `DetachCurrentThread` on a Java thread or inside a native call | `DetachCurrentThread on thread N, which is running Java code` |
| A JNI function the model does not provide (`GetStringChars`, `Call…Method`, …) | `the program called X, which host.jni does not provide` |

Two rules are stricter than HotSpot or ART, on purpose:

- **A frame holds exactly its capacity**: 16 for a native call or an attach (JNI's guarantee, section 4.4), `n` for `PushLocalFrame(n)`, raised by `EnsureLocalCapacity`. Real JVMs grow the table, and CheckJNI only warns. A program that needs the leniency is wrong by the specification, and `with_local_frame`'s `capacity` argument (step 5) would be untestable without the rule.
- **A reference value is never used again.** A JVM reuses slots, so a stale reference there can name a live object of another class. Here a stale one is always recognised and the error says why it died.

As a C callee the host also leaves junk above every `jint` and `jboolean` result, as the mock JVM of the native tests does.

To revert: either strict rule is one line (`Frame::capacity` unbounded; reuse of `next_ref`). Weakening any other check lets the matching hole of step 5 through and should not be done without a JVM-level argument.

### 4. Threads: a model, one thread running at a time

A thread is a Java thread (always attached, never detached by native code) or a native thread (attached by `AttachCurrentThread`, which gives it a 16-entry frame, and detached by `DetachCurrentThread`, which ends its references). Each has its own `JNIEnv` address, frames and pending exception. `GetEnv` on a detached thread gives `JNI_EDETACHED` and above the JVM's version `JNI_EVERSION`. The driver chooses the running thread (`Jvm::set_thread`), so "a `JNIEnv*` cached on one thread and used on another" and "a native thread that uses its `JNIEnv` after it detached" are tests.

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

`interp::jni_host::Model` repeats the Java model of `cg-a64/tests/jni_roundtrip.rs` (classes with loaders, superclasses and declared methods; HotSpot's and ART's loaders; `RegisterNatives` as HotSpot does it). Moving the native mock onto the shared model, as `native_activity::World` is shared, would rewrite a 2,000-line test file that two reviews just went through; it is tracked instead (#179). Until then `the_interpreter_on_host_jni_agrees_with_a64_sim` holds the two together: for the load and for every input of the 1c corpus (the A5 strings, the buffer limits, lone surrogates, a string past the buffer, null, NULs) the native library on `a64-sim` and the interpreter make the same JNI calls in the same order, return the same string and leave the same exception.

To revert: delete the test; the two runs then stand alone.

### 7. JNI libraries of the adversarial corpus run on `host.jni`

A `// lib` program with a native used to be recorded as `interp [] error runtime` (a library has no entry). It now runs: `JNI_OnLoad` against a HotSpot model that declares each native, then one Java call per `// jni: method args…` line (`docs/process/adversarial-corpus.md`). `expect.txt` changes for the three accepted programs of #171 (they now load, and two of them are called) and for the two `forge_vm` programs (item 2 above).

To revert: remove `jni_run` from `tests/adversarial/lib.rs` and re-bless.

## Evidence

| Layer | Where | What |
|---|---|---|
| The 1c library on the interpreter (`interp/tests/jni_host.rs`) | `test` job | `JNI_OnLoad` binds exactly the two natives and leaves no local; the A5 corpus and the buffer limits round-trip with three locals per call and no `EnsureLocalCapacity`; lone surrogates, a string past the buffer, an `Integer` and null; a lying `GetStringLength`; each of `echo`'s JNI calls failing or missing; a failed load, a second and a third load; a JVM below JNI 1.6, a NULL `JNIEnv`, no `GetEnv`; ART's loaders |
| The attack library on the interpreter (same file; `tests/adversarial/jni_host/raw_attacks.onu`) | `test` job | every row of decision 3's table, each as raw JNI that the host must stop and name, with the legal form next to it where there is one |
| Issue #177 (`a_copied_or_forged_env_is_refused_twice`, `issue_177_generated_names_and_duplicate_exports`; `tests/adversarial/jni_host/`) | `test` job | 13 spellings of a copied or by-value `Env` in the test (15 corpus programs), 3 legal re-borrows, 10 uses and definitions of generated names with their lines, `fc`/`tn`, the duplicate export |
| Native against interpreter (`cg-a64/tests/jni_roundtrip.rs`) | `test` job | decision 6 |
| Real JVM (`jvm_round_trip`, `ONURI_JNI_JVM=1`) | `a64-native` on the arm64 runner | unchanged by this step: the library's source is the same and the generated glue differs only in two local names. Not run by the author (no arm64 JVM on the machine) |

## Consequences

- Criterion 3a: core step 4's JNI half is done; the interpreter runs the boundary forms of steps 1–3 for JNI. Still missing for 3a: core step 5 (`extern type`, `std::jni`, `#[jni_on_load]`, the `Vm` cell, `text::utf16_to_utf8_lossy`), the `host.js` half of step 4 with `std::js` (2d), the conformance list of step 6, and step 7.
- Criterion 1c: the library is unchanged in source and now has the interpreter as its reference run. It "goes through the boundary types" only when `jni::read_str` and `jni::new_str` replace its three raw calls (core step 5); the host of this step is where those functions get their attack tests: a stale local after a frame pops, a call with an exception pending, a `JNIEnv` on the wrong thread, a wrong-class or null handle and the 17th local are all errors here already.
- `host.jni` provides the whole stage-2 surface of section 4.12 that needs a JVM (strings by region, the seven primitive-array families, exceptions, global and local references, frames, `GetJavaVM`, `GetEnv`, attach and detach) so step 5 should need no new JNI function in the host, only `std` code and its tests.
- Tracked (#179): the two Java models (decision 6); interleaved threads (decision 4); `[*env; 1]` is refused with a diagnostic that has no rule id.
