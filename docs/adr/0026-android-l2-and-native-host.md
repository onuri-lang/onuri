# ADR-0026: Android L2 and the native test host (criterion 1b)

- **Status:** Accepted
- **Date:** 2026-12-04
- **Decided by:** the Android-lane author under ADR-0007 principle 2. Each decision implements text that is already accepted (ADR-0010 1b, RFC-0011 §4.8, spec/ir-v0.md §5) or is a test-side choice that is easy to reverse (principle 6).
- **Decides:** how L2 is written and modelled, how A7 becomes a compile error, and how the native test host of criterion 1b is built and run
- **Required by:** ADR-0010 criterion 1b and decision 7; domains/android/VALUES.md A1, A4, A7 and L2; RFC-0011 §4.8 ("a background thread posts its result to the UI thread instead (Android L2)")

## Context

Criterion 1b asks for L1 and L2 as `.so` files, run by a test host built natively on the arm64 runner through the NativeActivity callback table (A1), with stub `libandroid` and `liblog` libraries. The checks are: the framebuffer log and event trace match the interpreter's; the A4 destroy variant; the A7 compile error. On 2026-12-03, L1 met this on a64-sim (#104). L2 did not exist, and neither did the native host. PR #153 moves the `a64-native` CI job to an arm64 runner (`ubuntu-24.04-arm`).

Three things had to be decided:

