# RFC-0016 (draft): JNI libraries: state across native calls, and typed member access

- **Status:** Draft. Nothing here is accepted and nothing is implemented. Written by the core/Android-lane implementing agent because the items below are not specified by accepted text, so they could not be built under ADR-0017 and CONSTITUTION 6.2. It is a list of candidates and questions for Lumina and the reviewers, not a decided design. A sound design of Part B needs its own adversarial soundness review (ADR-0011 decision 9).
- **Author:** core/Android lane (agent)
- **Reviewers:** Android (core, veto); security (CONSTITUTION 6.6); server and embedded for Part C
- **Depends on:** RFC-0011 (sections 4.4, 4.8, 4.12, 9 item 16, 11), RFC-0012 section 4.7, ADR-0031, ADR-0034, ADR-0037, ADR-0041, ADR-0043
- **Would decide:** (A) where a JNI library that has no NativeActivity keeps state, a `Global<T>` included, between native calls; (B) how Onuri calls Java methods and reads Java fields without `unsafe`; (C) what the E3 stack bound means across a C import

## 1. Why this document exists

Criterion 3a of ADR-0010 asks that RFC-0011 be "implemented in the frontend and interpreter". After ADR-0043 the remaining items are of two kinds.

Specified and waiting for an implementing PR: thread attach (RFC-0011 4.8), UI slots and `ui_thread` natives in the NativeActivity model (4.4, 4.8; Android step 4), `Global::get` (4.4; needs `extern type` handles), the panic path (4.7; Android step 5).

Not specified, and so collected here:

| Item | What the accepted text says |
|---|---|
| A. State across native calls in a JNI-only library | RFC-0011 section 9 item 16, open: "How a JNI-only program records its UI thread (for example a `#[cap(ui_thread)]` registration call from Java's main thread). Until then such exports need the NativeActivity model." Section 10.7 S9: "Open: a `Global<T>` lives inside one native call and its frames until then." |
| B. Typed member access | Section 11: "It is not in v0. Until a later RFC, member access is raw JNI inside `unsafe`", with eight requirements a later RFC must meet. |
| C. The E3 bound across an import | Section 4.2 states a rule whose literal reading rejects every `no_heap` export that calls C (ADR-0043 decision 6, RFC-0011 10.7 M9). |

## 2. Part A: state across native calls

### 2.1 The problem

A JNI native runs on any Java thread, and two threads may be in the same native at once (RFC-0011 4.8, S1). So a `global var` a native reaches must be an `Atomic` (`thread_shared_global`), and since ADR-0041 that holds on the interpreter too. Today a JNI library can keep only `Atomic<T>` scalars between calls. It cannot keep:

- a `Global<T>` (a Java object: a listener, a `Context`, a cached class);
- any structure larger than a word (a table, a buffer, a parser state);
- anything on the heap (the heap has no lock; RFC-0012 10.12).

The classic JNI answer, a native peer (`long` handle to a C struct kept in a Java field), needs raw pointers on the Onuri side and a Java field write, which is Part B.

Three shapes of state have to be told apart, because one mechanism does not serve all:

1. **UI-thread state.** Touched only on the Android main thread (View callbacks, an `InputConnection`).
2. **Shared state.** Touched by natives on several threads (a codec called from a thread pool).
3. **Load-time state.** Written once in `#[jni_on_load]`, read afterwards (cached classes, a configuration). Issue #185 notes that a `global var` written only there and read by natives is rejected today, although the JVM runs `JNI_OnLoad` before any native of the library.

### 2.2 Candidates

