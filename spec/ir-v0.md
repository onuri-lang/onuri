# Onuri IR — v0 (draft)

- **Status:** Draft
- **Owner:** `core-runtime`
- **Audience:** the IR reference interpreter (stage 0), every backend (stage 1+), the capability checker

## 1. Goals and non-goals

**Goals for v0**
- Run the L1 litmus program of every core domain on the reference interpreter (ADR-0001 graduation criterion 2).
- Make every memory-relevant action an explicit instruction, so the capability checker can work on IR alone, independent of surface syntax (CONSTITUTION 4.1).
- Be small: an interpreter fits in a few thousand lines of Rust.

**Non-goals for v0**
- Optimization, register allocation, machine code.
- Ownership and lifetimes. These are checked by the frontend; the IR receives explicit `drop` calls (RFC-0001 section 4.1). This keeps the IR stable whichever RFC-0001 candidate wins.
- A stable binary encoding. v0 has a text format only.

## 2. Structure

```
module   := { type_def | global | extern_fn | fn }
fn       := attrs "fn" @name "(" params ")" "->" type "{" block+ "}"
block    := ^label "(" block_params ")" ":" inst* terminator
```

- **SSA with block parameters** (no phi nodes), as in Cranelift and MLIR. Every value is defined once.
- **Typed.** Every value has a type; the interpreter and the verifier reject mismatches.
- **Text format** is the source of truth for tests (`*.oir` files). Comments start with `;`.
- Function parameters are in scope in the first block; the first block may omit its parameter list.

### Top-level items

```
extern fn @name(T, T) -> T          ; host-provided function; may carry cap(...)
global @name: T = <literal>         ; one static cell; an array global starts with every element = literal; a struct element sets every scalar field to the literal (`0` also makes `bool` fields false) and leaves every pointer field unset (RFC-0012 §5: uninitialized in the interpreter, zero bits in native images), so a `Vec` or `Map` global is `= 0`
rodata @name: [u8; N] = b"…"        ; read-only static bytes (RFC-0006 text literals)
rodata @name: [T; N] = [lit, …]     ; a typed read-only array (RFC-0012 `const` tables)
```

`rodata` holds exactly `N` bytes, written in the text format as printable ASCII other than `" \ ; [ ]`, and any byte as `\xNN`. `global.addr` gives its address as a `private` pointer (`ptr<[u8; N], private>`, not `global`): a `&str` holds either a literal or a validated stack buffer, so both are reached the same way. The verifier rejects a `store`, `volatile.store`, `copy.bytes` destination or atomic through a pointer derived from its address (`global.addr`, then `elem.addr`/`field.addr`, or a block argument carrying such a pointer: the block parameter is then read-only on every path); it is the guard, because no backend faults on such a store (on mps2-an385, flash at address 0 is writable SSRAM with no MPU). The interpreter also rejects a store at run time. The frontend emits one `rodata` per distinct text literal (`@str.0`, `@str.1`, …), so identical literals are merged. cg-thumb keeps it in flash next to the RAM image, which the reset handler copies; rodata is never copied to RAM (E1, embedded condition of RFC-0006). cg-x64 and cg-a64 put it in the data segment.

**Typed `rodata` (RFC-0012 section 5, ADR-0012 step 4).** `rodata @name: [T; N] = [lit, …]` holds an array of a scalar `T` (an integer type, `bool`, `f32`, `f64`) or nested arrays of one (`[[u16; 3]; 2]`). The list gives every scalar leaf in order (row-major for nested arrays), one literal of `T` each: integers in range (decimal, `-`, `0x`), `true`/`false`, float literals. The verifier checks the shape, the count and each literal, and applies the same read-only rule as for bytes; `global.addr` gives a `private` pointer here too. Each object is aligned to its element type's natural alignment (the alignment of a `global` of that type; E10: an unaligned word load faults on Cortex-M0+), and no backend packs it lower, even after an odd-length text literal. Each backend emits the leaves in its target's byte order (all are little-endian today: `ir::Global::rodata_le`). cg-thumb places it in flash after the RAM image (padding to the alignment), cg-x64 and cg-a64 in the data segment (every global there starts 8-aligned); cg-thumb rejects float elements (no FPU). The frontend emits one per array `const` (`@NAME`), and a table of text as the bytes `@NAME.text` plus `@NAME: [u32; 2N]` of offsets and lengths. A typed `rodata` is never written, so sharing it between interrupt and main context is no race (E8), as for bytes.

### Example

```
cap(no_heap)
fn @toggle(%led: ptr<volatile u32, private>, %state: bool) -> bool {
^entry(%led: ptr<volatile u32, private>, %state: bool):
    %next = not %state
    %v    = zext.u32 %next
    volatile.store %led, %v
    ret %next
}
```

## 3. Types

