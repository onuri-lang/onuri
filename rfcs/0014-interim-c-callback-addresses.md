# RFC-0014: Interim C callback addresses for stage 2

- **Status:** Draft (PR #104)
- **Author:** Android lane
- **Reviewers:** core domains with veto (Android, embedded, server, AI/GPU; CONSTITUTION 6.3); Web (advisory); security (6.6)
- **Depends on:** RFC-0008 §9.1 (`#[export]`), RFC-0012 §4.9 (`ir::prune`), ADR-0010 (criteria 1b, 1d, 1e)
- **Replaced by:** RFC-0011 §4.2 and §4.6 (boundary types), once decided. RFC-0011 is blocked at the soundness stop line (PR #87, needs-human). This RFC is **interim** on purpose.
- **Decides:** the smallest C binding that lets an Onuri library fill a C callback table (NativeActivity's `ANativeActivityCallbacks`), so criterion 1b can be built and tested in stage 2 without RFC-0011.

## 1. Summary

Two things are added, and nothing else:
1. **IR `%a = func.addr @f`** gives the C address of the IR function `@f` as a `u64`. `@f` must carry `export("sym")`; the verifier rejects any other function. Source: the built-in **`export_addr(f)`**, which is safe and gives a `u64`.
2. **In a shared library only**, `cg-a64` lowers `inttoptr` + `volatile.load` / `volatile.store` (source: `unsafe { Volatile<T>::at(addr) }`) as one access of the integer's width at that address. That is how the program reads `activity->callbacks`, writes the table and fills a window's pixels. Executables still reject both, as before.

`cg-x64` and `cg-thumb` reject `func.addr` (an `unsupported` lowering error). The interpreter gives `interp::CODE_BASE + 16 k` for the `k`-th function. `Machine::export_at` maps it back, so an interpreter host can call through a table, as the Android framework does.

## 2. Motivation

ADR-0010 criterion 1b drives L1 "through the NativeActivity callback table (A1)": the platform calls `ANativeActivity_onCreate(activity, …)` and the library stores function pointers into `activity->callbacks`. v0 has no function-pointer types, no `#[layout(c)]` structs and no raw-pointer dereference (spec/syntax-v0.md §5). RFC-0011 designs all three, but it is stopped at the soundness stop line and waits for Lumina. Without some binding, 1b, 1d and 1e cannot be built at all. Android's VALUES A1 ("expose C-ABI callbacks (NativeActivity …)") has no implementation.

## 3. Design

### 3.1 `func.addr` and `export_addr`

```
#[export("onuri_l1_resume")]
pub fn on_resume(activity: u64) { … }

#[export("ANativeActivity_onCreate")]
pub fn on_create(activity: u64, saved_state: u64, saved_state_size: u64) {
    let table = unsafe { Volatile<u64>::at(activity).read() };   // activity->callbacks
    unsafe { Volatile<u64>::at(table + 8).write(export_addr(on_resume)); }   // ->onResume
}
```

- **Exports only.** `f` must name a function in scope that has `#[export("sym")]`; otherwise there is a frontend error naming `f`. An export already has a C signature (RFC-0008 §9.1: integers, floats, `bool`, raw pointers), uses the target's C calling convention, and is already a root that foreign code enters. So the set of functions whose address exists is exactly the set foreign code could already call by symbol. The address adds no new entry point.
- **A `u64`, not a function value.** Onuri cannot call it: there is no `call_indirect` from it and no `fnptr` type. It can only be stored and compared, like any integer. `export_addr` is therefore **safe**: it creates no capability that safe code can use. The unsafe step is putting it into C memory (§3.2), and that step is already `unsafe`.
- **IR.** `func.addr @f : u64`; verifier rule "`@f` has `export`". `ir::prune` (spec §8.1) treats it as an edge to `@f`. `@f` is a root already, so nothing changes in what is kept, but the graph stays closed under every reference, and `closed` checks it.
- **Backends.** `cg-a64`: `ADR xd, f`, PC-relative, so no relocation in a library (no text relocation, 1d). `cg-x64`, `cg-thumb`: rejected; they are in maintenance (RFC-0010 §3.2). `cg-wasm`: not covered. A later RFC (or RFC-0011) defines table indices for Wasm.

### 3.2 C memory through `Volatile` in a library

- **Source form, unchanged.** `Volatile<T>::at(addr)` already needs `unsafe` (spec §5) and already lowers to `inttoptr` + `volatile.*`. The out-parameter of an NDK call is `addr_of(local)`, which needs `unsafe`. Passing a raw pointer to an extern needs `unsafe` too. Nothing in the frontend changes. Tests pin all three rejections for the L1 shapes (`interp/tests/android_l1_activity.rs`, `c_memory_needs_unsafe`).
- **Meaning.** In IR v0 an `inttoptr` address is the program's claim (spec §4). In a shared library the claim may be the host's C memory. `cg-a64`'s `lower_so` emits one `LDR`/`STR` of the integer's width, never merged or omitted, which is exactly a C field access. In an executable, `cg-a64` still rejects `volatile.*` and `inttoptr`: a Linux user process has no device memory.
- **Interpreter.** `volatile.*` already goes to the host's `mmio_*` hooks. The hook for stores gains the width (`Host::mmio_store(addr, bits, v)`, whose default calls the old `mmio_write`, so existing hosts are unchanged). `host.native_activity` serves the hooks from a byte-addressed model of the host's C memory. An access outside it is an error.
- **Handles are `u64`.** `ANativeWindow*`, `AInputQueue*` and `ALooper*` have the size and ABI of `u64` on arm64. The program only passes them back.

### 3.3 What this RFC does not add

No function-pointer types, no `call_indirect`, no `#[layout(c)]`, no raw-pointer dereference, no JNI, no `Option<fn>`, no `ui_thread` (A7), no threads. No change to `Volatile` outside libraries, so embedded E7 (MMIO) and its `led.write(…)` stay as they are.

## 4. Safety argument

Safe Onuri code must not be able to corrupt memory through this RFC.
1. **`export_addr` yields an inert integer.** Safe code cannot call it, dereference it or turn it into a pointer without `unsafe { Volatile::at }`, which already needs `unsafe` for any integer.
2. **Every access to C memory starts in `unsafe`.** The only way to name an address is `Volatile<T>::at` (unsafe). Out-parameters need `addr_of` (unsafe). Extern calls with raw pointers are unsafe. As in v0 today, a `Volatile<T>` value made inside `unsafe` may be read and written afterwards without `unsafe` (spec §5, E7): the trust point is its creation, which asserts "this address is valid for volatile `T` access while the value lives". The litmus writes every access inside the `unsafe` block anyway. Section 7, item 1 asks whether a library should require it.
3. **Re-entry adds nothing new.** Foreign code that calls the address enters an export, which it could already do by symbol (RFC-0008). E3 stack bounds, E8 global rules and `ir::prune` roots already count exports as foreign-entered roots, so none of them changes.
4. **No new trap or runtime work.** `func.addr` is one instruction, there is no relocation (A6, 1d), and no routine is inserted (1e).
5. **Interpreter/native agreement.** Both runs use one platform model (`onuri_interp::native_activity`). The 1b test compares their full traces, so a miscompiled access shows as a trace difference.

## 5. Relation to RFC-0011 and migration

RFC-0011 §4.2 says that **taking the address of an export is an error (`export_address`)**: exports are entered only by foreign code, and a pointer to them would be a second, unchecked way in. This RFC does the opposite, and for a reason specific to the interim. Without function types, a non-exported function would need a C ABI and a root of its own, which is RFC-0011's whole design. An export already has both. The conflict is deliberate and bounded:
- When RFC-0011 is decided, NativeActivity callbacks become plain `fn`s stored as `Option<unsafe fn(…)>` fields of a `#[layout(c)]` `ANativeActivityCallbacks` (RFC-0011 §5). They stop being exports, and `export_addr` / `func.addr`-of-an-export are **removed** in that change, by an ADR that names this RFC.
- Migration of the one user (`litmus/android/l1-activity.onu`): drop `#[export]` from each callback, replace `set_callback(table, SLOT, export_addr(f))` with `cb.on_x = Some(f)`, and replace the `Volatile` field accesses with `#[layout(c)]` fields. The trace tests stay as they are and check the migration.
- IR: RFC-0011's `func.addr` takes the same spelling with a `fnptr` result. The verifier rule changes from "must be an export" to "must not be an export". The interim form is not kept for compatibility (pre-1.0, CONSTITUTION 4.1).

## 6. Test plan (in PR #104)

- **Frontend:** `export_addr` of a non-export and of an unknown name is rejected. Every C-memory form outside `unsafe` is rejected (`android_l1_activity.rs`).
- **IR:** the verifier rejects `func.addr` of a non-export. `export_at` maps addresses back (`verify.rs`). `func.addr` is a prune edge (`prune.rs`).
- **1b:** the L1 trace on the interpreter equals the trace of the `.so` on a64-sim (4 and 16 KiB pages), including the A4 destroy variant. The A4 breaches fail with the same message on both.
- **1d:** the shared checker passes. **1e:** the touch callback reaches no runtime routine (`android_so.rs`).

## 7. Open for decision

1. **Volatile access without `unsafe` in a library.** Today a `Volatile` made in `unsafe` is used safely afterwards (E7, embedded). In a library its address is foreign C memory that the host may free (after `onDestroy`). Options: (a) keep the v0 rule; (b) require `unsafe` for `read`/`write` in a module with no `#[entry]`; (c) wait for RFC-0011. Recommendation: (a). The handle is created per access in the litmus, and RFC-0011 replaces the form. The reviewers may choose otherwise.
2. **`cg-wasm`.** Not covered. Web uses exports by name and needs no table in stage 2.

## 8. Domain review

(Section 9 records the reviews.)

## 9. References

- ADR-0010 criteria 1b, 1d, 1e; decision 8
- RFC-0008 §9.1; RFC-0011 §4.2, §4.6, §5 (PR #87); RFC-0012 §4.9; spec/ir-v0.md §4, §8.1; spec/syntax-v0.md §5
- android/native_activity.h (`ANativeActivityCallbacks`), android/input.h, android/looper.h
