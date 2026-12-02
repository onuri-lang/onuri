# RFC-0011: Cross-target boundary types

- **Status:** Draft (to be decided by ADR after review; ADR-0010 criterion 3a)
- **Author:** core lane (drafted for Lumina)
- **Reviewers:** Android (core, veto); embedded, server, AI/GPU (core, veto on their own hard constraints); Web (advisory); security (CONSTITUTION 6.6)
- **Depends on:** RFC-0001 (candidate A, ADR-0003), RFC-0003 (a2), RFC-0004 (`Option`/`Result`), RFC-0005 (P1, K1, must-use), RFC-0006 §4.9, RFC-0007, RFC-0008 §9.1, RFC-0010 §3.5 item 1
- **Decides:** how Onuri values cross into C-ABI code, into Java/Kotlin through JNI, and into JavaScript from WebAssembly: function pointers in the frontend, `#[layout(c)]` structs, opaque handles and their lifetimes, error mapping, threads, text, and what is checked at compile time and what traps at run time

Citations are at `8553fca` (the `main` this RFC starts from) unless noted.

## 1. Summary

There is one boundary model with three bindings: `c`, `jni` and `js`. The core gives every binding the same five pieces:

1. **Boundary types.** A closed set of types that may appear in a foreign signature: scalars, `bool`, raw pointers, references to foreign or `#[layout(c)]` data, `Option` of a reference, and function pointers whose signatures use only boundary types (section 4.1).
2. **Function pointers.** `fn(T) -> U` in the frontend, lowering to IR `fnptr` and `call_indirect`. A function pointer captures nothing. Creating one from foreign memory is `unsafe`; calling one is safe (section 4.2).
3. **Opaque foreign types.** `extern type JString;` declares a type that Onuri code can only refer to, never read (section 4.3).
4. **One lifetime rule for handles.** A handle that foreign code gives Onuri is a borrow, `&JString`, valid only until the entry call returns. Keeping it longer needs an explicit promotion to an owned resource, `Global<JString>`, freed when it is dropped. The candidate A borrow checker enforces the rule; no new checker is needed (section 4.4).
5. **Imports and exports.** `#[import(c = "libandroid.so")]`, `#[import(js = "document.getElementById")]`, `#[export("sym")]` and `#[export(jni = "dev.onuri.demo.Echo.echo")]`. The compiler generates every piece of glue: JNI name mangling, the JS shim, argument checks, error mapping (section 4.5).

Errors cross as `Result` both ways. A pending Java exception is `Err(JniError::Exception)` in Onuri, and an `Err` returned to Java is a pending exception there. A JS exception is `Err(JsError)` when the import says so, and an `Err` returned to JS is a thrown `Error`. A panic never unwinds into foreign code; it stops the program (RFC-0005 K1).

Text crosses only through RFC-0006 §4.9. Java and JS strings arrive as UTF-16 code units and are decoded strictly by default, lossily only by a named function. Integers cross exactly or not at all: `i64` is a JS `BigInt`, and a JS `Number` that is not an exact `i32` is a `RangeError` before Onuri runs.

The std modules `std::jni` and `std::js` are domain extensions (CONSTITUTION 4.6), written in Onuri on top of these pieces. User code never needs `unsafe` to use them.

## 2. Motivation

- **Android needs it now.** ADR-0010 criterion 1c is a JNI round trip: an exported `Java_…` function reads a `jstring` through the `JNIEnv` function table and returns a new one. 1b drives L1 through the NativeActivity callback table (A1). Both need function pointers, which the v0 frontend does not have (spec/syntax-v0.md §4, §5), and C-ABI structs, which it does not have either (`#[layout(..)]` is listed under "Not in the v0 frontend").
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
| `bool` | `_Bool` (1 byte) | `i32` | At entry, any nonzero value is `true`; never undefined. Not a `#[layout(c)]` field type (use `u8`) |
| `*T`, `*mut T` (syntax-v0 `*T`) | pointer | `i32` | Raw; `unsafe` to use, as today |
| `&T`, `&mut T` | non-null pointer | `i32` (memory address) or `u32` slot (handle, section 4.6) | `T` is an `extern type`, a `#[layout(c)]` struct, a scalar or an array of these. In JS export parameters only for an `extern type` |
| `Option<&T>`, `Option<&mut T>` | nullable pointer: `None` is 0 | as `&T`; `None` is address 0, or slot 0, which always holds `ref.null` | |
| `fn(B, …) -> B` | code pointer | `funcref` table index | `B` = boundary types; section 4.2 |
| `Option<fn(…) -> B>` | nullable code pointer | index; `None` is 0 | |
| `()` (no return) | void | no result | |

