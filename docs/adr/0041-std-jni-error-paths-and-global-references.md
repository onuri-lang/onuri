# ADR-0041: `std::jni` follow-ups: error paths that cannot abort or overflow, and no `Global<T>` in a `global`

- **Status:** Accepted
- **Date:** 2026-12-07
- **Decided by:** the core/Android-lane author under ADR-0007 principles 2, 3 and 6 (agent); reported after the fact (ADR-0017). Decisions 1, 2, 5 and 6 answer findings of the review of #188 (issue #185, comment of 2026-12-06). Decision 3 applies RFC-0011 section 4.8 as written; decision 4 adds tests only.
- **Decides:** what `jni::throw_new` does with a run-time message; how `std::jni` gets the local references its own error paths need; whether a `global` may keep a `Global<T>` across native calls; the exact IR shape in which `lower_so` takes the load-time `JNIEnv*`; the trap of a missing `ExceptionCheck`
- **Amends:** ADR-0037 decisions 1, 2, 6 and 7 and its consequence "`Global<T>` cannot yet outlive a native call" (the claim holds, for another reason than the one given); RFC-0011 section 10.7 rows S3 and S9, new rows S10 to S12
- **Follow-ups:** issue #185
- **Amended by:** ADR-0043 (decision 2: the glue traps `jni_no_function` on a table without one of its four entries instead of going on; decision 3: the heap clause, added below; the `MaxJNILocalCapacity` note, added below; decision 5: `@jnix_load`'s callers)

## Context

The review of #188 approved `std::jni` (ADR-0037) and left six findings. Two of them let a caller of a library stop or break it from outside, with safe code on both sides:

- `jni::throw_new` takes a run-time `&str` since v0 has no `c"…"` literal. A message with a scalar above U+FFFF, a U+0000 or more than 511 bytes trapped `jni_bad_name`. A library that puts text Java supplied into an exception message could be aborted by whoever chose the text.
- `throw_new` makes two class references, and the array functions and the glue reach it or make one of their own. Inside `jni::with_local_frame(env, 0, …)` the strict host reported a local reference table overflow instead of raising the exception: the caller cannot see that `std` needs room.

A third finding was a false statement: ADR-0037 said a `global` cannot hold a resource, so a `Global<T>` cannot outlive a native call. A `global var G: FixedVec<Global<JString>, 4>` used inside `critical` was accepted and ran on the interpreter.

## Decision

### 1. A message is transcoded and, past 511 bytes, cut with a mark; only a class name traps

`jni::throw_new(env, class, msg)` writes `msg` into its 512-byte buffer as Modified UTF-8 (`jnix_s_msg` in `interp/src/front/jni_std.onu`): U+0000 becomes `C0 80`, a scalar above U+FFFF becomes the two three-byte forms of its surrogate pair, everything else is copied. If the result is longer than 511 bytes it is cut at a scalar boundary of the output (a surrogate pair is one unit and is never split) so that at most 508 bytes are left, and U+2026 `…` is put after them. The string is always NUL-terminated inside the buffer. No message traps.

Why transcode and cut, and not return `Err`: `throw_new` is itself the error path, and its result type is `JniError`, the error the caller is about to return. A second way to fail there would have to be either a trap (the defect being fixed) or a different exception than the one the program asked for. Java gets the class the program named and the message it gave, as Java would see the same string (`"😀"` is that pair in Java). The cut is not silent (ADR-0007 principle 2): a message that was cut ends in `…`, and one that was not is byte for byte what the program passed. A message that itself ends in `…` and is not longer than 511 bytes is the one case the mark does not tell apart; the length does (a cut message is 506 to 511 bytes long).

Why 511 bytes stay: the buffer is the `&[u8; 512]` the `JNIEnv` table view declares for `ThrowNew`, the same one as for names. A longer buffer is a later change of that one type.

The class name still traps `jni_bad_name` when it is not a binary class name in strict Modified UTF-8 (RFC-0011 section 4.12, B5-3): it is the program's choice of class, not data, and there is no class to throw instead.

The transcoder is total. A `&str` is valid UTF-8 by construction: safe code makes one from a literal, from `text::from_utf8` (which validates) or as a part of one at scalar boundaries; only `unsafe { text::from_utf8_unchecked(…) }` breaks that. The function does not rely on it: a byte that is not part of a well-formed sequence (a stray continuation byte, a truncated or overlong form, an encoded surrogate, a value above U+10FFFF) becomes U+FFFD, and every index is below a bound tested before it. So there is no input it stops on and none it passes on unchecked.

What a JVM leaves undefined here, and why safe code cannot reach it:

| Undefined | Why unreachable | Test |
|---|---|---|
| A message that is not Modified UTF-8, or that a JVM reads past (`E0 00`, no NUL) | The JVM reads only `std`'s buffer, which `jnix_s_msg` wrote: strict Modified UTF-8 of at most 511 bytes and then zeros. `host.jni` reads it as a JVM does and refuses anything else | `std_throw_new_takes_any_run_time_message` (30 lengths and patterns, 6 strings from Java), `a_str_that_is_not_utf8_is_still_a_well_formed_message` |
| A class that is not a `Throwable`, or a name that is not a class name | unchanged: `jni_bad_name`, `jni_not_throwable` | `std_throws_only_a_throwable_by_a_checked_name`; `msg 9` in `std_errors.onu` |

To revert: in `jnix_p_throw_new`, check the message with `jnix_s_mutf8(&mut m, msg.as_bytes(), false)` again and trap 12; delete `jnix_s_msg`.

### 2. `std` asks for the local references of its own error paths

`throw_new` calls `EnsureLocalCapacity(2)` after its entry check and before the first `FindClass`, and deletes both class references before it returns (it did already). The glue's `jnix_n_throw` (the `IllegalStateException` for an `Err` with nothing pending, and the `IllegalArgumentException` for a parameter of the wrong class) calls `EnsureLocalCapacity(1)` before its `FindClass`. If `EnsureLocalCapacity` fails with its `OutOfMemoryError` pending (the JNI specification; ART), nothing is looked up and that error is what Java sees. If it fails with nothing pending (HotSpot returns `JNI_ERR` without an exception for a capacity it refuses, which 1 and 2 never are), `throw_new` returns `JniError::OutOfMemory`, and the glue goes on to its `FindClass` and throw, so Java never gets a silent result. In `std`, a table without the entry traps `jni_no_function`; the glue went on without it, as it did for its other entries, which gave Java 0 with no exception on a table without `FindClass`, `ThrowNew` or `ExceptionCheck` (review of #195). *Amended by ADR-0043 decision 1:* the glue traps `jni_no_function` for each of its four entries.

A JVM may refuse the capacity without throwing. HotSpot does when the request is above `-XX:MaxJNILocalCapacity` (default 65536): with `-XX:MaxJNILocalCapacity=1`, `EnsureLocalCapacity(2)` returns `JNI_ERR` and nothing is pending. `throw_new` then returns `JniError::OutOfMemory` without having thrown what the program asked for, and when the native returns that `Err` the glue throws `IllegalStateException("onuri: JniError::OutOfMemory")`: the program's exception is replaced by one that names why. That is defined and loud (Java sees an exception, never a silent result), and it happens only under a limit the person running the JVM chose below what JNI guarantees a native (16). `host.jni` and the mock model it with a failing `EnsureLocalCapacity` (`std_error_paths_need_no_room_in_the_callers_frame`).

Why this and not the two alternatives: deleting the references earlier does not help, since `IsAssignableFrom` needs both at once; and a frame wrapper that reserves two slots would fix only frames, not a native that filled its own 16 entries (`full 15` in `std_errors.onu`, which the glue's `FindClass` overflowed). `EnsureLocalCapacity` is the JNI function for exactly this, costs one call on a path that is already throwing, and is what `-Xcheck:jni` expects before locals beyond the guaranteed 16.

The rule a program can rely on: **a `std::jni` function needs room in the caller's frame only for a reference it returns** (`new_str`, `new_<p>_array`, `new_local_ref_<c>`, `take_exception`: one each). Every error path works at any capacity, also 0. A local the caller asks for in a full frame is still the program's defect and the JVM's to report (RFC-0011 section 4.10; `frames 9 0`).

`EnsureLocalCapacity` is not allowed with an exception pending; `throw_new` has trapped `jni_exception_pending` before it, and the glue's callers have checked that nothing is pending.

Tests: `std_error_paths_need_no_room_in_the_callers_frame` (capacity 0 and 1, nested frames, the calls in order, a failing and a missing `EnsureLocalCapacity`, the full native frame), `every_array_family_throws_its_errors_in_a_frame_of_no_capacity` (7 families, 3 error paths each).

To revert: remove `jnix_s_ensure` and its call, the `EnsureLocalCapacity` entry of `NATIVE_ENTRIES` and the three lines in `jnix_n_throw`; a program then needs two free entries wherever a `std` function may throw.

### 3. A `global` does not keep a `Global<T>`: the thread rule applies to every JNI library when it is compiled

The false statement first. A `global var` may hold a fixed collection of resources (`FixedVec<R, N>`, `FixedMap<K, R, N>`); only a heap collection is `global_holds_resource`, and a bare resource has no initializer. So `global var G: FixedVec<Global<JString>, 4> = FixedVec::new();` with `critical { let _ = G.push(g); }` in a native compiled, and on `host.jni` the reference lived across calls and threads.

It must be rejected, and RFC-0011 section 4.8 ("Concurrent entries", S1) already says so: a JNI export that is not `ui_thread` can run on any thread, at the same time as another call of itself, so a `global var` it reaches must be an `Atomic`, and "`critical` does not count here, because it masks interrupts and does not lock between threads" (`thread_shared_global`). Two Java threads in `G.pop()` at once read the same length and both get the same reference: `DeleteGlobalRef` twice, which a JVM leaves undefined, from safe code. `cg-a64` refused the library for that reason (`lower_so` runs `check::threads`), which is why it "did not lower". The interpreter accepted it because the thread rule "needs the target" and the interpreter counted as one thread.

Decision: **a library with a `#[export(jni = …)]` native is a program for a target with threads on every backend.** The frontend runs `check::threads(module, false)` on it when it is compiled (`front::jni::thread_rule`, called by `link`). JNI exists only inside a JVM, a JVM has threads, and `host.jni` models them; there is no one-thread target for such a program. What the interpreter accepts and runs is then what can be built, which is what a reference implementation is for. The diagnostic is the existing one with a `fix` that names `Atomic<T>` and says where a `Global<T>` lives.

This is not "reject now, relax later" in the sense of ADR-0007 principle 3: the code is not safe (two threads, one unlocked collection), on any JVM. The safe form is the RFC's: a UI slot (`#[cap(ui_thread)] global var … : Option<R>`, section 4.4) used from `ui_thread` exports, whose entry check needs the recorded UI thread of the NativeActivity model (Android step 4; a `ui_thread` native is `not_in_v0` until then). So until Android step 4 **a `Global<T>` lives inside one native call and the frames it opens**, as ADR-0037 said; the reason is `thread_shared_global`, not `global_holds_resource`.

No other program of the corpus changes its verdict: one moves from "accepted, does not lower" to rejected (`jni_export/plain_global_via_callee.onu`, written to show exactly this rule), and every JNI program that lowered before still compiles.

**The heap clause runs too** (added by ADR-0043; a behaviour change of #195 this text did not state). `check::threads` has two clauses: a `global var` reached from an any-thread entry must be an `Atomic`, and code reached from one must not allocate or free on the heap, because the native heap is one global with no lock (RFC-0012 section 10.12). Running the rule in the frontend runs both. So a native that uses a heap collection, also a local one (`var v: Vec<u32> = Vec::new(); v.push(1);`), is now `thread_shared_global` ("`@drop.Vec<u32>` may allocate or free on the heap and is reached from …") when it is compiled, on the interpreter as well. `cg-a64` refused such a library before #195 already, so no library that could be built changes; what changes is that the interpreter no longer runs it. The diagnostic's `fix` for a JNI library names what a native can write today (a fixed collection or an array), not `#[cap(ui_thread)]`, which is `not_in_v0` for a native until Android step 4 (test: `natives_run_on_any_thread`).

**The drop paths, checked anyway.** The rule is the only thing between safe code and this shape, so the shape was run with the rule off (`front::jni::with_one_thread`, for tests of the host only; `cg-a64` applies the rule again to whatever it lowers). One call at a time, on `host.jni`, which refuses a second `DeleteGlobalRef` of a reference and any use after it:

| Path | Result |
|---|---|
| `G.clear()`, `G.truncate(1)`, `let _ = G.pop()`, `G.swap_remove(0)`, each on another Java thread than the one that made the references, then again on the emptied collection | each reference deleted once; a second pass deletes nothing |
| `G.pop()` and a use of the value through `new_local_ref_string` | the object is the string that was kept; deleted once after the use |
| `M.insert(7, g)` over a key that is there, `M.remove(&7)` | the old value is given back and dropped once; the rest once |
| `G = FixedVec::new()`, `M = FixedMap::new()` (assignment over the whole global) | before ADR-0040 (on 4ddd18e): each reference deleted once. Since ADR-0040: `global_reentrant_drop` at compile time, with or without the thread rule |
| `G.clear()` from a C export on a thread Java did not start and that is not attached | trap `jni_drop_detached` before any `DeleteGlobalRef`; the references are still live |

So there is no double `DeleteGlobalRef` and no drop on a detached thread that goes unnoticed in this shape; what is unsound is only the concurrency, which the rule rejects. ADR-0040 (#189, issue #187) rejects the assignment form by itself: a whole-global assignment drops in place, and the destructor of a `Global<T>` calls the JVM through the `JNIEnv` table, which for the checker may reach every address-taken function, among them the native's glue, which uses the global. That is conservative for this destructor (`DeleteGlobalRef` runs no Java code and re-enters nothing) and costs nothing here, since the thread rule rejects every form.

Tests: `natives_run_on_any_thread` (`interp/tests/jni_export.rs`: a plain global, through a helper, in `critical`, from `#[jni_on_load]`, `FixedVec` and `FixedMap` of `Global<JString>`, the heap form, the controls), `a_global_reference_in_a_global_is_refused_and_would_be_deleted_once` (`interp/tests/jni_host.rs`), `tests/adversarial/jni_host/global_in_global.onu`.

To revert: delete the call of `thread_rule` in `front::modules::link`. A JNI library that shares a plain global is then accepted by the frontend and the interpreter again and refused by `cg-a64`.

### 4. `std::jni` runs as AArch64 code, call by call against the interpreter

Tests only. The mock JVM of `cg-a64/tests/jni_roundtrip.rs` gained `PushLocalFrame`/`PopLocalFrame` (a stack of frames, each with its capacity; a pop frees the frame's references; a native that returns with a frame pushed is an error), `NewLocalRef`, `GetArrayLength` and the 21 primitive array functions (elements shared by every reference to the array, the family checked, a range outside the array raises).

`std_jni_runs_as_aarch64_code_and_agrees_with_the_interpreter` and `std_jni_error_paths_run_as_aarch64_code_and_agree_with_the_interpreter` run every `// jni:` call of `std_jni.onu` (45) and `std_errors.onu` (41) on `host.jni` and, lowered by `lower_so`, on `a64-sim`: the same JNI calls in the same order, the same result, the same pending exception, at load and for each call. A call the interpreter stops with a `std::jni` trap must stop at a trap instruction (7), and one `host.jni` refuses for more locals than the frame holds must be refused by the mock (3). This executes what was only lowered before: frames, `Global<T>` made and dropped, `#[jni_on_load]` through `jnix_env_call`, the `Vm` cell (`GetJavaVM`, `GetEnv`), the array functions of all seven families, and `throw_new`.

To revert: delete the two tests; the mock's additions are unused then.

### 5. `lower_so` takes the load-time `JNIEnv*` in exactly the generated shape

ADR-0037 decision 7 let an `inttoptr` result to a struct named `Env` be an argument of `call_indirect`. As implemented that was any struct of that name in any C library, in any function, to any `call_indirect`, any number of times. `cg-a64` now accepts it only as (`env_call` in `cg-a64/src/lower.rs`):

```
fn @jnix_load(%env: u64) -> i32          ; not an export
    %fp = func.addr @jnix_on_load_w      ; fn @jnix_on_load_w(ptr<{Env}, private>) -> i32, not an export
    %p = inttoptr %env, ptr<{Env}, private>
    %r = call_indirect %fp(%p)
```

The three instructions are next to each other in one block; `%p` and `%fp` have no other use; `%env` is the function's own parameter; `Env` is the one-word struct; the function holds no other `inttoptr` to a struct named `Env`. Any other shape is foreign memory like any other, which no call takes. *Added by ADR-0043:* every `call @jnix_load` is in the function exported as `JNI_OnLoad`, and no `func.addr` names `@jnix_load`, so the word is the one `GetEnv` wrote.

On "pointer mutability": IR pointers have none (`&Env` and `&mut Env` are one IR type), so the backend cannot pin it. What it pins is the type (`private`, not volatile, the layout). The frontend builtin `jnix_env_call` now takes exactly the source type `fn(&Env) -> i32`; only generated code may name it (`private_item`).

Negative tests, as edits of the IR of a library that lowers (`the_load_time_env_pointer_is_accepted_in_one_shape_only`; IR text has no struct types, so the cases are edits of the module, each still accepted by the verifier): the call in a function of another name; in the load made an export; to another callee of the same type; a second `call_indirect` with the pointer; an address that is not the parameter; another instruction between the cast and the call; a second `Env` pointer in the function; and, on a module of the three functions alone, a struct of another layout or another name (refused by this check), a volatile pointer and another address space (refused by the older rule for `inttoptr`).

To revert: restore `env_words` in `foreign_struct_ptrs` (`git show 4ddd18e:cg-a64/src/lower.rs`).

### 6. A table without `ExceptionCheck` traps `jni_no_function`

`std` used the glue's `jnix_n_pending`, which counts a missing entry as "pending", so the entry check trapped `jni_exception_pending` (11) on a table without `ExceptionCheck`. `std` now has its own `jnix_s_pending`, which traps `jni_no_function` (16) there. The glue's function is unchanged: on its paths "pending" is the fail-closed answer and there is no trap to give. Test: `std_stops_at_a_jni_function_the_table_lacks` (three functions with a NULL `ExceptionCheck`).

To revert: replace `jnix_s_pending` by `jnix_n_pending` in `jni_std.onu`.

### 7. Attach is not in this step

`vm.attach_current_thread()` and `jni::with_local_frame_on` (RFC-0011 section 4.8) need three things v0 does not have, none of them small:

1. `#[import(c)]` in the frontend (the attribute does not parse), for `pthread_key_create`, `pthread_once` and `pthread_setspecific`, and a callback type for the key destructor.
2. A per-thread attach count. v0 has no thread-local storage; the count has to live behind the `pthread` key, so it depends on 1.
3. `AttachCurrentThread`/`DetachCurrentThread` in `std`'s view of the invocation table, and a guard resource whose drop is the detach. `host.jni` already models native threads, attach, detach and stale `JNIEnv`s (`a_native_thread_attaches_and_detaches`), so the tests have a host.

Until then no safe code attaches or detaches, so `jni_drop_detached` is reachable from safe code only through a C export of a JNI library that drops a `Global<T>`; decision 3 leaves such an export nothing to drop.

To revert: nothing was added.

## The 1c library and the real JVM

`echo.onu` and the Java side are unchanged. What Java observes for the 26 cases is unchanged: the same strings, `null` for `null`, `IllegalArgumentException` with the same two messages. One JNI call was added on the two refusal paths: `EnsureLocalCapacity(2)` before the first `FindClass` of `throw_new`. The three runners were updated together (`host.jni`, the mock on `a64-sim`, the static host), and the differential test of ADR-0034 decision 6 still holds call by call.

Not run here: the real-JVM run (`ONURI_JNI_JVM=1`, CI's `a64-native` job); this machine has no AArch64 JDK and no `qemu-aarch64`. CI must confirm that the 26 Java cases pass unchanged under `-Xcheck:jni`, in particular that HotSpot's checked `EnsureLocalCapacity(2)` returns `JNI_OK` in a native frame and that the two refusals still arrive as `IllegalArgumentException` with their messages. Both are specified behaviour (JNI specification, "EnsureLocalCapacity").

## Evidence

- `cargo test -p onuri-interp --test jni_host`: 46 tests (5 new, 2 extended).
- `cargo test -p onuri-interp --test jni_export`: 24 tests (`natives_run_on_any_thread` rewritten).
- `cargo test -p cg-a64 --test jni_roundtrip`: 34 tests (3 new).
- `tests/adversarial/jni_host/std_errors.onu` (41 calls on two threads, accepted, lowers to a `.so`), `global_in_global.onu` (rejected, `thread_shared_global`); `jni_export/plain_global_via_callee.onu` is now rejected by the frontend; `std_jni.onu` case 10 throws instead of trapping.

## Consequences

- A library can put any text into an exception message and throw from a frame of any capacity; neither can be turned into an abort or an overflow by its caller.
- The interpreter no longer runs a JNI library that no backend builds for a thread-rule reason.
- Keeping a Java object across native calls is still open (RFC-0011 section 10.7, S9): it needs UI slots and `ui_thread` natives (Android step 4), or a lock.
- Next for criterion 3a: `#[import(c)]`, then attach (decision 7); typed member access is a later RFC (section 11).