| Type | Notes |
|---|---|
| `i8 i16 i32 i64 u8 u16 u32 u64` | Fixed width. Signedness is part of the type |
| `f16 bf16 f32 f64` | IEEE 754; no fast-math (G4) |
| `bool` | |
| `be.u16 be.u32 …`, `le.u16 …` | Byte-order integer types for wire and register layout (N5); `load`/`store` convert to and from the host's byte order automatically |
| `[T; N]` | Fixed-size array |
| `struct { … }` with `layout(default|c|packed)` | `c`/`packed` fix layout exactly (E10, G5) |
| `ptr<T, space>` | Raw pointer. `space` ∈ `private`, `global`, `shared`, `host` (G2). Safe references from the frontend lower to `ptr` after checking |
| `ptr<volatile T, space>` | Only `volatile.load`/`volatile.store` may access it (E7) |
| `fnptr<(T, …) -> R>`, then optionally `, cap(no_heap)` and `, cap(ui_thread)` in that order | Function pointer (RFC-0011 §4.2): a code address of that signature, 8 bytes in memory. The capabilities are part of the type. By value, a pointer may drop `cap(no_heap)` (a promise) and gain `cap(ui_thread)` (a demand), never the reverse, and parameter and result types match exactly. The verifier checks this wherever a value holding a function pointer flows: call arguments, `ret`, block arguments, `store` and `copy.bytes` (through memory the types are equal). No `global` holds one: its literal initializer cannot express a function or a null pointer. Null only from `fnptr.null`. Rejected under `cap(gpu)`, at any depth (G1) |

## 4. Instructions

### Arithmetic and logic
`add sub mul div rem` with an overflow mode suffix: `.wrap` or `.trap` (E6); a missing suffix is a parse error. `div`/`rem` truncate toward zero and always trap on a zero divisor; `MIN / -1` follows the overflow mode. `shl`/`shr` have no suffix: a shift amount not less than the width traps, bits shifted out are dropped, and `shr` is arithmetic for signed types. `and or xor not shl shr`, comparisons `eq ne lt le gt ge`, conversions `zext.T sext.T trunc.T fcvt bitcast`. `trunc.T` must narrow and `zext.T`/`sext.T` must widen (a `bool` source counts as 1 bit); the one exception is a same-width `zext.T` that only changes signedness, which reinterprets the bits. `zext` fills the new high bits with zeros. `sext` extends by the *source type's* signedness: it is a value-preserving widen, so for an unsigned or `bool` source it equals `zext`.

Floats: `fadd fsub fmul fdiv` round to the operand width (IEEE 754 round-to-nearest-even, no fast-math, G4); `fneg`; comparisons are IEEE (every comparison with NaN is false except `ne`); `fcvt.T` converts int↔float and float↔float, and float→int truncates toward zero and traps on NaN or out of range. Interpreter types: `f32`, `f64` (f16/bf16 later).