- **Normalization.** AAPCS64 and SysV leave the upper bits of a narrow argument unspecified. Onuri entry code zero- or sign-extends every narrow argument, and turns `bool` into 0 or 1, before Onuri code sees it. Outgoing narrow values are extended too. This is one instruction per argument (A2). It is emitted only for entries that foreign code calls (exports, address-taken functions); never for `#[entry]`, interrupt handlers or internal calls. A program with no boundary gets no glue at all (E4).
- **Address space.** A boundary reference or raw pointer is host memory: it lowers to IR `ptr<T, private>`, never `global` or `shared`. Every boundary type, `#[import]` and `#[export]` is rejected under `cap(gpu)`, like RFC-0006's boundary APIs (§4.8), so a boundary pointer can never become a device pointer (G2, G6).
- **Layout at the boundary.** Inside Onuri, `Option<&T>` is an enum with a tag (RFC-0004). At a boundary signature or in a `#[layout(c)]` struct it is one pointer, with 0 for `None`. The frontend converts at the boundary. RFC-0004's layout is unchanged.
- **Not boundary types:** slices, `&str`, `&CStr` (pass `c.as_ptr()`), `Option` of a scalar, enums, `Result` (except an export's return, section 4.7), plain structs without `#[layout(c)]`, resources, collections, `f16`, `bf16`. A `#[layout(c)]` struct **by value** is not a boundary type in stage 2: it needs AAPCS64 HFA and SysV classification rules, and neither JNI nor NativeActivity passes one. The error says "pass `&S`" (section 9, item 2).
- **Pointer-sized integers.** Onuri has no `usize`. No stage-2 API needs one (JNI sizes are `jsize` = `i32`). Section 9, item 3.

**`#[layout(c)]` structs.** Fields are boundary types other than `bool` and `&T` (use `u8` and `Option<&T>`: foreign code may write 2 or 0 there), or `#[layout(c)]` structs and arrays of them. Size, alignment and field offsets follow one rule on every target: each scalar is aligned to its size, fields are in order, the struct is padded to its largest alignment. For these types that is the C rule of AAPCS64, AAPCS32 (Thumb), SysV AMD64 and wasm32; only pointer-sized fields differ in width between targets. So a struct of scalars has the same bytes on host and device (G5). A struct with pointer, handle or function-pointer fields is rejected under `cap(gpu)`. The layout is part of the module interface (RFC-0008 §9.2) and is checked by a layout test (E10, G5). A struct of this kind is plain data: it is copied, has no destructor and may be a `global`. `align(N)`, packed C layouts and bit fields (E10 register maps) are not in this RFC (section 9, item 10).

**Trust at the declaration.** Foreign code can break any promise a signature makes: a garbage function pointer in a table, a `&mut T` that aliases another. The compiler cannot check that. The trust point is the declaration: an `#[import]`, an `#[export]`, an `extern type` or a `#[layout(c)]` struct that foreign code fills is where a reviewer checks the foreign API's documentation. The rules above remove the cases that are cheap to remove (null, a `bool` that is not 0 or 1); the rest is documented, not checked. `std::jni` and `std::js` keep each `unsafe` block small and state its invariant in a comment. Unions are not added: JNI's `jvalue` is a `#[layout(c)] struct JValue { bits: u64 }` with constructors (`JValue::int(7)`), which gives the same 8 bytes.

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
- **Calling is safe; creating from foreign data is `unsafe`.** Reading a function pointer out of a `#[layout(c)]` struct that safe code already holds a reference to is safe (the type says what it is). Turning an integer or a raw pointer into a function pointer is `unsafe`. `std::jni` reads the `JNIEnv` table inside its own `unsafe` blocks; user code does not.
- **No equality.** `==` on function pointers is an error. Identical functions may be merged, so addresses do not identify functions.
- **Capabilities are part of the type.** `#[cap(no_heap)] fn(u32) -> u32` and `#[cap(ui_thread)] fn(&Activity)` are types. A call through a pointer is checked exactly as a direct call to a function with the type's capabilities:
  - `no_heap` is a promise of the callee. A function converts to a `no_heap` pointer type only if it is `no_heap`. `no_heap` code calls only pointers whose type is `no_heap` (E1, E2).
  - `ui_thread` is a demand of the callee. A `ui_thread` function converts only to a `ui_thread` pointer type, never to a plain one. Only `ui_thread` code may call a `ui_thread` pointer. Code that is not `ui_thread` (a background task, a non-UI export) calling one is a `capability` error, as a direct call already is (A7, IR v0 §5).
  - There is no `gpu` pointer type at all (below).
- **Stack bound (E3).** The whole program is one IR module (RFC-0008 §5.4), so the set of functions whose address is taken (`func.addr`, after unused items are removed) is known. Exports are not in the set: Onuri never calls them through a pointer. For a `no_heap` call through `fn(A) -> R`, the bound uses the largest bound among the address-taken `no_heap` functions of that signature. A cycle through a pointer is reported like a direct cycle. **A pointer from foreign data never has a `no_heap` type**: converting foreign data to a `no_heap` pointer type is a compile error, even in `unsafe`. So every `no_heap` indirect call reaches an Onuri function with a known bound.
- **`gpu`.** Function pointer types are rejected under `cap(gpu)`, as `fnptr` already is in IR v0 (G1).
- **ABI.** A function whose address is taken, and every `#[export]`, uses the target's C calling convention: AAPCS64 on `cg-a64` and the Wasm function type on `cg-wasm`. IR-level signatures hold only scalars and pointers (structs pass by pointer, syntax-v0 §7), so this needs no new lowering for arguments.
- **Backends in maintenance.** `cg-x64` and `cg-thumb` do not implement `func.addr`, `fnptr.*`, `call_indirect` or `import` in stage 2. Each rejects them with a structured `unsupported_target` error naming the instruction, as `cg-thumb` rejects `heap.*` today, and never miscompiles them. Their oracles stay green (RFC-0010 §3.2). SysV AMD64 is the convention `cg-x64` will use when server reopens and needs foreign calls.

**Candidates for the pointer type.**

| | Form | For | Against |
|---|---|---|---|
| F1 | one type `fn(T) -> U`; it crosses a boundary only when its signature is a boundary signature | one concept; every pointer already uses the C convention at IR level | an Onuri-only pointer (taking `&str`) and a C pointer look alike; the boundary check tells them apart |
| F2 | two types: `fn(T) -> U` and `extern "C" fn(T) -> U` (Rust) | the ABI is visible in the type | two concepts; agents mix them up (Rust's most common FFI error is a missing `extern "C"`); the backends would need two conventions |

**Recommendation: F1.** The boundary check at the import, export or `#[layout(c)]` field is the one place an agent sees, and its error names the bad parameter.

### 4.3 Opaque foreign types

```
extern type ANativeWindow;     // C: struct ANativeWindow, never read
extern type JObject;           // JNI: jobject
```

- An `extern type` has no size, no fields and no value. It exists only behind `&`, `&mut`, `Option<&…>`, `*`, and as the parameter of `Global<T>` or `JsRef<T>`. `*r`, a field access, a copy and `size_of` are errors.
- Two `extern type`s are different types. JNI's class hierarchy is written as conversions in `std::jni`: `s.as_object() -> &JObject` is free; `env.cast_string(o) -> Result<&JString, JniError>` calls `IsInstanceOf`.
- **Identity** is a foreign question: `env.is_same_object(a, b)` for JNI, `js::is(a, b)` (`Object.is`) for JS. `==` on references to an `extern type` is an error that names these functions.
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
- JS: `js: &Js`, a zero-size value made by the generated glue. It costs nothing at run time; it exists for the lifetime.
- C has no managed references, so C entries have no context. A `&T` parameter of a C entry is valid for the call, by the same rule.

Every handle the entry creates (`env.new_string(…)`, a JS import that returns a value) borrows the context. Elision follows candidate A: with one reference parameter, the result borrows it. In an `#[export(jni = …)]` or a JS export, every reference parameter and the result share the call's lifetime; this is the one extra elision rule.

**What the borrow checker then gives for free (compile time):**
- A scoped handle cannot be stored in a `global`, returned past the entry, or put in a resource that outlives the call: `boundary_handle_escapes`, with the fix "promote it: `env.new_global_ref(s)?`" (JNI) or "`js.keep(v)`" (JS).
- It cannot be held across an `await` (RFC-0003 a2, `a2_borrow_across_await`).
- It cannot move to another thread: it borrows `&Env`, and `Env` is not sendable (RFC-0001 4.7).

**Promotion.** `env.new_global_ref(r) -> Result<Global<T>, JniError>` and `js.keep(v) -> JsRef<T>` turn a scoped handle into an owned one. They are explicit calls that take a foreign resource (a JVM global-reference entry, a table slot); neither touches the Onuri heap (E2). `g.get(env) -> &T` (JNI) and `r.get(js) -> &T` (JS) borrow it back for the current entry. An owned handle is a `resource`: it moves, is dropped once, and its destructor frees the foreign reference (`DeleteGlobalRef`; the table slot). That gives A4 and S5 without a GC.

**Who frees what:**

| Handle | Freed by | When |
|---|---|---|
| JNI local reference (`&JString`) | the JVM | when the native method returns, or when `with_local_frame`'s callee returns |
| `Global<T>` | its destructor (`DeleteGlobalRef`) | at scope end; on the current thread, which must be attached (section 4.8) |
| JS scoped value (`&JsValue`) | generated Wasm code | when the export returns: the table top is reset, O(1) |
| `JsRef<T>` | its destructor (frees the table slot) | at scope end |
| C owned wrapper (`Window` holding `ANativeWindow`) | its destructor (`ANativeWindow_release`) | at scope end |
| A value Onuri passes to foreign code | Onuri still owns it | ownership never crosses implicitly; an API that takes ownership is called through an `unsafe` `into_raw` |

**Local frames (JNI).** A loop that creates local references fills the JVM's local table. JNI guarantees only 16 free entries per call. The form is a call through a function pointer:

```
fn visit(env: &Env, arr: &JObject, cx: &mut Walk) -> Result<(), JniError> {
    let item = env.get_object_array_element(arr, cx.i)?;   // a local of this call
    …
    return Ok(());
}

var i = 0;
while i < n {
    cx.i = i;
    jni::with_local_frame(env, 4, items.as_object(), &mut cx, visit)?;   // PushLocalFrame, visit, PopLocalFrame
    i += 1;
}
```

`with_local_frame<C>(env: &Env, capacity: i32, obj: &JObject, cx: &mut C, f: fn(&Env, &JObject, &mut C) -> Result<(), JniError>) -> Result<(), JniError>`. `obj` passes one outer handle in; `cx` holds plain data (v0 has no reference fields). Every local that `f` makes borrows `f`'s own `env` parameter, so it ends when `f` returns, which is inside the frame. `f` returns no handle, and its locals live shorter than `cx`, so none can leave. The rule is sound by construction and needs no run-time check. (A frame as a `resource` with `frame.env()` was in the first draft. Server review showed that a local made through the outer `env` inside such a frame outlives `PopLocalFrame`.)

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
- It is used only through `take() -> Option<R>`, `put(r)` (an old value is dropped) and `is_some()`. No reference into it is ever handed out.
- The A4 litmus checks that after the destroy event no `Window` and no `Global` is live. `onDestroy` runs on the main thread, which is attached, so dropping a `Global` there never traps (section 4.8).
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
| `#[export(jni = "dev.onuri.demo.Echo.echo")]` | JNI | The compiler computes `Java_dev_onuri_demo_Echo_echo`, with JNI's escapes (`_1`, `_2`, `_3`, `_0xxxx`) |

- **No hand-mangled JNI names.** An `#[export("Java_…")]` is rejected with the `jni =` form as the fix: mangling by hand is error-prone (`_1` for `_`, `_00024` for `$`) and the compiler cannot check the signature without knowing it is JNI.
- **JNI export signature.** `env: &Env` first, then the receiver (`this: &JObject`, or `class: &JClass` for a static method), then the parameters. Every object parameter after the receiver is `Option<&T>`, because Java can pass `null` for any of them. A bare `&JString` there is an error, `jni_nullable_param`, whose fix is "write `s: Option<&JString>`". The return is a boundary type or `Result<B, JniError>` (section 4.7).
- **JS imports.** Parameters may also be `&str` and `&[u8]`: the shim decodes or copies them (section 4.9). An import that returns a handle takes `js: &Js` first, so the result has a lifetime; without it the error is `js_import_needs_context`. `&str` is not allowed as a JS export parameter: JS owns that string. Take `s: &JsValue` and read it with `js::read_str` (section 4.9); the error is `js_str_param`.
- **JS export signature.** An export may take `js: &Js` first; the glue supplies it, and JS callers do not pass it.
- **Fixed JS operations.** The four forms above (`js`, `js_method`, `js_get`, `js_set`) are the whole set. Constructors are `js = "new Uint8Array"`. There is no reflective `call(obj, "name", args)`: every import is typed, so its glue is generated and checked. A path is JS identifiers joined by `.`, with an optional `new ` prefix; anything else is a compile error. The shim emits it as property lookups from `globalThis`, never as code text.
- **JS export parameters** are scalars, `bool`, `&Js` and references to `extern type`s (handles). Never a memory reference or a raw pointer: a JS caller could pass any address. Only the shim's wrapped exports are visible to JS; the raw Wasm exports (slot numbers, the trampoline) are not.
- **Must use.** An `#[import]` whose return is not `()` is must-use by default (S4); `let _ = f();` discards the result on purpose.
- **Unused imports** are not emitted (RFC-0008 §9.5). The shim has glue only for imports the program uses (ADR-0010 2e).
- **IR.** One function attribute, `import("lib", "sym")` on an `extern fn`: `lib` is the ELF library or the fixed Wasm module name `js`; `sym` is the symbol, or a generated name that the shim maps to its path. `export("sym")` is unchanged; `jni =` is frontend-only.

### 4.6 The three bindings

**C ABI.** Used for the NDK (`libandroid`, `liblog`) and NativeActivity.
- Calling conventions: AAPCS64 on `cg-a64` (arguments in `x0`–`x7` and `v0`–`v7`, result in `x0`/`v0`, `x19`–`x28` and `d8`–`d15` callee-saved, 16-byte stack alignment); SysV AMD64 on `cg-x64` if needed. Thumb (`cg-thumb`) has no foreign calls.
- Imports are dynamic (`DT_NEEDED`, `.dynsym`, PLT/GOT), never linked from an archive (CONSTITUTION 2.1).
- Callbacks: a `#[layout(c)]` struct of `Option<fn(…)>` fields, filled by Onuri and handed to C. NativeActivity's `ANativeActivityCallbacks` is declared this way in the Android extension, and `ANativeActivity_onCreate` fills it.

**JNI.** `std::jni` wraps the `JNIEnv` function table.
- Names mirror JNI in snake case, one method per JNI function used: `env.find_class(c"java/lang/String")`, `env.get_method_id(…)`, `env.call_void_method_a(obj, mid, &args)`, `env.get_string_length(s)`. Agents know these names from training data.
- JNI names and signatures are `&CStr`. This RFC adds the C-string literal `c"…"` (type `&'static CStr`; an interior NUL or a `\0` escape is a compile error). It is static data, like a text literal (RFC-0006 §4.2).
- Arrays are read and written by copies: `env.get_int_array_region(a, start, dst: &mut [i32]) -> Result<(), JniError>` and `set_…_region`. No pinning, no `Release…` call to forget. `Get…ArrayCritical` is not wrapped in stage 2 (section 9, item 5).

**JS / WebAssembly.**
- Numbers. `i32`, `u32` and smaller ↔ `Number`; `i64`, `u64` ↔ `BigInt` (the JS-API BigInt integration); `f32`, `f64` ↔ `Number`; `bool` ↔ `boolean`. The glue of each export checks what JS passes: an integer parameter needs an integer `Number` in the range of its type, an `i64` or `u64` needs a `BigInt` with `BigInt.asIntN(64, v) === v` (or `asUintN`), a `bool` needs a `boolean`, a handle takes any value. Otherwise the glue throws `TypeError` or `RangeError`, naming the export and the parameter, before Onuri runs. So `2 ** 32` never wraps to 0 and `3.7` never becomes 3 silently. Results: `u32` leaves through `>>> 0`, `u64` through `BigInt.asUintN(64, …)`, `bool` as `true`/`false`.
- Handles. A JS value lives in one of two Wasm `externref` tables that the module owns. In IR it is a `u32` slot number. Slot 0 of each table always holds `ref.null` and stands for `None`.
  - The **scoped table** is a stack. Each entry keeps the current top in a Wasm local (never a global). Its exit nulls the slots it used (`table.fill`, so the JS GC can collect DOM nodes) and resets the top. A nested entry (a JS callback that calls an export while an import runs) keeps its own mark, so the stack stays LIFO. The cost is O(slots used by the call).
  - The **owned table** has a free list. `js.keep(v)` copies the value into it; `JsRef`'s destructor nulls the slot and frees it. A scope exit never touches it.
  - JS `null` is `None` in `Option<&JsValue>`; `undefined` is a value.
- **Candidates for where the table lives.** H1: a JS array in the shim, with a free list in JS. H2: a Wasm `externref` table, managed by generated Wasm code. **Recommendation: H2.** The shim holds no handle logic at all and stays within decision 10; the table code is ordinary generated Wasm, checked by the oracle. It needs the reference-types feature, which every Node.js LTS ships (RFC-0010 §3.4).
- Function pointers are indices into a Wasm `funcref` table; index 0 is reserved for `None`. A JS callback import (`js::add_event_listener(js, target, "click", on_click)`) gets a small JS closure from the shim that calls back into one exported trampoline. That is "scheduling on the event loop" (decision 10). The closure comes back to Onuri as a `JsRef` in the owned table, so `remove_event_listener` can name it; the shim keeps no registry.
- The instance has one thread. `&Js` and every JS handle are not sendable.
- **Memory views.** The shim makes a `Uint8Array` or `Uint16Array` view over `memory.buffer` for each copy and never keeps one, because `memory.grow` detaches old views. A `&[u8]` import argument is copied into a new JS array before the JS function runs.
- **Results through memory.** An import or export whose Onuri type is `Result` passes its tag and value through an out-slot in memory, not through multi-value returns. Wasm features used: reference types (with `table.fill`), bulk memory, sign extension, and the JS-API BigInt integration. Every Node.js LTS line ships them; the Web lane's first PR lists the versions (RFC-0010 §3.4).

### 4.7 Errors

| Situation | Onuri sees | Foreign side sees |
|---|---|---|
| A JNI call raises a Java exception | `Err(JniError::Exception)`; the exception **stays pending** | — |
| Onuri handles it | `env.take_exception() -> Option<&JThrowable>` (`ExceptionOccurred` + `ExceptionClear`) | — |
| A JNI export returns `Err(JniError::Exception)` (usually by `?`) | — | the original exception is thrown in Java; the glue returns 0 or `null` |
| Onuri wants to throw | `return Err(env.throw_new(c"java/lang/IllegalArgumentException", c"empty input"));` (`throw_new` returns `JniError::Exception`) | that exception |
| A JNI export returns another `Err` with no exception pending | — | glue throws `java.lang.IllegalStateException` with the variant name |
| A call through `Env` while an exception is pending | **trap** `jni_exception_pending`; fix: "handle it with `env.take_exception()` or return the `Err`". Exempt: the calls JNI allows with an exception pending (`ExceptionCheck`, `ExceptionOccurred`, `ExceptionClear`, `ExceptionDescribe`, `DeleteLocalRef`, `DeleteGlobalRef`, `PopLocalFrame`). So destructors that run on the way out of a `?` never trap | process ends (K1) |
| A JS import declared `-> Result<T, JsError>` throws | `Err(JsError)`; `e.value(js) -> &JsValue` is the thrown value | — |
| A JS import declared without `Result` throws | **trap**; the instance is marked dead | the original exception; every later export call throws `Error("onuri: instance stopped")`. Any exception that leaves Wasm without passing through an import's `Result` (a trap, a stack-overflow `RangeError`) marks it dead the same way |
| A JS export returns `Err(e)` | — | the shim throws `Error` with `.code` = the variant name of `e` (`E` is an enum; payloads are not passed to JS) |
| Wrong JS argument type or range | — | `TypeError`/`RangeError` from the glue; Onuri does not run |
| A C function reports failure (return code, `NULL`) | the `std` wrapper returns `Result`; a raw import can be `#[must_use]` (S4) | — |
| Onuri panics (bounds, overflow, `unwrap`) | — | Android: `android_set_abort_message(msg)`, then `abort()`. Both are in bionic `libc`, so no `liblog` import is added (A6); the message reaches logcat and the tombstone. Wasm: `unreachable` → `WebAssembly.RuntimeError`, instance marked dead. Never unwinding (RFC-0005 K1, A1) |

- Every `std::jni` and `std::js` function that can fail returns `Result`, and raw imports are must-use (section 4.5). So S4 makes it impossible to ignore one.
- `JniError` is `enum { Exception, OutOfMemory, Detached, Version }`; `JsError` holds a scoped value. Both are plain data in `no_heap` code. `JniError::OutOfMemory` also leaves an `OutOfMemoryError` pending in the JVM, so `?` gives Java the right exception.
- Why keep the Java exception pending instead of turning it into an Onuri value? Most native code only propagates it. Keeping it pending makes `?` the whole rethrow, costs nothing and keeps the Java stack trace. Code that handles it asks for it explicitly.

### 4.8 Threads

- **`Env` is not sendable.** A `JNIEnv` belongs to one thread (JNI spec). So `&Env` and every JNI local reference stay on their thread, checked at compile time (RFC-0001 4.7).
- **`Vm` is sendable and shareable.** It is the `JavaVM*`. `JNI_OnLoad` receives it, and the program stores it in a `global` explicitly. Nothing runs at load time (A6).
- **`Global<T>` is sendable and shareable** (a JNI global reference may be used on any attached thread).
- **Attaching.** A thread that Onuri code started must attach before it uses JNI:
  ```
  let att = vm.attach_current_thread()?;     // AttachCurrentThread; resource, not sendable
  let env = att.env();
  …                                          // drop: DetachCurrentThread
  ```
  If the thread is already attached (a Java thread, or a nested attach), the guard remembers it and its drop does not detach. So a native method can never detach the thread that called it.
- **Run-time check.** `Global<T>`'s destructor needs an `Env`. It gets one with `GetEnv` (a thread-local read). On a thread that is not attached, it traps with `jni_drop_detached` and the fix "drop it while `attach_current_thread()` is live, or send it to an attached thread". The rule for programs: a thread that may drop a `Global<T>` (including an executor thread that cancels tasks holding one, S3) attaches once when it starts and stays attached. The trap is the backstop. This is the only JNI thread rule the compiler cannot see; section 9 item 4 asks whether a stricter type is worth it.
- **Attach cost.** `AttachCurrentThread` can take milliseconds on a new thread. It is called once per thread, at its start, never per event. On the main thread it is a no-op (the thread is already attached), so it never costs UI time (A2).
- **UI thread (A7).** `ui_thread` means the thread that runs the host's lifecycle callbacks. In the NativeActivity model that stage 2 builds (criterion 1b), that is the Java main thread, where Android gives `gettid() == getpid()`. The stage-0 interpreter host follows `native_app_glue` (the program pulls events on its own thread); there `ui_thread` is that loop's thread, and the host records its id at start. A native glue model, if one is built later, does the same.
  - A NativeActivity callback runs on the main thread, so its pointer type carries `#[cap(ui_thread)]` and the callback may call UI-only APIs.
  - A JNI export is **not** `ui_thread` by default: Java may call a native method from any thread. An export that Java calls on the UI thread (for example from an `InputConnection` for the IME) is declared `#[cap(ui_thread)]`. Its glue checks at entry that it runs on the UI thread and traps with `not_ui_thread` otherwise. The declaration is the rule; the check is the backstop. It is one system call and runs only on those exports (A2).
- **JS.** One thread; no attach. Wasm threads are not used in stage 2.
- **Callbacks into the event loop (A3).** Every callback is an entry: it runs, returns, and leaves no Onuri scheduler on the thread. RFC-0003 tasks are polled from these entries (`executor.run_ready(max)`).

### 4.9 Text

Text uses RFC-0006 §4.9 and adds what JNI and JS need. All functions are `no_heap` and write into caller buffers.

**Java → Onuri.** One way: UTF-16 through `GetStringRegion`, then the strict decoder.
```
let t: &str = jni::read_str(env, s, &mut units, &mut bytes)?;   // units: [u16; N], bytes: [u8; 3 * N]
```
`read_str` calls `GetStringLength` and `GetStringRegion` (a copy, no pinning, nothing to release), then `text::utf16_to_utf8`. Its error is `StrError { Jni(JniError), Text(TranscodeError), TooLong { len: u32 } }`.

**Onuri → Java.** `jni::new_str(env, t, &mut units) -> Result<&JString, StrError>` encodes UTF-16 and calls `NewString`.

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
| Foreign data converted to a `no_heap` pointer type | `capability` (even in `unsafe`) | — |
| A resource in a `global` other than a `#[cap(ui_thread)]` `Option<R>` slot | `resource_global` | — |
| JS export parameter that is a memory reference or raw pointer; JS path that is not identifiers | `boundary_type`, `js_path` | — |
| `func.addr`, `fnptr.*`, `call_indirect`, `import` on `cg-x64` or `cg-thumb` | `unsupported_target` | — |
| `ui_thread` JNI export called off the UI thread | — | **trap** `not_ui_thread` |
| Hand-mangled `Java_…` export; JNI escapes | `jni_export_form` | — |
| JS import that returns a handle without `js: &Js` | `js_import_needs_context` | — |
| Ignored `Result` from any boundary call, or ignored non-`()` result of a raw import | `unused_result` (S4) | — |
| JNI call with an exception pending (except the calls JNI allows then) | — | **trap** `jni_exception_pending` |
| Local reference table overflow | — | JVM abort on device; the interpreter's JNI host reports it at JNI's 16-entry guarantee (use `with_local_frame`) |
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

#[export("ANativeActivity_onCreate")]
pub fn on_create(a: &mut ANativeActivity, state: *u8, size: u32) {
    let cb = a.callbacks();                    // &mut ANativeActivityCallbacks, #[layout(c)]
    cb.on_resume = Some(on_resume);            // Option<#[cap(ui_thread)] fn(&ANativeActivity)>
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
  | Callback | a named function as `fn(…)`, or `Option<fn(…)>` in a `#[layout(c)]` table |
  | JNI export name | `#[export(jni = "pkg.Class.method")]` |

- **Familiar names.** JNI calls keep their JNI names in snake case; JS imports name the JS path as a string. An agent that knows JNI or the DOM does not learn a second API.
- **Errors name the fix.** Each error in section 4.10 states the rule in one line and the code to write (example above). The benchmark checks that agents fix these on the next round (section 9, item 7).
- **No `unsafe` in user code** for JNI, NativeActivity or JS through `std`. `unsafe` appears only for raw foreign APIs that `std` does not wrap.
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

**Library:** `std::jni` (Android extension) and `std::js` (Web extension), in Onuri source like `text.onu`; `text::utf16_to_utf8_lossy`; `CStr::as_ptr`.

## 8. Implementation plan (stage 2)

Each step is one PR with tests. Core steps first; the lanes start as soon as the core step they need is on `main`.

**Core lane (frontend and interpreter; criterion 3a).**
1. Function pointers: `fn` types, `func.addr`, `call_indirect` in the parser, verifier and interpreter; capability types; the E3 bound over address-taken functions; `gpu` rejection test.
2. `extern type`, `#[layout(c)]` with layout tests, `Option<&T>`/`Option<fn>` at boundaries, `c"…"` literals, the boundary-type check and its errors.
3. `#[import(…)]`, `#[export(jni = …)]` with mangling tests against the JNI specification's escapes.
4. Interpreter hosts: `host.jni` (a `JNIEnv` table of host functions reached by `call_indirect`, a local-reference table with frames and JNI's 16-entry guarantee, a pending-exception flag, threads with attach state) and `host.js` (a value table, UTF-16 strings that may hold lone surrogates, `BigInt`, thrown values). The A1 callback table in `host.android` (today "not yet", spec/ir-v0.md §7).
5. `std::jni` and `std::js` in Onuri; `text::utf16_to_utf8_lossy`.
6. Conformance: every row of section 4.10 has a test (a program that must fail with that error, or a run that must trap with that code); A5 corpus through `host.jni` and `host.js`, including lone surrogates both strict and lossy and a leading U+FEFF; the A4 destroy variant through a UI slot.
7. `cg-x64` and `cg-thumb`: the `unsupported_target` errors, with one test each. Their oracles stay green. A layout test for `#[layout(c)]` on AAPCS32 alongside AAPCS64 and wasm32.

**Android lane (`cg-a64`).**
1. AAPCS64 for every call, narrow-argument normalization at entries, `func.addr` (`ADR`/`ADRP`) and `call_indirect` (`BLR`). Part of the Web gate's calls work (ADR-0010 decision 2).
2. ELF dynamic imports for `import("lib", "sym")`: `DT_NEEDED`, `.dynsym`, PLT/GOT, no text relocations (1d).
3. JNI: the `jni =` export symbols, `JNI_OnLoad`, the `Result` glue (zero or `null` return), the `not_ui_thread` check. Test 1c on the arm64 CI runner with a real JVM.
4. NativeActivity: `ANativeActivity_onCreate`, the callback table, L1 and L2 with the native test host (1b), the A4 destroy variant.
5. Panic path: `android_set_abort_message`, then `abort()`, both from `libc` (no `liblog` import).

**Web lane (`cg-wasm`).** Items 1–3 are shim and module-writer work, allowed before the Web gate (RFC-0010 §3.4).
1. Shim generator: per-export argument checks and result conversions, per-import glue for the four JS operations, `BigInt`, text in (code-unit copy) and out (`TextDecoder`, fatal, `ignoreBOM`), `Result` → `throw`, the dead-instance flag, the callback trampoline. Glue only for used imports. Size test against 4 KiB (2e), counted as emitted.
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
9. **`c"…"` and Modified UTF-8.** A `c"…"` literal with a non-BMP character is valid UTF-8 but not valid Modified UTF-8, and JNI names must be Modified UTF-8. Reject such literals where a JNI name is expected, or leave it to CheckJNI.
10. **E10 layouts.** `align(N)`, packed C layouts and bit fields for register maps. Needed when embedded reopens; `#[layout(c)]` here covers only natural alignment.
11. **Constant tables of function pointers** in flash (interrupt vector tables; embedded preference). This RFC has only `func.addr` in code; a `rodata` initializer that holds function addresses would need a relocation form in IR.
12. **ADR-0010 decision 10 wording (Web).** The shim here does argument checks, the dead-instance flag and `&[u8]` copies. Web reads them as "imports and exports"; Lumina is asked to name them explicitly when she confirms decision 10.
13. **GPU host APIs** as a later `c` binding (Vulkan, CUDA driver). They need `size_t` (item 3), `dlopen`-style lookup (possible today through an `unsafe` integer-to-pointer conversion) and a rule for `f16`/`bf16`/vector fields in kernel argument structs, which are not boundary types here.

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

### 10.2 Moderator summary

No veto is open. Every blocking condition from the four core domains has a change in the text, listed above. The conditions did not conflict with each other. The largest changes are the local-frame form (now a call through a function pointer), the UI slot for lifecycle handles (which lifts one v0 limit on resources in globals), and the split of the JS table into scoped and owned parts. Before the ADR for criterion 3a, a short round 2 should have each reviewer confirm that its conditions are met by the revised text, and Web's decision-10 question should go to Lumina with it.

## 11. References

- CONSTITUTION 2.1, 2.4, 2.5, 4.3–4.6, 6.2, 6.3, 6.6
- RFC-0001 §4 (decision 7, thread safety) · ADR-0003 · RFC-0003 §5 (Android waker), a2 rule · RFC-0004 · RFC-0005 §4.4, §4.5 (K1) · RFC-0006 §4.2, §4.9, §8 item 9 · RFC-0007 · RFC-0008 §5.4, §9.1, §9.2, §9.5 · RFC-0010 §3.3–§3.5, §3.7 · ADR-0010 criteria 1b–1e, 2c–2e, 3a, decision 10
- spec/syntax-v0.md §3, §4, §5, §8 · spec/ir-v0.md §3 (`fnptr`), §4 (`call_indirect`, `call_extern`), §5, §7
- `domains/android/VALUES.md` A1–A7 · `domains/embedded/VALUES.md` E1–E10 · `domains/server/VALUES.md` S1–S8 · `domains/ai-gpu/VALUES.md` G1–G7
- Prior art: JNI Specification (Java SE 17), ch. 2 (design: local and global references, exceptions, threads) and ch. 4 (functions); Android "JNI tips"; Procedure Call Standard for the Arm 64-bit Architecture (AAPCS64); System V AMD64 psABI; WebAssembly JS API (BigInt integration) and reference types; WHATWG Encoding (`TextEncoder` replaces lone surrogates); Rust `extern "C"`, `extern type` (RFC 1861), `jni` crate; wasm-bindgen's heap of JS values
