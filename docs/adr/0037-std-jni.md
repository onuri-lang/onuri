# ADR-0037: `std::jni` in v0 (RFC-0011 core step 5, JNI part)

- **Status:** Accepted
- **Date:** 2026-12-06
- **Decided by:** the core/Android-lane author under ADR-0007 principles 2, 3 and 6 (agent); reported after the fact (ADR-0017). Each decision implements accepted RFC-0011 text or closes a gap between that text and what v0 can express.
- **Decides:** the form `std::jni` has in v0 (RFC-0011 sections 4.4, 4.7, 4.8, 4.9 and 4.12), which rules keep safe code away from what a JVM leaves undefined, what of the section 4.12 surface is deferred, and how the 1c library moves onto it
- **Required by:** RFC-0011 section 8, core step 5; ADR-0010 criteria 1c and 3a; ADR-0034 decision 1 ("core step 5 is not in this step")
- **Amends:** ADR-0031 decision 7 and RFC-0011 section 10.7 X3 (`#[jni_on_load]` is no longer `not_in_v0`); ADR-0024 decision 1 (one more use of an `inttoptr` struct pointer in `lower_so`, decision 7 below)
- **Follow-ups:** issue #185
- **Amended by:** ADR-0041 (a message of `throw_new` is transcoded and cut, not trapped on; `std` asks for the local references of its error paths; the reason a `Global<T>` does not outlive a native call; the exact shape of decision 7's pointer; the trap of a missing `ExceptionCheck`)

## Context

After ADR-0034 the interpreter has a JVM (`host.jni`) that names everything CheckJNI aborts on, and the 1c library (`cg-a64/tests/jni/echo.onu`) still made its three string calls as raw JNI inside `unsafe`. Core step 5 is "`std::jni` and `std::js` in Onuri; `text::utf16_to_utf8_lossy`".

Every safe function of `std::jni` is new attack surface: it takes values from safe code and passes them to a JVM that checks almost nothing. RFC-0011 writes the surface with features v0 does not have: methods on foreign types (`env.new_global_ref(r)`), generic functions (`with_local_frame<O, C>`, `Global<T>`), `extern type` handles that are real borrows, `&CStr` and `c"…"` literals, a view inside a `Result` (`Result<&str, StrError>`), and a compare-and-swap on `Atomic`. So the question of this step is which form gives the same guarantees today.

## Decision

### 1. `std::jni` is Onuri source added to every program with a native

`interp/src/front/jni_std.onu` is v0 source. `front::jni::expand` adds it to a program that has an `#[export(jni = …)]` native, next to the glue of ADR-0031; functions the program does not call are pruned. Its JNI calls go through the `JNIEnv` table view the glue already has (`JniXNat`, slots from `ENV_FNS`, which a test compares with jni.h), each inside `unsafe` with its invariant stated.

The surface is free functions, called as `jni::f(env, …)`:

| Area | Functions |
|---|---|
| Strings | `jni::read_str`, `jni::read_str_lossy`, `jni::new_str` |
| Primitive arrays | `jni::new_<p>_array`, `jni::get_<p>_array_length`, `jni::get_<p>_array_region`, `jni::set_<p>_array_region`, for `p` in byte, char, short, int, long, float, double |
| Exceptions | `jni::take_exception`, `jni::throw_new` |
| References | `jni::new_global_ref_<c>`, `jni::new_local_ref_<c>`, `jni::as_object_<c>`, for `c` in object, class, string, throwable and the seven `<p>_array`; the type `Global<T>` |
| Frames | `jni::with_local_frame` |
| VM | `jni::vm`, `#[jni_on_load]` |

v0 has neither methods on these types nor generic functions, so a function that the RFC writes once per type has one name per class or per array family. `Global<T>` is written as in the RFC; the parser maps it to a generated resource per class. A name that is not in the table is `unknown_item`.

Three signatures differ from the RFC because of v0 limits (issue #185 items 6 to 8):

- `jni::read_str(env, s, &mut units, &mut bytes) -> Result<u32, StrError>` gives the number of bytes written; the text is `text::from_utf8(&bytes[0..n])`. v0 cannot return a view inside a `Result`.
- `jni::throw_new(env, class: &str, msg: &str) -> JniError`. The frontend has no `c"…"` literal. `std` checks both strings (strict Modified UTF-8, and a binary class name for `class`) and copies them into 512-byte NUL-terminated buffers of its own, so the JVM never reads a string that safe code terminated. (ADR-0041 decision 1: the message is transcoded to Modified UTF-8 and cut at 511 bytes instead of checked; only the class name traps.)
- `jni::with_local_frame(env, capacity, obj, &mut cx, f)` takes the name of a function. `expand` replaces each call by a call of a generated wrapper for `f`: `PushLocalFrame`, `f(env, obj, cx)`, `PopLocalFrame`.

To revert: delete `jni_std.onu`, `std_source` and the `jni::` path in the parser; `echo.onu` returns to the form of ADR-0031 (`git show 6c21d63:cg-a64/tests/jni/echo.onu`).

### 2. What a JVM leaves undefined, and the rule that keeps safe code from it

This table is the reason for every other decision. "Test" names are in `interp/tests/jni_host.rs` (run-time, on `host.jni`) and `interp/tests/jni_export.rs` (compile-time); the programs are `tests/adversarial/jni_host/std_jni.onu`, which has no `unsafe`.

| What is undefined in a JVM | Rule | Test |
|---|---|---|
| A local reference used after its frame was popped | The callee of `with_local_frame` returns `Result<(), JniError>` and its context type holds no handle (`frame_context_borrows`); no struct, enum, resource or global holds one (`boundary_handle_escapes`, decision 3) | `nothing_leaves_a_local_frame_through_its_context`, `a_scoped_handle_lives_only_in_locals_parameters_and_results`, `std_local_frames_bound_the_references_and_keep_none` |
| A local reference used after its native returned | The same two rules: only a global outlives a native call, and none holds a handle | `a_scoped_handle_lives_only_in_locals_parameters_and_results` |
| A reference or a `JNIEnv` used on another thread | A handle and `&Env` are never a field, a global or part of a task (`boundary_handle_escapes`); `Env` is never copied (ADR-0034) | the same, and `std_global_references_are_deleted_once_and_work_on_any_thread` |
| A JNI call with an exception pending | Every `std::jni` function that makes a call JNI does not allow then starts with an `ExceptionCheck` and traps `jni_exception_pending`; after each call that may throw it checks before the next | `std_makes_no_jni_call_with_an_exception_pending` |
| A copy past a native buffer | The count passed with a pointer is the length of the view the pointer is the first element of (`dst.len()`), or at most the length of a whole array of `std`'s own; a string's length is compared with the buffer before the copy. Nothing relies on the host: for a part of a buffer the test checks that the neighbours are unchanged | `std_arrays_copy_exactly_the_view_they_are_given`, `std_strings_round_trip_and_never_copy_past_a_buffer`, `std_never_trusts_a_length_the_jvm_gives` |
| A range outside a Java array | Checked against `GetArrayLength` before the region call (`ArrayIndexOutOfBoundsException`); a negative length or capacity is never passed on | `std_arrays_copy_exactly_the_view_they_are_given`, `std_local_frames_bound_the_references_and_keep_none` |
| A handle of the wrong class | The class is the handle's type: `read_str` takes `&JString`, each array function its own array type and element type. The only conversion is the upcast `as_object_<c>` | `a_handle_of_another_class_or_none_is_a_type_error` |
| A null reference | Nullable is `Option<&T>` (ADR-0031); a `std` call that gets NULL returns `Err`, so a handle is never null | the same; `std_makes_no_jni_call_with_an_exception_pending` (failing `NewString`) |
| A forged reference | A handle, a `Global<T>` and `Vm` are made, and their bits read, only inside `unsafe`; the helpers of `std` are not named by user code | `std_jni_types_are_opaque_and_its_helpers_private` |
| `ThrowNew` of a class that is not a `Throwable`; a name a JVM reads past | `IsAssignableFrom` first (trap `jni_not_throwable`); both strings checked and copied before any call (trap `jni_bad_name`) | `std_throws_only_a_throwable_by_a_checked_name` |
| A global reference used after `DeleteGlobalRef`, or deleted twice | `Global<T>` is a resource: it moves, is not copied, and its destructor runs once | `std_jni_types_are_opaque_and_its_helpers_private`, `std_global_references_are_deleted_once_and_work_on_any_thread` |
| A global reference never deleted | The destructor runs at scope end, also on the way out of a `?` with an exception pending (`DeleteGlobalRef` is allowed then) | `std_makes_no_jni_call_with_an_exception_pending`, `std_global_references_are_deleted_once_and_work_on_any_thread` |
| `DeleteGlobalRef` on a thread that is not attached | The destructor gets its `JNIEnv` from `GetEnv` and traps `jni_drop_detached` | no safe program reaches it yet: nothing attaches or detaches (below) |
| Detaching a thread that holds live references | `std::jni` has no attach and no detach in this step (decision 6), so safe code cannot detach | — |
| A call through a NULL table slot | trap `jni_no_function` | `std_stops_at_a_jni_function_the_table_lacks` |
| Unpaired `PushLocalFrame`/`PopLocalFrame` | Only the generated wrapper makes the pair; if the push fails, neither the callee nor the pop runs | `std_local_frames_bound_the_references_and_keep_none` |

One thing is left to the JVM, as RFC-0011 section 4.10 has it: a program that makes more local references than its frame holds. ART aborts with a message and HotSpot grows the table; neither is undefined. `host.jni` reports it (`std_jni.onu` cases 14 and 15).

To revert: a rule of this table is removed only together with the function it guards.

### 3. Handles stay ADR-0031's interim structs; where one may be written is checked on types

`extern type` and reference fields are not in v0, so a handle is still a generated struct with the reference in it, and a copy of it is the same reference. The borrow checker therefore does not give `boundary_handle_escapes` for free (RFC-0011 section 4.4). Instead `expand` checks every type the program writes:

- A handle type or `&Env`, at any depth (inside `Option`, an array, a `Vec`, a `Result`), is not the type of a struct, resource or class field, of an enum payload, of a `global` or `const`, or of a parameter, result or annotated local of a task: `boundary_handle_escapes`.
- The context type `C` of a `with_local_frame` callee holds no handle: `frame_context_borrows`.

This is enough because every nominal type is then free of handles, so the only places a handle can be are locals, parameters and results; the frame callee's parameters are fixed and its result is `Result<(), JniError>`; and nothing but a global outlives a native call. A `Global<T>` is not a handle in this sense and may be a field.

It rejects nothing the RFC accepts: the RFC's rule for fields is the same until reference fields exist, and stricter after.

To revert: when `extern type` gives handles real lifetimes, delete `check_handle_places` and `holds_handle`; the tests of the table must then pass by the borrow checker's own diagnostics.

### 4. The pending-exception rule is a check at entry, not a state the compiler tracks

RFC-0011 section 4.7 says a call through `Env` with an exception pending traps `jni_exception_pending`. Each `std::jni` function calls `ExceptionCheck` first (one call through the table, no allocation). `take_exception`, the drop of a `Global<T>` and the pop of a frame make only calls JNI allows with an exception pending, and do not trap. `read_str` also checks after `GetStringRegion` and when `GetStringLength` gives 0 or less, so no call follows a failed one.

To revert: remove `jnix_s_enter`; the host then reports the same programs as errors instead of traps.

### 5. Traps

`std::jni` stops the program with IR `trap N`, through a builtin only generated code may call (`jnix_trap`): 11 `jni_exception_pending`, 12 `jni_bad_name`, 13 `jni_not_throwable`, 14 `jni_no_vm`, 15 `jni_drop_detached`, 16 `jni_no_function`. The interpreter's JNI host names the rule. In a native library the trap is the plain trap instruction: the process stops, without the name (issue #185 item 12; the panic path is Android step 5).

`jni_no_function` is new: a `JNIEnv` table without an entry `std` needs. The 1c library used to return an error there. A JVM's table has every entry, so the difference shows only on a mock; a trap is the answer that cannot be a silent null.

To revert: map the codes to `Err(JniError::Version)` in `jni_std.onu`.

### 6. The `Vm` cell, `Global<T>`, and what is deferred

- **`Vm` cell.** `JNIX_VM: Atomic<u64>`. The generated `JNI_OnLoad` calls `GetJavaVM` and stores the result before it registers a native, in programs that use `jni::vm` or a `Global<T>` (others load exactly as before, which keeps the 1c library's load unchanged). v0's `Atomic` has no compare-and-swap, so the store is "if empty, store"; every writer stores the same `JavaVM*` (a process has one), so the result is what a compare-and-swap from empty gives.
- **`Global<T>`'s destructor** reads the cell, calls `GetEnv` and `DeleteGlobalRef`; `jni_no_vm` and `jni_drop_detached` are its two traps.
- **`#[jni_on_load]`.** `fn f(env: &Env) -> Result<(), JniError>`, at most one, only in a library with a native. The generated `JNI_OnLoad` runs it after the last registration, inside `PushLocalFrame(16)`/`PopLocalFrame`. An `Err`, or an exception it leaves pending, fails the load by the path of section 4.5 (unregister, `JNI_ERR`).
- **Deferred** (issue #185): `vm.attach_current_thread` and `with_local_frame_on` (they need `#[import(c)]` for the `pthread` key); `Global::get` (needs a borrow of two owners; `new_local_ref_<c>` covers it); a place to keep a `Global<T>` across native calls (a `global var` a native reaches is `thread_shared_global`, which the frontend applies to every JNI library since ADR-0041 decision 3; UI slots are Android step 4. The first text here said "a `global` cannot hold a resource", which is false for a fixed collection); the `onCreate` glue's store of `activity->vm`; `std::js`.

Because nothing attaches a thread, every thread that runs safe JNI code is a Java thread, which is always attached. So `jni_drop_detached` and "detach with live references" have no safe path in this step. They must be tested when attach arrives.

To revert: `#[jni_on_load]` back to `not_in_v0` in `parse.rs`; delete `Extra::vm` and the three load entries.

### 7. One more use of an `inttoptr` pointer in `lower_so`

`JNI_OnLoad` has its `JNIEnv*` as a word from `GetEnv`, and `#[jni_on_load]` takes `&Env`. A builtin only generated code may call (`jnix_env_call`) makes the pointer and calls the function through its address. `cg-a64`'s `foreign_struct_ptrs` accepted an `inttoptr` struct pointer only as the base of a read; it now also accepts the `inttoptr` result itself, to the struct `Env`, as an argument of `call_indirect`. That is the pointer a JVM gives a native. A pointer stepped from it stays read-only (spec/ir-v0.md section 4). (ADR-0041 decision 5 narrows this to the one generated shape.)

Both builtins and `jnix_register` are now refused outside a program with a native as well (`private_item`); `jnix_register` was reachable there before.

To revert: remove `env_words` from `foreign_struct_ptrs` and the sentence in spec/ir-v0.md; `#[jni_on_load]` then cannot be lowered to a `.so`.

### 8. The 1c library on `std::jni`

`echo.onu` now has no `unsafe`, no table and no `.raw`: `jni::read_str`, `text::from_utf8`, `jni::new_str`, and `jni::throw_new` for the two refusals. The Java side is unchanged, and so is what Java observes for the 26 cases: the same strings back, `null` for `null`, and `IllegalArgumentException` with the same two messages.

What changed is the order of JNI calls, and the three runners were updated together: `host.jni` (`interp/tests/jni_host.rs`), the mock JVM on `a64-sim` and the static host (`cg-a64/tests/jni_roundtrip.rs`, `cg-a64/tests/jni/host.rs`; both gained `IsAssignableFrom`). An echo now makes `ExceptionCheck, GetStringLength, GetStringRegion, ExceptionCheck, ExceptionCheck, NewString`; a refusal makes `FindClass` twice (the class, then `java/lang/Throwable`), `IsAssignableFrom`, `ThrowNew` and two `DeleteLocalRef`. The differential test of ADR-0034 decision 6 still holds call by call.

Two results differ on a mock that lies, and on no JVM: a negative `GetStringLength` gives `IllegalStateException` (`JniError::Version`) instead of the "longer than 1024" message, and a NULL table slot traps (decision 5).

The real-JVM run (`ONURI_JNI_JVM=1`, CI's `a64-native` job) was not run here: this machine has no AArch64 JDK. CI must confirm that the 26 Java cases pass unchanged with `-Xcheck:jni`, in particular that HotSpot accepts `DeleteLocalRef` after `ThrowNew` and resolves `java/lang/Throwable` from the native's class loader. Both are specified behaviour.

To revert: `git checkout 6c21d63 -- cg-a64/tests/jni/echo.onu` and the three test files.

### 9. `text::utf16_to_utf8_lossy`

`text::utf16_to_utf8_lossy(src: &[u16], dst: &mut [u8]) -> Result<u32, TranscodeError>`: each lone surrogate becomes U+FFFD; only `DstFull` fails. `jni::read_str_lossy` uses it. Lossy is chosen in source, never a default (RFC-0011 section 4.9).

A program with a native now always links the text library, since `std::jni` is built on it; unused functions are pruned.

To revert: delete the function and `read_str_lossy`.

## Evidence

- `cargo test -p onuri-interp --test jni_host`: 41 tests; the 8 `std_…` tests and `jni_on_load_runs_after_the_registrations_in_a_frame_of_its_own` are this step's, with injected faults (`Fault::LengthIs`, `Fault::Throws`, `Fault::NullEntry`) for a JVM that lies or fails.
- `cargo test -p onuri-interp --test jni_export`: 24 tests; four new ones for the compile-time rules.
- `tests/adversarial/jni_host/std_jni.onu`: 50 lines of `expect.txt`, 46 calls on two threads; it also lowers to an AArch64 `.so` (`a64-so ok`).
- `cargo test -p cg-a64 --test jni_roundtrip`: 31 tests; the interpreter and `a64-sim` agree call by call on the migrated library, and the static host passes on `a64-sim`.

## Consequences

- Safe Onuri can read and make Java strings, copy primitive arrays, throw, keep an object for the length of a call and bound its local references, and the 1c library is safe code.
- The form differs from the RFC's in names (free functions, one per class) and in three signatures; a program written today changes when methods, generics and `c"…"` arrive. Issue #185 lists each.
- `Global<T>` cannot yet outlive a native call (ADR-0041 decision 3 has the reason and the tests), so the A4 pattern of section 4.4 is still open.
- Next: Android step 4 (the NativeActivity glue, UI slots, `host.android`'s A1 table) and attach (`#[import(c)]`); then criterion 3a's remaining JNI item is typed member access (RFC-0011 section 11), which is a later RFC.