- **What "background work" is.** Onuri has no thread API. RFC-0011 §4.8 says that in a program with foreign entries, task pools live on the UI thread, and a background thread posts its result to the UI thread.
- **How A7 becomes a compile error.** The spec already said that a `cap(ui_thread)` function "may be called only from functions with `ui_thread`", but marked the rule "not enforced yet". Only the pointer form was checked (ADR-0022, #128).
- **How the native host is built**, given CONSTITUTION 2.1 (no third-party build tools). ADR-0010 calls it "built natively" without saying how. The agents' machine is x86-64 and has no arm64 C toolchain or sysroot.

## Decision

### 1. L2 uses the NDK's own threads and looper: `pthread_create`, a pipe and `ALooper_addFd`

`litmus/android/l2-activity.onu` works like this:
- A touch starts one job. The UI thread makes a pipe, has its looper watch the read end (`ALooper_addFd` with a callback), and starts a thread with `pthread_create`.
- The thread's start routine, `work`, computes the job's color, writes it to the pipe, and closes the write end.
- The looper then calls `on_result` on the UI thread. It reads the result, joins the thread, closes the read end, and draws.
- A result that arrives while the activity is paused, or while it has no window, is kept and drawn later.
- `onDestroy` with a job in flight removes the looper registration, joins the thread, and then closes the read end. So the thread never writes into a closed pipe (on a device, SIGPIPE would kill the process), and nothing survives the activity (A4).

L2 calls `ALooper_removeFd` only on the UI thread, which is the looper's own thread. Android's documentation warns that a callback may run one last time after `removeFd` when the removal is made from another thread while a dispatch is under way. That case cannot arise here, so L2 does not depend on it. A callback that did run late would find `BUSY` false or a different `RFD` and return 0.

This is how native Android code posts to the UI thread without Java; `native_app_glue` uses the same pipe-and-looper pattern. The imports come from three NDK libraries. `pthread_create`, `pthread_join`, `pipe`, `read`, `write` and `close` come from bionic's `libc.so`, so the stub set is `libandroid.so`, `liblog.so` and `libc.so`. ADR-0010 names only the first two, because L1 imports only from those.

`work` is passed to `pthread_create` as an RFC-0011 function pointer (`unsafe fn(u64) -> u64`), not with `export_addr`. So the address-taken function is an any-thread root of `check::threads`, and a `ui_thread` function cannot be passed (it does not convert to a plain pointer). What C reads back (the callback table, a window's pixels, the looper callbacks) stays on RFC-0014's interim form, as in L1.

**C9 is not needed for 1b.** RFC-0011 §10.7's C9 (the write half of raw dereference, so that the callback table can be filled through a `#[layout(c)]` struct) is the L1 migration off `export_addr`. Criterion 1b does not require that migration. L1 and L2 meet 1b with RFC-0014's interim binding, which is accepted (ADR-0014), and C9 stays open for that migration.

To revert: delete `litmus/android/l2-activity.onu`, its tests, and the libc and looper-fd functions of the model. Criterion 1b's L2 is then open again.

### 2. The model runs background threads at script steps; a join runs a pending thread

`onuri_interp::native_activity` (the platform model that the interpreter, a64-sim and the native host share) gains:
- threads;
- pipes, with descriptor numbers that are never reused, so a stale descriptor is always caught;
- descriptors watched by the UI looper.

A thread runs at a `Work` step of the script, to completion. A `pthread_join` of a thread that has not run yet runs it inside the join (`Reply::Run`): the interpreter does this through `Ext::Call`, a64-sim through a nested call on a stack of its own, and the native host on a real thread. `WorkUndelivered` models a thread that finishes while the UI thread is busy, so the next callback (`onDestroy`) runs before the looper delivers the result. So the trace is deterministic, and every interleaving that matters to the lifecycle is a script:
- the work finishes while the activity is resumed;
- it finishes while the activity is paused;
- it finishes while the activity has no window;
- the activity is destroyed while the work is pending;
- the activity is destroyed after the work finished but before its result was delivered.

The model's run-time rules are backstops behind the compile-time A7 rule:
- the window and input-queue functions are UI-thread only;
- threads are started and joined only from the UI thread;
- a write to a pipe whose read end is closed is an error (on a device, SIGPIPE);
- a read that would block the UI thread is an error;
- a descriptor cannot be closed while the looper watches it;
- after `onDestroy`, no thread may be unjoined and no descriptor may be open or watched (A4).

To revert: remove `Step::Work`, `Step::WorkUndelivered`, `Reply::Run`, `Ext::Call` and `Host::reentered`, and remove the libc and looper-fd functions from `SIGNATURES`.

### 3. A7: UI-only code is called only from code that runs on the UI thread

`check` now enforces the rule that spec/ir-v0.md §5 already stated (it was marked "not enforced yet"). UI-only code is:
- a `cap(ui_thread)` function;
- a `cap(ui_thread)` extern (`#[cap(ui_thread)] extern fn` declares a UI-thread-only C function);
- the `#[entry]` function, which is the main context and so the UI thread of a program that has one (RFC-0012 §4.7.3; RFC-0011 §4.8, the `native_app_glue` loop).

Code that may run off the UI thread is every function reachable over call edges from a root that is not UI:
- an `#[export]` without `#[cap(ui_thread)]`;
- an address-taken function without it (a thread's start routine);
- an interrupt handler;
- a kernel.

A call from such code to UI-only code is a `capability` error (`cap` = `ui_thread`, with a `via` key).

Every other function runs only on the UI thread and needs no mark. That includes a helper reached only from `ui_thread` code or the entry, and compiler-generated code: drop glue of a resource nested in a struct, an `Option` or a `Vec`; collection methods; `main.body` of a `Result` entry. So the checker is precise (ADR-0007 principle 3) and never asks the user to mark code they cannot name. An error inside generated code is reported at the user's own call or drop that reached it (review of #154, B1).

The rule does not depend on the target. On Wasm every entry runs on the one thread, so `#[export] fn a() { u(); }` with a `ui_thread` `u` is safe there. It is now rejected anyway, and the fix is to mark `a` `#[cap(ui_thread)]`, which costs nothing on Wasm. A7 says UI-thread-only APIs are type-checked. A rule that held on some targets only would let a library that is correct on Wasm become a data race when built for Android. The adversarial case `att109_s10` changes verdict accordingly.

The types close the pointer route: `work` is an `unsafe fn(u64) -> u64`, which no `ui_thread` function converts to. The interim `export_addr`, a `u64` handed to C inside `unsafe`, can still hide a `ui_thread` export. So the platform model refuses a `ui_thread` (or entry) function as a thread's start routine at run time (`check_start`), on all three hosts (review of #154, N1). The claim "A7 is a compile error" holds for code written with RFC-0011's function pointers; for the interim binding, the run-time backstop holds instead.

To revert: delete the reachability block at "A7 (domains/android/VALUES.md …)" in `interp/src/check.rs` and the `ui_thread` test in `check_start`, and restore "not enforced yet" in spec/ir-v0.md §5.

### 4. The native host: an executable that `cg_a64` assembles, run by the system's dynamic loader, with stub libraries that answer through the model

There is no C host and no third-party build tool. The test writes:
- the Onuri library;
- three stub libraries, each a shared object assembled with `cg_a64::asm` and written with `cg_a64::elf_so`, under its NDK `DT_SONAME`, defining the model's functions of that library;
- a host executable, built the same way. It is an `ET_DYN` with an entry point, whose `DT_NEEDED` is the Onuri library and whose one import, `ANativeActivity_onCreate`, is bound through a GOT slot (`R_AARCH64_GLOB_DAT`).

The test starts the host as `ld-linux-aarch64.so.1 --library-path DIR host`. So the system's glibc loader maps the library, loads the stubs as the library's `DT_NEEDED` entries, and binds every import before `_start` runs (`DF_BIND_NOW`). An import that no stub defines makes the loader refuse the library.

The stubs do no platform work. Each one sends its arguments to the test process and returns the answer of the same `World` model that the interpreter and a64-sim run. The test process implements `Platform` over a small protocol on the host's standard input and output. So the three traces come from one model and are compared event by event. The host process is a hostile but conforming C caller and callee:
- junk in X8–X18, X19–X28 and D8–D15, and checks on X18, X19–X28, D8–D15 and SP after every call;
- junk above every `int` argument and result;
- clobbered caller-saved registers after every stub;
- a check of SP's alignment at every stub entry, made before the stub touches the stack;
- a check that every stub call comes from the right thread (`gettid`).

A background thread is a real thread, made with `clone` (the flags `pthread_create` uses) and waited for with `CLONE_CHILD_CLEARTID` and a futex. Its start routine is checked like a call: X18, X19–X28, D8–D15 and SP must survive it. The thread runs serialized with the UI thread: the UI thread waits while it runs, so its own id, its own stack and the cross-thread handoff are real, but no concurrent interleaving is exercised. The model's script chooses the order, and the order is the same on every host. Concurrency itself is covered by the type rules (decision 3, `thread_shared_global`), not by this host. A region the model frees is unmapped, so a late access is a real `SIGSEGV`.

The host is built on any machine and runs on the arm64 runner. It also runs under `qemu-aarch64`, given an arm64 loader (`ONURI_A64_LOADER`, `ONURI_QEMU_LD_PREFIX`). The loader is used only as the platform's own interface (CONSTITUTION 2.1); it is never built into anything.

Why not a C host: CONSTITUTION 2.1 forbids third-party compilers in the toolchain. A test host compiled by a C compiler would arguably be an oracle under 2.5, but the `cg_a64::asm` route needs no tool at all, runs where no arm64 C toolchain exists, and keeps one model behind all three runs. `cg-a64/tests/jni/host.rs` (1c) sets the same precedent.

What this host does not check:
- bionic's loader (ADR-0010 decision 8);
- a 16 KiB-page kernel, since GitHub's arm64 runners use 4 KiB pages; the 16 KiB property stays a structural check.

To revert: delete `cg-a64/tests/android_native.rs` and `cg-a64/tests/native_host/`. 1b's native half is then open again.

## Consequences

- Criterion 1b is met once the `a64-native` job runs `android_native` on the arm64 runner and its pass lines appear (CI is human-owned, CONSTITUTION 7.4). Locally, the whole suite passes under `qemu-aarch64` with Ubuntu's arm64 glibc loader.
- `onuri_interp::native_activity::World::call` returns a `Reply` instead of a `u64`. `Platform` gains `run_thread`, `Args` gains `read_in`, `C` gains `I64` (`ssize_t`), and a plain `fnptr` passes as a C pointer.
- The interpreter gains `Ext::Call`, `Host::reentered`, `Machine::fn_at` and `Machine::call_at`, so foreign code can call an address-taken function, not only an export.
