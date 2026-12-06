# ADR-0043: `#[import(c = "lib.so")]` (RFC-0011 core step 3, the import half), and the open items of the #195 review

- **Status:** Accepted
- **Date:** 2026-12-07
- **Decided by:** the core/Android-lane author under ADR-0007 principles 2, 3 and 6 (agent); reported after the fact (ADR-0017). Decisions 2 to 5 implement accepted RFC-0011 text (sections 4.5, 4.6, 4.10, 4.11 N1 and N2b, 7, and section 8 core step 3) and settle only what that text leaves open. Decision 1 answers the review of #195 (issue #185, comment of 2026-12-06). Decision 6 lists what was found specified and not built, and what is not specified at all.
- **Decides:** the form a C import has in the frontend and in IR; what a library name may be; which programs may have imports on which backend; what the JNI export glue does on a `JNIEnv` table without an entry it needs; five smaller items of the #195 review
- **Required by:** RFC-0011 section 8 core step 3 ("`#[import(…)]`, `#[export(jni = …)]`"; ADR-0031 built the export half); ADR-0010 criterion 3a; ADR-0041 decision 7 (attach needs `#[import(c)]` first)
- **Amends:** ADR-0041 decisions 2, 3 and 5 (text added there); RFC-0011 section 10.7 (new table "Core step 3, the import half"; C5); spec/ir-v0.md sections 2, 4 and 5; spec/syntax-v0.md section 6
- **Follow-ups:** issue #185

## Context

After ADR-0041, issue #185 listed what remains for criterion 3a: `#[import(c)]`, then thread attach; a place to keep a `Global<T>` across calls; `Global::get`; typed member access; trap names in a native library; and six smaller findings of the #195 review.

An implementing agent builds only what accepted text specifies (ADR-0017, CONSTITUTION 6.2). So the first step was to find, for each item, the text that specifies it:

| Item | Specified by | Status after this ADR |
|---|---|---|
| `#[import(c = "lib.so")]` | RFC-0011 4.5: "`#[import(c = "libandroid.so")] extern fn ANativeWindow_release(w: &ANativeWindow);` … Dynamic import; `DT_NEEDED` for the library, the symbol is the function name"; "An `#[import]` whose return is not `()` is must-use by default (S4)"; "Unused imports are not emitted"; "One function attribute, `import("lib", "sym")` on an `extern fn`: `lib` is the ELF library". 4.6: "Imports are dynamic (`DT_NEEDED`, `.dynsym`, PLT/GOT), never linked from an archive". 4.10: "Calling any C import, or taking its address, outside `unsafe`: `unsafe_required`"; "`func.addr`, `fnptr.*`, `call_indirect`, `import` on `cg-x64` or `cg-thumb`: `unsupported_target`"; "imports and exports under `cap(gpu)`: `capability`". 4.11 N1, N2b. Section 8, core step 3 | **Built** (decisions 2 to 5). Not built: the import's address inside `unsafe` (IR has no form), `&T` parameters of an `extern type` (no `extern type` yet), the E3 re-entry bound (decision 6) |
| Thread attach (`vm.attach_current_thread`, `jni::with_local_frame_on`) | RFC-0011 4.8: "`std::jni` keeps a per-thread attach count. Each guard adds one; its drop subtracts one; the thread detaches when the count reaches zero and only if `std` attached it"; "`std` registers a `pthread` key destructor when it first attaches a thread … The key is created once per process with `pthread_once`"; 4.11 N8; 4.12 | Specified, **not built here**: it is the next step and needs this one (decision 6) |
| A place to keep a `Global<T>` across calls | RFC-0011 4.4: "A `global var` may hold `Option<R>` for a resource `R` only if it is `#[cap(ui_thread)]` … used only through `take()`, `put(r)` and `is_some()`". 4.8: the UI thread's id is "recorded by the generated `ANativeActivity_onCreate` glue" | UI slots are specified and are Android step 4 (NativeActivity). For a **JNI-only library it is not specified**: RFC-0011 section 9 item 16 is open ("How a JNI-only program records its UI thread"). Draft RFC, separate PR |
| `Global::get` | RFC-0011 4.4: "`g.get(env) -> &T` (JNI) borrows **both** `g` and `env`: the result cannot outlive either"; 4.10: "`g.get(env)` used after `g` is dropped: borrow check" | Specified, **not buildable soundly in v0**: a handle is ADR-0031's interim struct, a copy of the reference with no lifetime, so nothing would stop its use after `g` is dropped (`DeleteGlobalRef`, then a use: undefined in a JVM). It comes with `extern type` handles; `jni::new_local_ref_<c>` covers the use until then (ADR-0037 decision 6) |
| Typed member access (methods and fields of Java objects, generic forms) | RFC-0011 section 11: "It is not in v0. Until a later RFC …"; ADR-0011 decision 9 | **Not specified**: cut from v0 by Lumina. Section 11 lists the eight things a later RFC must show sound. Draft RFC, separate PR, questions only |
| Trap names in a native library | RFC-0011 4.7: "Android: `android_set_abort_message(msg)` with the static, NUL-terminated message from `rodata`, then `abort()` … Both are in bionic `libc`, so no `liblog` import is added". Section 8, Android step 5 | Specified, **not built here**. It needs imports the backend adds itself, which decision 4's `DT_NEEDED` path now carries |
| The six findings of the #195 review | issue #185 | Closed (decision 1 and "Smaller items"), except the precision of S1 for a global written only at load, which is a question for the maintainer (draft RFC) |

