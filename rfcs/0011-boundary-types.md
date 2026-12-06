# RFC-0011: Cross-target boundary types

- **Status:** Decided (ADR-0011, accepted by Lumina on 2026-12-03). Soundness pass 4 found 3 blocking holes after the last fix attempt, all in typed JNI member access (section 10.5). Lumina accepted the recommendation: typed JNI member access is cut from the v0 surface and deferred (section 11); every hole of passes 1–4 is closed by that cut or by a rule (section 10.6). Soundness pass 5 (on `067f911`) found 3 blocking, 4 medium and 9 minor items; each is closed by a rule decided under ADR-0007 principle 2 (ADR-0011 decision 11) and listed in section 10.6. Soundness pass 6 found 2 blocking, 3 medium and 10 minor items; each is closed by a rule (agent, ADR-0007 principle 2) (ADR-0011 decision 12, section 10.6). **Lumina accepted RFC-0011 after pass 6 (2026-12-03, ADR-0016).** No more text-only soundness passes: further checking happens in the implementing PRs, each with its own adversarial review and device tests. **Amended by ADR-0021** (Web lane, the review of #137): §4.6 gains the listener event-type allowlist, `replaceWith` on the W9 allowlist, and the first listener form with its limit (section 10.6, "Implementing PRs").
- **Author:** core lane (drafted for Lumina)
- **Reviewers:** Android (core, veto); embedded, server, AI/GPU (core, veto on their own hard constraints); Web (advisory); security (CONSTITUTION 6.6)
- **Depends on:** RFC-0001 (candidate A, ADR-0003), RFC-0003 (a2), RFC-0004 (`Option`/`Result`), RFC-0005 (P1, K1, must-use), RFC-0006 §4.9, RFC-0007, RFC-0008 §9.1, RFC-0010 §3.5 item 1
- **Decides:** how Onuri values cross into C-ABI code, into Java/Kotlin through JNI, and into JavaScript from WebAssembly: function pointers in the frontend, `#[layout(c)]` structs, opaque handles and their lifetimes, error mapping, threads, text, and what is checked at compile time and what traps at run time

Citations are at `8553fca` (the `main` this RFC starts from) unless noted. RFC-0012 (ADR-0012) and RFC-0014 (ADR-0014) were decided on `main` while this RFC was open; where they touch this RFC, the text says so (N9, section 4.1, ADR-0011 decision 10).

## 1. Summary

There is one boundary model with three bindings: `c`, `jni` and `js`. The core gives every binding the same five pieces:

1. **Boundary types.** A closed set of types that may appear in a foreign signature: scalars, `bool`, raw pointers, references to foreign or `#[layout(c)]` data, `Option` of a reference, and function pointers whose signatures use only boundary types (section 4.1).
2. **Function pointers.** `fn(T) -> U` in the frontend, lowering to IR `fnptr` and `call_indirect`. A function pointer captures nothing. Calling a pointer made from an Onuri function is safe; a pointer from foreign data is an `unsafe fn` and calling it needs `unsafe` (sections 4.2, 4.11).
3. **Opaque foreign types.** `#[jni_class("java/lang/String")] extern type JString;` declares a type of one binding that Onuri code can only refer to, never read (section 4.3).
4. **One lifetime rule for handles.** A handle that foreign code gives Onuri is a borrow, `&JString`, valid only until the entry call returns. Keeping it longer needs an explicit promotion to an owned resource, `Global<JString>`, freed when it is dropped. The candidate A borrow checker enforces the rule; no new checker is needed (section 4.4).
5. **Imports and exports.** `#[import(c = "libandroid.so")]`, `#[import(js = "document.getElementById")]`, `#[export("sym")]` and `#[export(jni = "dev.onuri.demo.Echo.echo")]`. The compiler generates every piece of glue: JNI name mangling, the JS shim, argument checks, error mapping (section 4.5).

Errors cross as `Result` both ways. A pending Java exception is `Err(JniError::Exception)` in Onuri, and an `Err` returned to Java is a pending exception there. A JS exception is `Err(JsError)` when the import says so, and an `Err` returned to JS is a thrown `Error`. A panic never unwinds into foreign code; it stops the program (RFC-0005 K1).

Text crosses only through RFC-0006 §4.9. Java and JS strings arrive as UTF-16 code units and are decoded strictly by default, lossily only by a named function. Integers cross exactly or not at all: `i64` is a JS `BigInt`, and a JS `Number` that is not an exact `i32` is a `RangeError` before Onuri runs.

The std modules `std::jni` and `std::js` are domain extensions (CONSTITUTION 4.6), written in Onuri on top of these pieces. User code never needs `unsafe` to use them. In v0, `std::jni` covers strings, primitive arrays, exceptions, references, local frames and threads (section 4.12). Calling Java methods and reading or writing Java fields is **not** in the v0 surface: it is raw `unsafe` JNI until a later RFC designs typed member access soundly (section 11).

## 2. Motivation

- **Android needs it now.** ADR-0010 criterion 1c is a JNI round trip: a native method reads a `jstring` through the `JNIEnv` function table and returns a new one. 1b drives L1 through the NativeActivity callback table (A1). Both need function pointers, which the v0 frontend does not have (spec/syntax-v0.md §4, §5), and C-ABI structs, which it does not have either (`#[layout(..)]` is listed under "Not in the v0 frontend").
- **Web needs it before lowering.** Criterion 2d needs JS text, lone surrogates and `BigInt` defined. ADR-0010 decision 10 limits the shim to imports and exports, text conversion and scheduling. The boundary decides how much JS that is, so it has to be designed before the shim generator is written.
- **One model, not three.** JNI local references, JS values and `ANativeWindow*` look different but pose the same questions: who frees it, how long it is valid, what a null means, what an error turns into, which thread may touch it. If each lane answers them alone, agents must learn three sets of rules, and the third binding (a GPU host API, a server C library) gets a fourth. CONSTITUTION 4.3 asks for one way.
- **The async design already assumes it.** RFC-0003 §5 (Android) makes the waker a C-ABI function that calls `ALooper_wake`. That needs a function pointer.
- **Open items carried here.** RFC-0006 §8 item 9 (lossy UTF-16, a Modified UTF-8 encoder) and RFC-0010 §3.7 ("Function pointers not in the v0 frontend").

## 3. Requirements

| Requirement | Source |
|---|---|
| C-ABI calls in both directions; callbacks registered through a C table | A1 (veto) |
| No runtime work on the UI thread beyond 4 ms; boundary checks are O(1), text work is bounded by buffers sized in source | A2 (veto) |
| Callback and event code runs inside the host's loop, with no own scheduler | A3 (veto) |
| Handles tied to a lifecycle are released deterministically | A4 (veto), S5 |
| Java strings, including Hangul and non-BMP text, round-trip exactly | A5 (veto) |
| No load-time work when no runtime feature is used | A6 (veto), E4 |
| UI-thread-only APIs stay type-checked across callbacks and threads | A7 (veto) |
| Safe code cannot use a freed or out-of-scope handle; no data race through a handle | S1 (veto) |
| A failed foreign call cannot be silently ignored | S4 (veto) |
| Foreign text becomes Onuri text only through a check | S7 (veto) |
| Function pointers are rejected under `gpu`; layout is exact on both sides | G1, G5 (veto) |
| Nothing in the boundary allocates in `no_heap` code; stack bound stays computable with function pointers | E1–E3 (veto) |
| Exact struct layout | E10 (veto), G5 |
| The JS shim stays inside ADR-0010 decision 10; L1 shim ≤ 4 KiB | CONSTITUTION 2.4, ADR-0010 2e |
| `i64` crosses as `BigInt`; lone surrogates have a defined result | ADR-0010 2d |
| One canonical form; errors that name the fix | CONSTITUTION 4.3, 4.4 |

## 4. Design

### 4.1 Boundary types

A **boundary signature** uses only these types. Every `#[import]`, every `#[export]` and every function pointer that foreign code calls or provides must have one. Any other type there is a compile error, `boundary_type`, that names the parameter and the fix (section 6).

| Type | C ABI (AAPCS64, SysV AMD64) | Wasm | Notes |
|---|---|---|---|
| `i8 … u64` | integer of that width | `i32` (≤ 32 bits) or `i64` | Values narrower than a register are normalized at entry (below) |
| `f32`, `f64` | float register | `f32`, `f64` | |
| `bool` | `_Bool` (1 byte) | `i32` | Must be 0 or 1; any other value traps (`boundary_bool`), at entry and at every result (section 4.11). Only by value: never a `#[layout(c)]` field, a pointee (`&bool`, `*bool`, `Option<&bool>`) or an array element (`[bool; N]`) at a boundary, at any depth (`boundary_type`; use `u8`), because foreign code can write any byte there (pass 5, M5-2) |
| `*T`, `*mut T` (syntax-v0 `*T`) | pointer | `i32` | Raw; `unsafe` to use, as today. Foreign code passes NULL as an ordinary value, and IR `ptr` is never null, so wherever foreign code hands one over (a parameter or result of an export, a C function or a function pointer type, a `#[layout(c)]` field) it lowers to IR `u64`, an address; a null one is not a trap (section 10.7, I3 and C1). An `extern fn`'s parameter takes Onuri addresses (`addr_of`) and stays `ptr` |
| `&T`, `&mut T` | non-null pointer | `i32` (memory address) or `u32` slot (handle, section 4.6) | `T` is an `extern type`, a `#[layout(c)]` struct, a scalar or an array of these. In JS export parameters only for an `extern type` |
| `Option<&T>`, `Option<&mut T>` | nullable pointer: `None` is 0 | as `&T`; `None` is address 0, or slot 0, which always holds `ref.null` | |
| `fn(B, …) -> B`, `unsafe fn(B, …) -> B` | code pointer | `funcref` table index | `B` = boundary types. In foreign positions the type is `unsafe fn` (sections 4.2, 4.11) |
| `Option<unsafe fn(…) -> B>` | nullable code pointer | index; `None` is 0 | The only function-pointer form in a `#[layout(c)]` field |
| `()` (no return) | void | no result | |

- **Normalization.** AAPCS64 and SysV leave the upper bits of a narrow argument unspecified. Onuri entry code zero- or sign-extends every narrow argument and checks every `bool` before Onuri code sees it. The same is done to the result of every import and every `call_indirect` (section 4.11). Outgoing narrow values are extended too. This is one instruction per argument (A2). It is emitted only for entries that foreign code calls (exports, address-taken functions); never for `#[entry]`, interrupt handlers or internal calls. A program with no boundary gets no glue at all (E4).
- **Address space.** A boundary reference or raw pointer is host memory: it lowers to IR `ptr<T, private>` (or, when it may be null, to IR `u64` converted with explicit checks: section 10.7, I3 and C1), never `global` or `shared`. Every boundary **form** is rejected under `cap(gpu)`: references and raw pointers to host memory, handles, function pointers, `#[import]` and `#[export]`, like RFC-0006's boundary APIs (§4.8). So a boundary pointer can never become a device pointer (G2, G6). Scalars and scalar-only `#[layout(c)]` structs stay legal in kernels.
- **Layout at the boundary.** Inside Onuri, `Option<&T>` is an enum with a tag (RFC-0004). At a boundary signature or in a `#[layout(c)]` struct it is one pointer, with 0 for `None`. The frontend converts at the boundary. RFC-0004's layout is unchanged.
- **Not boundary types:** slices, `&str`, `&CStr` (pass `c.as_ptr()`), `Option` of a scalar, enums, `Result` (except an export's return, section 4.7), plain structs without `#[layout(c)]`, resources, collections, `f16`, `bf16`. A `#[layout(c)]` struct **by value** is not a boundary type in stage 2: it needs AAPCS64 HFA and SysV classification rules, and neither JNI nor NativeActivity passes one. The error says "pass `&S`" (section 9, item 2).
- **Pointer-sized integers.** Onuri has no `usize`. No stage-2 API needs one (JNI sizes are `jsize` = `i32`). Section 9, item 3.

**`#[layout(c)]` structs.** Fields are boundary types other than `bool`, `&T`, `Option<&mut T>` and a non-`Option` function pointer (use `u8`, `Option<&T>`, `*mut T` and `Option<unsafe fn(…)>`: foreign code may write 2 or 0 there, and a `&mut` in a struct would alias), or `#[layout(c)]` structs and arrays of them. Size, alignment and field offsets follow one rule on every target: each scalar is aligned to its size, fields are in order, the struct is padded to its largest alignment. For these types that is the C rule of AAPCS64, AAPCS32 (Thumb), SysV AMD64 and wasm32, and of RV32 ILP32 if that target is added; only pointer-sized fields differ in width between targets. So a struct of scalars has the same bytes on host and device (G5). A struct with pointer, handle or function-pointer fields is rejected under `cap(gpu)`. The layout is part of the module interface (RFC-0008 §9.2) and is checked by a layout test (E10, G5). A struct of this kind with only scalar, raw-pointer, function-pointer and array fields is plain data: it is copied and has no destructor. It is not a `const` (RFC-0012 §4.1 keeps raw and function pointers out of constants). In v0 it is a `global var` only if it holds no function pointer (IR keeps function pointers out of globals, section 10.7, I4), and then with v0's literal initializer (`= 0`, every field zero). **A struct with any reference or handle field (`Option<&T>`) has a lifetime** and is not plain data: it may not be a `global var`, a task parameter, a `with_local_frame` context or a UI-slot value (section 4.11, N5). `align(N)`, packed C layouts and bit fields (E10 register maps) are not in this RFC (section 9, item 10). Unions are not added. JNI's `jvalue` is never seen by user code: `std::jni` calls take typed arguments and build the `jvalue` array itself (section 4.11, N4).

**`Option` fields are copied, never borrowed.** An `Option<&T>` or `Option<fn(…)>` field of a `#[layout(c)]` struct is one pointer in memory, while Onuri's own `Option` has a tag (RFC-0004). So such a field is only read by copy (`let f = cb.on_resume;`) and written whole (`cb.on_resume = Some(g);`). Taking `&` or `&mut` of it, of an array of them, or matching it by reference is an error, `boundary_option_borrow`, whose fix is "copy it out: `let f = cb.on_resume;`". The conversion between the two layouts happens only at these copies.

**Trust at the declaration.** Foreign code can break any promise a signature makes: a garbage function pointer in a table, a `&mut T` that aliases another. The compiler cannot check that. The trust point is the declaration: an `#[import]`, an `#[export]`, an `extern type` or a `#[layout(c)]` struct that foreign code fills is where a reviewer checks the foreign API's documentation. The rules above remove the cases that are cheap to remove (null, a `bool` that is not 0 or 1); the rest is documented, not checked. `std::jni` and `std::js` keep each `unsafe` block small and state its invariant in a comment.

**Who may declare a trust point.** A C import (`#[import(c = …)]`) is `unsafe` to call: a wrong declaration of it can break memory safety (a `&mut T` the C side keeps, a wrong length), so the call site says so. `std` wraps the C imports it declares behind safe functions and states their invariants; a C import declared in `std` is private to its module (a child module counts as outside; pass 6, (agent, ADR-0007 principle 2)), and calling it is `unsafe` everywhere, inside its own module too, like any C import; so the module's safe wrapper, which calls it inside a stated `unsafe` block, is the only safe way in (pass 5, M5-3; pass-6 verification, (agent, ADR-0007 principle 2)). **`std` means the package shipped with the toolchain**; a dependency named `std` is rejected (`std_name_reserved`), so no user package gets `std`'s privileges. A JS import is safe to call wherever it is declared: JS reaches Onuri memory only through the shim's copies into buffers Onuri passes, and a JS import returns only scalars, handles and `Result`, never a memory reference (`boundary_type` otherwise). JNI has no user imports; everything goes through `std::jni`.

**No variadic calls.** Onuri never calls a C function through `...`. JNI provides `…A` forms (`CallVoidMethodA` with a `jvalue` array) for every variadic call, and `std::jni` uses only those.

### 4.2 Function pointers

```
fn double(x: u32) -> u32 { return x * 2; }

let f: fn(u32) -> u32 = double;      // a named, top-level function; no `&`
let y = f(21);                        // call_indirect
```

**Rules.**
- A function pointer comes only from a named, top-level, non-generic, non-`async` function, or from foreign code. It captures nothing. Context goes through a parameter, as C does (`user_data: *u8`) or through a handle.
- A function pointer is never null. A nullable one is `Option<fn(…)>`, read with `match` or `if let`.
- **Calling an Onuri-made pointer is safe; calling a foreign one is `unsafe`.** A pointer from a named Onuri function has type `fn(…)` and is called safely. A pointer that came from foreign data (read from a `#[layout(c)]` field, received as a parameter of a C entry, returned by an import) has type `unsafe fn(…)`, and calling it needs `unsafe`, in `std` too: the compiler cannot know what it points to. A `fn` coerces to `unsafe fn` by value (filling a callback table), never back. Turning an integer or a raw pointer into a function pointer is `unsafe`. The address of **any** C import, declared in `std` or not, has type `unsafe fn(…)` and is taken only inside `unsafe`, as is the address of any other `unsafe fn` (section 4.11, N1, N2; pass 6, B6-2 (agent, ADR-0007 principle 2)). `std::jni` reads the `JNIEnv` table inside its own `unsafe` blocks; user code does not.
- **No equality.** `==` on function pointers is an error. Identical functions may be merged, so addresses do not identify functions.
- **Capabilities are part of the type.** `#[cap(no_heap)] fn(u32) -> u32` and `#[cap(ui_thread)] fn(&Activity)` are types. A call through a pointer is checked exactly as a direct call to a function with the type's capabilities:
  - `no_heap` is a promise of the callee. A function converts to a `no_heap` pointer type only if it is `no_heap`. `no_heap` code calls only pointers whose type is `no_heap` (E1, E2).
  - `ui_thread` is a demand of the callee. A `ui_thread` function converts only to a `ui_thread` pointer type, never to a plain one. Only `ui_thread` code may call a `ui_thread` pointer. Code that is not `ui_thread` (a background task, a non-UI export) calling one is a `capability` error, as a direct call already is (A7, IR v0 §5).
  - There is no `gpu` pointer type at all (below).
  - **The conversion is a by-value coercion only**: a function name, or a pointer value, assigned or passed where a pointer type is expected. It never applies under `&mut`, inside an `Option` behind a reference, or to a generic argument. So `fn put(s: &mut Option<fn()>)` cannot be called with a `&mut Option<#[cap(no_heap)] fn()>`, and a `ui_thread` function never reaches a plain-typed slot. Pointer types with different capabilities are different types everywhere else. In particular the parameter and result types of a pointer type match exactly: `fn(fn())` and `fn(#[cap(no_heap)] fn())` are different, with no coercion between them.
- **Stack bound (E3).** The whole program is one IR module (RFC-0008 §5.4), so the set of functions whose address is taken (`func.addr`, after unused items are removed) is known. Taking the address of an export is an error (`export_address`): exports are entered only by foreign code, so they are never in the set. **Foreign re-entry** counts too: for a call that can run foreign code that may call back (a C or JS import, a foreign `unsafe fn`, raw JNI, and of the `std::jni` calls only those that can run Java code: `throw_new`, whose `FindClass` may run a static initializer and whose `ThrowNew` runs a constructor, and, conservatively, `attach_current_thread`, which constructs a `java.lang.Thread`; pass 5, m6), the bound adds the largest bound among the exports and address-taken functions that foreign code could enter, since it may re-enter one of them; a cycle through re-entry is reported as unbounded. Foreign frames themselves are not counted, as for `extern fn` today. For a `no_heap` call through `fn(A) -> R`, the bound uses the largest bound among the address-taken `no_heap` functions of that signature. A cycle through a pointer is reported like a direct cycle. **A pointer from foreign data never has a `no_heap` type.** A `no_heap` function-pointer type may not appear, at any depth, in a boundary signature, a `#[layout(c)]` field or the pointee of a raw pointer (`capability` error). Converting foreign data to a `no_heap` pointer type is a compile error, even in `unsafe`. So every `no_heap` indirect call reaches an Onuri function with a known bound.
- **`gpu`.** Function pointer types are rejected under `cap(gpu)`, as `fnptr` already is in IR v0 (G1).
- **ABI.** A function whose address is taken, and every `#[export]`, uses the target's C calling convention: AAPCS64 on `cg-a64` and the Wasm function type on `cg-wasm`. IR-level signatures hold only scalars and pointers (structs pass by pointer, syntax-v0 §7), so this needs no new lowering for arguments.
- **Backends in maintenance.** `cg-x64` and `cg-thumb` do not implement `func.addr`, `fnptr.*`, `call_indirect` or `import` in stage 2. Each rejects them with a structured `unsupported_target` error naming the instruction, as `cg-thumb` rejects `heap.*` today, and never miscompiles them. Their oracles stay green (RFC-0010 §3.2). SysV AMD64 is the convention `cg-x64` will use when server reopens and needs foreign calls.

**Candidates for the pointer type.**

| | Form | For | Against |
|---|---|---|---|
| F1 | one type `fn(T) -> U`; it crosses a boundary only when its signature is a boundary signature | one concept; every pointer already uses the C convention at IR level | an Onuri-only pointer (taking `&str`) and a C pointer look alike; the boundary check tells them apart |
| F2 | two types: `fn(T) -> U` and `extern "C" fn(T) -> U` (Rust) | the ABI is visible in the type | two concepts; agents mix them up (Rust's most common FFI error is a missing `extern "C"`); the backends would need two conventions |

**Recommendation: F1, narrowed.** The boundary check at the import, export or `#[layout(c)]` field is the one place an agent sees, and its error names the bad parameter. Soundness pass 2 narrowed F1: a pointer from foreign data is typed `unsafe fn`, because calling it safely would trust foreign memory. This is not F2: the ABI is the same, and Onuri-made pointers are still the one plain type.

### 4.3 Opaque foreign types

```
#[c_type] extern type ANativeWindow;                     // C: struct ANativeWindow, never read
#[jni_class("java/lang/String")] extern type JString;    // JNI: a jstring (declared in std::jni)
#[js_type] extern type JsValue;                          // JS: any value
```

- **Every `extern type` declares its binding** (soundness pass 3, H2): `#[c_type]`, `#[jni_class("binary/Name")]` or `#[js_type]`. A type appears only in positions of its binding: a `jni_class` type in JNI exports, `std::jni` calls, `Global<T>` and `new_global_ref`; a `c_type` in C imports, C exports, `#[layout(c)]` fields and C function pointers; a `js_type` in JS imports, JS exports, `JsRef<T>` and `std::js`. One **boundary signature** never mixes bindings (a `std` function such as `with_local_frame_on(activity, …)` may take a C type and an `Env`; it is not a boundary signature). Anything else is `binding_mismatch`, whose fix names the binding the position needs. So a `jobject` can never reach `ANativeWindow_acquire`.
- **`jni_class` is `std`-only in v0** (pass 4, B1, and the class-identity finding). Only `std::jni` declares `jni_class` types, and it declares a fixed set: `JObject`, `JClass`, `JString`, `JThrowable` and the seven primitive-array types (section 4.12). Each is a `java.lang` class or a primitive array class, which only the bootstrap class loader defines (the JVM refuses to define a `java.*` class in any other loader), so on HotSpot a name always means one class and no class loader can duplicate it. That is a note, not the rule: ART's behaviour is not verified (pass 5, U5-1), so the export glue also checks each object parameter whose type is not `JObject` with `IsInstanceOf` (section 4.5), and correctness does not rest on class-loader behaviour. Each string is exactly one binary class name or one primitive-array descriptor, fixed in `std`. A `#[jni_class]` outside `std` is the error `jni_class_outside_std`, whose fix is "take `&JObject` (Java `Object`) instead; typed access to your own classes is future work (RFC-0011 §11)". The JNI descriptor of a `jni_class` type is `L` + its name + `;`, or the name itself for an array class such as `"[I"`.
- An `extern type` has no size, no fields and no value. It exists only behind `&`, `&mut`, `Option<&…>`, `*`, and as the parameter of `Global<T>` or `JsRef<T>`. `*r`, a field access, a copy and `size_of` are errors.
- Two `extern type`s are different types. For JNI, every `jni_class` reference converts to `&JObject` for free (`s.as_object()`), since every class extends `Object`. No other conversion between classes is in stage 2: downcasts (`IsInstanceOf`) and identity (`IsSameObject`) are future work (sections 4.12, 11). So every `&C` in safe code really is a `C`: it comes from a JNI export parameter after the receiver (its class is in the descriptor that `RegisterNatives` matched, and the glue checks it with `IsInstanceOf`) or the receiver itself (always `&JObject` or `&JClass`, section 4.5), from a `std` call whose JNI function returns that class (`NewString`, `New<P>Array`, `ExceptionOccurred`), from a `Global<C>` or a local made from one, or by upcast to `JObject`.
- **Identity** is a foreign question: `js::is(a, b)` (`Object.is`) for JS. `==` on references to an `extern type` is an error.
- **Send and share** (section 4.11): an `extern type` is neither sendable nor shareable unless its declaration says `#[unsafe_send]` / `#[unsafe_share]`.
- Lowering: a reference to an `extern type` is a pointer-sized integer in IR (`u64` on `cg-a64`, `u32` on `cg-wasm`), not an IR `ptr`. No IR `load` or `store` can reach it without `inttoptr`, which is `unsafe` in source. So safe code can never dereference a `jobject` or a JS slot number.

### 4.4 Handles and lifetimes

A **handle** is any reference to an `extern type`. There are three kinds, the same for every binding.

| Kind | Form | Valid until | Freed by | Example |
|---|---|---|---|---|
| **Scoped** | `&T` (a borrow) | the entry call returns, or its local frame ends | the foreign side, automatically | a JNI local reference; a JS value passed to an export; the `ANativeActivity*` of a callback |
| **Owned** | a `resource` such as `Global<T>`, `JsRef<T>`, `Window` | it is dropped | its destructor, at scope end (RFC-0001 4.1) | a JNI global reference; a JS value kept in the module's table; an acquired `ANativeWindow` |
| **Raw** | `*T` | whatever the foreign API says | the programmer | anything `std` does not wrap |

**The entry context.** Every entry from managed foreign code receives a context that scoped handles borrow:
- JNI: `env: &Env` (the `JNIEnv*`).
- JS: `js: &Js`, a zero-size value made only by the generated glue. `Js` has no public constructor, so no `&'static Js` exists. It costs nothing at run time; it exists for the lifetime.
- C has no managed references, so C entries have no context. A `&T` parameter of a C entry is valid for the call, by the same rule.

Every handle the entry creates (`env.new_string(…)`, a JS import that returns a value) borrows the context. Elision follows candidate A: with one reference parameter, the result borrows it. In an `#[export(jni = …)]` or a JS export, every reference parameter and the result share the call's lifetime; this is the one extra elision rule.

**What the borrow checker then gives for free (compile time):**
- A scoped handle cannot be stored in a `global`, returned past the entry, or put in a resource that outlives the call: `boundary_handle_escapes`, with the fix "promote it: `env.new_global_ref(s)?`" (JNI) or "`js.keep(v)`" (JS).
- It cannot be held across an `await` (RFC-0003 a2, `a2_borrow_across_await`).
- It cannot move to another thread: it borrows `&Env`, and `Env` is not sendable (RFC-0001 4.7).

**Promotion.** `env.new_global_ref(r) -> Result<Global<T>, JniError>` and `js.keep(v) -> JsRef<T>` turn a scoped handle into an owned one. They are explicit calls that take a foreign resource (a JVM global-reference entry, a table slot); neither touches the Onuri heap (E2). To use an owned handle in the current entry:
- `g.get(env) -> &T` (JNI) borrows **both** `g` and `env`: the result cannot outlive either. To return a kept object to Java, or keep it past `g`'s drop, make a local: `env.new_local_ref(g) -> Result<&T, JniError>`, which borrows only `env`.
- `r.get(js) -> &T` (JS) copies the value into the scoped table (`table.get`, `table.set`) and returns that slot, which borrows only `js`. So every `&JsValue` is a scoped slot, and an import never has to know which table a handle is in. A later drop of `r` cannot change what the scoped slot holds. An owned handle is a `resource`: it moves, is dropped once, and its destructor frees the foreign reference (`DeleteGlobalRef`; the table slot). That gives A4 and S5 without a GC.

**Who frees what:**

| Handle | Freed by | When |
|---|---|---|
| JNI local reference (`&JString`) | the JVM | when the native method returns, or when `with_local_frame`'s callee returns |
| `Global<T>` | its destructor (`DeleteGlobalRef`) | at scope end; on the current thread, which must be attached (section 4.8) |
| JS scoped value (`&JsValue`) | generated Wasm code | when the export returns: its slots are nulled and the top is reset, O(slots used by the call) |
| `JsRef<T>` | its destructor (frees the table slot) | at scope end |
| C owned wrapper (`Window` holding `ANativeWindow`) | its destructor (`ANativeWindow_release`) | at scope end |
| A value Onuri passes to foreign code | Onuri still owns it | ownership never crosses implicitly; an API that takes ownership is called through an `unsafe` `into_raw` |

**Local frames (JNI).** A loop that creates local references fills the JVM's local table. JNI guarantees only 16 free entries per call. The form is a call through a function pointer:

```
const SAMPLES: [&str; 3] = ["한글 텍스트", "😀 non-BMP", "plain"];   // the A5 corpus, abridged

struct Check { i: u32, bad: u32 }                 // plain data: no borrows (rule below)

fn round_trip(env: &Env, this: &JObject, cx: &mut Check) -> Result<(), JniError> {
    var units = [0u16; 64];
    var bytes = [0u8; 192];
    let s = match jni::new_str(env, SAMPLES[cx.i], &mut units) {   // a local of this call
        Ok(s) => s,
        Err(StrError::Jni(e)) => { return Err(e); }
        Err(_) => { cx.bad += 1; return Ok(()); }
    };
    …                                         // read `s` back with jni::read_str, compare, count in cx.bad
    return Ok(());
}

var cx = Check { i: 0, bad: 0 };
while cx.i < 3 {
    jni::with_local_frame(env, 4, this, &mut cx, round_trip)?;   // PushLocalFrame, round_trip, PopLocalFrame
    cx.i += 1;
}
```

`with_local_frame<O, C>(env: &Env, capacity: i32, obj: &O, cx: &mut C, f: fn(&Env, &O, &mut C) -> Result<(), JniError>) -> Result<(), JniError>`, with `O` a `jni_class` type. `obj` passes one outer handle in. **`C` holds no borrows**: no reference and no scoped handle anywhere in it (`frame_context_borrows` otherwise); plain data and owned values such as `Global<T>` are allowed. That is a rule, not a v0 limit, so it stays when reference fields arrive. If `PushLocalFrame` fails, `with_local_frame` returns `Err` without calling `f` or `PopLocalFrame`. The call has the capabilities of `f`'s type: with a `#[cap(ui_thread)] fn` it is a `ui_thread` call (the std function is generic over the capability, checked at instantiation, RFC-0008 §9.2). Every local that `f` makes borrows `f`'s own `env` parameter, so it ends when `f` returns, which is inside the frame. `f` returns no handle, and its locals live shorter than `cx`, so none can leave. The rule is sound by construction and needs no run-time check. (A frame as a `resource` with `frame.env()` was in the first draft. Server review showed that a local made through the outer `env` inside such a frame outlives `PopLocalFrame`.)

**Handles that live across callbacks (A4).** A surface lives from `onNativeWindowCreated` to `onNativeWindowDestroyed`. No lexical scope spans that, so "freed at scope end" needs a place to keep it. That place is a **UI slot**:

```
#[cap(ui_thread)] global var WINDOW: Option<Window> = None;

#[cap(ui_thread)]
fn on_window_created(a: &ANativeActivity, w: &ANativeWindow) { WINDOW.put(Window::acquire(w)); }

#[cap(ui_thread)]
fn on_window_destroyed(a: &ANativeActivity, w: &ANativeWindow) {
    let old = WINDOW.take();          // `old` is dropped here: ANativeWindow_release
}
```

- A `global var` may hold `Option<R>` for a resource `R` only if it is `#[cap(ui_thread)]`. Only `ui_thread` functions reach it, so it is never shared between threads (S1; E8 by construction).
- It is used only through `take() -> Option<R>`, `put(r)` and `is_some()`. No reference into it is ever handed out. `put` swaps first and drops the old value afterwards, so a destructor that touches the slot neither leaks nor double-drops.
- `R` holds no borrows (no reference or scoped handle anywhere in it), so a slot cannot keep a scoped handle past its entry.
- UI slots and `ui_thread` are rejected in a program with any `handler(interrupt(n))` (embedded), and `ui_thread` is never allowed on an interrupt handler. So a UI slot is never touched from interrupt context (E8).
- The interpreter's Android host reports, after the destroy event, every UI slot that is still full and every live owned handle; the A4 litmus requires both to be empty. A lint for slots not emptied in `onDestroy` is a later tool.
- `onDestroy` runs on the main thread, which is attached, so dropping a `Global` there never traps (section 4.8).
- This lifts the v0 limit "resources cannot be stored in globals" (syntax-v0 §3) for this one form. Other threads keep state in task slots (RFC-0003).

### 4.5 Imports and exports

One attribute pair, one key per binding:

| Form | Binding | Meaning |
|---|---|---|
| `#[import(c = "libandroid.so")] extern fn ANativeWindow_release(w: &ANativeWindow);` | C | Dynamic import; `DT_NEEDED` for the library, the symbol is the function name |
| `#[import(js = "document.getElementById")] extern fn get_by_id(js: &Js, id: &str) -> Result<Option<&JsValue>, JsError>;` | JS | Call the function at that path from `globalThis` |
| `#[import(js_method = "setAttribute")]` | JS | Call a method on the first `&JsValue` argument |
| `#[import(js_get = "style")]`, `#[import(js_set = "background")]` | JS | Read or write a property of the first argument |
| `#[export("sym")]` | C, Wasm | Unchanged from RFC-0008 §9.1: symbol `sym`, never mangled |
| `#[export(jni = "dev.onuri.demo.Echo.echo")]` | JNI | The compiler generates the JNI descriptor from the Onuri signature and registers the method with `RegisterNatives` in a generated `JNI_OnLoad`. A mismatch with the Java declaration fails at load (section 4.11, N3) |

- **No hand-written JNI names.** An `#[export("Java_…")]` or `#[export("JNI_OnLoad")]` is rejected with the `jni =` form as the fix: mangling by hand is error-prone (`_1` for `_`, `_00024` for `$`) and a symbol cannot be checked against the Java declaration. No `Java_…` symbol is exported; the methods are bound by `RegisterNatives`.
- **Which classes a native may bind to** (pass 5, M5-1). The class part of a `jni =` target may not start with `java.`, `javax.`, `jdk.`, `sun.`, `com.sun.`, `android.`, `dalvik.`, `libcore.`, `com.android.`, `org.w3c.`, `org.xml.`, `org.ietf.`, `org.json.`, `org.apache.http.` or `org.apache.harmony.` (`jni_export_platform`; the last six added by pass 6, M6-2, (agent, ADR-0007 principle 2)). Two exports with the same target are `jni_export_duplicate`; the target is the class, the method name and the generated descriptor, so Java overloads with different descriptors are different targets, and only an exact repeat is an error (pass 6 note). At load, the generated `JNI_OnLoad` reads each target class's loader (`getClassLoader`, called by `std`-internal glue) and requires that it is neither the boot loader (`null`) nor the platform loader (`ClassLoader.getPlatformClassLoader()` on HotSpot, `BootClassLoader` on ART), and that all targets share one loader (`IsSameObject`); otherwise the load fails (pass 6, M6-2, (agent, ADR-0007 principle 2)). So a program can never re-register a JDK or platform native.
- **Load order** (pass 5, B5-2). The generated `JNI_OnLoad` runs every check first (find each class, its loader, static-ness), then registers, then calls `#[jni_on_load]`. If anything fails after the first `RegisterNatives`, including `#[jni_on_load]` returning `Err`, it unregisters before it returns. The failure path is fixed (pass 6, M6-1, (agent, ADR-0007 principle 2)): `ExceptionOccurred` (keep the pending exception as a local, if any), `ExceptionClear`, `UnregisterNatives` for every class it registered, delete the global references it cached (minor), then: if `ExceptionOccurred` returned an exception, `Throw` it again; if none was pending (for example `#[jni_on_load]` returned `Err(JniError::Version)`), throw `java.lang.IllegalStateException` naming the variant, as section 4.7 does for exports; then return `JNI_ERR`. So the unregister calls never run with an exception pending, `Throw` never gets `null`, and Java always sees a cause (pass-6 verification, (agent, ADR-0007 principle 2)). Tested on HotSpot and on ART.
- **The library is never unmapped** (pass 6, B6-1, (agent, ADR-0007 principle 2)). Unregistering is not enough on HotSpot: a thread may already be inside a native of the library when `JNI_OnLoad` fails, and HotSpot then `dlclose`s the library under it; and when the class loader that loaded the library is collected, HotSpot runs `JNI_OnUnload` and `dlclose`s it while function pointers into it (callbacks handed to C, a `Vm` cell, cached globals) may still be used. So the generated `.so` sets `DF_1_NODELETE` in `DT_FLAGS_1`, and `dlclose` never unmaps it. Tests for the implementing PR (Android step 2/3): the dynamic section has `FLAGS_1` with `NODELETE` (`readelf -d`); on HotSpot, a load that fails while another thread is inside one of its natives, and a library whose class loader is collected (a custom `URLClassLoader`, then `System.gc()`), both followed by a call that still runs the library's code without a fault.
- **Object parameters are checked** (pass 5, U5-1). Before Onuri runs, the glue checks every object parameter whose type is not `JObject` with `IsInstanceOf` against the class it cached at load (one JNI call per parameter, O(1)), and throws `IllegalArgumentException` naming the first parameter that does not match; the checks stop there (pass 6, M6-1, (agent, ADR-0007 principle 2)). A `null` passes as `None`. The cached classes are global references written once at load with release ordering and read with acquire ordering; a failed load deletes them (pass 6 minor, (agent, ADR-0007 principle 2)).
- **Names are Modified UTF-8** (pass 5, m7). Generated class, method and descriptor strings are emitted in Modified UTF-8, as JNI requires.
- **JNI export signature.** `env: &Env` first, then the receiver, then the parameters. The receiver is exactly `this: &JObject` for an instance method or `class: &JClass` for a static method; any other receiver type is `jni_export_receiver` (pass 4, B2: the receiver's class is not part of the descriptor, so `RegisterNatives` never checks it, and `this: &JString` on a method of another class would let `read_str` read out of bounds). Parameter and result object types are `std`'s `jni_class` types (section 4.3); a Java declaration that uses an app class for one of them does not match the generated descriptor, and the load fails (N3), so the Java side declares `Object` there. Every object parameter after the receiver is `Option<&T>`, because Java can pass `null` for any of them. A bare `&JString` there is an error, `jni_nullable_param`, whose fix is "write `s: Option<&JString>`". The return is a boundary type or `Result<B, JniError>` (section 4.7).
- **JS imports.** Parameters are scalars, `bool`, `&Js`, `js_type` handles, function pointers (callbacks), `&str` and `&[u8]`; the shim decodes or copies the last two (section 4.9). A memory reference to anything else (`&S`, `&mut T`) or a raw pointer is `boundary_type`: JS never gets an Onuri address. An import that returns a handle takes `js: &Js` first, so the result has a lifetime; without it the error is `js_import_needs_context`. `&str` is not allowed as a JS export parameter: JS owns that string. Take `s: &JsValue` and read it with `js::read_str` (section 4.9); the error is `js_str_param`.
- **JS export signature.** An export may take `js: &Js` first; the glue supplies it, and JS callers do not pass it.
- **Fixed JS operations.** The four forms above (`js`, `js_method`, `js_get`, `js_set`) are the whole set. Constructors are `js = "new Uint8Array"`. There is no reflective `call(obj, "name", args)`: every import is typed, so its glue is generated and checked. A path or member name must be in the shim's allowlist of DOM members that cannot run code (W9; `cg_wasm::shim::allow`, extended only by RFC); a free-form path is `js_path` (pass 5, B5-1). `eval`, `Function`, constructors reached from `globalThis` other than the allowlisted ones, `Reflect`, `Proxy`, `Object.defineProperty` and anything else that can run code or change a built-in are never importable. The shim emits an allowlisted path as property lookups from `globalThis`, never as code text.
- **JS export parameters** are scalars, `bool`, `&Js` and references to `extern type`s (handles). Never a memory reference or a raw pointer: a JS caller could pass any address. On `cg-wasm` every `#[export]` is a JS export and follows this rule. Only the shim's wrapped exports are visible to JS; the raw Wasm exports (slot numbers, the trampoline) are not. A JS `null` passed to a plain `&JsValue` parameter is a `TypeError` from the glue that names the parameter; `Option<&JsValue>` takes it as `None`.
- **Must use.** An `#[import]` whose return is not `()` is must-use by default (S4); `let _ = f();` discards the result on purpose.
- **Unused imports** are not emitted (RFC-0008 §9.5). The shim has glue only for imports the program uses (ADR-0010 2e).
- **IR.** One function attribute, `import("lib", "sym")` on an `extern fn`: `lib` is the ELF library or the fixed Wasm module name `js`; `sym` is the symbol, or a generated name that the shim maps to its path. `export("sym")` is unchanged; `jni =` is frontend-only.

### 4.6 The three bindings

**C ABI.** Used for the NDK (`libandroid`, `liblog`) and NativeActivity.
- Calling conventions: AAPCS64 on `cg-a64` (arguments in `x0`–`x7` and `v0`–`v7`, result in `x0`/`v0`, `x19`–`x28` and `d8`–`d15` callee-saved, 16-byte stack alignment); SysV AMD64 on `cg-x64` if needed. Thumb (`cg-thumb`) has no foreign calls.
- Imports are dynamic (`DT_NEEDED`, `.dynsym`, PLT/GOT), never linked from an archive (CONSTITUTION 2.1).
- Callbacks: a `#[layout(c)]` struct of `Option<unsafe fn(…)>` fields, filled by Onuri (a `fn` coerces) and handed to C. NativeActivity's `ANativeActivityCallbacks` is declared this way in the Android extension, and `ANativeActivity_onCreate` fills it.

**JNI.** `std::jni` wraps the `JNIEnv` function table.
- The stage-2 surface is small and listed in section 4.12. Names follow JNI where they map one to one. There are no method or field ids in the v0 surface: calling a Java method or touching a Java field is raw JNI inside `unsafe` (section 4.12), until typed member access is designed (section 11). The only generated descriptors are those of `#[export(jni = …)]` natives.
- JNI names and signatures are `&CStr`. This RFC adds the C-string literal `c"…"` (type `&'static CStr`; an interior NUL or a `\0` escape is a compile error). It is static data, like a text literal (RFC-0006 §4.2).
- Primitive arrays are typed handles (`JIntArray`, `JByteArray`, …) and are read and written by copies: `env.get_int_array_region(a: &JIntArray, start, dst: &mut [i32]) -> Result<(), JniError>` and `set_…_region`. No pinning, no `Release…` call to forget. `Get…ArrayCritical` is not wrapped in stage 2 (section 9, item 5).

**JS / WebAssembly.**
- Numbers. `i32`, `u32` and smaller ↔ `Number`; `i64`, `u64` ↔ `BigInt` (the JS-API BigInt integration); `f32`, `f64` ↔ `Number`; `bool` ↔ `boolean`. The glue of each export checks what JS passes: an integer parameter needs an integer `Number` in the range of its type, an `i64` or `u64` needs a `BigInt` with `BigInt.asIntN(64, v) === v` (or `asUintN`), a `bool` needs a `boolean`, a handle takes any value. Otherwise the glue throws `TypeError` or `RangeError`, naming the export and the parameter, before Onuri runs. So `2 ** 32` never wraps to 0 and `3.7` never becomes 3 silently. Results: `u32` leaves through `>>> 0`, `u64` through `BigInt.asUintN(64, …)`, `bool` as `true`/`false`.
- Handles. A JS value lives in one of two Wasm `externref` tables that the module owns. In IR it is a `u32` slot number. Slot 0 of each table always holds `ref.null` and stands for `None`.
  - The **scoped table** is a stack. The live top is one Wasm global. Each entry saves the top it found in a Wasm local (its mark). Its exit nulls the slots from its mark to the top (`table.fill`, so the JS GC can collect DOM nodes) and resets the top to its mark. A nested entry (a JS callback that calls an export while an import runs) saves its own mark above the outer entry's slots, so the stack stays LIFO and the outer slots are untouched. The cost is O(slots used by the call). If the table cannot grow (`table.grow` fails), the program traps with `js_table_full`.
  - Values made by JS (an import's result, a thrown value, an event argument) arrive as `externref` in the Wasm import or export signature, and generated Wasm code writes them into the table. The shim never manages slots.
  - The **owned table** has a free list. `js.keep(v)` copies the value into it; `JsRef`'s destructor nulls the slot and frees it. A scope exit never touches it.
  - JS `null` and `undefined` are both `None` in `Option<&JsValue>`, and both are rejected for a plain `&JsValue`, the same way for export parameters, callback arguments and import results (pass 5, m8).
  - **JSPI and stack switching** (pass 5, m9). The scoped table is a LIFO stack that relies on entries nesting. JS Promise Integration or Wasm stack switching would let an entry suspend while another runs, which breaks that. Neither is used in stage 2; a later RFC that adds either must redesign the scoped table first.
- **Candidates for where the table lives.** H1: a JS array in the shim, with a free list in JS. H2: a Wasm `externref` table, managed by generated Wasm code. **Recommendation: H2.** The shim holds no handle logic at all and stays within decision 10; the table code is ordinary generated Wasm, checked by the oracle. It needs the reference-types feature, which every Node.js LTS ships (RFC-0010 §3.4).
- Function pointers are indices into a Wasm `funcref` table; index 0 is reserved for `None`. A JS callback import (`js::add_event_listener(js, target, "click", on_click)`) gets a small JS closure from the shim that calls back into one exported trampoline. The closure checks the dead-instance flag and each callback argument exactly as export glue does (types, ranges, `null`/`undefined`) before it enters Wasm (pass 5, m1; ADR-0011 decision 6). That is "scheduling on the event loop" (decision 10). It returns a `Listener`, a resource that holds the closure and the target in the owned table; its destructor calls `removeEventListener` and frees both slots (section 4.11, N11). The shim keeps no registry. *Amendment (ADR-0021 decisions 5 and 6, agent, ADR-0007 principle 6):* the event types a listener may take are an allowlist checked at run time (`cg_wasm::shim::allow::EVENTS`: `click`, `input`), and the W9 method allowlist gains `replaceWith` (ChildNode, like `remove`). The first implementation passes fixed arguments to one export instead of a funcref trampoline, and has no removal yet; until the `Listener` resource exists, releasing the handle of a node that has a listener traps `js_listening` (review of #137, F3).
- The instance has one thread. `&Js` and every JS handle are not sendable.
- **JS never gets the memory** (pass 5, B5-1). The shim captures every intrinsic it uses when it loads: the constructors, the functions (`Number.isInteger`, `BigInt.asIntN`, …), and the prototype methods and accessors it would otherwise look up at call time (the getter of `WebAssembly.Memory.prototype.buffer`, `TextDecoder.prototype.decode`, `TextEncoder.prototype.encodeInto`, `String.prototype.charCodeAt`). It calls only those captured copies, through a captured `Function.prototype.call`. It uses no species-sensitive method (`subarray`, `slice`, `TypedArray.from`); a copy is a new array filled by a loop or by a captured `TypedArray.prototype.set`. It never exposes the `Memory`, the `Instance`, the tables or the raw Wasm exports. JS that ran before the shim loads is trusted: it could already replace anything. A hook installed later through any importable path never sees memory, because no importable path can install one and the shim never calls a method it did not capture. *State of #98 (`cg-wasm/src/shim.rs`, merged):* imports already go through the W9 allowlist (`allow`), and `CAPTURE` already holds `globalThis`, `Error`, `TypeError`, `RangeError`, `Number.isInteger`, `BigInt.asIntN`/`asUintN`, `WebAssembly` and `Uint8Array`. The glue still reads `$M.buffer`, calls `$td.decode`, `$te.encodeInto` and `charCodeAt` through the prototype at call time and copies with `.slice()`. The Web lane changes those to captured calls (section 8, Web step 1); PR #120 does this, and also stops the loader from awaiting a promise that resolves to the instance (a `then` getter on `Object.prototype` would see it).
  - **Known engine limit: V8 `CallSite.getThis()`** (from #120). In V8 a stack-trace `CallSite` for a Wasm frame returns the `Instance` from `getThis()`, so JS that formats a stack trace (`Error.prepareStackTrace`) during an import or after a trap could reach the instance. #120 mitigates it partly: at load the shim makes `prepareStackTrace` on the intrinsic `%Error%` a non-configurable accessor that hands the page's function stand-in `CallSite`s whose `getThis` and `getFunction` return `undefined`, and `load` refuses (`onuri: stack unguarded`) when it cannot install that guard. Two routes stay open: a same-origin iframe's `Error`, and in Node.js a global `Error` replaced after load with its own `prepareStackTrace`. Only page code, trusted by the threat model, can take either route; the program cannot run code. This is recorded as an engine limit, not closed.
- **Memory views.** The shim makes a `Uint8Array` or `Uint16Array` view over `memory.buffer` for each copy and never keeps one, because `memory.grow` detaches old views. A `&[u8]` import argument is copied into a new JS array before the JS function runs.
- **Results through memory.** An import or export whose Onuri type is `Result` passes its tag and value through an out-slot in memory, not through multi-value returns. Wasm features used: reference types (with `table.fill`), bulk memory, sign extension, and the JS-API BigInt integration. Every Node.js LTS line ships them; the Web lane's first PR lists the versions (RFC-0010 §3.4).

### 4.7 Errors

| Situation | Onuri sees | Foreign side sees |
|---|---|---|
| A JNI call raises a Java exception | `Err(JniError::Exception)`; the exception **stays pending** | — |
| Onuri handles it | `env.take_exception() -> Option<&JThrowable>` (`ExceptionOccurred` + `ExceptionClear`); the result is a local that borrows `env` | — |
| A JNI export returns `Err(JniError::Exception)` (usually by `?`) | — | the original exception is thrown in Java; the glue returns 0 or `null` |
| Onuri wants to throw | `return Err(env.throw_new(c"java/lang/IllegalArgumentException", c"empty input"));` (`throw_new` returns `JniError::Exception`; the class is checked to be a `Throwable` at run time, section 4.12) | that exception |
| A JNI export returns any `Err` (including `Exception`) and `ExceptionCheck` finds nothing pending | — | glue throws `java.lang.IllegalStateException` with the variant name, so Java never gets a silent `null` |
| A call through `Env` while an exception is pending | **trap** `jni_exception_pending`; fix: "handle it with `env.take_exception()` or return the `Err`". Exempt: the calls JNI allows with an exception pending (`ExceptionCheck`, `ExceptionOccurred`, `ExceptionClear`, `ExceptionDescribe`, `DeleteLocalRef`, `DeleteGlobalRef`, `PopLocalFrame`). So destructors that run on the way out of a `?` never trap | process ends (K1) |
| A JS import declared `-> Result<T, JsError>` throws | `Err(JsError)`; `e.value(js) -> &JsValue` is the thrown value | — |
| A JS import declared without `Result` throws | **trap**; the instance is marked dead | the original exception; every later export call throws `Error("onuri: instance stopped")`. Any exception that leaves Wasm without passing through an import's `Result` (a trap, a stack-overflow `RangeError`) marks it dead the same way |
| A JS export returns `Err(e)` | — | the shim throws `Error` with `.code` = the variant name of `e` (`E` is an enum; payloads are not passed to JS) |
| Wrong JS argument type or range | — | `TypeError`/`RangeError` from the glue; Onuri does not run |
| A C function reports failure (return code, `NULL`) | the `std` wrapper returns `Result`; a raw import's non-`()` result is must-use by default (S4) | — |
| Onuri panics (bounds, overflow, `unwrap`) | — | Android: `android_set_abort_message(msg)` with the static, NUL-terminated message from `rodata`, then `abort()`. The symbol needs API level 21 or later, which every stage-2 target meets. Both are in bionic `libc`, so no `liblog` import is added (A6); the message reaches logcat and the tombstone. Wasm: `unreachable` → `WebAssembly.RuntimeError`, instance marked dead. Never unwinding (RFC-0005 K1, A1) |

- Every `std::jni` and `std::js` function that can fail returns `Result`, and raw imports are must-use (section 4.5). So S4 makes it impossible to ignore one.
- `JniError` is `enum { Exception, OutOfMemory, Detached, Version }`, plain data, usable in `no_heap` code. `JsError` holds the thrown value as a scoped handle, so it borrows `&Js` like any scoped handle: it cannot go into a task, a global or past the entry (`e.value(js)` is only valid in the entry that got it).
- Destructors on the `?` path: `std` destructors use only the exempt JNI calls. A user `#[drop]` that calls `Env` while an exception is pending traps (`jni_exception_pending`), loudly; it should not call JNI, or should run its work before the `?`. `JniError::OutOfMemory` also leaves an `OutOfMemoryError` pending in the JVM, so `?` gives Java the right exception.
- **No foreign unwinding through Onuri frames** (pass 5, m5). Onuri frames carry no unwind information. A C++ exception, a `longjmp` or a forced unwind that crosses an Onuri frame breaks the trust point of the import or callback that let it in, as a wrong signature would; the declaration's reviewer checks that the foreign API never does this.
- Why keep the Java exception pending instead of turning it into an Onuri value? Most native code only propagates it. Keeping it pending makes `?` the whole rethrow, costs nothing and keeps the Java stack trace. Code that handles it asks for it explicitly.

### 4.8 Threads

- **`Env` is not sendable.** A `JNIEnv` belongs to one thread (JNI spec). So `&Env` and every JNI local reference stay on their thread, checked at compile time (RFC-0001 4.7).
- **`Vm` is sendable and shareable.** It is the `JavaVM*`. The generated `JNI_OnLoad` stores it in a write-once cell owned by `std::jni`, before it registers the natives. NativeActivity may load the library without running `JNI_OnLoad`, so the generated `ANativeActivity_onCreate` glue also stores `activity->vm` when the cell is empty (pass 3, H6). `jni::vm() -> Vm` reads it and traps `jni_no_vm` if it is still empty. `JNI_OnLoad` (on the thread that runs `System.loadLibrary`) and the `onCreate` glue (on the main thread) may store at the same time (pass 4), so the store is one compare-and-swap from empty with release ordering, and every read is an acquire load. The loser of the race leaves the cell as it is; both would store the same `JavaVM*`, since a process has one VM. The JVM runs `JNI_OnLoad` before any native method of the library can be called, so every later reader sees the stored value. The cell is not an `Atomic` the program manages, and user code never stores it. A program's own load work is `#[jni_on_load] fn f(env: &Env) -> Result<(), JniError>`, which the generated `JNI_OnLoad` calls after registration, inside a local frame it pushes and pops around the call (as `with_local_frame` does). Nothing else runs at load time (A6).
- **`Global<T>` is sendable and shareable** (a JNI global reference may be used on any attached thread).
- **Attaching.** A thread that Onuri code started must attach before it uses JNI:
  ```
  let att = vm.attach_current_thread()?;              // AttachCurrentThread; resource, not sendable
  jni::with_local_frame_on(&att, 16, &mut cx, work)?;  // `work` gets the `&Env`, inside a frame
  …                                                   // drop of `att`: see below
  ```
  - `std::jni` keeps a per-thread attach count. Each guard adds one; its drop subtracts one; the thread detaches when the count reaches zero and only if `std` attached it. So guards may be dropped in any order, and a native method can never detach the thread that called it (a Java thread is never detached by Onuri).
  - **Thread exit while attached** (pass 5, m4). `std` registers a `pthread` key destructor when it first attaches a thread; if the thread exits with the attach count above zero, the destructor detaches it. So a thread that `std` attached never exits attached. The key is created once per process with `pthread_once`. POSIX does not order key destructors, so another destructor may run after this one; a `Global<T>` it drops then traps `jni_drop_detached`, loudly (pass 6 note, (agent, ADR-0007 principle 2)).
  - **Where an `&Env` comes from.** Only three places: the parameter of a JNI export (a JNI native-method call, whose locals the JVM frees on return); the callee of `with_local_frame` / `with_local_frame_on(&att, …)` / `with_local_frame_on(activity, …)` (inside a pushed frame); and the parameter of the `#[jni_on_load]` function (inside the frame the generated `JNI_OnLoad` pushes; pass 4 wording). There is no `att.env()` and no `activity.env()`. So every local reference is freed by a native-method return or a frame pop, also on looper callbacks and long-lived threads, which have no JNI frame of their own.
- **Run-time check.** `Global<T>`'s destructor needs an `Env`. It gets one with `GetEnv` (a thread-local read). On a thread that is not attached, it traps with `jni_drop_detached` and the fix "drop it while `attach_current_thread()` is live, or send it to an attached thread". The rule for programs: a thread that may drop a `Global<T>` (including an executor thread that cancels tasks holding one, S3) attaches once when it starts and stays attached. The trap is the backstop. This is the only JNI thread rule the compiler cannot see; section 9 item 4 asks whether a stricter type is worth it.
- **Attach cost.** `AttachCurrentThread` can take milliseconds on a new thread. It is called once per thread, at its start, never per event. On the main thread it is a no-op (the thread is already attached), so it never costs UI time (A2).
- **UI thread (A7).** `ui_thread` means the thread that runs the host's lifecycle callbacks. In the NativeActivity model that stage 2 builds natively (criterion 1b), that is the Java main thread. Its thread id is **recorded** by the generated `ANativeActivity_onCreate` glue, which always runs there; the entry check compares `gettid()` with the recorded id. The id is written once, atomically (compare-and-swap from empty with release; reads acquire). A later `onCreate` on a different thread traps `ui_thread_changed` (pass 5, m2). Android runs every `onCreate` of a process on its main thread, so the trap fires only on a host that breaks that; a new process records its own id (pass 6 note, (agent, ADR-0007 principle 2)). It does not use `gettid() == getpid()`, which is false on a desktop JVM (the 1c test host). Before `onCreate` has run, the check traps. So in stage 2 a `ui_thread` JNI export needs the NativeActivity model; a JNI-only program has none (section 9, item 16). The stage-0 interpreter host follows `native_app_glue` (the program pulls events on its own thread); there `ui_thread` is that loop's thread, the host records its id at start, and it must be attached before it gets an `Env`. Stage 2 builds no native glue model; one built later uses the recorded-id form and puts its NativeActivity callbacks outside `ui_thread`.
  - A NativeActivity callback runs on the main thread, so its pointer type carries `#[cap(ui_thread)]` and the callback may call UI-only APIs.
  - A JNI export is **not** `ui_thread` by default: Java may call a native method from any thread. An export that Java calls on the UI thread (for example from an `InputConnection` for the IME) is declared `#[cap(ui_thread)]`. Its glue checks at entry that it runs on the UI thread and traps with `not_ui_thread` otherwise. The declaration is the rule; the check is the backstop. It is one system call and runs only on those exports (A2).
  - The same entry check is emitted for **every** `ui_thread` function that foreign code can enter: a `ui_thread` C export, and a `ui_thread` function whose address is taken. Only Onuri-to-Onuri calls skip it, since the compiler already checked them.
- **Concurrent entries (S1).** A JNI export that is not `ui_thread`, a C export, an address-taken function (on native targets) and a `#[jni_on_load]` function can each run on any thread, at the same time as another **and as another call of itself** (pass 3, H5: two Java threads may call the same native method; `System.loadLibrary` may run on a background thread while the UI runs). Each such entry counts as its own thread for the shared-state rule (RFC-0001 4.7, IR v0 §6, which so far counted only interrupt handlers): a `global var` reached from one of them at all (even from that entry alone) must be `Atomic` (or another thread-safe cell). `critical` does not count here, because it masks interrupts and does not lock between threads (`thread_shared_global` otherwise). RFC-0003 task pools are static globals, so in a program with such entries a pool's `start`, `poll` and `cancel` must be `ui_thread` (the pool lives on the UI thread's executor); a background thread posts its result to the UI thread instead (Android L2).
- **JS.** One thread; no attach. Wasm threads are not used in stage 2. The Web UI thread is that single JS thread: every JS entry (export, callback) and every address-taken function on `cg-wasm` is `ui_thread`, needs no run-time check and is not a concurrent entry (section 4.11, N11).
- **Callbacks into the event loop (A3).** Every callback is an entry: it runs, returns, and leaves no Onuri scheduler on the thread. RFC-0003 tasks are polled from these entries (`executor.run_ready(max)`).

### 4.9 Text

Text uses RFC-0006 §4.9 and adds what JNI and JS need. All functions are `no_heap` and write into caller buffers.

**Java → Onuri.** One way: UTF-16 through `GetStringRegion`, then the strict decoder.
```
let t: &str = jni::read_str(env, s, &mut units, &mut bytes)?;   // units: [u16; N], bytes: [u8; 3 * N]
```
`read_str` calls `GetStringLength` and `GetStringRegion` (a copy, no pinning, nothing to release), then `text::utf16_to_utf8`. Its error is `StrError { Jni(JniError), Text(TranscodeError), TooLong { len: u32 } }`. The result `&str` borrows only `bytes`, the buffer it was decoded into, not `env` or `s` (pass 4 asked for the lifetime to be stated): `read_str<'b>(env: &Env, s: &JString, units: &mut [u16], bytes: &'b mut [u8]) -> Result<&'b str, StrError>`. The same holds for `read_str_lossy` and `js::read_str`.

**Onuri → Java.** `jni::new_str(env, t, &mut units) -> Result<&JString, StrError>` encodes UTF-16 and calls `NewString`. The result is a local that borrows `env` only.

**Why not Modified UTF-8?** `GetStringUTFChars` and `NewStringUTF` use Modified UTF-8. It differs from UTF-8 exactly where A5 cares: non-BMP characters (emoji, rare Hangul-adjacent scripts) become six bytes, and Android's CheckJNI aborts on standard 4-byte UTF-8 given to `NewStringUTF`. One path with UTF-16 avoids both. So this RFC answers RFC-0006 §8 item 9: **no Modified UTF-8 encoder in stage 2.** `text::from_mutf8` stays for reading MUTF-8 that an API already gives (class names from `getName`).

**JS → Onuri.** The shim copies the string's UTF-16 code units into a buffer the Onuri code passes, then Onuri decodes:
```
let t: &str = js::read_str(js, v, &mut units, &mut bytes)?;
```
The shim does not use `TextEncoder`, because it replaces lone surrogates with U+FFFD without saying so. Copying code units keeps the decision in Onuri. The shim checks `typeof v === "string"` (otherwise `Err`, never a coercion) and copies at most the buffer's capacity; a longer string is `TooLong { len }`.

**Onuri → JS.** A `&str` argument of an import is valid UTF-8, so the shim decodes it with `TextDecoder("utf-8", { fatal: true, ignoreBOM: true })`. `ignoreBOM` matters: without it the decoder drops a leading U+FEFF, a silent change (S7). The A5 corpus gets a case that starts with U+FEFF. No copy is made in Onuri.

**Lone surrogates (ADR-0010 2d).** Java and JS strings may hold a lone surrogate; Onuri text never does (S7).
- Default: `read_str` returns `Err(StrError::Text(TranscodeError { kind: Invalid, at }))`, with `at` the UTF-16 index.
- Explicit: `read_str_lossy` replaces each lone surrogate with U+FFFD. It is built on a new `text::utf16_to_utf8_lossy(src, dst) -> Result<u32, TranscodeError>` (only `DstFull` can fail). This answers the other half of RFC-0006 §8 item 9.
- Never: a silent replacement. A program that accepts user input from a text field chooses `_lossy` in source, where a reviewer sees it.

**Cost.** Text conversion is O(n) in the string's length, bounded by the caller's buffer, which is sized in source. So a UI-thread handler has a static bound on its text work (A2). IME composition strings are short. A handler that may get long text sizes its buffer for the frame budget and treats `TooLong` as "read it in a background task".

**Buffer sizes** follow RFC-0006 §4.9: at most 3 UTF-8 bytes per UTF-16 unit, at most 1 unit per UTF-8 byte. `TooLong` reports the length when the caller's buffer is too small, so the caller can retry with a larger buffer or reject the input.

**C strings.** A `c"…"` literal lowers to IR `rodata` with the final NUL counted in `N`. It is merged like a text literal, kept in flash on embedded targets and never copied to RAM. NDK APIs take NUL-terminated strings: `&CStr` from a `c"…"` literal, or `CStr::from_bytes_with_nul` at run time (RFC-0006 §4.9). `liblog`'s `__android_log_write` is the main user.

### 4.10 What is checked when

| Rule | Compile time | Run time |
|---|---|---|
| Only boundary types in foreign signatures | `boundary_type` | — |
| `#[layout(c)]` field types (`bool` and `&T` fields rejected); struct by value at a boundary | `boundary_type`, `boundary_struct_by_value` | — |
| Boundary types, imports and exports under `cap(gpu)`; `#[layout(c)]` with pointer fields under `gpu` | `capability` | — |
| Scoped handle escapes (global, return, longer-lived resource) | `boundary_handle_escapes` (borrow check) | — |
| Scoped handle across `await` | `a2_borrow_across_await` | — |
| `Env`, local refs, `&Js` to another thread | `not_sendable` | — |
| Null from Java for a non-`Option` object parameter | `jni_nullable_param` | — |
| Null for a `&T` parameter of a C entry or a C callback | — | **trap** `boundary_null` (one compare at entry) |
| Capabilities through function pointers (`no_heap` promised, `ui_thread` demanded); any function pointer type under `gpu` | `capability` with the pointer type | — |
| Foreign data converted to a `no_heap` pointer type; a `no_heap` pointer type inside a boundary signature, `#[layout(c)]` field or raw pointee | `capability` (even in `unsafe`) | — |
| Capability coercion under `&mut` or through a generic argument | type mismatch | — |
| `&`/`&mut`/match-by-reference of an `Option<&T>` or `Option<fn>` field of a `#[layout(c)]` struct | `boundary_option_borrow` | — |
| `with_local_frame` context or UI-slot resource that holds a borrow | `frame_context_borrows`, `boundary_handle_escapes` | — |
| `g.get(env)` used after `g` is dropped | borrow check (`get` borrows `g` and `env`) | — |
| A `JsError` moved into a task or global | `boundary_handle_escapes` | — |
| Calling any C import, or taking its address, outside `unsafe` | `unsafe_required` | — |
| `global var` shared between concurrent foreign entries (or one and the UI thread) without `Atomic`; task pool used off the UI thread in a program with such entries | `thread_shared_global`, `capability` | — |
| `ui_thread` on an interrupt handler; UI slots or `ui_thread` with interrupt handlers | `capability` | — |
| A resource in a `global` other than a `#[cap(ui_thread)]` `Option<R>` slot | `resource_global` | — |
| JS export parameter that is a memory reference or raw pointer; a JS path or member that is not in the W9 allowlist | `boundary_type`, `js_path` | — |
| `func.addr`, `fnptr.*`, `call_indirect`, `import` on `cg-x64` or `cg-thumb` | `unsupported_target` | — |
| `ui_thread` function entered by foreign code (JNI or C export, address-taken) off the UI thread | — | **trap** `not_ui_thread` |
| JS `null` for a plain `&JsValue` export parameter | — | JS `TypeError` from the glue |
| Scoped JS table cannot grow | — | **trap** `js_table_full` |
| Hand-written `Java_…` or `JNI_OnLoad` export | `jni_export_form` | — |
| `jni =` target in a JDK or platform package; two exports with the same target | `jni_export_platform`, `jni_export_duplicate` | target class not loaded by the library's loader: load fails |
| A check or registration in the generated `JNI_OnLoad` fails, or `#[jni_on_load]` returns `Err` | — | every registered class unregistered, then `JNI_ERR` |
| JNI export object parameter of the wrong class | — | `IllegalArgumentException` in Java from the glue (`IsInstanceOf`) |
| `throw_new` class or message not strict Modified UTF-8, or class not a JNI binary name | — | **trap** `jni_bad_name`, before any JNI call |
| `bool` as a pointee or array element at a boundary | `boundary_type` | — |
| A dependency named `std`; a `std` C import used unsafely outside its module; a non-constant name reaching `FindClass`/`Get…ID` in `std` | `std_name_reserved`, `unsafe_required`, `std_jni_dynamic_name` | — |
| `onCreate` on a thread other than the recorded UI thread | — | **trap** `ui_thread_changed` |
| An `extern type` in a position of another binding; an `extern type` with no binding | `binding_mismatch` | — |
| A non-Java type in a JNI signature (`u8`, `u32`, `u64`, …) | `boundary_type` | — |
| A `#[jni_class]` declared outside `std` | `jni_class_outside_std` | — |
| A JNI export receiver that is not `this: &JObject` or `class: &JClass` | `jni_export_receiver` | — |
| A typed JNI method or field id (`method_id`, `field_id`, …) in user code | not in v0: no such item (`unknown_item`); raw JNI is `unsafe` (`unsafe_required`) | — |
| Taking the address of an export | `export_address` | — |
| JNI static-ness differs from the Java declaration | — | the generated `JNI_OnLoad` fails before `RegisterNatives`; `System.loadLibrary` throws |
| `throw_new` with a class that is not a `Throwable` | — | **trap** `jni_not_throwable` (checked on every call); a class that is not found gives `Err(Exception)` with `NoClassDefFoundError` pending |
| `jni::vm()` before any `JNI_OnLoad` or `onCreate` | — | **trap** `jni_no_vm` |
| JNI descriptor differs from the Java declaration | — | `RegisterNatives` fails; `JNI_OnLoad` returns `JNI_ERR`; `System.loadLibrary` throws |
| JS import that returns a handle without `js: &Js` | `js_import_needs_context` | — |
| Ignored `Result` from any boundary call, or ignored non-`()` result of a raw import | `unused_result` (S4) | — |
| JNI call with an exception pending (except the calls JNI allows then) | — | **trap** `jni_exception_pending` |
| Local reference table overflow | — | JVM abort on device; the interpreter's JNI host reports it at JNI's 16-entry guarantee, or at the capacity a frame declared (use `with_local_frame`) |
| `Global<T>` dropped on an unattached thread | — | **trap** `jni_drop_detached` |
| JS argument type or range | — | JS `TypeError`/`RangeError` from the glue |
| Invalid UTF-16 (lone surrogate) | — | `Err(Invalid)` (strict) or U+FFFD (lossy, chosen in source) |
| Reentry into a stopped Wasm instance | — | JS `Error` from the shim |
| Non-string given to `js::read_str`; string longer than the buffer | — | `Err`, `TooLong { len }` |
| Unsafe misuse of raw handles | — (`unsafe`) | the interpreter's JNI and JS hosts report a dead or foreign handle; CheckJNI on device |

Every compile error is structured (CONSTITUTION 4.4) and carries a `fix`:
```json
{"error": "boundary_handle_escapes", "fn": "on_text", "at": "echo.onu:14",
 "handle": "s: &JString", "into": "global LAST",
 "fix": "a JNI local reference ends when `on_text` returns; keep it with `let g = env.new_global_ref(s)?;` and store `g`"}
```

### 4.11 Soundness rules (pass 2)

A second soundness review of the decided text found more holes. These rules close them (ADR-0011 decision 7). Each is a conformance test in section 8, core step 6: **R** is a program that must be rejected (with the named error), **T** a run that must trap or fail as stated.

| # | Rule | Test |
|---|---|---|
| N1 | The address of any C import (in `std` or not) has type `unsafe fn(…)`, and it, like the address of any `unsafe fn`, is taken only inside `unsafe`. Otherwise a safe `fn` value would call it with no `unsafe` anywhere (pass 6, B6-2, (agent, ADR-0007 principle 2)). | R `unsafe_required`: `let f: unsafe fn(…) = c_import;` outside `unsafe`, for a user C import and for a `std` C import inside its own module |
| N2a | A function pointer from foreign data (a `#[layout(c)]` field, a C-entry parameter, an import result) has type `unsafe fn(…)` and is called only inside `unsafe`, in `std` as everywhere else (pass 5, M5-3). This narrows F1 (section 4.2). | R `unsafe_required`: `(cb.on_x.unwrap())(a)` in safe code |
| N2b | The result of every import and every `call_indirect` is normalized like an entry argument: narrow integers are extended; a `bool` that is not 0 or 1 traps (`boundary_bool`). Entry arguments use the same `bool` rule. A non-`Option` `&T` result that is null traps `boundary_null`, as a `&T` entry argument does (pass 6, (agent, ADR-0007 principle 2)). | T: a C stub returning `_Bool` 2 traps `boundary_bool`; a stub returning garbage upper bits gives the extended value; a stub returning NULL for `&T` traps `boundary_null` |
| N2c | A `#[layout(c)]` field may hold a function pointer only as `Option<unsafe fn(…)>`. | R `boundary_type`: a `fn(…)` field |
| N2d | `boundary_null` covers non-`Option` function-pointer parameters of C entries too. | T `boundary_null`: C passes NULL for a `unsafe fn` parameter |
| N3 | `#[export(jni = …)]` methods are registered by `RegisterNatives` in a generated `JNI_OnLoad`, with the descriptor generated from the Onuri signature; no `Java_…` symbol is exported. Arrays are typed handles. After Lumina's decision (2026-12-03) `std::jni` has no method or field ids at all; every form that names a member (a descriptor string, a raw id, a raw array, `env.raw()`) is `unsafe` (section 11). | T: a Java `native` declaration that differs from the Onuri signature makes `System.loadLibrary` throw; R `unsafe_required`: a raw JNI call in safe code |
| N4 | `std::jni` calls take typed arguments and build the `jvalue` array themselves. `JValue` is private to `std`; no user code makes one. | R: naming `JValue` outside `std` (`private_item`) |
| N5 | A `#[layout(c)]` struct with any reference or handle field has a lifetime and is not plain data: not a `global`, task parameter, `with_local_frame` context or UI-slot value. `Option<&mut T>` fields are banned; use `*mut T`. | R `boundary_handle_escapes` for each of the four places; R `boundary_type` for an `Option<&mut T>` field |
| N6 | Every Web import's glue checks the dead-instance flag after the JS call returns or throws (a nested entry may have trapped meanwhile), and throws `Error("onuri: instance stopped")` instead of returning into Wasm. | T: an import whose JS callback traps in a nested export; the outer import does not return into Wasm |
| N7 | The shim checks and converts import **results** as it does export arguments: integers must be exact integers in range, else trap (`js_result_range`); `bool` must be a `boolean`; `i64`/`u64` through `BigInt` with an exact range check; `u32` and `u64` arguments to JS are passed unsigned (`>>> 0`, `BigInt.asUintN`); a non-`Option` handle result must not be `null`/`undefined`. Part of ADR-0011 decision 6's closed list. | T for each: `3.5`, `2 ** 32`, `"1"`, `1n << 64n`, `null` for `&JsValue` |
| N8 | `with_local_frame_on` and every C or own-thread entry that holds an `Env` check for a pending exception on exit and trap `jni_exception_pending` (nobody would ever see it). So a `?` that carries `Err(Exception)` out of a `with_local_frame_on` callee traps; the callee handles it with `env.take_exception()` first. Dropping the last attach guard with an exception pending traps the same way. | T: an exception left pending in a `with_local_frame_on` callee; T: the last guard dropped with one pending |
| N9 | While a borrow of a `global` is live, a call that can reach foreign code (an import, a `std::jni` or `std::js` call, a `call_indirect`) is an error: foreign code may re-enter Onuri and touch the same global. On hosted targets (`cg-a64`, `cg-wasm`) `critical` does not exist (there are no interrupt handlers to mask), so a global is borrowed only inside `unsafe`. An implicit drop counts as a call: a destructor that can reach foreign code may not run while the borrow is live. *Superseded in part by RFC-0012 §4.7 (ADR-0012):* the first two sentences and the implicit-drop rule stand; the "only inside `unsafe`" part is replaced by RFC-0012's rules S and B, which make a safe borrow of a non-shared global sound. | R `foreign_call_under_global_borrow`; R `critical_on_hosted` |
| N10 | `with_local_frame_on(activity, …)` is `ui_thread`. It gets the `Env` with `GetEnv` on the current thread and traps `jni_detached` if the thread is not attached. The `ANativeActivity_onCreate` glue is `ui_thread`. | R `capability`: the activity form from a non-UI function; T `jni_detached` from the interpreter host |
| N11 | On the Web the UI thread is the single JS thread, so every JS entry is `ui_thread`. `add_event_listener` returns a `Listener` resource; its destructor removes the listener. | R: dropping the `Listener` result without binding (`unused_result`); T: after the drop, the event no longer reaches Onuri |

**Partial items, closed the same way:**
- A method call on an `Option<fn>`/`Option<&T>` field of a `#[layout(c)]` struct (`cb.f.is_some()`) borrows it, so it is `boundary_option_borrow`; copy the field out first. **R.**
- An array `[Option<unsafe fn(…)>; N]` is copied element by element, each converted between the two layouts. **T:** a copied table calls the right functions.
- "Handed to foreign code" means **every** address-taken function, whether or not the pointer reaches foreign code: each gets the entry glue (normalization, `ui_thread` check) and, on native targets and unless it is `ui_thread`, counts as a concurrent entry for the shared-state rule. On `cg-wasm` it is `ui_thread` (N11). **R** `thread_shared_global` for a non-`Atomic` global used by an address-taken function and by `main`.
- `env.delete_local_ref(r)` is `unsafe`: a borrowed `&T` may still be live. **R** `unsafe_required`.
- `f32` export arguments: a JS `Number` is rounded to `f32` by IEEE round-to-nearest-even (Wasm's `f32.demote_f64`), and NaN passes. This is documented, not an error. **T:** `0.1` arrives as the nearest `f32`.
- **Send and share of `extern type`s.** An `extern type` is neither sendable nor shareable by default. A declaration may say otherwise only with `#[unsafe_send]` / `#[unsafe_share]`, which are trust points like an import. `std` marks none of its JNI or NDK types; `Global<T>` and `Vm` are sendable by their own definitions. **R** `not_sendable`: a `&ANativeWindow` moved to another thread.

### 4.12 The stage-2 `std::jni` surface (pass 3; cut after pass 4)

Soundness pass 3 found its holes in the `std::jni` API surface, so fix attempt 3 shrank the surface to what criteria 1b and 1c need. Pass 4 then found its three blocking holes in the one part that went beyond them: typed member access (method and field ids, section 10.5). Lumina decided on 2026-12-03 to cut that part from v0 (ADR-0011 decision 9). What is left is listed here in full. Everything else is raw JNI inside `unsafe` until a later RFC (section 11).

**Types.**
- **Classes** are `std`'s fixed set of `jni_class` types (section 4.3): `JObject` (`java/lang/Object`), `JClass` (`java/lang/Class`), `JString` (`java/lang/String`), `JThrowable` (`java/lang/Throwable`) and the primitive arrays `JByteArray` (`[B`), `JCharArray` (`[C`), `JShortArray` (`[S`), `JIntArray` (`[I`), `JLongArray` (`[J`), `JFloatArray` (`[F`), `JDoubleArray` (`[D`). User code declares no classes in v0 (`jni_class_outside_std`).
- **JNI signature types** (H4): `i8` (`B`), `i16` (`S`), `u16` (`C`, Java `char`), `i32` (`I`), `i64` (`J`), `f32` (`F`), `f64` (`D`), `bool` (`Z`, checked 0 or 1), `()` (`V`), and the object types above. Anything else, such as `u8`, `u32` and `u64`, is `boundary_type`: Java has no unsigned types, so they could only cross silently wrong. In v0 the only JNI signatures are those of `#[export(jni = …)]` natives.
- **Nullable objects are `Option<&T>`** (H3). Every object that Java can make null is `Option<&T>`: the object parameters of a JNI export after the receiver (`jni_nullable_param`) and the result of `take_exception`. A `std` call whose JNI function returns null only on failure (`NewString`, `New<P>Array`, `NewGlobalRef`, `NewLocalRef`) returns `Err` instead (section 4.7). So a non-`Option` `&T` from JNI is never null.

**Natives** (H1, B2; pass 5, B5-2, M5-1, U5-1). The load order, the class-loader and platform checks, the unregistration on failure and the parameter checks are in section 4.5. The generated `JNI_OnLoad` finds each export's declaring class with `FindClass` (in `JNI_OnLoad`, so through the class loader that loads the library), checks static-ness with `GetMethodID` or `GetStaticMethodID` as the receiver says (`this: &JObject` for instance, `class: &JClass` for static), and then calls `RegisterNatives` with the generated descriptor. Any mismatch fails the load. The receiver is never a narrower class (`jni_export_receiver`), and every other object in the descriptor is a bootstrap class, so every handle an export receives has the class its Onuri type says.

**Exceptions** (H1; pass 5, B5-3). `env.throw_new(class: &CStr, msg: &CStr) -> JniError`:
1. Both strings are checked in O(n) before any JNI call. Each must be strict Modified UTF-8: no 4-byte forms, no truncated or overlong sequences, nothing that a JNI implementation could read past the terminating NUL (such as `[0xE0, 0x00]`). `class` must also be a binary class name in JNI form: Java identifiers joined by `/`, with no `.`, `;` or `[`. Otherwise `throw_new` makes no JNI call and traps `jni_bad_name`, naming the string; the strings are almost always `c"…"` literals, so this is a program bug, found on first run. This keeps `NewStringUTF` and `FindClass` on older ART from reading past the end, and fixes the class-name syntax (pass 5, m3). The check is O(n) in the two strings' lengths; for `c"…"` literals n is fixed in source, so it adds a static bound to a path that is already throwing (A2; pass 6 note, (agent, ADR-0007 principle 2)).
2. `FindClass(class)`. If that fails, it returns `JniError::Exception` with the `NoClassDefFoundError` pending: loud, and Java sees it.
3. `IsAssignableFrom(cls, java/lang/Throwable)`. If false, it traps `jni_not_throwable`: the program named a class that cannot be thrown. This replaces attempt 3's `throwable` declaration, which needed user-declared classes. It costs two JNI calls on a path that is already throwing.
4. `ThrowNew(cls, msg)`. It returns `JniError::Exception` in every case. If `ThrowNew` itself fails (no `(String)` constructor, an abstract class), the exception that failure leaves pending is what Java sees.

`FindClass` on a thread that Java did not start (an own thread; some callbacks) uses the system class loader and cannot see app classes; `throw_new` of an app class then gives the pending `NoClassDefFoundError` of step 2. `java.lang` classes are always found.

`env.take_exception() -> Option<&JThrowable>` (`ExceptionOccurred`, then `ExceptionClear`); the result is a local that borrows `env`.

**References.** `env.new_global_ref(r) -> Result<Global<T>, JniError>`; `g.get(env) -> &T`, which borrows `g` and `env`; `env.new_local_ref(g) -> Result<&T, JniError>`, which borrows `env` only; `r.as_object() -> &JObject`, an upcast and the only conversion between classes.

**Arrays.** `env.new_<p>_array(len)`, `env.get_<p>_array_region`, `env.set_<p>_array_region` and `env.get_array_length(a)`. `get_array_length` takes only the seven primitive-array types; it is defined once per type, not for any `jni_class` type (pass 4 wording).

**The whole stage-2 surface:**

| Area | Entries |
|---|---|
| Strings | `jni::read_str`, `jni::read_str_lossy`, `jni::new_str` (section 4.9) |
| Primitive arrays | `env.new_<p>_array(len)`, `env.get_array_length(a)`, `env.get_<p>_array_region`, `env.set_<p>_array_region`, for `p` in byte, char, short, int, long, float, double |
| Exceptions | `env.take_exception`, `env.throw_new` |
| References | `env.new_global_ref`, `Global::get`, `env.new_local_ref`, `s.as_object()` |
| Frames | `jni::with_local_frame`, `jni::with_local_frame_on` |
| VM and threads | `jni::vm`, `vm.attach_current_thread`, `#[jni_on_load]` |
| Natives | `#[export(jni = …)]` with the generated `JNI_OnLoad` (section 4.5) |

This covers criterion 1c (the echo native reads and returns a string) and 1b (NativeActivity goes through the C binding and needs no Java call).

**Not in v0; raw and `unsafe` until a later RFC.** Typed method and field ids, and every call of a Java method or access to a Java field (section 11); user-declared `jni_class` types; object arrays; boolean arrays; constructors (`NewObject`); downcasts (`IsInstanceOf`); `IsSameObject`; monitors; weak references; direct buffers; reflection; `Get…ArrayCritical`; `DefineClass`; hand-written `RegisterNatives`; `delete_local_ref`. Raw access is `unsafe { env.raw() }`, a `*JNINativeInterface`, and every use states its invariant. A `std` domain extension (for example `std::android`, section 9 item 14) may wrap one specific Java call behind a safe function, as `std` does for C imports: inside `unsafe`, with its invariant stated and its own review. Such a wrapper is `std` code under `std`'s rules: inside `std`, a class, member or descriptor string that reaches `FindClass` or `Get…ID` must be a compile-time constant (`std_jni_dynamic_name` otherwise), and only the toolchain's `std` package has this allowance (pass 5, M5-3). A constant that depends on a generic parameter is not a compile-time constant for this rule, and code expanded from a `std` macro counts as `std` code, so the rule applies to it. The one named exemption is `throw_new`'s run-time class name, which reaches `FindClass` only after the check of step 1 under **Exceptions** (pass 6, M6-3, (agent, ADR-0007 principle 2)). Outside `std`, the same raw calls stay `unsafe` at every call site, and no wrapper outside `std` makes them safe.

## 5. Examples

**JNI round trip (criterion 1c).**
```
use std::jni::{Env, JClass, JString, JniError, StrError};

#[export(jni = "dev.onuri.demo.Echo.echo")]
pub fn echo(env: &Env, class: &JClass, s: Option<&JString>) -> Result<Option<&JString>, JniError> {
    let s = match s { Some(s) => s, None => { return Ok(None); } };
    var units = [0u16; 256];
    var bytes = [0u8; 768];
    let t = match jni::read_str(env, s, &mut units, &mut bytes) {
        Ok(t) => t,
        Err(StrError::Jni(e)) => { return Err(e); }
        Err(_) => { return Err(env.throw_new(c"java/lang/IllegalArgumentException", c"bad text")); }
    };
    let out = jni::new_str(env, t, &mut units)?;   // the same text, back to Java
    return Ok(Some(out));
}
```

**NativeActivity callback table (A1, criterion 1b).**
```
#[cap(ui_thread)]
fn on_resume(a: &ANativeActivity) { … }

#[cap(ui_thread)] #[export("ANativeActivity_onCreate")]
pub fn on_create(a: &mut ANativeActivity, state: *u8, size: u64) {   // size_t is 64-bit on AArch64 (section 9, item 3)
    let cb = a.callbacks();                    // &mut ANativeActivityCallbacks, #[layout(c)]
    cb.on_resume = Some(on_resume);            // field: Option<#[cap(ui_thread)] unsafe fn(&ANativeActivity)>; `fn` coerces
}
```

**JS (criteria 2c, 2d).**
```
use std::js::{Js, JsValue, JsError};

#[import(js = "document.getElementById")]
extern fn get_by_id(js: &Js, id: &str) -> Result<Option<&JsValue>, JsError>;
#[import(js_set = "textContent")]
extern fn set_text(el: &JsValue, t: &str) -> Result<(), JsError>;

#[export("greet")]
pub fn greet(js: &Js, name: &JsValue, visits: u64) -> Result<(), Fail> {   // `visits` is a BigInt in JS
    var units = [0u16; 64];
    var bytes = [0u8; 192];
    let n = js::read_str(js, name, &mut units, &mut bytes)?;   // Err on a lone surrogate
    let el = get_by_id(js, "out")?;
    …
}
```

## 6. AI-writability

- **One way per task.**

  | Task | The one form |
  |---|---|
  | Java string in | `jni::read_str` |
  | Java string out | `jni::new_str` |
  | Keep a Java object | `env.new_global_ref(r)?` → `Global<T>` |
  | Keep a JS value | `js.keep(v)` → `JsRef<T>` |
  | Java exception | `?` to rethrow; `env.take_exception()` to handle; `env.throw_new` to raise |
  | JS string in / out | `js::read_str` / a `&str` import parameter |
  | Callback | a named function as `fn(…)`, stored as `Option<unsafe fn(…)>` in a `#[layout(c)]` table |
  | Call a Java method or touch a field | not in v0: raw JNI, `unsafe { env.raw() }`, with its invariant stated (section 11) |
  | JNI export name | `#[export(jni = "pkg.Class.method")]` |
  | JNI from a callback or own thread | `jni::with_local_frame_on(activity or &att, n, &mut cx, f)` |
  | Return a kept Java object | `env.new_local_ref(g)?` |

- **Familiar names.** JNI calls keep their JNI names in snake case; JS imports name the JS path as a string. An agent that knows JNI or the DOM does not learn a second API.
- **Errors name the fix.** Each error in section 4.10 states the rule in one line and the code to write (example above). The benchmark checks that agents fix these on the next round (section 9, item 7).
- **No `unsafe` in user code** for JNI, NativeActivity or JS through `std`. `unsafe` appears only for raw foreign APIs that `std` does not wrap. In v0 that includes every Java method call and field access (section 11).
- **Nothing to remember to release.** Every release is a destructor. The only manual rule is the `Global` drop thread, and it traps with a named fix.

## 7. What this RFC adds

**Syntax (frontend):** function pointer types and values (syntax-v0 §4 already reserves `fn(T) -> V`); `extern type`; `#[layout(c)]` (listed in syntax-v0 §3, not implemented); `#[import(…)]`; `#[export(jni = …)]`; `c"…"` literals.

**IR (CONSTITUTION 4.5):**
- `func.addr @f` gives `fnptr<sig>`. Today IR v0 has the `fnptr` type and `call_indirect`, but no way to make a pointer.
- `fnptr.null sig` and `fnptr.is_null %p`, for the `Option<fn>` layout at a boundary, used only by frontend-generated code.
- `fnptr<sig>` carries capabilities (`fnptr<sig, cap(no_heap)>`), and the capability checker reads them at `call_indirect`.
- `import("lib", "sym")` on an `extern fn`.
- No new value type. Handles are pointer-sized integers; `&Js` lowers to nothing.
- IR v0 §4 says of `inttoptr` that "in v0 every such address is a device address". It gains: "or a host address that foreign code gave". Boundary pointers are `private` (section 4.1).
- `cg-x64` and `cg-thumb` reject the new instructions and attribute with `unsupported_target` (section 4.2).

**Language rule:** a `#[cap(ui_thread)] global var` may hold `Option<R>` for a resource `R` (section 4.4). This lifts one v0 limit; it is a core change, made here.

**Types (pass 2):** `unsafe fn(…)` for pointers from foreign data; typed array handles in `std::jni` (section 4.12). Binding attributes on `extern type`: `#[c_type]`, `#[jni_class("…")]` (`std` only in v0), `#[js_type]`. Typed method and field ids are not added (section 11).

**Library:** `std::jni` (Android extension) and `std::js` (Web extension), in Onuri source like `text.onu`; `text::utf16_to_utf8_lossy`; `CStr::as_ptr`.

## 8. Implementation plan (stage 2)

Each step is one PR with tests. Core steps first; the lanes start as soon as the core step they need is on `main`.

**Core lane (frontend and interpreter; criterion 3a).**
1. Function pointers: `fn` types, `func.addr`, `call_indirect` in the parser, verifier and interpreter; capability types; the E3 bound over address-taken functions; `gpu` rejection test.
2. `extern type`, `#[layout(c)]` with layout tests, `Option<&T>`/`Option<fn>` at boundaries, `c"…"` literals, the boundary-type check and its errors.
3. `#[import(…)]`, `#[export(jni = …)]` with mangling tests against the JNI specification's escapes.
4. Interpreter hosts: `host.jni` (a `JNIEnv` table of host functions reached by `call_indirect`, a local-reference table with frames and JNI's 16-entry guarantee, a pending-exception flag, threads with attach state) and `host.js` (a value table, UTF-16 strings that may hold lone surrogates, `BigInt`, thrown values). The A1 callback table in `host.android` (today "not yet", spec/ir-v0.md §7).
5. `std::jni` and `std::js` in Onuri; `text::utf16_to_utf8_lossy`.
6. Conformance: every row of section 4.10 has a test (a program that must fail with that error, or a run that must trap with that code); A5 corpus through `host.jni` and `host.js`, including lone surrogates both strict and lossy and a leading U+FEFF; the A4 destroy variant through a UI slot; every round-2 soundness counterexample (section 10.3) and every pass-2 item N1–N11 and partial item of section 4.11 as a program that must be rejected or must trap (the list in section 4.11 names each test); for pass 3: a `jobject` passed to a `c_type` parameter (`binding_mismatch`), a `u32` in a JNI signature (`boundary_type`), a static/instance mismatch (load fails), `throw_new` on a class that is not a `Throwable` (trap `jni_not_throwable`) and on a missing class (`Err` with `NoClassDefFoundError` pending), a self-racing export global (`thread_shared_global`), `jni::vm()` with an empty cell (trap), `&export` (`export_address`); for pass 4: `#[jni_class("[ILjava/lang/Object;")]` and any other `#[jni_class]` outside `std` (`jni_class_outside_std`), `this: &JString` on a JNI export (`jni_export_receiver`), a use of `method_id` or `field_id` (no such item) and a raw JNI call outside `unsafe` (`unsafe_required`), `JNI_OnLoad` and the `onCreate` glue storing the `Vm` at the same time (one value, no torn read; interpreter host with two threads), an `&Env` local made in `#[jni_on_load]` and stored in a global (`boundary_handle_escapes`), and the local frame around `#[jni_on_load]` (the interpreter host reports no locals left after load); for pass 5: the tests named in section 10.6, including a hook installed through every importable JS path that must never see the `Memory` (B5-1), a failing `JNI_OnLoad` after registration on HotSpot and on ART that leaves no native registered (B5-2), and `throw_new` with `[0xE0, 0x00]`, a 4-byte form and `java.lang.Error` (dots) that traps before any JNI call (B5-3). Section 10.6 lists every hole with its test.
7. `cg-x64` and `cg-thumb`: the `unsupported_target` errors, with one test each. Their oracles stay green. A layout test for `#[layout(c)]` on AAPCS32 alongside AAPCS64 and wasm32.

**Android lane (`cg-a64`).**
1. AAPCS64 for every call, narrow-argument normalization at entries, `func.addr` (`ADR`/`ADRP`) and `call_indirect` (`BLR`). Part of the Web gate's calls work (ADR-0010 decision 2).
2. ELF dynamic imports for `import("lib", "sym")`: `DT_NEEDED`, `.dynsym`, PLT/GOT, no text relocations (1d).
3. JNI: the generated `JNI_OnLoad` with descriptors and `RegisterNatives`, the `Result` glue (zero or `null` return), the exception check on exit, the `not_ui_thread` check against the recorded id. Test 1c on the arm64 CI runner with a real JVM, plus a descriptor-mismatch case that must fail at load. Notes for this PR (pass-6 verification): bionic honours `DF_1_NODELETE` only from API level 23, so confirm the minimum SDK of the Android targets is 23 or later (or state what protects older ones); `UnregisterNatives` unbinds every native of the class, including natives another library registered on it, which the one-loader and deny-list rules make unlikely but the PR states and tests. The load order, `UnregisterNatives` on failure, the loader check, the `IsInstanceOf` parameter checks and Modified UTF-8 names (section 4.5), tested on HotSpot and on ART.
4. NativeActivity: `ANativeActivity_onCreate`, the callback table, L1 and L2 with the native test host (1b), the A4 destroy variant.
5. Panic path: `android_set_abort_message`, then `abort()`, both from `libc` (no `liblog` import).

**Web lane (`cg-wasm`).** Items 1–3 are shim and module-writer work, allowed before the Web gate (RFC-0010 §3.4).
1. Shim generator: per-export argument checks and result conversions, per-import glue for the four JS operations, `BigInt`, text in (code-unit copy) and out (`TextDecoder`, fatal, `ignoreBOM`), `Result` → `throw`, the dead-instance flag, the callback trampoline with argument checks. Every intrinsic captured at load and called only as a captured copy, no species-sensitive method, nothing of the instance exposed (section 4.6, B5-1); this changes #98's call-time `$M.buffer`, `$td.decode`, `$te.encodeInto`, `charCodeAt` and `.slice()`. Glue only for used imports. Size test against 4 KiB (2e), counted as emitted.
2. Module writer: the scoped `externref` table (mark in a local, `table.fill` on exit) and the owned one (free list), the `funcref` table with slot 0 reserved.
3. Node.js test host: the A5 corpus with lone surrogates and a leading U+FEFF, `i64` as `BigInt`, wrong-type and out-of-range arguments, a nested entry (a callback that calls an export during an import), `memory.grow` during an import (2d).
4. After the gate: lowering of `func.addr`, `call_indirect`, handle slots and entries.

**Order and conflicts.** Core steps 1–2 block both lanes' boundary work. Android step 1 does not wait: it can lower `call_indirect` from hand-written IR before the frontend has `fn` types. The two lanes share no code here; `cg-a64` and `cg-wasm` each lower the same IR.

## 9. Open for decision

1. **Spelling.** `#[import(c = …)]` and `#[export(jni = …)]` vs `extern "jni" fn` (Rust style). The meaning is fixed here; surface syntax is decided last (CONSTITUTION 4.1).
2. **Structs by value at a C boundary.** Needed for some NDK APIs (`ARect` is passed by pointer, so not yet). Adds the AAPCS64 HFA and SysV classification rules.
3. **A pointer-sized integer** (`usize`/`isize`) for `size_t`. Needed once a C API takes `size_t`; on Wasm32 it is 32 bits.
4. **`Global<T>` drop off-thread.** Keep the run-time trap, or make `Global<T>` drop only through `g.delete(env)` (a must-consume resource, which Onuri does not have yet).
5. **Large Java arrays.** A scoped view through `Get…ArrayCritical` for bitmaps, with the GC paused while it lives. Costs A2 risk; deferred until a litmus needs it.
6. **JS Promises and RFC-0003 tasks.** How an `await` on a JS promise wakes a task. The shim's scheduling part (decision 10) carries it; the form is left to the Web lane's async work.
7. **Benchmark check.** Measure whether agents fix the section 4.10 errors in one round, and whether they reach for `unsafe` when `std` has a form.
8. **Server/app shared types** (Android preference). `#[layout(c)]` structs are the base for it. A wire format is a later RFC.
9. **`c"…"` and Modified UTF-8.** *Decided after passes 5 and 6 (agent, ADR-0007 principle 2):* generated JNI names are emitted in Modified UTF-8 (section 4.5, m7), and the only place a program passes a JNI name in v0, `throw_new`, checks both strings as strict Modified UTF-8 before any JNI call and traps `jni_bad_name` otherwise (section 4.12, B5-3). Rejecting such literals at compile time is a later convenience, not a soundness rule.
10. **E10 layouts.** `align(N)`, packed C layouts and bit fields for register maps. Needed when embedded reopens; `#[layout(c)]` here covers only natural alignment.
11. **Constant tables of function pointers** in flash (interrupt vector tables; embedded preference). This RFC has only `func.addr` in code; a `rodata` initializer that holds function addresses would need a relocation form in IR.
12. **ADR-0010 decision 10 wording (Web).** *Decided by ADR-0011 decision 6:* the shim's argument checks, the dead-instance flag and `&[u8]` copies are safety checks of the same DOM-access calls, so they fall inside decision 10's reading. They are a closed list; anything else (a registry, a queue, program logic) still crosses the "JS shim" stop line. Confirmed by Lumina 2026-12-03, together with decision 10 (recorded in ADR-0015).
13. **GPU host APIs** as a later `c` binding (Vulkan, CUDA driver). They need `size_t` (item 3), `dlopen`-style lookup (possible today through an `unsafe` integer-to-pointer conversion) and a rule for `f16`/`bf16`/vector fields in kernel argument structs, which are not boundary types here.
14. **Typed UI-only wrappers.** Which `std::android` and `std::jni` functions are `ui_thread` (View calls through JNI cannot be checked by the compiler; their wrappers carry the capability). Listed by the Android lane with `std::jni`.
15. **Device layout test.** A SPIR-V/PTX row in the `#[layout(c)]` layout test, added when the GPU domain opens.
16. **`ui_thread` JNI exports without NativeActivity.** How a JNI-only program records its UI thread (for example a `#[cap(ui_thread)]` registration call from Java's main thread). Until then such exports need the NativeActivity model.
17. **Typed JNI member access.** Cut from v0 by Lumina's decision (ADR-0011 decision 9). What a sound design needs is in section 11.

## 10. Domain review (round 1, 2026-12-02)

**How the round ran.** Paper review: the frontend has none of these features yet, so no litmus program ran. Each reviewer was a fresh agent that read only CONSTITUTION, the shared expert rules (`agents/EXPERT-BASE.md` in the harness), its own `AGENT.md` and `VALUES.md`, and the first draft of this RFC. Reviewers ran in parallel and did not see each other's opinions (CONSTITUTION 7.2). Web has no `VALUES.md` yet and reviewed against ADR-0010 criteria 2b–2e and decision 10. The RFC author wrote the moderator summary and the revisions; reviewers have not yet confirmed them (section 10.2).

| Domain | Tier | Verdict | Position | Blocking conditions (first draft) | Resolved in |
|---|---|---|---|---|---|
| Android | core | no veto; conditional veto on A7 and A4 if left unresolved | accept with conditions (F1) | `ui_thread` polarity through pointers; lifecycle handles cannot be freed at scope end; "UI thread" undefined per host model | §4.2, §4.4 (UI slots), §4.8 |
| Embedded | core (maintenance) | no veto | F1 | E3 bound for foreign-origin pointers undefined; what `cg-thumb` does with the new IR | §4.2 (no `no_heap` type for foreign pointers; `unsupported_target`) |
| Server | core (maintenance) | no veto; condition 1 named as an S1 veto if left as is | F1, H2 | local frame let a local outlive `PopLocalFrame` (S1); drops trap with an exception pending (S5); `TextDecoder` strips a BOM (S7); foreign-filled structs and JS address parameters (S1); raw imports not must-use (S4) | §4.4 (`with_local_frame`), §4.7, §4.9, §4.1, §4.5 |
| AI/GPU | core (closed) | no veto | F1, H2 | address space of boundary pointers (G2); host/device layout (G5); `gpu` pointer-type contradiction (G1) | §4.1, §4.2, §4.10 |
| Web | advisory | no veto possible; no "cannot use this" | F1, H2 | (advisory conditions) two tables, mark in a local, `ignoreBOM`, views per call, results without multi-value, exact `BigInt` check | §4.6, §4.9 |

**Vetoes.** No reviewer cast a veto against the first draft as written. Two named conditional vetoes: server on S1 (the local-frame hole) and Android on A7/A4 (the `ui_thread` rule and lifecycle handles). Both are resolved by the revisions in the table: the frame became a function-pointer call that is sound by construction, `ui_thread` is a demand checked through pointers, and owned lifecycle handles live in `#[cap(ui_thread)]` UI slots. No veto is open.

### 10.1 Reviews

**Android** (core, veto). *"I like the one-model design, and A1, A3 and A5 look solid. I worry about the word 'UI thread'. It means three different threads on Android: the Java main thread, the glue thread and the IME caller. The RFC treats them as one. Lifecycle also is not a lexical scope. A surface lives from create to destroy, across callbacks, and a destructor at scope end will not free it. Fix those two things and I will accept."*
- Blocking, resolved: (1) `ui_thread` polarity: non-`ui_thread` code must not call a `ui_thread` pointer (§4.2); (2) lifecycle pattern for handles across callbacks, A4 litmus with zero live handles, no `Global` trap in `onDestroy` (§4.4); (3) define `ui_thread` per host model (§4.8).
- Other, folded in: text cost is O(n), bounded by buffers (§4.9); IME exports declared `ui_thread`, trap as backup (§4.8); no `liblog` import on the panic path (§4.7); `Get…ArrayCritical` stays out (§9 item 5); attach cost (§4.8).
- Litmus (paper): A1 holds through the `Option<fn>` table; A2 holds (one instruction per argument, one system call on `ui_thread` exports); A5 holds (UTF-16, no MUTF-8 on the main path); A6 holds once the panic path imports nothing new.

**Embedded** (core, veto; maintenance). *"I counted the bytes. A program that never takes a function address pays nothing, and that is what I care about. The call-through-pointer bound over address-taken functions of one signature is the right idea. But the foreign-pointer case pointed at a rule that does not exist yet. Fix that, and tell me what cg-thumb does with the new IR."*
- Blocking, resolved: (1) foreign-origin pointers can never be `no_heap` (§4.2); (2) `cg-thumb` and `cg-x64` reject the new IR with `unsupported_target`, oracles green (§4.2, §8).
- Other, folded in: no `bool` in `#[layout(c)]` (§4.1); AAPCS32 named and tested (§4.1, §8); exports not in the address-taken set, set taken after dead-code removal (§4.2); no glue without a boundary (§4.1); `c"…"` in `rodata` with its NUL (§4.9); promotion is not Onuri heap (§4.4).
- Open: E10 alignment, packing and bit fields (§9 item 10); constant function-pointer tables in flash (§9 item 11, preference).

**Server** (core, veto; maintenance). *"I carry a pager, so I want loud failure and no silent corruption. The traps here are acceptable, because each one stops the process and none corrupts memory. The design is mostly sound: borrows for scoped handles, destructors for owned ones, `Result` plus must-use for errors. But the local-frame hole and the pending-exception drop trap would page me at 3 a.m. The BOM strip is a silent text change, which S7 forbids."*
- Blocking, resolved: (1) S1: local frames (§4.4, `with_local_frame`); (2) S5: calls allowed with an exception pending are exempt from the trap (§4.7); (3) S7: `ignoreBOM: true` and a test (§4.9, §8); (4) S1: no `bool`/`&T` fields in foreign-filled structs, trust stated at the declaration, no memory references in JS export parameters (§4.1, §4.5); (5) S4: non-`()` imports are must-use (§4.5).
- Other, folded in: only wrapped exports visible to JS, JS paths checked (§4.5); `cg-x64` reports `unsupported_target` (§4.2); executor threads that may drop a `Global` stay attached (§4.8); small `unsafe` blocks with invariants (§4.1).

**AI/GPU** (core, veto; closed). *"Function pointers stay out of device code, and that is the right call. Handles as plain integers also suit us. I did not like that boundary pointers carried no address space, or that the layout rule said 'target's C rules' when host and device are two targets. Fix those two and the dispatch contradiction, and I have no objection."*
- Blocking, resolved: (1) G2: boundary pointers are `private` host memory, and all boundary forms are rejected under `gpu`; the `inttoptr` wording is amended (§4.1, §7); (2) G5: one layout rule on all targets, so a struct of scalars has the same bytes on host and device (§4.1); (3) G1: no `gpu` function-pointer type; `#[layout(c)]` with pointer fields rejected under `gpu` (§4.2, §4.10).
- Open: `size_t`, `dlopen`-style lookup, `f16`/`bf16`/vector fields for a later GPU host binding (§9 items 3, 13). A GPU host API fits as a `c` binding without a special case.

**Web** (advisory). *"I have fought shim size for years, and this design keeps the shim small. The handle table in Wasm is the right call: the JS side stays dumb. The risks are in small details. A BOM silently dropped by `TextDecoder` would break the round trip. A single table would let a scope reset eat an owned handle. Nested entries are fine only if the mark is a local. Fix those and 4 KiB is easy."*
- Folded in: two tables; mark in a Wasm local; `table.fill` on exit; `ignoreBOM`; `typeof` check and capacity in `read_str`; views made per copy; results through an out-slot (no multi-value); exact `BigInt` check; the dead flag on any escaping exception; listener closures kept as `JsRef`; feature list in the first PR (§4.6, §4.7, §4.9).
- Recorded opinion: argument checks, the dead-instance flag and `&[u8]` copies are outside a literal reading of decision 10. Web reads them as "imports and exports" and asks Lumina to name them (§9 item 12). No "cannot use this" (ADR-0010 promotion stop line not touched).

### 10.2 Moderator summary (round 1)

No veto is open. Every blocking condition from the four core domains has a change in the text, listed above. The conditions did not conflict with each other. The largest changes are the local-frame form (now a call through a function pointer), the UI slot for lifecycle handles (which lifts one v0 limit on resources in globals), and the split of the JS table into scoped and owned parts.

### 10.3 Domain review (round 2, 2026-12-02) and soundness review

**How the round ran.** Six fresh agents, in parallel, none of them a round-1 reviewer and none seeing another's opinion. The five domain reviewers read only their own `AGENT.md` and `VALUES.md`, the shared expert rules and the revised RFC (commit `2635fbe`), and checked the text, not the summary, against their round-1 conditions. A sixth reviewer, for soundness (CONSTITUTION 6.6), read the RFC with spec/syntax-v0.md §5–6, RFC-0001, RFC-0003 and RFC-0007 §11, and tried to build counterexamples. Paper review; nothing ran.

| Reviewer | Round-1 conditions | Veto | New blocking conditions | Resolved in |
|---|---|---|---|---|
| Android | all met | none | locals pile up on entries that are not native-method calls (looper callbacks, own threads) | §4.8: an `&Env` exists only in a JNI export or a `with_local_frame` callee |
| Embedded | all met | none | a `no_heap` pointer type in a foreign-filled table (E3); UI slots reachable from an interrupt handler (E8) | §4.2 (no `no_heap` pointer type at any depth in boundary positions), §4.4 (`ui_thread` and UI slots rejected with interrupt handlers) |
| Server | all met | none; "a safe call to a user-declared C import" named as an S1 veto if allowed | the trust point must be marked | §4.1: calling a non-`std` C import is `unsafe`; JS imports stay safe (no memory reach) |
| AI/GPU | all met | none | none (wording: "every boundary type" also banned scalars) | §4.1: "boundary forms" |
| Web (advisory) | all met | — | the scoped top cannot live in a local across nested entries; table growth failure; who writes JS values into the tables | §4.6: top in a global, mark in a local, `js_table_full`, Wasm writes the slots |
| Soundness | — | (security veto available, not cast) | 10 holes, below | below |

**Soundness holes and their fixes.** Every hole was a program the first revision accepted.

| # | Counterexample (short) | Fix |
|---|---|---|
| 1 | Two Java threads call a non-`ui_thread` export that does `N += 1` on a `global var`, or poll the same task pool: a data race; a `Global` in the task is dropped twice | §4.8 "Concurrent entries": each foreign entry is its own thread for the shared-state rule; `Atomic` required; task pools only on the UI thread when such entries exist |
| 2 | `set(&mut cb.f)` on an `Option<fn>` field of a `#[layout(c)]` struct writes a tagged `Option` into an 8-byte slot | §4.1: such fields are copied and assigned whole, never borrowed (`boundary_option_borrow`) |
| 3 | `with_local_frame`'s `cx` holds the outer `&Env` and stores a local made inside the frame | §4.4: `C` holds no borrows, as a rule (`frame_context_borrows`) |
| 4 | `return Ok(Some(g.get(env)))` after `g` is dropped: Java gets a deleted reference; a freed JS slot is reused | §4.4: `g.get(env)` borrows `g` and `env`; `env.new_local_ref(g)`; `r.get(js)` copies into the scoped table |
| 5 | `Option<#[cap(no_heap)] fn(u32)>` in a struct that C fills: a `no_heap` call reaches unknown code | §4.2: no `no_heap` pointer type at any depth in boundary positions |
| 6 | `put(&mut nh_slot)` with `fn put(s: &mut Option<fn()>)` stores a heap-using function in a `no_heap` slot | §4.2: capability conversion is by value only |
| 7 | Two attach guards, the first dropped early: the thread detaches while the second's `Env` is used | §4.8: per-thread attach count; detach at zero |
| 8 | A `ui_thread` C export or callback runs off the UI thread with no check, touching a UI slot from two threads | §4.8: every foreign-entered `ui_thread` function gets the entry check |
| 9 | A `JsError` (holding a scoped value) moved into a task outlives its slot | §4.7: `JsError` borrows `&Js` |
| 10 | A user destructor calls `take_exception()` on the `?` path; the export returns `Err(Exception)` with nothing pending; Java gets a silent `null` | §4.7: on any `Err` with nothing pending the glue throws `IllegalStateException` |
| 11 | Minor: `PushLocalFrame` failure; UI-slot `R` with borrows; `put` order; "top in a local" vs `&Js` lowering to nothing | §4.4, §4.6 |

What held (the reviewer's own list): function pointers capture nothing; tasks take no references and the a2 rule blocks handles across `await`; nested JS entries stay LIFO and the owned table is never reset; safe code cannot forge a slot number; a UI slot hands out no reference; local-table overflow is loud; `==` on pointers and handles is rejected.

**Vetoes.** None was cast in round 2. One was named as conditional: server, on S1, if a user-declared C import were safe to call. That condition is met in the text. **No veto is open.**

**Reviews (round 2).**
- **Android:** *"I accept this. The UI slot and the `ui_thread` rules fix my round-1 worries. Locals are freed per call only for native methods; a touch loop on a long-lived thread would fill the local table and crash. Fix that and I have no objection."* Fixed (§4.8). Non-blocking, folded in: `with_local_frame` takes `f`'s capabilities (§4.4); host report of full slots after destroy (§4.4); glue model wording (§4.8); static abort message and API 21 (§4.7). Open: typed UI-only wrappers (§9 item 14).
- **Embedded:** *"My bytes are safe: nothing is paid unless you take an address. The thumb backend now says no out loud instead of guessing. A foreign table must not hold a `no_heap` pointer, and an interrupt handler must not be `ui_thread`. Write those and I will sign."* Both written (§4.2, §4.4); RV32 ILP32 named (§4.1).
- **Server:** *"I have no veto. The frame fix is sound and the exempt list stops drops from trapping on the way out of `?`. A declaration that foreign code can break should say so in plain words."* Fixed: non-`std` C imports are `unsafe` to call (§4.1). Also folded in: every `#[export]` on `cg-wasm` is a JS export; JS `null` for a plain `&JsValue` is a `TypeError` (§4.5); the must-use wording (§4.7). The exempt list omits `DeleteWeakGlobalRef`, `MonitorExit` and `Release*`, none of which `std` wraps yet; they join the list when wrapped.
- **AI/GPU:** *"Function pointers stay out of device code. Boundary pointers are host memory and can never become device pointers. One layout rule means a host struct and a device struct match byte for byte. I have no veto and no objection."* Wording fixed (§4.1); device layout test is §9 item 15.
- **Web:** *"The design is good. The shim stays dumb and 4 KiB looks reachable. A local cannot carry the mark across a JS callback. Put the top in a global and the mark in a local, and the nested entry is safe. Then I use it."* Fixed (§4.6). On §9 item 12 Web agrees, as a closed list. No "cannot use this".

### 10.4 Moderator summary (round 2)

No veto is open, and every blocking condition of round 2 and every soundness hole has a rule in the text, listed above. The soundness round found more than the domain rounds did; its fixes are mostly narrowing rules (no borrows in a frame context or a UI slot, by-value capability coercion, copied `Option` fields) that cost nothing at run time, and one rule that extends the shared-state check from interrupts to concurrent foreign entries. These fixes were then reviewed again (section 10.5).

### 10.5 Soundness passes 2, 3 and 4

**Pass 2.** A second fresh soundness reviewer read the text at `e8dc958` and found more holes: N1–N11 and the partial items of section 4.11. The decisions on them were made by the coordinator under ADR-0007 (principle 2: memory unsafety and silently wrong values block), as soundness fix attempt 2 of 3; the stop line after 3 goes to Lumina. Each is now a rule in section 4.11 and a must-reject or must-trap test.

The largest changes:
- function pointers from foreign data are `unsafe fn`, so F1 is narrowed (section 4.2);
- JNI natives are registered from generated descriptors, method ids are typed, and `jvalue` is hidden (N3, N4);
- C structs with references have lifetimes (N5);
- foreign results are normalized and checked on both bindings (N2b, N7);
- re-entrancy into borrowed globals is rejected (N9).

**Pass 3.** A third fresh soundness reviewer read the text at `2c567ce`. **Verdict: 7 holes found, 6 of them blocking** (memory-unsafe or silently wrong). Fixed in soundness fix attempt 3 of 3 (the coordinator's decision, ADR-0011 decision 7): every hole as proposed below, plus the wording issues, plus a smaller stage-2 `std::jni` surface (section 4.12), so that fewer API entries can hold holes. Where each lands: H1 §4.12; H2 §4.3; H3, H4 §4.12; H5, H6 §4.8; H7 §4.2.

| # | Hole | Smallest fix proposed |
|---|---|---|
| H1 | `MethodId<Sig>` and `FieldId<T>` are typed by signature but not by class or by static-ness. A call or field write on an object of the wrong class reads or writes out of bounds on ART, in safe code. `throw_new` accepts a class that is not `Throwable`. `RegisterNatives` does not check static against instance. | Class-typed ids: `MethodId<C, Sig>`, `StaticMethodId<C, Sig>`, `FieldId<C, T>` with receiver `&C`. `throw_new` takes a `Throwable` class. The generated `JNI_OnLoad` checks static-ness before registering. |
| H2 | An `extern type` has no binding, so a `jobject` can be passed where an `ANativeWindow` is expected (`Window::acquire`). There is also no rule for which JNI descriptor a user's extern type gets. | Each extern type declares its binding (`#[jni_class("…")]`, C, JS) and appears only in positions of that binding. The JNI descriptor comes from the class name. |
| H3 | JNI object results that may be null are typed `&T`: method and field results and `get_object_array_element`. `IsInstanceOf(null)` is true, so `cast_string` passes a null on. | Every JNI object result is `Option<&T>`, or `std` checks it and returns `Err`. |
| H4 | Unsigned integers have no Java type. If `u32` maps to `I`, Java's `-1` arrives as 4294967295 (silently wrong). | JNI signatures allow only `i8`, `i16`, `u16` (as `char`), `i32`, `i64`, `f32`, `f64` and `bool`. |
| H5 | Two concurrent-entry cases are missing. `#[jni_on_load]` can run at the same time as UI code. A single non-UI export that alone touches a global races with itself. | A concurrent entry is concurrent with itself, and `jni_on_load` is a concurrent entry. |
| H6 | NativeActivity may load the library without running `JNI_OnLoad`, so the `Vm` cell can be empty. | The `onCreate` glue also stores `activity->vm` if the cell is empty, and `jni::vm()` traps `jni_no_vm` when it is still empty. |
| H7 (minor) | The E3 bound leaves out frames that re-enter through foreign code. "Exports are not in the address-taken set" contradicts taking an export's address. | State it in the text. |

The reviewer also listed wording issues:
- `Js` must have no public constructor.
- "O(1)" and "O(slots)" both describe the table reset.
- The §4.4 example passes `&JObject` where a typed array is now expected.
- N8 traps whenever a `?` propagates `Err(Exception)` out of `with_local_frame_on`; that should be stated.
- On the Web, non-UI address-taken functions count as concurrent entries, which conflicts with N11.
- The example uses `size: u32` for `size_t`.
- What a JS import does with a `&S` or raw-pointer parameter is undefined.
- N9 is reachable only in `unsafe` on hosted targets, and it does not mention implicit drops.

What held: handle escape through function pointers, globals, UI slots, tasks, frame contexts and payloads; capability coercion and `ui_thread`; pending exceptions on every exit; Web nested entries, the dead flag and the result checks; attach counting and `Option` fields.

The wording issues are fixed too:
- `Js` has no public constructor (§4.4).
- The table reset is O(slots used by the call) everywhere (§4.4).
- The frame example uses a typed `List` call (§4.4).
- N8 states what happens to `?` (§4.11).
- On `cg-wasm`, address-taken functions are `ui_thread` (§4.8).
- `size_t` is `u64` in the example (§5).
- The parameters a JS import may take are defined (§4.5).
- N9 covers implicit drops, and is reached only in `unsafe` on hosted targets (§4.11).

**Pass 4.** A fourth fresh soundness reviewer read the text at `a883bcb`, after fix attempt 3. **Verdict: 3 blocking holes**, all in the JNI surface. Attempt 3 was the last before the stop line (ADR-0010 §6, "Fix attempts"), so these are **recorded, not fixed**, and the case goes to Lumina (CONSTITUTION 3.4).

| # | Hole | Smallest fix proposed by the reviewer |
|---|---|---|
| B1 | A `jni_class` name can carry several descriptors (`#[jni_class("[ILjava/lang/Object;")]`). A generated descriptor then has more parameters than `std` passes: the JVM reads past the `jvalue` array, and a value becomes a forged reference. On an export the parameters arrive shifted, so silently wrong. | A `jni_class` string must be exactly one binary class name (Java identifiers joined by `/`; no `;`, `[` or `.`) or exactly one array descriptor; anything else is a compile error. |
| B2 | The receiver class of a JNI export is not part of the descriptor, so `this: &JString` on a method of `app.Foo` is never checked. `read_str` on it reads out of bounds on ART. It also breaks §4.12's claim that every `&C` comes from a checked source. | `C` must be `JObject` or the export's own class; or the generated `JNI_OnLoad` checks `IsAssignableFrom(exportClass, C)` and fails the load. |
| B3 | Typed ids ignore Java access control and `final` (JNI does too). For example, `field_id::<JByteBuffer, i64>("address")` then `set` gives a `ByteBuffer` that reads and writes any address. `sun.misc.Unsafe.theUnsafe`, `String.count` and `<init>` on an existing object are other routes. | Making an id outside `std` is `unsafe`, as a trust point like a C import. As defense in depth, `std` refuses `<init>`/`<clinit>`, non-public members and `set` on `final` fields. Criterion 1c (echo) needs no ids, so the cost is low. This conflicts with §6 "No `unsafe` in user code" for ids. |

Non-blocking findings:
- Class identity is by name, so a child-first class loader that duplicates a class can mismatch; this needs either a stated trust assumption or an `IsInstanceOf` check.
- Ids are resources, so they can only be stored in UI slots. Ids made in `#[jni_on_load]` therefore cannot be cached, and whether ids are sendable is not stated.
- `FindClass` in NativeActivity callbacks uses the framework loader and cannot see app classes.
- The `Vm` cell can be written by `JNI_OnLoad` and the `onCreate` glue at the same time. It needs compare-and-swap with release/acquire ordering.
- The result lifetimes of `mid.call`, `fid.get`, `take_exception` and `read_str` are not stated.

Wording findings:
- `throw_new` has the old form in §4.7 and §5.
- "One signature never mixes bindings" should say "boundary signature", because `with_local_frame_on(activity, …)` takes a C type and an `Env`.
- `#[jni_on_load]` is a third source of `&Env`, but §4.8 names only two.
- `get_array_length` should take only the seven array types.

What held:
- Handle escape through frames, UI slots, tasks, `JsError` and `Global::get`.
- Ids across threads, and after their class reference.
- Upcast-only `as_object`, exact result descriptors, `Option` results, and Java-only integer types.
- Bindings through generic `Global<T>` and `JsRef<T>`.
- Concurrent entries, including self-concurrency and `jni_on_load`; the `ui_thread` check; N9; and the E3 re-entry bound.
- Coercion by value; pending-exception traps; and the Web nested entries, dead flag and result checks.

**State at the stop line.** The C binding, the JS binding, handles and lifetimes, function pointers, threads, text and errors held in pass 4. Every open hole is in typed JNI member access, the part of `std::jni` that 1c does not need. Options for Lumina:
1. Apply the three proposed fixes under a new ADR that allows a fourth attempt.
2. Cut typed ids out of stage 2 entirely, so that member access is raw `unsafe` JNI and the surface is only strings, primitive arrays, exceptions, references and frames. That still meets 1b and 1c.
3. Another direction.

**Decision (2026-12-03).** Lumina accepted the recommendation, option 2: typed JNI member access is cut from v0 and deferred to a later RFC (section 11), and the rest of the RFC stands (ADR-0011 decision 9). Section 10.6 records how each hole is closed.

**Pass 5.** A fifth fresh soundness reviewer read the text at `067f911`, after the cut. It found 3 blocking holes (B5-1: JS reaching Wasm memory through free-form import paths and patchable intrinsics; B5-2: a failed `JNI_OnLoad` leaving natives registered; B5-3: `throw_new` strings that are not Modified UTF-8), 4 medium items (M5-1 platform natives re-registered; M5-2 `bool` behind references; M5-3 the `std` allowance not enforced; U5-1 class identity on ART unverified) and 9 minor items (m1–m9). The coordinator decided a rule for each under ADR-0007 principle 2 (ADR-0011 decision 11); none touches the cut itself. Section 10.6 lists them.

**Pass 6.** A sixth fresh soundness reviewer read the text after pass 5. It found 2 blocking holes (B6-1: HotSpot can `dlclose` the library under a running native or after its class loader is collected; B6-2: the address of a `std` C import could be taken in safe code), 3 medium items (M6-1: the order of the failure path in `JNI_OnLoad`; M6-2: how the class-loader check works, and gaps in the deny list; M6-3: `throw_new` against the constant-name rule, generic constants, macro expansions) and 10 minor items. The coordinator decided a rule for each under ADR-0007 principle 2 (ADR-0011 decision 12). **Lumina then accepted RFC-0011 (2026-12-03, ADR-0016)**: further soundness checking moves to the implementing PRs, each with its own adversarial review and device tests; there are no more text-only passes.

### 10.6 Status of every soundness hole (after the cut)

"Removed" means the hole was in typed JNI member access, which v0 no longer has: no safe program can reach it, and the raw JNI that replaces it is `unsafe` (a trust point). "Rule" means a rule in this text closes it; "Test" names the conformance test of section 8, core step 6 (or the Web or Android lane step it names). **No hole is open** on paper; pass 5's rules await the implementing PRs' reviews.

**Pass 1 (round-2 soundness review, section 10.3).**

| # | Hole | Status | Where | Test |
|---|---|---|---|---|
| 1 | Concurrent foreign entries race on a `global var` or a task pool | Closed by rule | §4.8 "Concurrent entries"; RFC-0012 rule S uses the same contexts | R `thread_shared_global` |
| 2 | `&mut` to an `Option<fn>` field of a `#[layout(c)]` struct | Closed by rule | §4.1 | R `boundary_option_borrow` |
| 3 | Frame context holds the outer `&Env` | Closed by rule | §4.4 | R `frame_context_borrows` |
| 4 | `g.get(env)` after `g` is dropped; freed JS slot reused | Closed by rule | §4.4 | R (borrow check); T (JS slot copy) |
| 5 | `no_heap` pointer type in a C-filled table | Closed by rule | §4.2 | R `capability` |
| 6 | Capability coercion through `&mut Option<fn()>` | Closed by rule | §4.2 | R (type mismatch) |
| 7 | Early drop of one of two attach guards | Closed by rule | §4.8 (attach count) | T (interpreter host) |
| 8 | `ui_thread` C export or callback entered off the UI thread | Closed by rule | §4.8 | T `not_ui_thread` |
| 9 | `JsError` moved into a task | Closed by rule | §4.7 | R `boundary_handle_escapes` |
| 10 | `Err` returned to Java with nothing pending | Closed by rule | §4.7 | T `IllegalStateException` in Java |
| 11 | Minor: `PushLocalFrame` failure, UI-slot `R` with borrows, `put` order, scoped-table top | Closed by rule | §4.4, §4.6 | R / T as listed there |

**Pass 2 (section 4.11).**

| # | Status | Note |
|---|---|---|
| N1, N2a–N2d | Closed by rule | unchanged |
| N3 | Closed by rule; its id part removed | registration from generated descriptors stays; no ids exist in v0, raw member access is `unsafe` |
| N4 | Closed by rule | `JValue` stays private; no v0 `std` call builds a `jvalue` array |
| N5–N8 | Closed by rule | unchanged |
| N9 | Closed by rule | amended by RFC-0012 §4.7 (ADR-0012), which counts at least the same calls and is never weaker; only the "borrowed only inside `unsafe`" part is superseded |
| N10, N11 | Closed by rule | unchanged |
| Partial items (6) | Closed by rule | unchanged; `delete_local_ref` stays `unsafe` |

**Pass 3 (section 10.5).**

| # | Hole | Status | Where |
|---|---|---|---|
| H1 | Ids not typed by class or static-ness | Removed (no ids) | §4.12, §11 |
| H1 | `throw_new` with a class that is not a `Throwable` | Closed by rule: checked with `IsAssignableFrom` on every call, trap `jni_not_throwable`. **Reopened by pass 5 (B5-3)**: the `&CStr` strings could make older ART read past their end. **Closed again** by strict Modified UTF-8 and class-name checks before any JNI call (trap `jni_bad_name`) | §4.12 |
| H1 | `RegisterNatives` does not check static against instance | Closed by rule: the generated `JNI_OnLoad` checks first | §4.12 "Natives" |
| H2 | `extern type` without a binding | Closed by rule (`binding_mismatch`); `jni_class` is now `std`-only | §4.3 |
| H3 | Nullable JNI results typed `&T` | Method and field results removed; the remaining sources are `Option<&T>` or `Err` | §4.12 |
| H4 | Unsigned integers in JNI signatures | Closed by rule (export signatures) | §4.12 |
| H5 | Self-concurrent entry; `#[jni_on_load]` concurrent with UI | Closed by rule | §4.8 |
| H6 | Empty `Vm` cell under NativeActivity | Closed by rule; the store race is closed under pass 4 below | §4.8 |
| H7 | E3 bound misses foreign re-entry; `&export` | Closed by rule (`export_address`) | §4.2 |
| Wording (8) | | Fixed in attempt 3; the frame example was replaced again, without ids | §4.4 |

**Pass 4 (section 10.5).**

| # | Hole | Status | Where | Test |
|---|---|---|---|---|
| B1 | A `jni_class` string with several descriptors | Removed: user code declares no `jni_class`; `std`'s strings are fixed single names. `throw_new`'s class name goes to `FindClass`, never into a generated descriptor | §4.3 | R `jni_class_outside_std` |
| B2 | Export receiver class unchecked | Closed by rule: the receiver is exactly `&JObject` or `&JClass` | §4.5 | R `jni_export_receiver` |
| B3 | Ids ignore access control and `final` | Removed: no ids in safe code; raw member access is `unsafe` | §4.12, §11 | R `unsafe_required`; `method_id` is no item |
| — | Class identity by name (non-blocking) | Closed by rule: only bootstrap classes, which no loader can duplicate | §4.3 | — |
| — | Ids as resources; caching; sendability (non-blocking) | Removed; carried to section 11 | §11 | — |
| — | `FindClass` in NativeActivity callbacks (non-blocking) | No ids use it. `throw_new` does: a missing class is `Err` with the exception pending, loud, not unsound | §4.12 | T (missing class) |
| — | `Vm` cell written by two threads (non-blocking) | Closed by rule: compare-and-swap with release, acquire reads | §4.8 | T (two-thread host) |
| — | Result lifetimes (non-blocking) | `mid.call`, `fid.get` removed; `take_exception`, `new_str`, `new_local_ref` borrow `env`; `read_str` borrows `bytes` | §4.7, §4.9, §4.12 | R (borrow check) |
| — | Wording: `throw_new` forms | Fixed: `env.throw_new(class, msg)` is the one form in §4.7, §4.12 and §5 | | |
| — | Wording: "boundary signature" | Fixed | §4.3 | |
| — | Wording: third `&Env` source | Fixed: `#[jni_on_load]`, inside a pushed frame | §4.8 | |
| — | Wording: `get_array_length` | Fixed: the seven array types only | §4.12 | |

**Pass 5 (section 10.5).** All rules decided by the coordinator under ADR-0007 principle 2 (ADR-0011 decision 11).

| # | Hole | Status | Rule | Test |
|---|---|---|---|---|
| B5-1 | JS reaches Wasm memory: free-form import paths (`eval`, `Function`) and patchable intrinsics (`Memory.prototype.buffer`, `TextDecoder.prototype.decode`, `Number.isInteger`, `BigInt.asIntN`, species-sensitive `subarray`/`from`/`slice`) | Closed by rule | JS paths and members only from the W9 allowlist; code-running and built-in-changing names never importable; every intrinsic captured at load and called only as a captured copy; no species-sensitive methods; `Memory`, `Instance`, tables and raw exports never exposed; JS that ran before the shim is trusted (§4.5, §4.6). #98 already has the allowlist and part of the capture; the rest is Web step 1 | R `js_path` for each denied name; T: a hook installed through every importable path never sees the `Memory` |
| B5-2 | A failed `JNI_OnLoad` leaves natives registered (HotSpot unmaps the library; ART runs them anyway) | Closed by rule | all checks, then registration, then `#[jni_on_load]`; on any later failure `UnregisterNatives` for every registered class, then `JNI_ERR` (§4.5) | T on HotSpot and ART: a load failing after registration leaves no native callable |
| B5-3 | `throw_new` strings that are not Modified UTF-8 make older ART read past the NUL | Closed by rule (reopens and closes H1) | strict Modified UTF-8 for both strings, binary-name syntax for the class, O(n), before any JNI call; trap `jni_bad_name` (§4.12) | T `jni_bad_name`: `[0xE0, 0x00]`, a 4-byte form, `java.lang.Error` |
| M5-1 | `#[export(jni = …)]` on a JDK or platform class re-registers its natives | Closed by rule | compile-time deny list of platform packages; duplicate targets rejected; load requires the target class's loader to be the library's (§4.5) | R `jni_export_platform`, R `jni_export_duplicate`; T: wrong loader fails the load |
| M5-2 | `bool` behind a reference or in an array at a boundary | Closed by rule | `bool` only by value; never a pointee or array element at any depth (§4.1) | R `boundary_type` for `&bool`, `*bool`, `[bool; 4]` in a boundary signature and a field |
| M5-3 | The `std` wrapper allowance was not enforced | Closed by rule | foreign `unsafe fn` calls need `unsafe` in `std` too; `std` C imports private to their module and `unsafe` to call everywhere, inside it too; in `std`, names reaching `FindClass`/`Get…ID` are compile-time constants; `std` is the toolchain's package only (§4.1, §4.12, N2a) | R `std_name_reserved`; R `unsafe_required`; R `std_jni_dynamic_name` |
| U5-1 | Class identity on ART not verified | Closed by rule | glue checks each non-`JObject` object parameter with `IsInstanceOf` (O(1) each); the HotSpot loader argument stays as a note (§4.3, §4.5) | T: a wrong-class parameter gives `IllegalArgumentException` |
| m1 | JS callback arguments unchecked | Closed by rule | callback closures check the dead flag and every argument like export glue; added to ADR-0011 decision 6's list (§4.6) | T: a wrong-type callback argument is a `TypeError`; a callback after a trap throws |
| m2 | UI thread id could be rewritten | Closed by rule | write-once atomic id; a later `onCreate` on another thread traps (§4.8) | T `ui_thread_changed` |
| m3 | Class-name syntax (`.` vs `/`) | Closed by B5-3's rule | §4.12 | T `jni_bad_name` |
| m4 | A thread exits while attached | Closed by rule | a `pthread` key destructor detaches it (§4.8) | T (interpreter host): no attached thread after exit |
| m5 | Foreign unwinding or `longjmp` across Onuri frames | Closed as a trust point | Onuri frames have no unwind info; crossing them breaks the trust point of the import or callback (§4.7) | — (documented) |
| m6 | E3 re-entry too broad and unstated for `std::jni` | Closed by rule | re-entry counted for imports, foreign pointers, raw JNI, `throw_new` and (conservatively) `attach_current_thread` (§4.2) | R: an unbounded cycle through `throw_new` is reported |
| m7 | Generated JNI names not in Modified UTF-8 | Closed by rule | names emitted in Modified UTF-8 (§4.5) | T: a non-BMP method name registers |
| m8 | `undefined` treated differently from `null` | Closed by rule | both are `None` for `Option`, both rejected for a plain handle, for parameters, callback arguments and results alike (§4.6) | T: `undefined` for a plain `&JsValue` is a `TypeError` |
| m9 | JSPI or stack switching would break the scoped table | Closed as a constraint | not used in stage 2; any RFC adding them redesigns the scoped table first (§4.6) | — (recorded) |

**Pass 6 (section 10.5).** All rules (agent, ADR-0007 principle 2) (ADR-0011 decision 12). The tests are for the implementing PRs, which also carry the next adversarial reviews.

| # | Hole | Status | Rule | Test |
|---|---|---|---|---|
| B6-1 | HotSpot `dlclose`s the library after a failed `JNI_OnLoad` while a thread is inside one of its natives, and after its class loader is collected | Closed by rule | the generated `.so` sets `DF_1_NODELETE` in `DT_FLAGS_1` (§4.5) | `readelf -d` shows `NODELETE`; HotSpot: failed load with a thread in a native, and loader collection, then the library's code still runs |
| B6-2 | The address of a `std` C import could be taken in safe code and called as a safe `fn` | Closed by rule | the address of any C import is `unsafe fn`, taken only inside `unsafe` (N1, §4.2) | R `unsafe_required` for a user and for a `std` C import |
| M6-1 | `JNI_OnLoad`'s failure path ran JNI calls with an exception pending; parameter checks continued after a mismatch | Closed by rule | `ExceptionOccurred` → `ExceptionClear` → `UnregisterNatives` → `Throw` the kept exception, or `IllegalStateException` naming the variant if none was pending → `JNI_ERR`; `IsInstanceOf` checks stop at the first mismatch (§4.5) | T: a failing `#[jni_on_load]` gives Java its exception and leaves nothing registered; T: `#[jni_on_load]` returning `Err(JniError::Version)` with nothing pending gives `IllegalStateException` naming `Version` and leaves nothing registered; T: two wrong parameters name the first |
| M6-2 | The loader check had no mechanism; the deny list missed platform packages | Closed by rule | each target's loader is neither boot (`null`) nor platform (`getPlatformClassLoader()` / `BootClassLoader`), all targets share one loader (`IsSameObject`); deny list extended (§4.5) | R `jni_export_platform` for each new prefix; T: targets in two loaders fail the load |
| M6-3 | `throw_new`'s run-time class name broke the constant-name rule; generic-dependent constants; `std` macro expansions | Closed by rule | named exemption for `throw_new`, guarded by B5-3's check; generic-dependent constants are not constants; `std` macro expansions are `std` code (§4.12) | R `std_jni_dynamic_name` for a generic-dependent name and inside a macro expansion |
| minor 1 | §4.10's `js_path` row still said "identifiers" | Fixed | the row names the W9 allowlist (§4.10) | — |
| minor 2 | A null non-`Option` `&T` result of an import or `call_indirect` | Closed by rule | `boundary_null`, as for arguments (N2b) | T: a C stub returning NULL for `&T` |
| minor 3 | The `IsInstanceOf` class cache: publication and cleanup | Closed by rule | written once with release, read with acquire; deleted on a failed load (§4.5) | T: failed load leaves no global reference (interpreter host) |
| minor 4 | Is a Java overload a duplicate target? | Clarified | the target includes the descriptor; only an exact repeat is `jni_export_duplicate` (§4.5) | R for an exact repeat; overloads accepted |
| minor 5 | The `pthread` key: creation and destructor order | Clarified | created with `pthread_once`; destructor order is unspecified, so a later `Global` drop traps loudly (§4.8) | — |
| minor 6 | Do child modules of a `std` module count as inside it? | Closed by rule | they count as outside (§4.1) | R `unsafe_required` from a child module |
| minor 7 | When `ui_thread_changed` can fire | Clarified | only on a host that runs `onCreate` off the main thread (§4.8) | — |
| minor 8 | `throw_new`'s check had no stated bound | Clarified | O(n) in the strings; static for literals (§4.12) | — |
| minor 9 | §9 item 9 still open | Decided | MUTF-8 names and `throw_new`'s check (§9 item 9) | — |
| minor 10 | ADR-0011 Consequences repeated a sentence | Fixed | ADR-0011 | — |
| #137 F1 | The Wasm heap top wrapped at exactly 4 GiB (overlapping blocks) | Fixed | `alloc` fails past `0xffff_ffff` (ADR-0021) | T `heap_top_wraps_at_4gib`, `heap_fuzz_vs_model` |
| #137 F2 | Owned-table generations wrapped after 16384 reuses, so an old handle matched again | Fixed | a slot whose generation would wrap is retired (ADR-0021 decision 2) | T `owned_generation_wraps` |
| #137 F3 | A listener cannot be removed yet and kept a handle that went stale | Closed by a limit | `dom_release` of a node with a listener traps `js_listening` until the `Listener` resource exists (ADR-0021 decision 6, this section's §4.6 amendment) | T `owned_exhaustion_and_stale_listener` |
| #137 F4 | Owned handles are guessable among live ones | Documented | checked, not secret, until typed handles (ADR-0021 decision 2) | T (same) |
| #120 | V8 `CallSite.getThis()` returns the Wasm `Instance` | Engine limit, partly mitigated | #120's stack-trace guard; two page-code-only routes stay open (§4.6) | #120's `stack_loader_and_element_guards` |

### 10.7 Implementation notes (Android step 1; core steps 1–2)

The PR for section 8, Android step 1 (`cg-a64`: AAPCS64, `func.addr`, `call_indirect`, narrow-argument normalization) found these gaps in the text. Each was decided (agent, ADR-0007 principle 2) and is recorded here and in the PR.

| # | Gap | Decision |
|---|---|---|
| I1 | Android step 1 "lowers `call_indirect` from hand-written IR", but IR v0 had no `fnptr` type, no `call_indirect` and only the interim `func.addr` of an export, so hand-written IR could not be parsed, verified or run by the oracle. | The IR half of core step 1 lands with Android step 1: `fnptr<(T, …) -> R[, cap(no_heap)]>`, `func.addr` of any non-exported function, `call_indirect`, `fnptr.null`/`fnptr.is_null` (section 7), in the parser, verifier, capability checker (E1/E2 through the type, E3 and `nonblocking`/E8 edges through pointers, `gpu` rejection) and interpreter. The frontend half (`fn` types in source, `unsafe fn`, N1/B6-2, coercions) stays core step 1. |
| I2 | RFC-0014 section 5 changes `func.addr`'s verifier rule to "must not be an export" in the same change that removes `export_addr`, but the L1 litmus can only migrate once the frontend has `fn` types and `#[layout(c)]` (core steps 1–2). | Until then `func.addr` of an export keeps the interim `u64` type (`Module::func_addr_ty`) and `call_indirect` rejects it; every other function gives a `fnptr`. The migration PR removes the `u64` case, `export_addr` and ADR-0014 decisions 1–3 together. |
| I3 | Where `boundary_bool` and `boundary_null` are checked. IR v0 has no null `ptr` and no `bool` but 0 and 1, so such a foreign value cannot be represented once it is an IR value; but section 4.1 also lowers a raw `*T`, which may be null, to `ptr`. | The backend checks at the boundary: at the entry of every foreign entry (export or address-taken function) for each argument, and after every `call_indirect` and `call_extern` for the result: a `bool` above 1 traps `boundary_bool`, a `ptr` of 0 traps `boundary_null`, narrow integers are extended. IR `ptr` stays non-null; a nullable foreign pointer (`*T`, `Option<&T>`) crosses as `u64` today, and core step 2 chooses its final IR form. `fnptr` is nullable in IR (`fnptr.null`), so N2d (a non-`Option` `fn` parameter of a C entry) is checked by frontend-generated code with `fnptr.is_null` in core step 2. |
| I4 | A `no_heap` function's address has the type `fnptr<…, cap(no_heap)>`; the plain type must accept it by value only (section 4.2). IR v0's verifier type-checked only call arguments, so a pointer could change its signature or capabilities through `ret`, a block argument or memory, which broke the E3 target set (review of #128, B1–B4). | The verifier checks every flow of a value that holds a function pointer (call arguments, `ret`, block arguments, `store`, `copy.bytes`) with one rule: by value a pointer may drop `cap(no_heap)` and gain `cap(ui_thread)`, nothing else changes, and through memory the types are equal. A `global` may not hold a function pointer (its literal initializer cannot express one; section 9 item 11). Address-taken functions' signatures fall under the "no `no_heap` pointer type from foreign code" rule, like exports. The re-review found the same relabel through address arithmetic (H1: `elem.addr` from a field pointer into the next field). `elem.addr` with a non-zero index now steps only from an array-element pointer, for every type (no corpus program was affected), and for memory holding a function pointer that may lie inside a struct, array indices are constant or bounds-checked and `copy.bytes` counts are constant and within the pointee. |
| I5 | Foreign re-entry in the E3 bound (section 4.2) concerns calls of foreign code, which `call_extern` already is; nothing in this step adds a new one. | Not counted yet; it lands with the frontend's imports (core step 3, Android step 2). Indirect calls are counted. |
| I6 | B6-1's `DF_1_NODELETE` is assigned to Android step 2/3, but the `.so` that exists today already hands C pointers into its code (the L1 callback table). | Set now in every `.so` `cg_a64::elf_so` writes, checked by the shared ELF validator and by `readelf -d`. The HotSpot unload tests and the minimum-SDK question (bionic honours the flag from API level 23; the writer still supports API 21) stay with step 3. |
| I7 | `ui_thread` through pointers (section 4.2, A7) and the thread rule for address-taken functions (section 4.8, "Concurrent entries"). IR has `cap(ui_thread)` since #109. | `FnSig` carries `ui_thread`: a `ui_thread` function's address has a `cap(ui_thread)` type, which never converts to a plain one, and only `ui_thread` code calls through it. An address-taken function that is not `ui_thread` is an any-thread root of `check::threads`, like an export, when foreign code can get its pointer: always in a C library; in an executable only when a `fnptr` type it converts to appears in an extern or export signature or an `inttoptr` target (re-review H2: otherwise it runs on its caller's thread, and a heap-using callback stays legal). The run-time `not_ui_thread` entry check against the recorded id stays with Android step 3/4. |
| I8 | Rounds 1–3 of the #128 review kept finding ways to relabel a pointer's capabilities through memory (P2–P4, a `u64` escape). IR v0 lets memory be punned, so static address rules cannot prove it. | ADR-0022: `call_indirect` through a `cap(no_heap)` or `cap(ui_thread)` type traps `fnptr_class` unless its target is an address-taken function of that class (per-class jump tables on `cg-a64`). A plain type may hold a foreign function, so an address outside the table is unchecked; an address inside the table must be of the plain type's class (review of e7e94d4). In an executable, a pointer type stored to memory makes its functions any-thread roots. |

**Core steps 1–2 (frontend).**

The PR for section 8, core steps 1–2 in the frontend (function pointer types and values, `unsafe fn`, capabilities in the type, `#[layout(c)]`, the boundary-type check) decided these gaps (agent, ADR-0007), on top of the IR of Android step 1 (the table above).

| # | Gap | Decision |
|---|---|---|
| C1 | I3's final IR form of a nullable foreign pointer. | **`*T` and `Option<&T>` cross the IR boundary as `u64`, not `ptr`, and are converted with explicit checks** (agent, ADR-0007; section 4.1 updated). A `*T` parameter or result of an export, a C function or a function pointer type, and a `*T` field, is an address (`u64`): NULL is an ordinary value there (`savedState`, `JNI_OnLoad`'s `reserved`, `getenv`), never a trap (decision of the #131 review). A `*T` field is read and written only inside `unsafe` (`unsafe_required`). An `extern fn`'s `*T` parameter stays `ptr`: it takes Onuri addresses (`addr_of`), which are never null; handing a foreign address on to C takes a `u64` parameter until IR has `ptrtoint`. An `Option<&T>` field is laid out (one word, 0 for `None`) and may be set to `None`; reading it and writing `Some(&x)` are `not_in_v0` until the frontend has `Option<&T>` values with borrow tracking and IR has a `ptrtoint` for Onuri addresses handed to foreign code (an IR change, CONSTITUTION 4.5). |
| C2 | Source function pointer types carry more than IR `fnptr`: `unsafe fn`, and parameter types that IR spells alike (`&u32` and `u32`, `&S` and `S` are both by value or both `ptr`). | `FnSig::src` (`unsafe_fn` and the source spelling of the signature) is frontend-only: two pointer types are the same type when all of it is equal, and `Module::erase_source_types` clears it before the module leaves the frontend. `cap(ui_thread)` is IR's own `FnSig::ui_thread` (I7). |
| C3 | Which parameter and result types a function pointer type takes in v0. | Candidate A. Parameters: scalars, `bool`, raw pointers, function pointers, `&T`/`&mut T` of sized values, structs and arrays (passed as a function receives them, so a function's address has exactly the pointer type's IR signature). Not views (`&[T]`, `&str`: `fn_value` error naming the type). Results: scalars, `bool`, raw pointers, function pointers, `()`; not structs, enums or references. A function with another signature, an export (`export_address`), the entry, a handler, a kernel, `cap(gpu)` code and an `async fn` have no function pointer. |
| C4 | Where N2d's check runs. | In the callee: every export and every address-taken function tests each `fnptr` parameter with `fnptr.is_null` before its body and traps `boundary_null` (IR `trap 10`; the interpreter reports code 10, `cg-a64` a plain `trap`). Internal callers never pass null, so the check fails only for foreign code; it costs one compare per pointer parameter. The same check follows every `call_indirect` and `call_extern` whose result is a non-`Option` function pointer (N2b). |
| C5 | N1 for C imports before imports exist (core step 3). | The address of an `extern fn` is `unsafe_required` outside `unsafe`; inside `unsafe` it is `not_in_v0` until IR can name an import's address. `std`'s own C imports (B6-2) need `std` modules; the rule is the same code path. |
| C6 | N9 and RFC-0012 rule B for calls through a pointer. | A call through a pointer may reach any address-taken function or foreign code: the global analysis already counts a call of a name that is not a function as changing every global and reaching foreign code; lending a `global var` to such a call is `global_borrow_call`; a local pointer may not have a function's name (`fn_name_shadowed`), so a call by a function's name always means that function. Address-taken functions are any-thread roots (I7). |
| C7 | `&T` at a boundary when Onuri passes `&u32` by value. | A boundary `&T` is `&` or `&mut` of a `#[layout(c)]` struct or an array, or `&mut` of a scalar (passed as a pointer). `&u32` (`&` of a scalar) is `boundary_type` with the fix `*u32` or `&mut u32`. Results of exports and `extern fn`s are not references in v0. The `extern fn` rules of v0 stay; the boundary rules apply there to function pointer types and to raw pointees (M5-2). |
| C8 | Laying out `#[layout(c)]` with IR's packed structs. | The frontend inserts explicit `u8` padding fields (no source name reaches them; zero when Onuri builds the struct) so the packed IR layout is the one rule of section 4.1. Pointer-sized fields are 8 bytes (AAPCS64, SysV); a 32-bit target lays them out when it gets foreign calls (core step 7's AAPCS32 and wasm32 layout test). An `Option` field is copied out only by `let x = s.f;` (with or without a type) and written only whole (`s.f = e;`, a struct literal); `&`, `&mut`, a method, `match s.f` and passing `s.f` are `boundary_option_borrow` (stricter than "by reference": copy it first). Arrays of raw pointers or `Option`s are not fields in v0. A struct with an `Option<&T>` field, or any value holding one at any depth (a nested struct, an `Option`, an array, a collection's elements), is not plain data: it is moved, not copied, and is not a `global` (or in a collection a global holds) or an `async fn` parameter (`boundary_handle_escapes`, N5). IR rejects any global holding a function pointer (I4). Under `cap(gpu)` no `#[layout(c)]` struct with a raw-pointer, `Option<&T>` or function-pointer field appears at any depth (a `capability` error from the frontend: these fields lower to `u64` and `fnptr`, which the IR checker cannot tell from data). Behind a raw pointer, at any depth through named types, there is no `bool`, no function pointer other than a `#[layout(c)]` `Option<unsafe fn(…)>` field, no `no_heap` pointer type and no Onuri `Option` of a reference or function pointer (`boundary_type`). A function pointer coerces in `if`/`match` branches as in any by-value position: to the written type, else to the first branch's type. |
| C9 | RFC-0014 section 5's migration of `litmus/android/l1-activity.onu` off `export_addr`. | **Not done in this step; the features do not suffice yet.** The callback table can be a `#[layout(c)]` struct of `Option<#[cap(ui_thread)] unsafe fn(…)>` fields filled with `cb.on_resume = Some(on_resume);`, but the program cannot reach it: `activity->callbacks` is a C pointer, and turning it into a `&mut ANativeActivityCallbacks` needs a raw-pointer dereference (`unsafe { &mut *p }`), which v0 does not have, and `lower_so` lowers `inttoptr` only to volatile integer pointers (ADR-0014 decision 3). The window's pixels need the same with pointer offsets. So `export_addr`, the interim `u64` of `func.addr` (I2) and ADR-0014 decisions 1–3 stay until a step adds raw-pointer dereference for `#[layout(c)]` pointees (with `lower_so` support and IR `ptrtoint`, C1). |
| C10 | How the frontend's pointers meet #128's run-time class check (ADR-0022), which merged first. | A call through a `#[cap(no_heap)]` or `#[cap(ui_thread)]` pointer traps `fnptr_class` unless its target is an Onuri function of that class. A plain pointer (`fn`, `unsafe fn`) whose target is in the class table must be of its class too; any other address is foreign code and is called unchecked. So a C function read back from an `Option<#[cap(ui_thread)] unsafe fn(…)>` field and called from Onuri traps: the field's type promises an Onuri `ui_thread` function. C calling it, the NativeActivity direction, is unaffected. On a native target, a function stored to memory (a `#[layout(c)]` callback table) is an any-thread root unless it is `#[cap(ui_thread)]`, so a plain callback that touches a plain `global var` is `thread_shared_global` there (tested in `cg-a64/tests/fnptr_src.rs`). One field type cannot both hold Onuri `ui_thread` functions and safely call C-installed ones. 1c should mark local helpers `#[cap(ui_thread)]` or not take their addresses, because storing any plain `fnptr` makes the address-taken functions that are not `ui_thread` any-thread roots (tested in `fnptr_src.rs::c_installed_function_behind_a_ui_thread_field_traps`). Function pointers are not std collection elements in v0 (`fnptr_in_collection`, issue #147). (agent, ADR-0007) |

**Criterion 1c before `std::jni` (ADR-0024).**

The JNI round trip of ADR-0010 criterion 1c is built ahead of core steps 3–5 and Android step 3. These gaps were decided (agent, ADR-0007 principle 2):

| # | Gap | Decision |
|---|---|---|
| J1 | `JNIEnv*` is a pointer to a pointer to the function table, and v0 had no raw-pointer dereference (C9). | `(*s.f).g`: a field of the `#[layout(c)]` struct that a raw-pointer field `s.f: *S` points at, read by copy inside `unsafe`, only in a C library. It lowers to `inttoptr` to a non-volatile `private` pointer to `S` (section 7, "a host address that foreign code gave"), `field.addr` and `load`, which `lower_so` now accepts. Not written, not copied whole, not borrowed (no `&(*p).f` argument, `let` borrow or view either); an `Option<&T>` field stays `not_in_v0`. In `lower_so` the pointer and everything stepped from it feed only `field.addr`, `elem.addr` and `load`. The interpreter stopped with an error at such an access until `host.jni` (core step 4, ADR-0034), which serves the `JNIEnv` and `JavaVM` tables there. The write half, for the NativeActivity table (C9), comes with that migration. |
| J2 | `JNIEnv` holds `*JNINativeInterface`, whose entries take `&JNIEnv`: the frontend reported "`JNIEnv` contains itself". | A raw-pointer field's pointee is not needed to lay out a `#[layout(c)]` struct (it is a `u64`, C1), so the frontend no longer waits for it. A cycle by value, or through a reference with no raw pointer between, is still an error. |
| J3 | `#[export(jni = …)]`, the generated `JNI_OnLoad` and `std::jni` do not exist yet. | The 1c test library (`cg-a64/tests/jni/echo.onu`) writes `Java_…` and `JNI_OnLoad` by hand and holds Java objects as `u64` handles, as L1 does under ADR-0014. It reads strings only through `GetStringLength`/`GetStringRegion` and makes them with `NewString`, as section 4.9 prescribes. It moves to `#[export(jni = …)]` and `jni::read_str`/`jni::new_str` when those land, and `jni_export_form` then rejects the interim names. |

**Core step 3 and Android step 3: the JNI export form (ADR-0031).**

`#[export(jni = …)]`, the generated `JNI_OnLoad` and the export glue are built ahead of core steps 4–5 (`extern type`, `host.jni`, `std::jni`). These gaps were decided (agent, ADR-0007 principles 2, 3 and 6):

| # | Gap | Decision |
|---|---|---|
| X1 | Handles are `extern type`s (section 4.3), which do not exist yet, and v0 has no `Option<&T>` value. | Interim: in a package with a native, `&JString` (each of the eleven handles of section 4.12) is a generated struct holding the reference; a bare `JString` type and `&mut JString` are `boundary_type`; making one and reading its reference (`raw`) need `unsafe`. No handle outlives its call because every native is an any-thread root (no plain global, task or heap there). `Env` is the `#[layout(c)]` `JNIEnv`. Replaced by core step 5. |
| X2 | A `JNINativeMethod` holds Onuri addresses, which source cannot store (C1). | The glue and `JNI_OnLoad` are generated Onuri source, lowered and checked with the program; one built-in, `jnix_register`, callable only by generated code, builds the record in IR and calls `RegisterNatives` with one method. |
| X3 | `JNI_OnLoad` gets its `JNIEnv*` from `GetEnv` as a word, and IR passes no reference made from an integer (J1). | The load code holds it as a `u64` and reads the table through a `u64`-typed view. `#[jni_on_load]` (which needs `&Env` at load) and the `Vm` cell come with core step 5; `#[jni_on_load]` is `not_in_v0` until then. |
| X4 | `GetStaticMethodID`, `GetMethodID` and HotSpot's `RegisterNatives` find a superclass's method, so a target could bind a native of a class the loader checks never saw. | Before any registration, each target class must declare its method itself (`ToReflectedMethod`, `getDeclaringClass`, `IsSameObject`); otherwise the load fails. |
| X5 | How the platform loader is recognised on both VMs, and what a probe's failure means. | `IsSameObject` with `ClassLoader.getPlatformClassLoader()` where it exists (HotSpot), and `IsInstanceOf` `java.lang.BootClassLoader` where that exists (ART); a probe's exception is cleared only when it is the expected `NoSuchMethodError` or `NoClassDefFoundError`, and any other fails the load. A `jboolean` counts as true only when it is 1. |
| X6 | Section 4.5 deletes the cached classes on failure, but after a registration a native may already run on another thread and read them (B6-1's scenario). | A reference stored in the cache is never deleted (two first loads that race may replace one, which stays allocated; ADR-0034); a failed load deletes only the references it made and has not stored yet. `JNI_OnLoad` may run again on one image (a second file name or class loader): it uses the stored classes again and registers again (at most 11 global references per image stay after a failed registration; review of #171). |
| X7 | Limits of this step. | `ui_thread` natives wait for the UI thread that Android step 4 records; natives are declared in the root file; names, descriptors and messages fit 511 bytes of Modified UTF-8; `class` is a keyword, so the static receiver is `cls: &JClass`. Each is `not_in_v0`. `jni_export_form` also covers `JNI_OnUnload` and the static-library forms `JNI_OnLoad_L`/`JNI_OnUnload_L`. |
| X8 | The minimum SDK for B6-1 (I6). | JNI libraries need API 23, where bionic honours `DF_1_NODELETE`; the writer keeps API 21 for C-only libraries. A stated requirement until `SoOptions` has a target API level. |

The 1c library (`cg-a64/tests/jni/echo.onu`) now uses this form (J3): it exports only `JNI_OnLoad`, and `jni_export_form` rejects its old names.

**Core step 4: `host.jni` (ADR-0034).**

The interpreter's JVM is built ahead of core step 5 (`std::jni`, `extern type`) and without the other two hosts step 4 names (`host.js`, the A1 callback table of `host.android`). These gaps were decided (agent, ADR-0007 principles 2 and 6):

| # | Gap | Decision |
|---|---|---|
| H1 | Step 4 says "a `JNIEnv` table of host functions reached by `call_indirect`", but the interpreter's memory is typed slots, not bytes, and `(*s.f).g` (J1) is a plain `load` at an integer address. | A host may map foreign addresses: `Host::foreign_load` serves a plain `load` at one, `Host::foreign_call` a `call_indirect` through one, and `field.addr`/`elem.addr` step such a pointer by packed byte offsets. `host.jni` maps one `JNIEnv` word per thread, the `JavaVM` word and both tables at jni.h's layout; every slot is a host function, and one the model does not provide is an error that names it. Other hosts map nothing, and their errors are unchanged. |
| H2 | What the host checks. A JVM leaves most misuse undefined; an oracle that tolerated it would let `std::jni` (step 5) ship a hole the tests never see. | Everything CheckJNI aborts on is an error that names the call: a `JNIEnv` that is a copy, forged or another thread's; a stale, forged, null or wrong-thread reference; a call with an exception pending other than the exempt ones (`jni_exception_pending`, section 4.7); a wrong class or array kind; a buffer of the wrong element type or too small; a name that is not strict Modified UTF-8; unpaired local frames; a native's result that is stale or not of its descriptor's class. Two rules are stricter than any JVM, on purpose: a frame holds exactly its capacity (16 for a native call or an attach, section 4.4), and a reference value is never used again, so a stale one is always recognised. |
| H3 | Threads: step 4 asks for "threads with attach state"; the interpreter runs one thread. | The model has Java threads (always attached) and native ones (`AttachCurrentThread`, `DetachCurrentThread`, `GetEnv` giving `JNI_EDETACHED`); each has its own `JNIEnv` address, local frames and pending exception. The driver chooses which runs. Interleavings inside one call (two loads racing, section 4.8) are not modelled. |
| H4 | The result of a host function at the call's type. | As a backend after a foreign call (I3): narrow integers are cut to their width (the host leaves junk above them), a `bool` above 1 traps `boundary_bool`. A native's arguments are checked the same way at its parameter types. |
| H5 | `let e = *env;` copies the `JNIEnv` (issue #177 item 1), and nothing safe took `&Env` yet. | `Env` is written `&Env` and nothing else (`boundary_type`: no value, field, `&mut Env`, `*Env`), and `*env` as a value is `boundary_type`, also inside `unsafe`; `&*env` is the same reference and stays legal. The host refuses a `JNIEnv` at any other address as well. |
| H6 | Generated names (issue #177 items 2, 3, 6) and duplicate exports (item 4). | A file of a package with a native names no `JniX…`, `jnix_…`, `JNIX_…` item or `JNI_OnLoad` in any position, checked on its tokens: a definition is `jni_reserved`, any other use `private_item`, both on the user's line. `fc` and `tn` join the glue's hygiene list. A second `#[export("sym")]` on one function is a parse error. |
| H7 | Where the Java side is modelled. | `interp::jni_host::Model` repeats the model of `cg-a64/tests/jni_roundtrip.rs` (classes, loaders, declared methods, HotSpot and ART). The two are tied by a differential test (same JNI calls in the same order, same results and exceptions, at load and for every input of the 1c corpus) and merge when the mock moves to the shared model (#179). |

**Core step 5, JNI part: `std::jni` (ADR-0037).**

`std::jni` is v0 source the frontend adds to a program with a native. The surface of section 4.12 is there except attach (`vm.attach_current_thread`, `with_local_frame_on`) and `Global::get`. These gaps between the text above and v0 were decided (agent, ADR-0007 principles 2 and 6; issue #185 tracks each):

| # | Gap | Decision |
|---|---|---|
| S1 | Sections 4.4 and 4.12 write methods and generics (`env.new_global_ref(r)`, `with_local_frame<O, C>`, `env.get_array_length(a)`); v0 has neither on these types. | Free functions `jni::f(env, …)`, one name per class or array family (`jni::new_global_ref_string`, `jni::get_int_array_length`). `Global<T>` is written as here and is a generated resource per class. `jni::with_local_frame` takes the name of the callee, and the compiler generates the push, call and pop for it. |
| S2 | `read_str` returns `Result<&str, StrError>` (section 4.9), and v0 cannot return a view inside a `Result`. | It returns the number of UTF-8 bytes written; the text is `text::from_utf8(&bytes[0..n])`. |
| S3 | `throw_new` takes `&CStr` (section 4.12), and the frontend has no `c"…"` literal. | It takes `&str`; `std` writes both strings into NUL-terminated buffers of its own (511 bytes each), so no string that safe code terminated reaches the JVM. The class name gets the checks of section 4.12 step 1 (`jni_bad_name`). The message is run-time text, so it never traps (ADR-0041): it is transcoded to Modified UTF-8 (U+0000 as `C0 80`, a scalar above U+FFFF as its surrogate pair) and, past 511 bytes, cut at a scalar boundary with a final `…`. |
| S4 | Handles are not `extern type` borrows yet (X1), so the borrow checker does not give `boundary_handle_escapes` (section 4.4). | Checked on written types: a handle type or `&Env`, at any depth, is not a field, an enum payload, a `global`, a `const` or part of a task; the context of a frame callee holds none (`frame_context_borrows`). Every nominal type is then free of handles, and only a global outlives a native call. |
| S5 | Section 4.7's `jni_exception_pending` needs a place to be checked. | Each `std::jni` function that makes a call JNI does not allow with an exception pending starts with `ExceptionCheck`, and checks again after each call that may throw. |
| S6 | The `Vm` cell's store is a compare-and-swap (section 4.8); v0's `Atomic` has none. | "If empty, store": every writer stores the same `JavaVM*`. The store is generated only in a program that uses `jni::vm` or a `Global<T>`. |
| S7 | `#[jni_on_load]` needs an `&Env` made from the word `GetEnv` wrote (X3). | A builtin only generated code may call makes the pointer and calls the function; `lower_so` accepts an `inttoptr` `Env` pointer as that one call argument (spec/ir-v0.md section 4). |
| S8 | A `JNIEnv` table without an entry `std` needs (a mock; no JVM). | trap `jni_no_function`. |
| S9 | Where a `Global<T>` is kept across native calls. A `global var` may hold a fixed collection of resources, but a native runs on any Java thread, two at once, and `critical` is not a lock between threads (section 4.8, S1); UI slots (section 4.4) are Android step 4. | Open: a `Global<T>` lives inside one native call and its frames until then. A `global var` that a native reaches is `thread_shared_global` when the library is compiled, on every backend and the interpreter (ADR-0041 decision 3). |
| S10 | The local references `std` makes for itself: the two class references of `throw_new` (also reached from the array errors) and the one of the glue's own throws. The caller's frame may have no room (`with_local_frame(env, 0, …)`, a native that filled its 16). | `EnsureLocalCapacity` before them, and they are deleted before the function returns. A `std::jni` function needs room in the caller's frame only for a reference it returns (ADR-0041 decision 2). |
| S11 | S7's pointer in `lower_so`. | Accepted only in the generated shape: in `@jnix_load`, `func.addr @jnix_on_load_w`, `inttoptr` of the function's parameter to `ptr<{Env}, private>`, one `call_indirect` with it, nothing between and no other use (ADR-0041 decision 5). |
| S12 | A table without `ExceptionCheck`. | trap `jni_no_function`, as for every other entry (S8), not `jni_exception_pending`. |

The 1c library is now safe code on `jni::read_str`, `jni::new_str` and `jni::throw_new`; the Java side and what Java observes are unchanged. ADR-0037 decision 2 has the table of what a JVM leaves undefined, the rule for each row and its test.

**Core step 3, the import half: `#[import(c = …)]` (ADR-0043).**

Section 4.5's C import is built after the export half (ADR-0031) and `std::jni`. These gaps between the text above and what is built were decided (agent, ADR-0007 principles 2 and 3):

| # | Gap | Decision |
|---|---|---|
| M1 | Section 4.5 says "`lib` is the ELF library" and not how it is spelled; a `DT_NEEDED` entry with a `/` is a path the loader opens, and `$ORIGIN` is expanded. | A library is a file name: 1 to 255 bytes of ASCII letters, digits and `. _ + -`, not starting with `.` or `-` (`import_form`; the verifier applies the same rule to IR). |
| M2 | Where the attribute may stand and how often; the JS keys. | On an `extern fn`, once (`import_form` otherwise). `js`, `js_method`, `js_get` and `js_set` are `not_in_v0` until the frontend has `&Js` and `js_type` handles (ADR-0021 decision 4). |
| M3 | Section 4.10 demands `unsafe` for "calling any C import"; an executable's `extern fn` with scalar arguments was a safe call (a runtime function). | Every call of an import is `unsafe_required`, in every kind of program. A plain `extern fn` keeps its rules. The address stays `not_in_v0` inside `unsafe` (C5): IR has no form for it. |
| M4 | An import with the name and signature of a runtime function (`output(u32)`), which the global-borrow rules know not to call back. | An import is foreign-reaching whatever its name (N9), in the frontend and in the shadow IR check. |
| M5 | Several files declare one extern (RFC-0008 4.3). | Every declaration names the same library, or none does. |
| M6 | The `Map` seed `@rand_seed` (ADR-0030). | Never an import (`runtime_import_signature`; `lower_so` refuses the IR). |
| M7 | Which images have imports. | A `cg-a64` shared library: `DT_NEEDED` is the builder's list, then the library of each import that kept code calls, once each. A static `cg-a64` executable, `cg-x64` and `cg-thumb`: `unsupported_target`, read from the module as written. `cg-wasm`: only the module `js`. The interpreter: the host provides the function by its symbol. |
| M8 | Section 4.10's "imports … under `cap(gpu)`". | `check::check` rejects a `call_extern` of an import in a `gpu` function (`capability`). |
| M9 | Section 4.2's foreign re-entry in the E3 bound (I5: "it lands with the frontend's imports"). | **Open, for the maintainer** (ADR-0043 decision 6): read literally, every `no_heap` export that calls an import is on a re-entry cycle and so unbounded, and `bound(N)` does not count foreign re-entry. Not counted yet. |
| M10 | The example's `w: &ANativeWindow` parameter. | Needs `extern type`; an import takes what an `extern fn` took (scalars, raw pointers, function pointer types). |

## 11. Deferred: typed JNI member access

Calling Java methods and reading or writing Java fields through typed ids was the part of `std::jni` that kept producing holes: H1 and H3 in pass 3, then B1, B2 and B3 in pass 4. It is not in v0. Until a later RFC, member access is raw JNI inside `unsafe { env.raw() }`, and a `std` domain extension may wrap a specific call behind a safe function with its invariant stated (section 4.12).

A later RFC that adds it must show each of the following sound, and needs its own adversarial soundness review (ADR-0011 decision 9):
1. **Class names** (B1). A user `#[jni_class]` string is exactly one binary class name (Java identifiers joined by `/`; no `;`, `[` or `.`) or exactly one array descriptor, checked at compile time.
2. **Class identity** (pass 4, non-blocking). User classes can be defined twice by different class loaders. Either state a trust assumption that one library sees one loader, and show that the JVM cannot break it, or check with `IsInstanceOf` wherever a user-class handle enters Onuri from a source that does not fix its class.
3. **Export receivers** (B2). `this: &C` with `C` narrower than `JObject` needs `C` to be the declaring class, or a load-time check `IsAssignableFrom(declaringClass, C)` in the generated `JNI_OnLoad`.
4. **Ids typed by class, static-ness and signature** (H1). `MethodId<C, Sig>`, `StaticMethodId<C, Sig>`, `FieldId<C, T>`, `StaticFieldId<C, T>`, each holding a global reference to its class, made by `GetMethodID`/`GetFieldID` with the generated descriptor; signature types limited to Java types (H4); typed arguments and a hidden `jvalue` array (N4).
5. **Access control and `final`** (B3). JNI ignores both, so a typed id can write `Buffer.address`, read `Unsafe.theUnsafe` or call `<init>` on a live object. Making an id outside `std` must be a trust point (`unsafe`), and `std` must refuse `<init>`, `<clinit>`, non-public members and `set` on `final` fields. Whether public members of JDK-internal classes need a deny list must be argued. This also decides how the section 6 "no `unsafe` in user code" goal reads for ids.
6. **Nullable results** (H3). Every object result of a method or field is `Option<&T>` (`jni_nullable_result`), and its lifetime borrows `env` only.
7. **Storing ids** (pass 4, non-blocking). Whether ids are sendable and shareable, and where an id made in `#[jni_on_load]` is cached (today a resource fits only a UI slot), without a race.
8. **Class lookup off Java threads** (pass 4, non-blocking). `FindClass` in a NativeActivity callback or an own thread uses the system loader. Either make ids only in `#[jni_on_load]` or a native method, or cache the app's class loader at load and look classes up through it.

## 12. References

- CONSTITUTION 2.1, 2.4, 2.5, 4.3–4.6, 6.2, 6.3, 6.6
- RFC-0001 §4 (decision 7, thread safety) · ADR-0003 · RFC-0003 §5 (Android waker), a2 rule · RFC-0004 · RFC-0005 §4.4, §4.5 (K1) · RFC-0006 §4.2, §4.9, §8 item 9 · RFC-0007 · RFC-0008 §5.4, §9.1, §9.2, §9.5 · RFC-0010 §3.3–§3.5, §3.7 · ADR-0010 criteria 1b–1e, 2c–2e, 3a, decision 10
- spec/syntax-v0.md §3, §4, §5, §8 · spec/ir-v0.md §3 (`fnptr`), §4 (`call_indirect`, `call_extern`), §5, §7
- `domains/android/VALUES.md` A1–A7 · `domains/embedded/VALUES.md` E1–E10 · `domains/server/VALUES.md` S1–S8 · `domains/ai-gpu/VALUES.md` G1–G7
- Prior art: JNI Specification (Java SE 17), ch. 2 (design: local and global references, exceptions, threads) and ch. 4 (functions); Android "JNI tips"; Procedure Call Standard for the Arm 64-bit Architecture (AAPCS64); System V AMD64 psABI; WebAssembly JS API (BigInt integration) and reference types; WHATWG Encoding (`TextEncoder` replaces lone surrogates); Rust `extern "C"`, `extern type` (RFC 1861), `jni` crate; wasm-bindgen's heap of JS values
