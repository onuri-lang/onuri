# RFC-0014: Interim C callback addresses for stage 2

- **Status:** Decided ([ADR-0014](../docs/adr/0014-interim-c-callback-addresses.md), 2026-12-02); implemented in PR #104
- **Author:** Android lane
- **Reviewers:** core domains with veto (Android, embedded, server, AI/GPU; CONSTITUTION 6.3); Web (advisory); security (6.6)
- **Depends on:** RFC-0008 §9.1 (`#[export]`), RFC-0012 §4.9 (`ir::prune`), ADR-0010 (criteria 1b, 1d, 1e)
- **Replaced by:** RFC-0011 §4.2 and §4.6 (boundary types), once decided. RFC-0011 is blocked at the soundness stop line (PR #87, needs-human). This RFC is **interim** on purpose (§5).
- **Decides:** the smallest C binding that lets an Onuri library fill a C callback table (NativeActivity's `ANativeActivityCallbacks`), so criterion 1b can be built and tested in stage 2 without RFC-0011.

## 1. Summary

Three things are added, and nothing else:
1. **IR `%a = func.addr @f`** gives the C address of the IR function `@f` as a `u64`. `@f` must carry `export("sym")`; the verifier rejects any other function. The source form is the built-in **`export_addr(f)`**, which is safe and gives a `u64`.
2. **C-library compilation** (`front::compile_library`, IR `Module::c_library`). In a module compiled this way, every extern call, every `Volatile` read and write, and every pointer-sized result an export returns to C must be inside `unsafe`, as `Volatile::at` and `addr_of` already must be everywhere. The mark is not in the IR text format, so a module parsed from text is never a C library (fails closed).
3. **C memory in a shared library.** Only `cg-a64`'s `lower_so` accepts such a module. Only there does it lower `inttoptr` to a volatile integer pointer, with `volatile.load`/`volatile.store` through it, as one access of the integer's width at that address. That is how the program reads `activity->callbacks`, writes the table and fills a window's pixels.

Every other backend rejects `func.addr` with an error and never compiles it silently: `cg-x64` and `cg-thumb` (maintenance), `cg-wasm`, and the GPU backends when they exist. `inttoptr`/`volatile.*` stay rejected in executables and in any other backend's output. The interpreter gives a scattered token `interp::code_addr(k)` for the `k`-th function. `Machine::export_at` maps back only those exact values, so an interpreter host can call through a table, as the Android framework does, and `export_addr(f) + 16` reaches no function, as natively.

## 2. Motivation

ADR-0010 criterion 1b drives L1 "through the NativeActivity callback table (A1)": the platform calls `ANativeActivity_onCreate(activity, …)` and the library stores function pointers into `activity->callbacks`. v0 has no function-pointer types, no `#[layout(c)]` structs and no raw-pointer dereference (spec/syntax-v0.md §5). RFC-0011 designs all three, but it is stopped at the soundness stop line and waits for Lumina. Without some binding, 1b, 1d and 1e cannot be built at all. Android's VALUES A1 ("expose C-ABI callbacks (NativeActivity …)") has no implementation.

## 3. Design

### 3.1 `func.addr` and `export_addr`

```
#[export("onuri_l1_resume")]
pub fn on_resume(activity: u64) { … }

#[export("ANativeActivity_onCreate")]
pub fn on_create(activity: u64, saved_state: u64, saved_state_size: u64) {
    let table = unsafe { Volatile<u64>::at(activity).read() };            // activity->callbacks
    unsafe { Volatile<u64>::at(table + 8).write(export_addr(on_resume)); } // ->onResume
}
```

- **Exports only.** `f` must name a function in scope with `#[export("sym")]`. Otherwise there is a frontend error naming `f`, also when `f` is a local that shadows a function. An export already has a C signature (RFC-0008 §9.1: integers, floats, `bool`, raw pointers), uses the target's C calling convention, and is already a root that foreign code enters. So the set of functions that have an address is exactly the set foreign code could already call by symbol, and the address adds no new entry point.
- **A `u64`, not a function value.** Onuri cannot call it: there is no `call_indirect` of it and no `fnptr` type. It can be stored and compared, like any integer. `export_addr` is therefore **safe**: it creates nothing that safe code can use against memory. The unsafe step is handing it to C, either by storing it into C memory or by passing it to a C function, and in a C library both are `unsafe` (§3.2).
- **IR.** `func.addr @f : u64`, with the verifier rule "`@f` has `export`". `ir::prune` (spec §8.1) treats it as an edge to `@f`. `@f` is a root already, so what is kept does not change, but the graph stays closed under every reference and `closed` checks it.
- **`cap(gpu)`.** `func.addr` cannot appear in GPU code. A kernel entry point is not an `#[export]`, so `export_addr` cannot name one. A GPU backend rejects `func.addr` like every non-`cg-a64` backend (G1).
- **Backends.** `cg-a64`: `ADR xd, f`, which is PC-relative, so there is no relocation in a library (no text relocation, 1d). ADR reaches ±1 MiB. A library with more `.text` than that fails to build with an offset error and is never miscompiled; ADRP + ADD lifts the limit when one is needed. Every other backend: rejected (§1).

### 3.2 C libraries and C memory

- **Which code is a C library.** A module compiled with `front::compile_library` is a C library, and the IR marks it `c_library`. The rule depends on the output kind, not on the absence of `#[entry]`. Web modules (no `#[entry]`, imports called safely through the JS shim), embedded driver modules and server libraries are unaffected: they are not compiled as C libraries, and E7's MMIO rule (`led.write(…)` after an `unsafe` `Volatile::at`) stays as it is. `lower_so` refuses a module without the mark, so a `.so` always went through these checks.
- **In a C library, every C-boundary action is inside `unsafe`.** This covers:
  - naming an address: `Volatile<T>::at`, which lowers to `inttoptr`, needs `unsafe` everywhere already;
  - reading or writing through it: `Volatile::read`/`write` need `unsafe` in a C library, because the host owns that memory and may free it (a window's buffer at `onNativeWindowDestroyed`, the activity at `onDestroy`), so the claim "this address is valid" must be made at each access, not once at creation;
  - out-parameters: `addr_of` needs `unsafe` everywhere already;
  - **every call of an extern** needs `unsafe` in a C library. C trusts every argument, and a handle (`ANativeWindow*`) or code address passed as a `u64` is as much a pointer to C as a raw pointer is. Without this rule, `AInputQueue_attachLooper(q, l, 1, 0x4141, 0)` would hand C a forged callback from safe code (soundness review, §8). This matches RFC-0011 N1.

  - **every pointer-sized result an export returns** is produced inside `unsafe` (`return unsafe { … };` or a `return` inside an `unsafe` block). A result is pointer-sized when it is a 64-bit integer or a raw pointer. C may use it as a pointer or handle: `onSaveInstanceState` returns `void*`, which the framework reads `*outSize` bytes from. Without this rule, safe code could return `0x4141u64` there and hand C a forged pointer (experiment G, re-review of PR #104). An `int` or `void` result needs nothing. A pointer-sized C result that is only a number, such as a `size_t`, is still written in `unsafe`: the frontend does not know which C type the host reads it as.

  Tests pin each rejection (`interp/tests/android_l1_activity.rs`: `c_library_needs_unsafe`, `a_pointer_sized_export_result_needs_unsafe`, `the_rules_are_scoped_to_c_libraries`). The mark is not in the IR text format: `parse` gives `c_library = false`, so text cannot claim checks its source never had, and `lower_so` refuses it (a test pins this).
- **Lowering.** In IR v0 an `inttoptr` address is the program's claim (spec §4). In a C library the claim may be the host's C memory. `lower_so` accepts `inttoptr` only to a volatile integer pointer, and rejects any plain load, store, copy or address arithmetic through a volatile pointer, as the interpreter does. It emits one `LDR`/`STR` of the integer's width, never merged or omitted, which is exactly a C field access. `cg-a64`'s executable lowering still rejects `inttoptr` and `volatile.*` (a test pins this): a Linux process has no device memory.
- **Interpreter.** `volatile.*` already goes to the host's `mmio_*` hooks. The hook for stores gains the width: `Host::mmio_store(addr, bits, v)`, whose default calls the old `mmio_write`, so existing hosts and the embedded MMIO log are unchanged (the embedded tests pass unmodified). `host.native_activity` serves the hooks from a byte-addressed model of the host's C memory. An access outside it, or to memory the host has freed, is an error. The a64-sim test host bounds each C object byte-exactly (`Memory::bound_exact`), not only by page, so an access just past the 80-byte `ANativeActivity` faults natively too (experiment E).
- **Handles are `u64`.** `ANativeWindow*`, `AInputQueue*` and `ALooper*` have the size and ABI of `u64` on arm64. The program only passes them back, inside `unsafe`. The platform model holds the NDK's C signature of every function and callback, and both test hosts check the program's extern declarations against it, so `-> i64` for an `int` result is an error. Before every call through a table or looper slot, both hosts also check the export's signature against the slot's C signature (`check_callee`): an `int` focus flag taken as a `u64` is an error natively too (experiment B).

### 3.3 What this RFC does not add

No function-pointer types, no `call_indirect`, no `#[layout(c)]`, no raw-pointer dereference, no JNI, no `Option<fn>`, no `ui_thread` (A7) and no threads. It does not count toward L2 or A7. Nothing changes for `Volatile` outside C libraries.

## 4. Safety argument

Safe Onuri code must not be able to corrupt memory or reach arbitrary code through this RFC.
1. **`export_addr` yields an inert integer.** Safe code cannot call it, dereference it or turn it into a pointer.
2. **In a C library, every action at the C boundary is in `unsafe`:** forming an address, each access through it, out-parameters, every call into C with any argument, and every pointer-sized result an export returns to C (§3.2). So safe code can hand C no value that C uses as a pointer, handle or code address, in either direction. Outside C libraries nothing is new.
3. **Re-entry.** Foreign code that calls the address enters an export, which it could already do by symbol (RFC-0008). An export can now be entered while an extern that Onuri called is still running: the host calls back during `ALooper` or framework calls. That was possible by symbol before, and table callbacks make it the normal case. E3 counts exports as foreign-entered roots. E8's rules on borrowing a `global var` already treat an extern call as a point where foreign code may run (RFC-0012 §4.7, "foreign-reaching call"). Neither changes. For the global-loan rules of #100 (`global_touches`), an extern call in a C library touches, for reading and for writing, every global that any export or `export_addr` target touches transitively, so a view of a global held across it is rejected when some callback may change that global (test `an_extern_call_may_reenter_exports_that_change_globals`). *Amended (PR #109): this rule is ADR-0012 B3 (RFC-0012 §4.7.3) and holds in every module, not only C libraries, so "unaffected" in §3 and ADR-0014 decision 2 no longer covers re-entry; to revert, restrict the enterable roots to C libraries again, by its own ADR.*
4. **No new trap or runtime work.** `func.addr` is one instruction, with no relocation (A6, 1d) and no inserted routine (1e).
5. **Interpreter/native agreement.** Both runs use one platform model. The 1b test compares their full traces, with a hostile but conforming C caller and callee on the native side (junk above `int`s, junk in callee-saved registers, which are checked, and SP alignment checked). A miscompiled access shows up as a trace difference. Addresses do not leak into the trace. `code_addr` tokens are model-only values that no test forges.

## 5. Relation to RFC-0011 and migration

RFC-0011 §4.2 says that **taking the address of an export is an error (`export_address`)**: exports are entered only by foreign code, and a pointer to one would be a second, unchecked way in. This RFC does the opposite, for a reason specific to the interim. Without function types, a non-exported function would need a C ABI and a root of its own, which is RFC-0011's whole design. An export already has both. The conflict is deliberate and bounded:
- When RFC-0011 is decided, NativeActivity callbacks become plain `fn`s stored as `Option<unsafe fn(…)>` fields of a `#[layout(c)]` `ANativeActivityCallbacks` (RFC-0011 §5). They stop being exports, and `export_addr` and `func.addr`-of-an-export are **removed** in that change, by an ADR that names this RFC. Until then, a comment on the open RFC-0011 PR (#87) tracks it: its deciding ADR must replace RFC-0014.
- Migration of the one user (`litmus/android/l1-activity.onu`): drop `#[export]` from each callback, replace `set_callback(table, SLOT, export_addr(f))` with `cb.on_x = Some(f)`, and replace the `Volatile` field accesses with `#[layout(c)]` fields. The trace tests stay as they are and check the migration.
- IR: RFC-0011's `func.addr` keeps the same spelling with a `fnptr` result. The verifier rule changes from "must be an export" to "must not be an export". The interim form is not kept for compatibility (pre-1.0, CONSTITUTION 4.1). Embedded reviews the new rule and `fnptr` against E3 then (closed indirect-call sets), and AI/GPU reviews `fnptr` against G1.
- `cg-wasm`: when Wasm needs function addresses, they are table indices (`i32`) from a static element segment, with no start function (W2), Wasm 1.0 `call_indirect` and `funcref` only (W10), and no index or table reaching JS (W3, W9). A `u64` that crosses to JS is a `BigInt` (W5).

## 6. Test plan (in PR #104)

- **Frontend:** `export_addr` of a non-export, of an unknown name, and of a local is rejected. In a C library, every C-memory form, every extern call and every pointer-sized export result outside `unsafe` is rejected (experiment G: `on_save_instance_state` returning `0x4141u64` from safe code). The same source compiled as an ordinary module is not affected.
- **IR:** the verifier rejects `func.addr` of a non-export. `export_at` accepts only exact tokens (`verify.rs`). `func.addr` is a prune edge (`prune.rs`). `lower_so` rejects a module that is not a C library (including one parsed from text), a non-volatile `inttoptr`, and a plain load through it. An executable rejects `volatile.*`.
- **1b:** the L1 trace on the interpreter equals the trace of the `.so` on a64-sim (4 and 16 KiB pages), including the A4 destroy variant. The script covers:
  - every callback the litmus registers, and skipped ones (configuration change, low memory);
  - input that arrives before the queue is attached;
  - an event the IME consumes at `preDispatchEvent`;
  - `onSaveInstanceState`'s `void*`/`size_t*` contract.

  The A4 breaches fail on both: a kept window reference, a queue left attached, and a write to a destroyed window's pixels (freed memory: an error on the interpreter, a fault natively). Experiment A (`AInputQueue_getEvent -> i64`) is an error. Experiment B, a callback with the wrong C signature, is the same error on both runs. Experiment E, a read just past `ANativeActivity`, fails on both runs, and the object's last word is still readable natively.
- **1d:** the shared checker passes, including `STV_DEFAULT` on every symbol. **1e:** the touch callback reaches no runtime routine and no std helper (`android_so.rs`).

## 7. Open for decision

1. **`Volatile` access without `unsafe`.** Decided after review (§8): `unsafe` at each access in a C library (option b), keyed on the output kind (`compile_library`), not on "no `#[entry]`".
2. **`cg-wasm` and GPU backends.** Rejected for now (§1). The Wasm notes are in §5.

## 8. Domain review (round 1, 2026-12-02)

Each reviewer was a fresh agent that read only its domain's `VALUES.md` and this RFC. The soundness reviewer also read the implementation.

| Domain | Verdict | Conditions and notes | Resolution |
|---|---|---|---|
| Android (veto) | conditional veto (A4) | (i) option (b), or show that a `Volatile` cannot leave its callback; (ii) an A4 test of access to freed C memory, failing on both runs; pin the slot offsets; not counted toward L2/A7 | (i) option (b) for C libraries, §3.2; (ii) the third A4 breach (stale pixel pointer) fails on both runs; slot offsets are fixed by the model's `slot` table and every callback is exercised through the table, so a wrong offset breaks the trace; §3.3 |
| Embedded (veto) | no veto | E7 log must still pass unchanged; review `fnptr` against E3 when RFC-0011 replaces this; define "library" by output kind, not by absence of `#[entry]`; chose (a) | Embedded tests unchanged and green; §5; the rule depends on `compile_library`, so embedded modules keep E7 as is |
| Server (veto) | no veto | test that executables still reject `volatile`/`inttoptr`; one definition of "library" (by output kind); name a tracking item; chose (b) for `.so` only | Test added; §3.2; §5 |
| AI/GPU (veto) | conditional veto (G1, G2) | C1: `func.addr` rejected under `cap(gpu)` and by GPU backends; C2: library-only `inttoptr`/`volatile` for `cg-a64` `.so` only, `inttoptr` stays rejected under `cap(gpu)`; C3: kernel entry points are not exports | §1, §3.1 "`cap(gpu)`", §3.2 |
| Web (advisory) | can use, no objection | `cg-wasm` must reject explicitly; Wasm modules have no `#[entry]`, so don't key (b) on that; Wasm addresses are table indices; notes for later | §1, §3.2, §5 |
| Security (6.6) | security veto | Blocking: extern calls with only `u64` arguments were safe, so safe code could hand C a forged callback or handle. Minor: the RFC text lagged the code; a shadowing local in `export_addr`; ADR range; forgeable interpreter addresses; re-entry under E3/E8; chose (b) | Every extern call in a C library needs `unsafe` (§3.2), with rejection tests; text rewritten; shadowing local rejected; ADR limit documented (§3.1); scattered `code_addr` tokens with exact matching (§1); re-entry, §4.3 |

**Moderator summary.** Both conditional vetoes (Android A4, AI/GPU G1/G2) and the security veto have conditions that are met in the text and the code. Embedded and Web asked that "library" not mean "no `#[entry]`", and Android, server and security asked for `unsafe` at each access. Both are satisfied by keying the rules on C-library compilation. The coordinator decided the resolutions under ADR-0007 (principle 6), within the code review of PR #104, which added further requirements now in §3.2 and §6:
- extern calls are `unsafe` in a library;
- `inttoptr` only to volatile integer pointers;
- exact interpreter tokens;
- NDK signature checks in both hosts;
- the hostile-ABI simulated host;
- the extra lifecycle callbacks;
- a std-helper code kind for 1e.

The vetoes are recorded as lifted on that basis in ADR-0014. A domain that disagrees reopens the RFC.

**Re-review of PR #104** (adversarial, after the decision). It approved with one must-fix: an export's pointer-sized result reached C from safe code (experiment G). The coordinator chose option (a): the result is produced inside `unsafe` (§3.2, §4.2). Should-fix items, all done:
- the simulated host checks export signatures against the slot signatures (experiment B);
- the simulated host bounds C objects byte-exactly (experiment E);
- `with_c_library` restores the old mode with a drop guard;
- the IR text format documents that it has no `c_library` mark.

## 9. References

- ADR-0010 criteria 1b, 1d, 1e; decision 8
- RFC-0008 §9.1; RFC-0011 §4.2, §4.6, §5, N1 (PR #87); RFC-0012 §4.7, §4.9; spec/ir-v0.md §4, §8.1; spec/syntax-v0.md §5
- android/native_activity.h (`ANativeActivityCallbacks`), android/input.h, android/looper.h, android/native_window.h, android/log.h