**NaN bits are not specified.** Which NaN an operation produces is target behaviour: an invalid operation (`0/0`, `inf - inf`) gives the default NaN, which is negative on x86-64 (`0xFFF8…`) and positive on AArch64 (`0x7FF8…`), and the rules for propagating a NaN operand differ too. No v0 program can observe it (no instruction exposes a float's bits, and `fcvt` of a NaN traps). Once `bitcast` lands it becomes observable; it must then either canonicalize NaNs or declare the bits unspecified, and the oracles must not compare them (follow-up).


`%x = const T literal` defines a constant. `inttoptr %a, ptr<...>` makes a pointer from an integer address (`unsafe` in source; in v0 every such address is a device address, or, in a C library (`Module::c_library`, RFC-0014; the mark is set only by the frontend's `compile_library` and is not in the text format, so a module parsed from text is never a C library and `lower_so` refuses it), the host's C memory: `cg-a64`'s `lower_so` accepts `inttoptr` to a volatile integer pointer, rejects any plain access through one, and lowers `volatile.load`/`volatile.store` through it as one access of the integer's width; it also accepts `inttoptr` to a non-volatile `private` pointer to a struct, the host address of a `#[layout(c)]` struct that foreign code gave (RFC-0011 section 7), whose fields are reached by `field.addr`, `elem.addr` and plain `load` and by nothing else: such a pointer, or one stepped from it, in a store, an atomic, `copy.bytes`, `heap.free`, a call argument, a return or a block argument is a lowering error (the frontend's `(*s.f).g`, ADR-0024); the interpreter's `host.native_activity` serves the volatile form from its C-memory model; a plain access through such a pointer, and `field.addr`/`elem.addr` from it (packed byte offsets), is served by a host that maps the address (`Host::foreign_load`: `host.jni` maps the `JNIEnv` and `JavaVM` tables, RFC-0011 section 8, core step 4, ADR-0034; a `JNIEnv` word only between the attach that gave it and the detach) and is a runtime error under every other host). `global.addr @g` gives a pointer to a global. `func.addr @f` gives the code address of the function `@f` (RFC-0011 §4.2). For a function that is not exported it is a `fnptr` of `@f`'s parameter and result types, with `cap(no_heap)` when `@f` is `no_heap`; `@f` must not be the `entry` function, a handler, a kernel or `cap(gpu)` (verify error). Every such function is a foreign entry: foreign code may call it with the C ABI, so `cg-a64` checks its arguments like an export's (below, `call_indirect`). `@f`'s `cap(ui_thread)` is in the type, so a `ui_thread` function's address never becomes a plain pointer (A7). For an exported function it is still the interim `u64` of RFC-0014 (ADR-0014), which only foreign code calls (a NativeActivity callback table, ADR-0010 1b); it goes when the frontend's function pointers replace `export_addr` (RFC-0014 §5), and `call_indirect` rejects it meanwhile. `fnptr.null T` gives the null pointer of the `fnptr` type `T` and `fnptr.is_null %p` tests for it (a `bool`); only the frontend's `Option<fn>` layout at a boundary uses them (RFC-0011 §7). The interpreter gives a scattered token `interp::code_addr(k)` for the `k`-th function and 0 for null; `Machine::export_at` and `call_indirect` map back only those exact values, so arithmetic on an address reaches no function, as natively; `cg-a64` an `ADR` of the function; `cg-x64` and `cg-thumb` reject every function-pointer form (`unsupported_target`).

### Control flow (terminators)
`br ^block(args)`, `cond_br %c, ^then(args), ^else(args)`, `switch`, `ret`, `unreachable`, `trap` / `trap N` (panic; behavior set by `panic=halt|abort`, E9). `N` is an optional static `u32` code (RFC-0005 section 4.8), per module; a plain `trap` and `trap 0` have none. The interpreter reports it as the `code` field of its `trap` error. The v0 frontend uses code 1 for an `Err` returned from `#[entry]`. Backends accept the code and trap as for a plain `trap`; message tables and the message-free `panic=halt` mode come later.

`switch %v, ^default(args), k1: ^b1(args), k2: ^b2(args)` jumps to the case whose integer literal equals `%v`, else to the default. `%v` must be an integer, and the verifier rejects a case literal outside `%v`'s type and a case value that appears twice.

### Memory

| Instruction | Meaning | Capability notes |
|---|---|---|
| `stack.alloc T` | Stack slot for the current call. Only in the entry block, which no branch may target, so each call makes exactly one object per `stack.alloc` | Counted in the stack bound (E3) |
| `heap.alloc T[, %allocator]` | Heap allocation through an explicit allocator; omitted means the default allocator | **Rejected under `no_heap` and `gpu`** (E1, E2, G1) |
| `heap.alloc_n T, %n[, %allocator]` | `%n` (any unsigned integer) consecutive `T`s, as `ptr<T>`; the growable buffers of RFC-0007 `Vec`/`Map` | Same as `heap.alloc` |
| `heap.try_alloc_n T, %n, %dst[, %allocator]` | As `heap.alloc_n`, but gives a `bool`: `true` after storing the new `ptr<T>` to `*%dst` (a `ptr<ptr<T>>`), `false` on failure, writing nothing. RFC-0007 `try_*` | Same as `heap.alloc` |
| `heap.free %p, %allocator` | | Same |
| `load` / `store` | Normal access; bounds already checked or inside `unsafe` | |
| `volatile.load` / `volatile.store` | Never reordered, merged or removed (E7) | |
| `bounds.check %index, %len` | Traps unless `%index < %len`, compared as unsigned bit patterns whatever the signedness: a negative signed index (−1 is all ones) is out of bounds, so a passing index is never negative; both operands have the same integer type. Separate instruction so the interpreter can count checks (N4) | |
| `drop %v` | Runs the destructor chosen by the frontend (RFC-0001 4.1) | |
| `elem.addr %p, %i` | Pointer to element `%i`. On `ptr<[T; N]>` gives `ptr<T>`; on `ptr<T>` moves `%i` elements further. The index is any integer type and keeps its signedness: a negative signed index moves backwards, an unsigned index never does. Does not check bounds; an access outside the object is a memory-safety error in the interpreter and undefined in native code | |
| `copy.bytes %dst, %src, %n` | Explicit copy of `%n` **scalar slots** (leaves of the flattened type, the interpreter's slots), starting at the scalar `%dst`/`%src` point at, in order. For an array of scalars a slot is an element; for a struct (or an array of structs) it is one field leaf, so copying one whole `struct { u8, [u16; 2] }` takes `%n` = 3. `%n` is an integer read as unsigned. Both pointers have the same pointee type; when its leaves differ in size, the native backends need a constant `%n`. Counted by the interpreter (N1). An uninitialized source slot is copied as uninitialized, not read (the inactive payload slots of an enum, RFC-0004); reading it later is still an error | |

**Allocation failure (RFC-0007 F3, section 8 item 5).** `heap.alloc` and `heap.alloc_n` **trap on failure**, including a size that overflows: on x86-64 a size past 2^46 bytes or a failed `mmap`; in the interpreter an object of more than 2^22 slots (`interp::HEAP_OBJ_SLOTS`), or more live heap slots than the run's `heap_limit` (default 2^24 slots, `interp::HEAP_LIVE_SLOTS`; tests lower it). These interpreter limits are far below a real allocator's so that `try_*` reports failure instead of exhausting the host's memory (a slot is one host value, tens of bytes). They are an allowed divergence between the interpreter and native code, for plain allocation (trap) and for `try_*` (`Err`) alike: a program whose result depends on them is not a conformance (oracle) program. `heap.try_alloc_n` fails in exactly the same cases and gives `false` instead of trapping. The result shape is a flag plus an out-pointer, not a nullable pointer: IR v0 has no null pointer, and a failed `heap.try_alloc_n` produces no pointer value at all. The verifier checks that `%dst` points at `ptr<T>` and counts it as a store (the rodata rule). A module with no `heap.*` instruction links no allocator (x86-64; E1). cg-thumb rejects every `heap.*` instruction (embedded targets are `no_heap`).

### Atomics and synchronization

`atomic.load`, `atomic.store`, `atomic.rmw <op>`, `atomic.cmpxchg`, `fence`, each with an **order** (`relaxed acquire release acq_rel seq_cst`) and a **scope** (`workgroup device system`) (RFC-0001 4.8, G7). The v0 interpreter implements `atomic.load`, `atomic.store` and `atomic.rmw add %p, %v, order, scope` (wrapping for integers; gives the old value). In a kernel launch, an `atomic.rmw` with `workgroup` scope on memory that atomics from more than one workgroup update is a runtime error.

**Alignment of atomics.** An atomic access of `n` bytes needs an address that is a multiple of `n` (AArch64 faults on a misaligned exclusive or acquire/release access, and a locked x86 access across a cache line is not atomic everywhere). The memory layout is packed, so the verifier checks it, per function: a `global.addr`, `stack.alloc`, `heap.alloc*`, `gpu.shared_alloc` or `inttoptr` result counts as 8-byte aligned (every backend places globals, stack regions and heap blocks at multiples of 8; `inttoptr` is unchecked, the address being the program's claim); `field.addr` adds the field's packed offset and `elem.addr` the index times the element size (a constant index exactly, an unknown one keeping only the alignment the element size guarantees). A pointer parameter counts as aligned to the largest atomic access the function makes through it, directly or by passing it on to such a parameter, and every `call` must pass an argument provably aligned that much. An atomic access through any other pointer (a load, a call result, a block parameter, or a misaligned field such as an `i64` after a `u8` in a struct) is a verify error.

`critical.enter` / `critical.exit`: interrupt-masking section for embedded (E8).

### Calls

`call @f(args)`, `call_indirect %fp(args)` (rejected under `gpu`), `call_extern @name(args)` (FFI, C ABI; requires `unsafe` in source when it passes raw pointers, A1). `@name` must be an `extern fn`, never an IR function. Functions and externs are separate tables: a function and an extern may share a name (only an `export("sym")` function may not), and `call` always names the function, `call_extern` the extern, each with its own signature; a backend must never take one's type or address for the other (#168).

`call_indirect %fp(args)` calls the function `%fp` points at with the C ABI; the arguments and the result follow `%fp`'s `fnptr` type. In a `no_heap` function `%fp`'s type must be `cap(no_heap)` (E1, E2), and only a `cap(ui_thread)` function may call through a `cap(ui_thread)` type (A7). For the E3 stack bound and every reachability rule (`nonblocking`, E8, the thread rule), a `call_indirect` may reach every address-taken function whose own pointer type converts to the pointer's type (same parameter and result types; only `no_heap` ones through a `cap(no_heap)` type, `ui_thread` ones only through a `cap(ui_thread)` type), and a cycle through a pointer is a cycle. `call_indirect` through a type with `cap(no_heap)` or `cap(ui_thread)` traps (`fnptr_class`) unless its target is an address-taken function whose type converts to the pointer's type, so the target set is complete for every call made from IR (ADR-0022; `cg-a64` checks the address against a per-class jump table, the interpreter against its tokens). A plain pointer type may hold a foreign function: an address outside the table is called unchecked and counts as a call of foreign code, while an address inside it must be of the plain type's class too (same signature, plain or `no_heap`), else the call traps `fnptr_class`. In an executable a function whose pointer type is stored to memory (`store`, `copy.bytes`) or appears in a foreign signature (an extern, an export, an `inttoptr` target) is an any-thread root of `check::threads`; in a C library every address-taken function that is not `cap(ui_thread)` is. No instruction turns a `fnptr` into an integer: there is no `ptrtoint`, and a `bitcast` of a `fnptr` stays forbidden when `bitcast` lands, so memory is the only route to its bits. As early errors, the verifier also keeps a pointer's type on every flow (section 3), lets `elem.addr` with an index other than the constant 0 step only from an array-element pointer, and, for memory that holds a function pointer and may lie inside a struct, requires constant or bounds-checked array indices and constant `copy.bytes` counts within the pointee. A pointer from foreign data never has a `no_heap` type: a `cap(no_heap)` function-pointer type may not appear, at any depth, in the signature of an extern, an export or an address-taken function, or in an `inttoptr` target (`capability` error). Foreign re-entry through `call_extern` is not counted yet (RFC-0011 §4.2, frontend step). Calling a null or non-function address is a runtime error in the interpreter and a fault natively, unless the interpreter's host has a function there (`Host::foreign_call`: the JNI functions of `host.jni`); its result is then read at the call's result type as `cg-a64` reads a foreign result (narrow integers cut, a `bool` above 1 a `boundary_bool` trap).

**Boundary values (RFC-0011 §4.1, §4.11 N2b).** A value foreign code hands an IR function is checked where it enters IR: at the entry of a foreign entry (an export or an address-taken function) for each argument, and after each `call_indirect` and `call_extern` for the result. A `bool` other than 0 or 1 traps `boundary_bool`, a `ptr` that is 0 traps `boundary_null` (IR v0 has no null `ptr`; a nullable foreign pointer crosses as `u64` or as a `fnptr`), and a narrow integer is extended by its type. `cg-a64` emits these checks; values made by IR code never fail them, so the interpreter has nothing to check.

### GPU

`gpu.workgroup_id dim`, `gpu.local_id dim` (dim 0 or 1, `u32`), `gpu.barrier` (workgroup scope in v0; only directly in a `handler(kernel)` function), `gpu.shared_alloc T` (workgroup-shared memory: every invocation of a workgroup gets the same object for the same instruction). A `gpu.barrier` must not be reachable under divergent control flow (G3): the interpreter runs a workgroup's invocations in lockstep phases and reports a runtime error when they do not all reach the same barrier; a static verifier check comes later.

## 5. Attributes

| Attribute | On | Meaning |
|---|---|---|
| `cap(no_heap)` | fn, module | No `heap.*`; no calls to functions without `no_heap`; recursion only with `bound(N)` (E1–E3) |
| `cap(gpu)` | fn | `no_heap` + no recursion, no `call_indirect`, no `trap` unwinding, only `global`/`shared`/`private` pointers (G1) |
| `cap(ui_thread)` | fn, extern | May be called only from code that runs on the UI thread (A7, ADR-0026): a `call` or `call_extern` of a `ui_thread` function or extern, or a `call` of the `entry` function, from a function reachable from a root that is not UI (an `export` without `ui_thread`, an address-taken function without it, an interrupt handler, a kernel) is a `capability` error (`cap` = `ui_thread`), reported at the user's call when the function is compiler-generated; a function reached only from `ui_thread` code or the entry needs no mark. A `call_indirect` through a `cap(ui_thread)` pointer needs a `ui_thread` caller. An extern with it is a UI-thread-only C function (criterion 1b, L2). On an `export`, the platform calls it only on the UI thread, so it is main context, not any-thread (RFC-0012 §4.7.3, section 6) |
| `cap(nonblocking)` | fn | No blocking extern (`net_recv`, `net_wait`, `wfi`, `ui_next_event`) reachable through calls (RFC-0003 decision 13). The frontend puts it on the functions it generates for an `async fn` |
| `bound(N)` | fn | At most N active frames of this function at once, for stack bounds |
| `entry` | fn | Program entry point |
| `handler(kind)` | fn | Registered with the host: `interrupt(n)`, `event(name)`, `kernel` |
| `export("sym")` | fn | A platform finds this function by the symbol `sym` (JNI, NativeActivity, GPU kernel entry; RFC-0008 9.1). The function's IR name is `@sym`, never mangled; the verifier rejects any other name and an extern of the same name. Backends put `sym` in the image's symbol table |
| `panic=halt|abort` | module | Panic strategy (E9) |

## 6. Capability checker (stage 0's novel feature)

Runs on IR. For each function with a `cap(...)` attribute it checks the rules in section 5, transitively through calls. Output is structured (CONSTITUTION 4.4):

```json
{"error": "capability", "cap": "no_heap", "fn": "@main", "inst": "heap.alloc", "at": "main.oir:14", "via": ["@main", "@log", "@fmt"]}
```

It also reports, for `no_heap` functions, a **stack bound** in bytes (E3), or an error naming the unbounded call cycle.

**Memory in the interpreter.** Every `stack.alloc`, `heap.alloc` and `global` is one object; arrays are flattened into element slots. Reading an uninitialized slot, reading or writing outside the object, use after `heap.free`, and `heap.free` of a pointer that `heap.alloc*` did not return (a stack or global object, an interior pointer, a second free) are runtime errors (memory-safety violations, distinct from `bounds.check` traps).

**Shared state (E8).** When any `handler(interrupt(n))` exists, a global reached from both interrupt context (functions reachable from a handler) and main context (functions reachable from `entry` or an `export`) must be accessed only with `atomic.*` or inside `critical.enter`/`critical.exit`. Any other access is an error. Every `global.addr @g` in a function of either context counts as touching `@g`. A use of that address, or of an `elem.addr`/`field.addr` derived from it, is plain when it is outside a critical section and is not the pointer operand of `atomic.*`. That covers loads and stores. **A shared global's address must not escape a function or a critical section.** Returning it, storing it as a value, passing it to a call, or passing it as a block argument is a plain access even inside a critical section. Critical-section depth follows the control flow from the function's entry, which starts at depth 0 (so a callee never inherits its caller's section). Paths that join at different depths, and a `critical.exit` without an enter, are verify errors. Known limit (false positive): a helper that touches a shared global, or receives its address, is rejected even when every caller calls it inside a critical section.

**Any-thread context (RFC-0012 §4.7.3, B2, B5).** `check::threads(module, one_thread)` is rule S's thread part, which depends on the target, so each native backend (cg-x64, cg-a64, cg-thumb) runs it before lowering with `one_thread = false`; a one-thread target (Wasm without threads, the interpreter) has nothing to check. Every `export` without `cap(ui_thread)` is an any-thread root: a C or JNI caller may call it from any thread, at once with other entries. Every global (not `rodata`) touched by a function reachable from such a root must be accessed only through `atomic.*`, in every function of the module, with its address never escaping: `critical` masks interrupts but is no lock between threads. A task pool (`@f.tasks`, touched by `f`'s start, poll and cancel functions) is such a global, and so is the native heap: a function reachable from such a root may not contain `heap.alloc*` or `heap.free` until a thread-safe allocator exists (RFC-0012 §10.12; the error names the global `heap`). The error is `thread_shared_global`, naming the global, the function and the line.

## 7. Host interface (interpreter)

The interpreter simulates each domain's environment through **hosts**. A host provides extern functions and drives `handler` functions.

| Host | Provides | Used by |
|---|---|---|
| `host.embedded` | `@timer_start(u32 period_ms, u32 irq)`, `@wfi()` (sleep until the next tick, run its handler); MMIO with an access log; halts after a set number of ticks. UART receiver: `@uart_start(u32 irq)`; the data register `0x40011004` reads the next received byte and transmits on write. Each received byte raises one interrupt: `wfi` takes up to a set burst of them, and before any main-context instruction outside `critical` one is taken with probability 1/n (seeded; interrupts are masked in `critical` and not nested). With the UART on, `wfi` halts when no input is left and no interrupt came since the previous `wfi`. Calling `wfi` inside a critical section or a handler is a runtime error (it would deadlock or nest handlers), and so is an unbalanced `critical.exit` | embedded L1, L2 |
| `host.net` | `@net_accept() -> i32` (-1 when none left), `@net_recv(i32, ptr<u8>, u32 cap) -> u32` (0 at end of stream), `@net_emit(i32, u32 kind, u32 value)`, `@net_reject(i32)`, `@net_close(i32)`. Each connection is a byte stream pre-split into chunks. Bytes the host writes into program memory are not counted as copies. Datagrams: not yet. **Async variant** (RFC-0003 section 6; `AsyncNetHost`), for event loops: a virtual clock that starts at 0 and moves only inside `net_wait`. `@clock_now_ms() -> u64`; `@net_wait(ptr<i32> ready, u32 cap, u64 until_ms) -> u32`: if nothing is ready, moves the clock to the earlier of `until_ms` and the next host event, then writes up to `cap` ready ids (`-2` shutdown reached, level-triggered; `-1` connections arrived since `-1` was last reported, edge-triggered: accept until `-1`; readable handles ascending, level-triggered) and returns their count (0: `until_ms` reached; `cap` 0 is an error); `@net_accept() -> i32` (lowest free handle; -1 none pending now, -2 none ever, always so from shutdown on); `@net_try_recv(i32, ptr<u8>, u32 cap) -> i32` (-1 would block, 0 end of stream; `cap` 0 is an error); `@net_send(i32, ptr<u8>, u32 len) -> u32` (sends all); `@net_close(i32)`; `@net_emit` (counters on conn -1). `net_recv` is not part of it. Any use of a handle that is not open, including a second close, is a protocol error, and so are more than `stall_limit` (100,000) `net_wait` calls in a row with the clock not moving (a loop that keeps waiting after shutdown fails instead of hanging). The scenario gives each connection its arrival time and `(ms after accept, bytes)` chunks, plus the shutdown time; `Scenario::l2(seed, per_wave, div)` is the server L2 scenario (two waves, even ids echo, odd ids stall, shutdown at 4000 ms; times divided by `div`). Trace per connection: accept time, bytes received, bytes sent, close time. Natively (cg-x64): epoll, `accept4(SOCK_NONBLOCK)`, `clock_gettime(CLOCK_MONOTONIC)`, `setrlimit(RLIMIT_NOFILE)`, shutdown = SIGTERM through a signalfd; `net_send` waits for writability so it sends all; `net_close` with unread input sends RST | server L1, L2; network L1, L2 |
| `host.android` | Modeled on NativeActivity `native_app_glue` (the program pulls events): `@ui_next_event() -> u32` (create 0, resume 1, touch 2, pause 3, destroy 4), `@ui_acquire_surface() -> i32`, `@ui_fill(i32, u32 color)`, `@ui_release_surface(i32)`; fill log; protocol errors include holding the surface after pause/destroy (A4). C-ABI callback tables (A1): not yet | Android L1, L2 |
| `host.jni` | A JVM for a C library with `#[export(jni = …)]` natives (`interp::jni_host`, RFC-0011 core step 4, ADR-0034). No externs: the program reaches it as a native library does, through the `JNIEnv` and `JavaVM` function tables (jni.h's layout; every slot a host function at a foreign address, read by plain `load` and called by `call_indirect`). The host calls the generated `JNI_OnLoad`, then each native through the address `RegisterNatives` bound. Model: classes with loaders, superclasses and declared methods (HotSpot or ART); objects (strings as UTF-16 units, primitive arrays, throwables); local references in frames (16 entries for a native call or an attach, more by `PushLocalFrame`/`EnsureLocalCapacity`), global references; one pending exception per thread; Java threads and native threads with attach state, a new `JNIEnv` address at every attach; `GetEnv` grants only the JNI version constants up to the model's (1.1, 1.2, 1.4, 1.6) and writes NULL otherwise; `FindClass` without a Java frame resolves through the system loader (HotSpot: the application loader; ART: boot classes only). Errors (the run stops, naming the call): a `JNIEnv` that is a copy, forged, another thread's or of an earlier attach; a stale, forged, null, wrong-thread or wrong-class reference; a local past its frame's capacity; a call with an exception pending other than the exempt ones (`jni_exception_pending`); a buffer of the wrong element type; a copy (`GetStringRegion`, `NewString`, `Get`/`Set<P>ArrayRegion`, a C string, `RegisterNatives`' records) of more elements than the buffer holds, where the buffer is bounded by the array length of the pointer's type and by the end of the innermost array of the allocation that the pointed element belongs to (one element for a lone value or a non-array field), so a copy never runs from one struct field or array row into the next; not bounded: a range shorter than the rest of that array (a view's data pointer with too large a count stays undetected until it leaves the array); a name that is not strict Modified UTF-8; unpaired frames; a native's result that is stale or not of its descriptor's class; any JNI function the model does not provide | RFC-0011 conformance (core step 6); Android 1c on the interpreter |
| `host.gpu` | `Machine::launch(kernel, args, groups, size)`: 2-D grid of workgroups; each workgroup's invocations run in lockstep phases between barriers with their own shared memory; barrier divergence is a runtime error (G3). Invocations run in id order within a phase and workgroups in grid order, so data races (conflicting accesses without a barrier between them) are not detected yet. `gpu.shared_alloc` and `gpu.barrier` are allowed only directly in the kernel. Buffers are passed as pointers made with `Memory::alloc_array`. Address spaces (G2) are not enforced yet | AI/GPU L1, L2 |

Every host records a **trace** (MMIO log, framebuffer log, socket log). Litmus tests compare traces against expected output.

**Stack.** Running out of stack is a trap, reported as `stack overflow`, never a silent overwrite of other memory. Each target reaches it its own way:

- **Interpreter.** At most `interp::CALL_DEPTH_LIMIT` (2^16 = 65,536) IR frames are active at once, counting the `entry` function and interrupt handlers. A call that would go past it traps with the message `stack overflow` (error kind `trap`, at the call's line), so unbounded recursion, including recursion through destructors (RFC-0007), ends deterministically. The limit counts frames, not bytes. The interpreter itself recurses on the host stack once per IR call (about 1 KiB per frame, 4 KiB unoptimized), so it runs on a thread with `interp::STACK_BYTES` (512 MiB) of stack (`interp::with_stack`; `oir run`, the pilot grader and the oracle tests do), which holds the limit with room to spare. That stack is address space whose pages are used only as it grows, which holds where the host lets a process reserve memory it has not committed (Linux overcommit modes 0 and 1). When the host refuses a thread that large (strict overcommit, mode 2, or a low `RLIMIT_AS`), `with_stack` retries with half the size down to 8 MiB and then runs on the calling thread: the limit still applies, but a run that recurses deep enough may then overflow the host stack and abort before reaching it. `Machine::depth_limit` lowers it for tests.
- **x86-64.** cg-x64 programs raise their soft `RLIMIT_STACK` to the hard limit at start (`setrlimit`), as the async runtime does for `RLIMIT_NOFILE`, and allocate frames over one page with stack probes, so running out of stack always faults on the guard page (SIGSEGV).
- **Thumb.** The stack sits below the globals with an MPU guard under it; overflowing it ends in the fault handler's `stack overflow` report with the trap exit status (cg-thumb `lower.rs`).

The limit is an allowed divergence between the interpreter and native code, like the heap limits in section 4: a native program whose frames are small and whose stack limit is large can go deeper than 65,536 frames, and one with large frames or a small stack (the 28 KiB Thumb stack) overflows sooner. A program whose result depends on where the stack runs out is not a conformance (oracle) program; the deepest oracle program (`deep_recursion.onu`, about 50,000 frames) stays below the limit and within an 8 MiB native stack.

Every host also gives `@rand_seed() -> u64`, the hash seed of a seeded RFC-0007 `Map`. The interpreter returns a fixed seed (`interp::MAP_SEED`), so runs replay exactly; x86-64 calls `getrandom`; AArch64 (executables and shared libraries) calls `getrandom` and, when it fails (`ENOSYS` on a kernel older than Linux 3.17), reads 8 bytes of `/dev/urandom` (ADR-0030 amendment 2). Map output never depends on it (iteration follows insertion order).

The interpreter also counts, per run: heap operations, byte copies (`copy.bytes`), bounds checks, max stack depth, and runtime-inserted steps (must be zero, E5/A6).

## 8. Verifier

Before running, the interpreter verifies: SSA well-formedness, types, terminators at block ends, address-space consistency, `volatile` pointers used only by volatile instructions. Implemented so far (`check::verify`, run by `oir check`, `Machine::new` and the x86-64 and Thumb backends): SSA well-formedness — block labels are unique within a function; the entry block has no parameters or exactly the function's parameters (same names, types and order, as in section 2's example), which restate them rather than define new values; no terminator branches to the entry block (it runs once per call, so each of its `stack.alloc`s makes exactly one object per call, section 4); every value (function parameter, block parameter, instruction result) is defined once per function, and every use (instruction operand, terminator operand, block argument) is dominated by its definition over the `br`/`cond_br`/`switch` control-flow graph, where function parameters are defined everywhere, a block's parameters at its entry, and a use in the defining block must come after the definition; uses in blocks unreachable from the entry block are not checked for dominance (they never run) but must still name a value the function defines, and a definition in an unreachable block dominates no reachable use; `stack.alloc` only in the entry block; conversion widths (section 4); an `export("sym")` function named `@sym` and not also an extern; `bounds.check` operands of one integer type; `call_extern` only to an `extern fn`; an integer `elem.addr` index; a byte `rodata` type of `[u8; N]` with `N` its byte count, and a typed `rodata` of `[T; N]` (scalar `T`, nested arrays allowed) with one in-range literal of `T` per scalar leaf; no store into `rodata`; every `call` and `call_extern` passes as many arguments as the callee takes, each of the parameter's type (pointer address spaces aside: CPU memory is flat, and the frontend passes `global` pointers to `private` parameters; `cap(gpu)` checks spaces); every atomic access is provably naturally aligned (section 4, alignment of atomics); every value and global has a type whose size (including the types it points to) fits in 64 bits. A verifier error is always a bug in whoever produced the IR.

### 8.1 Pruning (`ir::prune`)

Decided by RFC-0012 §4.9 (ADR-0012 decision 3). Every item that no root reaches is removed from the module before any consumer sees it. This is a language rule, not an optimization: a program's image does not depend on code it does not reach, and the pass never changes a program's observable behaviour (its results, traps, outputs, or the runtime mode it starts in). Every backend validates extern declarations (is the extern supported, is its signature the one the runtime implements) on the module as written, before pruning, so an unsupported or mistyped extern is an error even when nothing calls it; prune only affects what is emitted. A backend that decides anything else from the externs a program *declares* (cg-x64: the async host.net mode, the listener set up at start, the clock) also reads the module as written. Only the routines for externs that kept code calls are emitted.

**Where.** `interp::ir::prune`, one IR-to-IR pass, after the frontend, the verifier and the capability checker, and before every consumer: `Machine::new` (the interpreter), `cg_x64::lower::lower`, `cg_thumb::lower::lower`, `cg_a64::lower::lower` and `cg_a64::lower::lower_so`, each of which calls it. Checking runs on the whole module first, so errors in unreached code are still reported.

**Roots.**
1. The `entry` function.
2. Every `handler(..)` function (`interrupt(n)`, `kernel`).
3. Every `export("sym")` function.
4. Every IR symbol (function, global, `rodata` or extern) that the consumer names besides these: its runtime, its vector table, the generated shim, a host. Each consumer declares its list: `cg_x64::lower::IR_ROOTS`, `cg_thumb::lower::IR_ROOTS`, `cg_a64::lower::IR_ROOTS`, and `Host::ir_roots` for the interpreter's hosts. All are empty today: the runtimes are machine code that implements externs and calls only `entry`, and the vector table names handlers, which are roots already. A name the module does not define is ignored here; see `require` below.

An address-taken function (RFC-0012 §4.9 root 4) is kept through its `func.addr` edge: a function whose address kept code takes is kept, and `call_indirect` reaches no other. IR v0 has no panic hook; when one is added it becomes a root (root 5).

**Edges.** From a kept function, every `call` target, every `call_extern` target, every `func.addr` target and every `global.addr` target (a `global` or `rodata`). Destructors and the generated functions of a std collection are reached through these, because the frontend lowers every drop and every collection method to an explicit `call`. A global's initializer is a literal, so a global has no outgoing edge.

**What is removed.** Every function, `global`, `rodata` and `extern fn` not reached. The survivors keep their order, so output stays deterministic. A removed `extern fn` gets no runtime routine, import entry or dynamic symbol. A module with nothing unused comes back unchanged, so its image is byte-identical.

**Hard failure.** After pruning, the pass checks that every `call`, `call_extern`, `func.addr` and `global.addr` in a surviving function names a surviving item. If one does not, it fails with an `internal` error that names both (`fn`, `ref`). A consumer that looks an IR symbol up by name calls `prune::require(module, by, syms)`, which fails the same way (`by`, `ref`) when a symbol is not in the pruned module; every backend calls it on its `IR_ROOTS`, and `Machine::new` on its host's `ir_roots` (`prune::require_in`). A miss in a root list is then a build failure, never a call to removed code. In the interpreter, calling a function the pass removed is a runtime error naming it, and a removed global is never allocated.

## 9. Versioning

- This is IR v0. Breaking changes are allowed until IR v1 (design note section 7: repositories split at IR v1).
- Each `.oir` file starts with `onuri.ir 0`.

## 10. Open questions

- Async: decided by RFC-0003 (ADR-0005, candidate a2): the frontend lowers `await` to state machines; IR v0 gets no async instruction.
- Exceptions: answered by RFC-0005. Recoverable errors are `Result` values lowered by the frontend; panics are `trap` with an optional code.
- Do we need `select` / `phi`-like instructions beyond block params? Probably not.