**A1. A recorded UI thread for JNI-only programs (item 16's own example).**
A native marked as the registration point records the calling thread's id (compare-and-swap from empty, as the `onCreate` glue does in 4.8); `#[cap(ui_thread)]` natives check `gettid()` against it and trap `not_ui_thread`; UI slots (4.4) then work unchanged.

- What it gives: shape 1, with the mechanism 4.4 already specifies.
- The hole to close: Java chooses which thread calls the registration native. For the *slot* rule that is harmless: the rule needs one thread, not the main thread. For `ui_thread` *wrappers* of View calls (section 9 item 14) it is not: they promise the Android main thread. So either the registration native verifies it (`Looper.getMainLooper().isCurrentThread()`, a Java call made by `std`-internal glue, API 23), or the capability is split into "the recorded thread" and "the Android main thread".
- A desktop JVM (the 1c test host) has no `Looper`: there the recorded thread is whatever thread registered, as 4.8 already accepts for `gettid() == getpid()` being false.
- Open: is a second registration from another thread a trap (`ui_thread_changed`, as for `onCreate`) or an `Err`?

**A2. A lock.**
`global M: Mutex<T>` in `std::sync`, built on `pthread_mutex_*` through `#[import(c = "libc.so")]` (ADR-0043). `M.lock()` returns a guard resource; the value is reached only through the guard.

- What it gives: shapes 2 and 3, and shape 1 at the cost of a lock.
- Holes to close, each of which is undefined behaviour in C if left open:
  - *Relock on the same thread.* A default `pthread_mutex_t` relocked by its owner is undefined. A native that holds the guard and calls anything that can re-enter the library (a Java call, an import; N9) can reach it. Use `PTHREAD_MUTEX_ERRORCHECK` and trap on `EDEADLK`, or forbid foreign-reaching calls while a guard is live (the rule B check already exists for global borrows; a guard is one).
  - *Drops under the lock.* Dropping a `Global<T>` calls `DeleteGlobalRef`. It runs no Java code, but the checker treats a call through the `JNIEnv` table as reaching every address-taken function (ADR-0040). Either `std` states the invariant for the calls JNI defines as not re-entering, or values are moved out of the guard and dropped after it.
  - *Static initialization.* `PTHREAD_MUTEX_INITIALIZER` is all zero bytes on bionic and glibc for the default type, not for `ERRORCHECK`; an init-once is needed, which is shape 3 again.
  - *The thread rule.* `check::threads` must learn that a `Mutex<T>` global is thread-safe, and that a pointer into it never outlives the guard (a reference field: needs the borrow checker's holder rules, RFC-0013).
  - *Heap inside the lock.* A `Mutex<Vec<T>>` protects the vector's fields, not the allocator. The heap clause stays, or the native heap gets its own lock (a separate decision with a cost on every allocation).
- Blocking on the UI thread: a lock held by a background native stalls the main thread (A2 of the Android values). The type cannot prevent that; a `try_lock` and a lint can help.

**A3. An init-once cell for load-time state.**
`global C: Once<T>`: `C.set(v)` succeeds once (compare-and-swap on a state word, release ordering), `C.get()` returns `Option<&T>` (acquire). `T` holds no interior mutability, so readers on any thread only read.

- What it gives: shape 3, and it is what `std` already does by hand for the `Vm` cell and the cached classes.
- Holes to close: `JNI_OnLoad` may run twice on one image (a second class loader, ADR-0031 section 6), so a second `set` must be a defined `Err(v)` that gives the value back, never an overwrite under a reader. A `T` with a destructor is never dropped (the library is never unmapped, B6-1), which must be stated. A `Once<Global<JClass>>` read on a thread gives `&Global<JClass>`, usable there because `Global<T>` is shareable (4.8).
- This does not need "written only in `#[jni_on_load]`" to become a compiler-tracked fact, which would be a new context in RFC-0012's rule S.

**A4. Thread-affine slots without a UI thread.**
A slot that records the first thread that uses it and traps on any other. Simple, but it turns a compile-time rule into a run-time trap for every program, and gives nothing A1 does not.

**A5. Java keeps the state.**
The native returns a `long` token and Java passes it back. Safe only with a table inside the library (generation-checked slots), which is shape 2 again and needs A2.

### 2.3 Tentative recommendation

A3 first: it is small, has no blocking and no deadlock, closes the #185 finding about load-time state, and A2 needs it. Then A1 for UI state with the main-looper check. A2 only with its own soundness pass; it is the one with undefined behaviour underneath.

### 2.4 Questions for the maintainer (Part A)

1. Is a JNI-only Android library (no NativeActivity) inside stage 2 at all? Criteria 1b and 1c do not need state across calls; if it is outside, Part A can wait for stage 3 and criterion 3a reads "the specified parts are implemented".
2. A1: must `ui_thread` mean the Android main thread (verified through `Looper`), or "the thread that registered"?
3. A2: is a lock in `std` wanted in stage 2, given that the server lane keeps state in task slots and the embedded lane has `critical`?
4. A3: `Once<T>` as a std type, or a language rule ("a `global` assigned only in `#[jni_on_load]` is read-only afterwards")? The second cannot hold when `JNI_OnLoad` runs twice.
5. Should the precision finding of #185 (a global written only at load) be closed by A3 alone?

## 3. Part B: typed member access

### 3.1 What is there today

Calling a Java method or touching a field is raw JNI in `unsafe { env.raw() }` (4.12). A `std` domain extension may wrap one specific call behind a safe function with constant names (`std_jni_dynamic_name`). So a library that needs `Context.getPackageName()` today needs either `unsafe` or a `std::android` wrapper written and reviewed for it.

### 3.2 A candidate that has no user-visible ids

Passes 3 and 4 found their holes in ids as values (H1, H3, B1 to B3). A design without id values removes the place most of them lived:

```
#[import(jni = "dev.example.Counter.add", static = false)]
extern fn counter_add(env: &Env, this: &JObject, by: i32) -> Result<i32, JniError>;
```

The compiler generates the descriptor from the signature, as for `#[export(jni = …)]`; the generated `JNI_OnLoad` resolves the class and the method id before any native is bound, and fails the load on a mismatch; the id lives in a cell only generated code names. A call is a generated `Call<Type>MethodA` with a hidden `jvalue` array (N4) and the pending-exception check of 4.7.

How it would meet section 11, and what stays open:

| Section 11 | Under this candidate | Open |
|---|---|---|
| 1. Class names (B1) | The target is `pkg.Class.member`, parsed as for exports; no descriptor strings in source | Nested classes (`Outer$Inner`), generics in signatures (erased) |
| 2. Class identity | The class is found in `JNI_OnLoad`, through the loader that loads the library; the receiver is checked with `IsInstanceOf` against that cached class at each call, as export parameters are (U5-1) | The cost of one extra JNI call per method call; whether a handle type narrower than `JObject` can carry the check instead |
| 3. Export receivers (B2) | Unchanged: receivers stay `&JObject`/`&JClass`; the check above is at the call | — |
| 4. Ids typed by class, static-ness, signature (H1) | No id values exist. Static-ness is in the attribute and checked at load (`GetStaticMethodID` or `GetMethodID`), as for exports | A superclass method is found by `GetMethodID` (X4): must the declaring class be exact? |
| 5. Access control and `final` (B3) | The load checks, through reflection made by `std`-internal glue, that the member is `public`, its class is `public`, and it is not `<init>`/`<clinit>`; field writes refuse `final` | **The hard one.** Which classes may be targets at all: only the app's own (the same deny list as `jni_export_platform`)? Then `Context.getPackageName()` is still not reachable, and the platform needs curated `std::android` wrappers. Or a platform allowlist, which is a list someone must own |
| 6. Nullable results (H3) | Every object result is `Option<&T>` with the call's lifetime (`jni_nullable_result`) | Needs handles with real lifetimes (`extern type`), or the result is as unsound as `Global::get` is today |
| 7. Storing ids | Nothing to store | The cells are written at load; a failed load after a class is cached (X6) |
| 8. Class lookup off Java threads | Lookup happens only in `JNI_OnLoad` | A library loaded by NativeActivity without `JNI_OnLoad` (H6) has no lookup point: the `onCreate` glue would need the activity's class loader |

Things this candidate does not answer: Java code run by the call may re-enter any export (N9 applies; the E3 bound of Part C); a method that blocks or runs on the wrong thread (`ui_thread` wrappers, section 9 item 14); constructors (`NewObject`), which B3 singled out; object arrays; fields at all (reads race with Java writers, which is defined in Java but must be said).

### 3.3 Questions for the maintainer (Part B)

1. Is typed member access wanted before stage 3? Criterion 3a names 1c and 2d as its users, and neither calls Java.
2. Targets: app classes only, or platform classes too? If platform classes, who owns the allowlist?
3. Is "no id values, everything resolved at load" acceptable as the direction, or is a first-class `MethodId<C, Sig>` (section 11 item 4) the intended shape?
4. Must `extern type` handles (real lifetimes) land first? The draft assumes yes: without them item 6 cannot hold.
5. Who runs the adversarial soundness review, and on what: text first (as passes 1 to 6), or an implementation on `host.jni` with the corpus (as #171, #188 and #195 were reviewed)?

## 4. Part C: the E3 bound across a C import

RFC-0011 4.2: for a call that can run foreign code that may call back, "the bound adds the largest bound among the exports and address-taken functions that foreign code could enter, since it may re-enter one of them; a cycle through re-entry is reported as unbounded."

A `no_heap` export `E` that calls an import: foreign code may re-enter `E`, so `E` is on a cycle through re-entry, so `E` is unbounded. `bound(N)` does not help, because the count of frames it promises says nothing about what foreign code does. Under this reading no `no_heap` export may call C.

Candidates: (C1) keep the literal rule and accept that `no_heap` libraries with C calls have no stack bound (then say so: the error should be a missing-bound report, not a rejection of the program); (C2) an attribute on the import declaration, a trust point like the signature, that says the function does not call back (`#[import(c = "libc.so", leaf)]`), with re-entry counted for every other import; (C3) count one level of re-entry and say so.

Question: which, and does it need to be decided before imports are used by a `no_heap` library that ships (none exists today)?

## 5. What an accepted version of this RFC would add

Nothing is proposed for acceptance yet. For orientation only: Part A would add a std type or two (`Once<T>`, perhaps `Mutex<T>`), one attribute for the UI-thread registration native, and a change to `check::threads`; Part B would add `#[import(jni = …)]`, generated load-time checks and calls, one or two diagnostics (`jni_nullable_result`, an access-control error), and depends on `extern type`; Part C would add either nothing, or one attribute argument and a change to `check::stack_bound`.

## 6. References

- RFC-0011 sections 4.2, 4.4, 4.5, 4.7, 4.8, 4.11 (N4, N9), 4.12, 9 (items 14, 16, 17), 10.5 (passes 3 and 4: H1, H3, B1 to B3), 10.7 (S9, M9), 11
- ADR-0011 decision 9 · ADR-0017 · ADR-0030 · ADR-0031 (X4, X6) · ADR-0034 · ADR-0037 · ADR-0040 · ADR-0041 decision 3 · ADR-0043 decision 6
- Issue #185 (comment of 2026-12-06, item 2) · RFC-0012 sections 4.7, 10.12 · RFC-0013 (holders)
- JNI Specification (Java SE 17), chapters 2 and 4 · POSIX `pthread_mutex_lock` (relock by the owner of a default mutex is undefined)