## Decision

### 1. The export glue traps `jni_no_function` on a table without an entry it needs

A native returned `Err` and nothing is pending. To tell Java, the glue needs four entries of the `JNIEnv` table: `ExceptionCheck`, `EnsureLocalCapacity`, `FindClass`, `ThrowNew`. On a table without `FindClass`, `ThrowNew` or `ExceptionCheck` the glue returned, and Java got 0 or `null` with no exception; without `EnsureLocalCapacity` it went on and made a 17th local in a full frame. ADR-0041 decision 2 claimed "Java never gets a silent result" and that held only for the paths through `EnsureLocalCapacity`.

Now each of the four is a trap `jni_no_function` (16), as in `std` (ADR-0037 decision 5, ADR-0041 decision 6): `jnix_n_pending` and `jnix_n_throw` in `interp/src/front/jni.rs`. No JVM has such a table, so on a JVM nothing changes; on a mock a trap is the one answer that cannot be a silent 0. `IsInstanceOf` missing stays fail-closed without a trap: the parameter is then refused with `IllegalArgumentException`, which is loud.

Test: `the_glue_never_gives_java_a_silent_result_for_an_err` (four entries, an empty and a full frame, no call after the missing one, nothing pending); `std_error_paths_need_no_room_in_the_callers_frame` (the missing `EnsureLocalCapacity` case, rewritten).

To revert: restore the three `None => {}` arms and `None => { return true; }` (`git show f3270f2:interp/src/front/jni.rs`).

### 2. The source form, and what a call of an import needs

```
#[import(c = "libandroid.so")]
extern fn ANativeWindow_release(w: u64);
```

- The attribute stands on an `extern fn` and nowhere else, once. The symbol is the function's name, never mangled (RFC-0011 4.5). Anything else is `import_form`: the attribute on a function, a global or a type; written twice; an unknown key. The JS keys of section 4.5 (`js`, `js_method`, `js_get`, `js_set`) are `not_in_v0`: the Web lowering still takes its bindings from its caller (ADR-0021 decision 4), and a JS path must never be read as a library name.
- **Every call needs `unsafe`** (`unsafe_required`, section 4.10 and N1), in an executable as in a C library and whatever the argument types. Before this step an executable's `extern fn` with scalar arguments was a safe call, because it is a function of the runtime; an import is a claim about foreign code that nothing checks.
- **Its address** is `unsafe_required` outside `unsafe` and stays `not_in_v0` inside (RFC-0011 10.7, C5): IR's `func.addr` names a function with a body. So no value of an import's address exists at all.
- **Its result is must-use** when it is not `()`, with no `#[must_use]` written (section 4.5, S4).
- **A call counts as foreign code whatever the import is called.** In an executable, an `extern fn` with the name and signature of a runtime function (`output(u32)`) is known not to call back, so a borrow of a `global var` may be live across it (RFC-0012 4.7.3). An import of that name is a C function that may call an export, so it is not on that list, in the frontend's rule B (`foreign_call_under_global_borrow`) and in the shadow IR check (`loans.rs`).
- **One library per symbol.** Externs are not namespaced, and the program has one IR declaration per extern (RFC-0008 4.3). Two files that give one symbol two libraries, or one with and one without the attribute, are a module error that names both files.
- **`rand_seed` is never an import** (`runtime_import_signature`): `@rand_seed() -> u64` is the runtime's own routine in every image (ADR-0030), and a library's `rand_seed` would choose the seed of every `Map`. `lower_so` refuses an IR module that marks it.
- Parameter and result types are what an `extern fn` took before (scalars, raw pointers, function pointer types under the boundary rules). The RFC's example takes `w: &ANativeWindow`; that needs `extern type` (core step 5's remaining part) and is unchanged by this step.

To revert: remove the `"import"` arm of `P::attrs` and `Attrs::import`; every other change is reached only through them.

### 3. A library is a file name

RFC-0011 says "`lib` is the ELF library" and nothing about its spelling. The string goes into `DT_NEEDED` as it stands, and a loader gives a `DT_NEEDED` entry with a `/` another meaning: it opens that path instead of searching its library directories, and it expands `$ORIGIN` and `$LIB`. A program's source would then choose a file by path on the device it runs on.

Decision: a library name is 1 to 255 bytes of ASCII letters, digits and `. _ + -`, not starting with `.` or `-` (`ir::import_lib_ok`). That is every soname of the NDK and of a Linux system, and never a path, an empty string, a `$` token, a space or a NUL. The frontend reports `import_form`; the verifier applies the same rule to IR text and to modules built in memory, so `lower_so` cannot be handed another name through `import(…)`.

To revert: widen `import_lib_ok`. A path form, if one is ever wanted, is a new decision with the loader's rules written down.

### 4. Which image binds an import

| Consumer | An `import("lib", "sym")` extern |
|---|---|
| `cg-a64`, shared library (`lower_so`) | Bound by the loader. `DT_NEEDED`: the builder's list (`SoOptions::needed`, for externs without the attribute), then the library of each import that kept code calls, in declaration order, once each. An undefined `.dynsym` entry and a PLT/GOT call per import; no text relocation; `DF_BIND_NOW` as before, so a missing symbol fails the load. The result is normalized as after every `call_extern` (N2b): narrow integers extended, a `bool` above 1 a `boundary_bool` trap |
| `cg-a64`, static executable | `unsupported_target`: there is no loader. Read from the module as written, so an import nothing calls is refused too (spec/ir-v0.md 8.1) |
| `cg-x64`, `cg-thumb` | `unsupported_target`, `inst` = `import` (RFC-0011 4.10, 7) |
| `cg-wasm` | refused unless the library is `js` (section 4.5's "fixed Wasm module name"); the frontend emits no `js` import yet |
| Interpreter | the host provides the function by its symbol, as for every extern; a symbol no host has is a run-time error naming it |
| Any, under `cap(gpu)` | `capability` (`check::check`): device code calls no C library |

An import that no kept code calls is pruned and adds neither a symbol nor a library (section 4.5, "Unused imports").

The plain `extern fn` of a C library is unchanged: it is still imported from the builder's `needed` list. L1 and L2 keep that form; moving them to the attribute is a follow-up.

To revert: remove the three `import_use` checks and the `needed` loop in `lower_so`.

### 5. What is undefined at a C import, and why safe code cannot reach it

An import adds no safe function. This table is the reason that is true.

| Undefined | Why safe code cannot reach it | Test |
|---|---|---|
| A call with a signature the C function does not have, or with an argument it trusts (a pointer, a handle, a length) | Every call is inside `unsafe`, in every program and from every caller: a JNI native, a helper, an executable. The declaration is the trust point; the call states its invariant | `no_safe_code_calls_an_import_or_takes_its_address`; `import_c/safe_call*.onu`, `unsafe_block_value.onu` |
| A safe function pointer to a C function, called with no `unsafe` anywhere (N1, B6-2) | The address is `unsafe_required` outside `unsafe` and has no value inside; `export_addr` takes only an export | the same; `import_c/addr_*.onu`, `export_addr_of_import.onu` |
| A C call with no `unsafe` written at it: an import named as a `#[drop(…)]` destructor, or called through a local of its name | A destructor is `fn f(x: R)` and an extern takes no resource; a local may not have a function's name (`fn_name_shadowed`) | `import_c/drop_is_import.onu`, `shadowed_by_local.onu` |
| A status code dropped (S4) | must-use by default | `the_result_of_an_import_is_must_use`; `import_c/discard_result.onu` |
| A C `_Bool` that is 2, junk above a narrow result | checked and extended by the backend after the call (N2b) | `imports_run_as_aarch64_code_and_agree_with_the_interpreter` (`boundary_bool` at the call, junk above 8- and 32-bit results, junk in every caller-saved register) |
| A callback from C into an export while a borrow of a `global var` is live (N9) | an import is foreign-reaching whatever its name | `an_import_is_foreign_code_whatever_its_name`; `import_c/runtime_name_under_borrow.onu` with its control |
| The loader opening a file the source chose by path | a library is a file name (decision 3), in source, IR text and in-memory IR | `the_attribute_names_one_symbol_of_one_library_file`, `the_ir_attribute_is_checked_by_the_verifier`, `only_a_shared_library_has_imports`; `import_c/lib_*.onu`, `ir/import_path.oir` |
| A call of `@f` bound to another symbol; a symbol from a library another file did not name | `sym` is the extern's own name (verifier); one library per symbol (modules) | `ir/import_wrong_sym.oir`; `every_file_binds_a_symbol_to_the_same_library`; `import_c/two_libs` |
| A null call when a library lacks the symbol | bound at load (`DF_BIND_NOW`): the load fails | `a_missing_symbol_fails_the_load` |
| An image that silently has no such function (a static executable, flash, Wasm) | `unsupported_target`, called or not | `only_a_shared_library_has_imports`, `imports_are_unsupported_target` (x64, Thumb), `a_c_library_import_is_unsupported_wasm` |
| The seed of every `Map` chosen by a library | `rand_seed` is never an import | `import_c/seed_import.onu`; `only_a_shared_library_has_imports` |

What stays the program's own duty, inside `unsafe`: that the declaration matches the C function, and that the function does not unwind through Onuri frames (RFC-0011 4.7, m5).

### 6. Specified, and not in this step

- **The E3 bound across an import (RFC-0011 4.2, 10.7 I5).** "For a call that can run foreign code that may call back (a C or JS import …) the bound adds the largest bound among the exports and address-taken functions that foreign code could enter …; a cycle through re-entry is reported as unbounded." Not built, on purpose, and for the maintainer to confirm before it is: read literally, a `no_heap` export that calls any import is always on such a cycle (foreign code may re-enter that same export), so every `no_heap` export that calls C would be "unbounded", and `bound(N)` cannot help, since foreign re-entry is not counted by it. The L1 and L2 libraries call C from exports. Either "that foreign code could enter" is meant to be narrowed by something (the import's declaration saying it does not call back?), or `no_heap` libraries are meant to lose the bound. spec/ir-v0.md section 4 still says re-entry through `call_extern` is not counted. Memory safety does not rest on it today: the only images with imports are `cg-a64` shared libraries, whose stack the platform guards, and `cg-thumb`, where the bound is what stands between a deep call chain and the data below the stack, has no imports.
- **Attach.** The next step. What it needs beyond this one, as far as reading the code shows (not built, so not verified): the key destructor as a function pointer parameter of an import (`Option<unsafe fn(u64)>`; extern parameters already take function pointer types under the boundary rules); a per-thread count, which can be the key's value itself (`pthread_setspecific(key, count)`), so no thread-local storage is needed; `pthread_once`, which takes a pointer to a control word that outlives the call, so the address of a `global` handed to C; `AttachCurrentThread`/`DetachCurrentThread` in `std`'s view of the invocation table; `pthread` keys and thread exit in `host.jni` and in the mock of `cg-a64/tests/jni_roundtrip.rs`. The rules to test are RFC-0011 4.8 (count, detach only what `std` attached, the destructor at thread exit) and N8 (a pending exception on exit).
- **Trap names in a native library** (Android step 5), **UI slots and `ui_thread` natives** (Android step 4), **`Global::get`** (`extern type` handles): see the table in Context.

## Smaller items of the #195 review

| Finding | Change | Test |
|---|---|---|
| The heap clause of the thread rule now also runs in the frontend; ADR-0041 did not say so, and the diagnostic advised `#[cap(ui_thread)]`, which a native cannot have | ADR-0041 decision 3 gained the paragraph; `front::jni::thread_rule` gives that diagnostic a `fix` that names fixed collections and says `ui_thread` natives are not in v0 | `natives_run_on_any_thread` |
| HotSpot `-XX:MaxJNILocalCapacity=1` | ADR-0041 decision 2 gained the paragraph: `JNI_ERR` with nothing pending, and the program's exception becomes `IllegalStateException("onuri: JniError::OutOfMemory")`; defined and loud | (text) |
| `env_call` did not look at the callers of `@jnix_load` | every `call @jnix_load` must be in the function exported as `JNI_OnLoad`, and no `func.addr` may name it; otherwise the `Env` pointer is foreign memory that no call takes | `the_load_time_env_pointer_is_accepted_in_one_shape_only` (two new cases, each an export so that it survives pruning) |
| The a64 mock's Modified UTF-8 decoder accepted bad continuation bytes and overlong forms | the mock uses `host.jni`'s strict decoder (`jni_host::from_mutf8`) | the 34 tests of `jni_roundtrip.rs`, which pass unchanged |
| `with_one_thread` | `#[doc(hidden)]` | — |
| `Echo.java` checked only that a refusal's message starts with `onuri: ` | it checks the exact message: the library tests the length before it reads the units, so a string past 1024 units is `onuri: string longer than 1024 UTF-16 units` and every other `T` line is `onuri: lone surrogate (not text)`. The corpus and its 26 cases are unchanged; only the comparison is stricter. Compiled here with `javac`; not run (below) | CI `a64-native` |

## Not run here

- **A real JVM.** This machine has no AArch64 JDK and no `qemu-aarch64`. CI's `a64-native` job must confirm: `PASS 26 cases` under `-Xcheck:jni` with the stricter `Echo.java`, that is, that HotSpot delivers both refusal messages byte for byte; and that the library still loads and runs, since the glue's four `None` arms are now traps (they are never taken on a JVM, whose table has every entry).
- **A real loader binding a real `libc.so`.** The simulator's loader binds the imports; the file form is the one criterion 1d checks. An on-device or `qemu-aarch64` run of a library that calls, say, `getpid` through `#[import(c = "libc.so")]` is the missing confirmation, and belongs to the CI job #156 adds.

## Evidence

- `cargo test -p onuri-interp --test import_c`: 9 tests. `--test jni_host`: 47 (1 new, 1 rewritten). `--test jni_export`: 24 (1 extended).
- `cargo test -p cg-a64 --test import_c`: 4 tests (the file form, execution on `a64-sim` against the interpreter, a missing symbol, the refusals). `--test jni_roundtrip`: 34.
- `cg-x64` `imports_are_unsupported_target`, `cg-thumb` `imports_are_unsupported_target`, `cg-wasm` `a_c_library_import_is_unsupported_wasm`.
- `tests/adversarial/import_c/` (30 programs and packages) and `ir/import_*.oir` (4): `expect.txt` gains 34 entries and changes none.

## Consequences

- A C library can name the library each of its C functions comes from, in source, and `std` modules written in Onuri can import from `libc` (the `pthread` functions attach needs, `android_set_abort_message` for step 5).
- An executable can declare an import and run on the interpreter with a host standing for the library; no native backend builds it.
- Next for criterion 3a: attach on top of this (decision 6); then Android step 4. Typed member access and the JNI-only UI thread need the maintainer (draft RFC).
