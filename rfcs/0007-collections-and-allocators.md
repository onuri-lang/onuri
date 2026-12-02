# RFC-0007: Collections and allocators

- **Status:** Decided (ADR-0005, 2026-12-01)
- **Author:** core lane (drafted for Lumina)
- **Reviewers:** core domains (embedded, server; Android and AI/GPU when they reopen) with veto; network advisory
- **Depends on:** RFC-0001 (4.2, 4.3; candidate A by ADR-0003), RFC-0004 (`Option`/`Result`), RFC-0005 (errors, panics), RFC-0006 (text)
- **Decides:** the minimal collection set, how allocators are passed, allocation failure, capability rejection, fixed-capacity alternatives, and the generic mechanism collections need

## 1. Summary

The standard library gets two heap collections, `Vec<T>` and `Map<K, V>`, plus `String` (RFC-0006) and `Box<T>` (syntax-v0). Each stores an allocator chosen at construction; the default allocator is used when none is given. Plain operations trap when allocation fails; `try_` operations return `Result`. `no_heap` and `gpu` code cannot name a heap type at all; it receives slices instead and uses fixed-capacity twins (`FixedVec<T, N>`, `FixedMap<K, V, N>`, `FixedString<N>`). Generic types are written with **parametric generics that only the standard library may declare** in stage 1, monomorphized, with one closed built-in bound (`Key`) for map keys. No traits.

## 2. Motivation

ADR-0004's core track needs "collections with explicit allocators (`Vec`, `Map`), which makes heap use explicit (E2)". A compiler written in Onuri needs, at minimum:

| Compiler part | Collection |
|---|---|
| token stream, AST and IR node storage (nodes refer to each other by index, which suits candidate A) | `Vec<Token>`, `Vec<Node>` |
| symbol tables, keyword table, string interning | `Map<&'src str, SymbolId>` |
| diagnostics (RFC-0005 4.7) | `Vec<Diagnostic>` |
| output: object code, listing, error text | `Vec<u8>`, `String` |

Nothing else is required for the lexer litmus or for moving the Thumb-2 encoder and IR parser to Onuri in stage 2 (ADR-0004). Sets are `Map<K, ()>`; queues and ordered maps wait for a user.

Determinism matters more than usual: the litmus compares output with the Rust lexer byte for byte, and moved components must match the Rust ones on the oracle suite (RFC-0002 3.2). So map iteration order must not depend on the hash seed.

## 3. Requirements

| Requirement | Source |
|---|---|
| A program that never allocates needs no allocator | E1, A6, G1 |
| Every allocation is visible in source and rejected under `no_heap` | E2 (veto), RFC-0001 4.2 |
| Heap allocation only through library types that take an allocator; a default exists | RFC-0001 4.2 |
| `no_heap` rejects allocating types; `gpu` too | RFC-0001 4.3, G1 |
| Static memory bound for `no_heap` | E3 |
| No hidden pauses; work the programmer can bound | E5, S6, A2 |
| Bounds-checked access; no iterator invalidation in safe code | S1, RFC-0001 4.5 |
| Allocation-free steady state with reusable buffers | N3 (advisory) |
| Deterministic destruction | S5, RFC-0001 4.1 |
| Novelty budget; one way to do it | CONSTITUTION 3.2, 4.2, 4.3 |

## 4. Design

### 4.1 Allocators

**Candidates.**

| | Model | For | Against |
|---|---|---|---|
| A1 | stored: the collection keeps an allocator handle from construction (C++ `pmr`, Rust `allocator_api`) | the allocator is named once, where the collection is made; `drop` frees through the right allocator | the allocator is not visible at each `push` |
| A2 | per call: every allocating method takes it (Zig "unmanaged") | the most explicit | verbose; passing a different allocator to `push` than to `drop` is a memory-safety bug the type system must then prevent |
| A3 | global only, no allocator parameter | simplest | breaks RFC-0001 4.2 ("take an allocator"); no arenas |

**Recommendation: A1.**

```
let toks = Vec::new();               // default allocator
let nodes = Vec::new_in(arena);      // explicit allocator
```

Visibility (E2) holds because allocation can happen only through a value whose **type** is a heap type, and every heap type is listed in the standard library and rejected by `no_heap`. Which calls can allocate is documented per method (`push`, `reserve`, `insert`, `clone`).

In stage 1 the allocator set is **closed**: `Heap` (the default; on x86-64 the `mmap`-based allocator of the server lane, on Android bionic `malloc`, in the interpreter `heap.alloc`) and, if stage 1 ships it, `Arena` (a bump allocator freed all at once; section 8, item 2).

- `Heap` is thread-safe. It initializes lazily on first use, so nothing runs before `entry` or `onCreate` (A6).
- `Arena` is non-sendable (RFC-0001 4.7) and resets in O(1), so a per-frame arena (Android) costs one pointer store per frame.
- A program that names no heap type links no allocator: embedded and Android L1 report 0 `heap.*` operations. User-defined allocators need either traits or function pointers in a fixed table; they wait for a later RFC. `Heap` is a zero-sized handle, so `Vec<T>` costs pointer, length and capacity only.

### 4.2 `Vec<T>` and `Map<K, V>`

`Vec<T>`: growable array. `new`, `with_capacity(n)`, `len`, `capacity`, `push`, `pop -> Option<T>`, `get(i) -> Option<&T>`, `get_mut`, `v[i]` (bounds-checked, traps), `as_slice() -> &[T]`, `as_mut_slice`, `clear`, `truncate`, `reserve(n)`, `swap_remove(i)`, `insert(i, x)`, `remove(i)`.

`Map<K, V>`: hash map that **iterates in insertion order** (like Python's `dict` or Rust's `indexmap`): a dense `Vec` of entries plus an index table. `new`, `with_capacity`, `len`, `get(&K) -> Option<&V>`, `get_mut`, `insert(K, V) -> Option<V>`, `remove(&K) -> Option<V>` (moves the last entry into the hole, so order changes only on remove), `entry_at(i) -> Option<(&K, &V)>`-style positional access (tuples are RFC-0004's call; a two-field struct otherwise).

- Insertion order makes output deterministic with no sorting and gives index access that `while` loops can use before an iterator protocol exists.
- **Hashing is seeded by default.** `Map::new()` uses a keyed hash (SipHash-1-3 or similar) with a per-map seed, so untrusted keys cannot force collisions (hash flooding). Output stays deterministic, because iteration follows insertion order, not the hash.
- `Map::new_unseeded()` (and `with_capacity_unseeded`) uses a fixed key, so probe counts and timings are reproducible for benchmarks and the oracle suite. It is greppable, so a server reviewer can find every use.
- `Key` excludes floats (`f16`, `bf16`, `f32`, `f64`) and any type containing one.

**Ownership (candidate A).** A collection is a `resource`: moved, not copied; dropping it drops its elements in index order, then frees its buffer. `&v[i]` borrows `v`, so `v.push(x)` while that borrow is live is rejected by the existing aliasing rule. This is how candidate A rules out iterator and reference invalidation at compile time, with no new rule. `clone` exists only when `T` is plain data (section 8, item 6). **Stage 1 ships without these borrows into growable storage; see section 11.**

**Growth.** When full, capacity doubles. The reallocation copy shows up in the interpreter as `copy.bytes` and `heap.*` operations, so it is visible, countable work (E5, S6). Code that must not reallocate calls `with_capacity`/`reserve` first, or uses a fixed type.

**Documented costs.** Every method documents its worst-case cost; every method that can grow also documents its p99 growth spike (the reallocation copy at the largest expected size). *(S6, A2)*

**Raw parts.** An `unsafe fn slice::from_raw_parts(ptr, len) -> &[T]` (and the `mut` form) exists for C-ABI boundaries such as NDK buffers. It is the only way to make a slice from a pointer.

### 4.3 Allocation failure

**Candidates.**

| | Rule | For | Against |
|---|---|---|---|
| F1 | every allocating operation traps on failure | short code; Rust's default | a server cannot shed load on out-of-memory |
| F2 | every allocating operation returns `Result<_, AllocError>` | nothing hidden | `push(x)?` everywhere; agents will write `let _ =` to quiet it |
| F3 | both: plain operations trap; `try_push`, `try_reserve`, `try_insert`, `try_with_capacity` return `Result<(), AllocError>` | the common path stays short; code that must recover can | two forms of each operation (a mild cost against CONSTITUTION 4.3) |

**Recommendation: F3.** A trap here is an ordinary panic (RFC-0005 4.5): `panic=abort` on servers, `panic=halt` on embedded (which never reaches it, because heap types are rejected). Size overflow (`n * size_of::<T>()` over the address range) is the same failure. `AllocError` is a plain, empty struct: reporting it allocates nothing. `AllocError` is itself must-use, so it cannot be dropped silently even after it leaves its `Result`.

IR v0 does not say what `heap.alloc` does on failure. This RFC proposes: **`heap.alloc` traps on failure**, and a later `heap.try_alloc` returns a pointer plus a success flag. Both are IR changes for the core lane (section 8, item 5).

### 4.4 Rejection under `no_heap` and `gpu`

The **heap types** are `Vec`, `Map`, `String`, `Box` and any type that contains one (a struct field, an enum payload, a type argument: `FixedVec<Vec<u8>, 4>` is a heap type).

**Candidates.**

| | Rule | For | Against |
|---|---|---|---|
| R1 | reject only operations that may allocate or free (`new`, `push`, dropping an owned value); allow read access through `&Vec<T>` | a `no_heap` function can read a caller's `Vec` | per-method knowledge in the checker; rules agents must learn |
| R2 | a `no_heap` function may not name a heap type anywhere: parameter, local, field, return, type argument, call | one rule, matching RFC-0001 4.3's "rejects allocating types"; easy to explain in an error | the heap-side caller must pass `v.as_slice()` |

**Recommendation: R2.** Slices (`&[T]`, `&str`) are the boundary type between heap and `no_heap` code. `gpu` includes `no_heap`, so the same rule applies, before G1's own rules. The check runs in the frontend on types, so the error names the source type; the IR checker's `heap.alloc` rejection stays as the backstop.

```
{"error": "capability", "cap": "no_heap", "fn": "count_idents", "type": "Vec<Token>", "at": "lex.onu:88:17", "fix": "take `&[Token]` and pass `v.as_slice()`"}
```

In stage 1 a `Vec` is not lent as a slice (section 11), so the hint names a `FixedVec` or an array instead of `v.as_slice()`.

Under `gpu` the hint names a slice with its address space (RFC-0006 section 4.10), for example "take `&global [f32]`" in whatever spelling RFC-0006 section 8 chooses.

Conformance tests (one per heap type, plus negative cases): each of `Vec`, `Map`, `String`, `Box` as a parameter, local, field and type argument is rejected under `no_heap` and `gpu`; `&[T]` from `as_slice()` is accepted. The `gpu` cases are part of the `gpu` conformance suite shared with RFC-0003, 0005 and 0006.

### 4.5 Fixed-capacity alternatives

| Type | Storage | Full |
|---|---|---|
| `FixedVec<T, N>` | inline `[T; N]` plus a `u32` length | `push` returns `Result<(), Full<T>>`, giving the element back |
| `FixedMap<K, V, N>` | inline open-addressed table, insertion-ordered like `Map` | `insert` returns `Result<Option<V>, Full<(K, V)>>` |
| `FixedString<N>` | `FixedVec<u8, N>` with the UTF-8 invariant (RFC-0006) | `push_str` returns `Result<(), Full<()>>` |

- Being full is an expected condition here, not a bug, so these return `Result` (must-use, RFC-0005 4.4) instead of trapping.
- They live wherever their owner lives (stack, `global`, a field), have a size known at compile time and count in the E3 bound. No allocator, no runtime (E1, E4, A6).
- The method names match `Vec`/`Map` wherever the semantics match, so moving code between heap and `no_heap` changes types, not logic.
- They cover N3 (pools of reusable buffers) and the embedded L2 ring buffer's storage.
- `FixedVec::new()` and `FixedMap::new()` are usable as compile-time initializers of a `global`.
- Their layout is fixed and documented (inline array, then `u32` length; for `FixedMap` the table layout too), so the same value can be shared with a device or a C caller (GPU).
- `FixedMap` operations have a bounded worst case: at most `N` probes, documented per method (embedded).
- **`Ring<T, N>` ships in stage 1:** a single-producer, single-consumer ring for the embedded L2 and network pools. Interrupt safety comes from `Atomic` indices, so a handler can push and main code can pop (E8).

### 4.6 Generics

Collections need type parameters (`T`, `K`, `V`) and, for fixed types, a constant parameter (`N`), like `[T; N]` today. `Map` also needs hashing and equality on `K`. syntax-v0 section 8 has no user generics; `Option`, `Atomic`, `Box` are built-ins.

**Candidates.**

| | Mechanism | For | Against |
|---|---|---|---|
| G-a | built-in generic types: every collection is written in the Rust compiler, as `Option` is today | no new language feature | every collection is compiler code; nothing moves to Onuri; the compiler-in-Onuri goal (ADR-0004) is not served |
| G-b | parametric generics (type and constant parameters) with monomorphization, declarable **only in the standard library** in stage 1; one closed built-in bound `Key` | collections are Onuri source; the mechanism is proven (ML, C++ templates, Rust without traits); user code only instantiates, which agents know well | users cannot write a generic helper yet |
| G-c | full user generics with traits (Rust) | general | a trait system is the largest open design in the language (coherence, bounds, objects); too much for stage 1 |

**Recommendation: G-b.**

- Generic bodies may only move, store, borrow and drop values of a parameter type. They cannot call methods on `T`, because there are no traits. A generic `fn` or type is type-checked once, generically, then monomorphized per instantiation (errors point at the library, never into an expanded copy).
- `K: Key` is a **closed, compiler-known bound**, not a user trait: it holds for integers, `bool`, `char`, `&str`, `String`, `&[u8]`, and plain structs/enums whose fields are all `Key`. The compiler derives hash and equality structurally. `Map` and `FixedMap` require it.
- Capabilities are checked per instantiation (R2 makes a type a heap type if any argument is).
- Type arguments may be any sized type, including `f16`, `bf16` and SIMD vector types; constant arguments (`N`) are allowed wherever a type is generic (GPU).
- Monomorphization has no runtime cost and no dynamic dispatch, so it is valid under `gpu` (G1).
- **Novelty budget.** None of G-a, G-b, G-c is new to the world, so none spends CONSTITUTION 3.2/4.2 budget; the stage-0 capability check stays the one novel feature. G-b is chosen for size, not novelty.
- Opening generics to user code (and adding traits) is a later RFC, decided by the stage-1 benchmark (ADR-0004 criterion 4) and the compiler work's need for, e.g., a generic arena or interner.

## 5. What this RFC adds to the IR

- `heap.alloc` semantics on failure (trap), and later `heap.try_alloc` (section 4.3).
- No other change: monomorphized code is ordinary IR; `Heap` lowers to the omitted allocator operand of `heap.alloc`/`heap.free` (IR v0 already allows this).

## 6. Domain check

| Constraint | How it is met |
|---|---|
| E1, A6, G1 | heap types are library types; a program without them links no allocator |
| E2, RFC-0001 4.2 | allocation only through heap types that store an allocator; R2 rejects them under `no_heap` |
| E3 | fixed types have compile-time sizes |
| E5, S6 | growth is visible `heap.*` and `copy.bytes` work; `with_capacity` and fixed types bound it |
| S1 | bounds-checked indexing; candidate A forbids mutation while borrowed |
| N3 | `FixedVec`/`FixedMap` pools; `clear` keeps capacity |

## 7. Debate record (round 1, 2026-12-01)

| Domain | Verdict | Recommendation | Main conditions |
|---|---|---|---|
| Server | no veto | agrees (A1, F3, R2, G-b) | strongest condition: `Map::new()` seeded by default, insertion order kept, `new_unseeded()` for benchmarks; `Heap` thread-safe; `Arena` non-sendable; `AllocError` must-use; p99 growth spike documented |
| Embedded | no veto | agrees | no heap type named → no allocator linked (0 `heap.*`); `FixedVec`/`FixedMap::new()` as global initializers; bounded `FixedMap` worst case; `Ring<T, N>` (SPSC) in stage 1; preference: one code body for all `N` |
| Android | no veto | agrees | `Heap` = bionic `malloc`, lazy and thread-safe; unsafe slice-from-raw-parts; worst-case cost per method; O(1) per-frame `Arena` reset |
| AI/GPU | no veto | agrees | `Vec` must not take the name G4 vector types need (`Simd<T, N>` or `f32x4`); R2 hint names an address-space slice; fixed `FixedVec`/`FixedMap` layout; f16, bf16, vectors and const `N` as arguments; `Key` excludes floats |

**Moderator summary.** No domain vetoes and all agree with the recommendation. The server's hash-flooding condition reverses the draft's unseeded default; it does not cost determinism, because output order comes from insertion order, and `new_unseeded()` keeps benchmarks reproducible. That and the other compatible conditions are folded into sections 4.1–4.6. Two points need a decision: the name clash between the growable `Vec` and GPU vector types, and embedded's preference for one code body across all `N`, which pulls against plain monomorphization.

## 8. Open for decision

1. **`Vec` and SIMD vector names (GPU, G4).** No name may mean both the growable array and a SIMD/shader vector. Options: (a) keep `Vec<T>` for the growable array and name vector types `Simd<T, N>`, with `f32x4`-style aliases (Rust, Zig precedent; what the GPU review proposes); (b) rename the growable array (for example `List<T>`) and leave `vecN`-style names to G4 (GLSL, WGSL precedent). (a) keeps agents' Rust habits; (b) keeps shader authors' habits.
2. **Arenas.** Ship `Arena` in stage 1 (RFC-0001 open question)? Its properties are fixed (section 4.1). Under candidate A a collection in an arena borrows it (`Vec<'a, T>`-like); does that lifetime cost agents first-try success?
3. **One code body across `N` (embedded preference).** Compile `FixedVec<T, N>` methods once per `T`, with `N` passed as a value, instead of once per `(T, N)`. Smaller images; costs a constant that is no longer known at compile time in the hot path.
4. **Seed source.** Where `Map::new()` gets its seed: a host entropy call on hosted targets, and in the interpreter a per-run seed written to the trace so a failing run can be replayed. Whether `FixedMap` is seeded too (it is mostly embedded, with bounded probes).
5. **IR allocation failure.** Confirm "`heap.alloc` traps"; define `heap.try_alloc`'s result shape.
6. **`clone` for resource elements.** Without traits, `Vec<T>::clone` works for plain `T` only. Acceptable for stage 1?
7. **Iteration.** An iterator protocol and `for` are needed by `Vec`, `Map` and text (RFC-0006 4.6). Separate RFC; positional access covers stage 1.

## 9. References

- `domains/embedded/VALUES.md` E1–E5 · `domains/server/VALUES.md` S1, S5, S6 · `domains/ai-gpu/VALUES.md` G1 · `domains/android/VALUES.md` A2, A6 · `domains/network/VALUES.md` N3
- RFC-0001 sections 4 and 8 · ADR-0003 · ADR-0004 (core track, compiler litmus) · RFC-0002 3.2 · RFC-0004 · RFC-0005 · RFC-0006
- spec/ir-v0.md (`heap.alloc`, `heap.free`, capability errors) · spec/syntax-v0.md sections 4, 8
- Prior art: Rust `Vec`/`HashMap`, `allocator_api`, `try_reserve`; `indexmap`; `heapless`; C++ `std::pmr`; Zig allocators; Go built-in generic `map`/slice before 1.18

## 10. Implementation status (v0 frontend, candidate A)

Implemented (`interp/src/front/colls.rs`, tests `interp/tests/collections.rs`, oracle programs `cg-x64/tests/oracle/coll_*.onu`, `native_heap_try_alloc_reports_failure` in `cg-x64/tests/oracle.rs`, and `src_fixed_*` in `cg-thumb/tests/qemu.rs`, run on thumb-sim and QEMU):

- **G-b, minimal.** Only the std collections are generic. Each instance is monomorphized in the frontend: an IR `struct` layout plus IR functions generated per element type (`@Vec<u32>.push`); unused ones are pruned. The bodies are generated by the compiler (Rust), not yet written as Onuri source; that waits for a generic-declaration syntax.
- **A1.** `Vec`/`Map` store their allocator; the set is closed to `Heap` (zero-sized, lowers to the omitted allocator operand). `new_in(Heap)` exists; `Arena` is not shipped (item 2, conservative answer).
- **F3.** Plain operations trap; `try_push`, `try_reserve`, `try_with_capacity`, `try_insert` return must-use `Result<_, AllocError>`; `AllocError` is an empty must-use struct. IR (item 5, settled): `heap.alloc_n T, %n` (new) and `heap.alloc` trap on failure; `heap.try_alloc_n T, %n, %dst` (new) gives `false` instead, and on success stores the pointer to `*%dst` and gives `true` (a flag plus an out-pointer, since IR v0 has no null pointer). `try_*` therefore reports both the size limit (2^31 bytes per buffer) and a real allocation failure (a failed `mmap` on x86-64, the interpreter's heap limits, `HEAP_OBJ_SLOTS`/`HEAP_LIVE_SLOTS` or a test's `heap_limit`), leaving the collection unchanged. The interpreter caps (2^22 slots per object, 2^24 live slots) are an allowed interpreter/native divergence for `try_*` and plain allocation; no oracle program depends on them.
- **R2** in the frontend on the lowered function (parameters, return, every stack slot), naming the source type, with a slice or Fixed-type fix; a `#![cap(no_heap)]` module also may not name `Vec`, `Map` or `Box` in a type it declares, used or not. The IR checker stays the backstop, and cg-thumb rejects every `heap.*` instruction, so a heap program never lowers for the embedded target.
- **Map**: insertion order, SipHash-1-3 seeded by default from `@rand_seed` (getrandom on x86-64; a fixed seed in the interpreter, so runs replay; item 4), `new_unseeded()`. `remove` rebuilds the index (O(len)).
- **Fixed types**: `FixedVec`, `FixedMap` (linear search, at most `N` comparisons, unseeded), `Ring<T, N>` (integers, power-of-two `N`, all accesses atomic), `FixedString<N>` (a `FixedVec<u8, N>` layout; text goes in only as `&str`, so it is always UTF-8; `push_str -> Result<(), ()>`, `as_str() -> &str`, `byte_len`, `capacity`, `clear`; no `len`, indexing or `as_slice`, per RFC-0006 L2/S7). Usable as `global` initializers (`X::new()`, integer elements), counted in the E3 stack bound (locals) and in the image's static RAM (globals).
- **`for`** over `&v`, `&mut v`, `&m` of the fixed collections of plain data (RFC-0009's closed list); rule A: a mutating method is a write, so `push` while iterating or while a slice is live is rejected. `Vec` and `Map` are walked by position (`for i in 0..v.len()`, `m.entry_at(i)`); see section 11.
- **Drops**: dropping a collection drops its elements in index (insertion) order, each once; moved-out elements are not dropped again. `clear` and `truncate(n)` instead drop from the back, one element at a time, like repeated `pop`: the length is lowered and the element moved out before its destructor runs. A destructor that reaches the same collection (a `global` `FixedVec`, inside `critical`) therefore sees only the elements not yet dropped, and each element is dropped exactly once. The length is read again after every drop, so elements a destructor pushes past `n` are dropped by the same call, and when it returns the length is at most `n`. A destructor that pushes on every drop makes `clear` loop forever, as any loop would (oracle program `coll_drop_reentrant`).
- **E1**: a module that names no heap type has no `heap.*` instruction; cg-x64 then links no allocator.

Scope cuts (stage 1):

- Growable `String` (RFC-0006's owned text) and `Box` are not in the v0 frontend, so R2's `String`/`Box` conformance cases are limited to the module-level name check above. `FixedString` has no `push(char)`, `truncate` or formatting yet.
- `get` / `Map::get` / `Map::entry_at` return a copy (`Option<T>`, `Option<V>`, `Option<Entry<K, V>>`) and need plain data; `get_mut` and `Option<&T>` results wait for section 11's stage 2.
- `Full<T>` is spelled as the element itself (`Result<(), T>`, `Result<Option<V>, Entry<K, V>>`), as `heapless` does.
- `Key` covers integers, `bool` and plain structs/arrays of them; `char`, `&str`, `String`, `&[u8]` and enum keys wait.
- Sets: `Map<K, ()>` (section 2) is rejected, because `()` is not a v0 element type; a set is written `Map<K, bool>` until unit values are supported. Elements cannot be zero-sized structs either (a buffer of them has no addresses to tell apart).
- Fixed capacities: `FixedVec`, `FixedMap`, `Ring` and `FixedString` take `1 <= N <= 2^31` (lengths and indices are `u32`).
- An element is read by index (`v[i]`, `s[i]`) only as a copy of plain data; a movable element (a resource, a nested `Vec`) is taken with `remove`/`pop`/`swap_remove`, or reordered with `swap`. In `v[i] = e` and `v[i] op= e`, `e` runs before the element's address is computed (Rust's order), and an argument may not change (`&mut`, move or mutating method, anywhere inside it) a collection an earlier argument or the receiver points into.
- A method on a nested element is called on the place (`vv[i].push(x)`, `vv[i].len()`) with simple arguments (section 11).
- Generated methods have no source lines; the interpreter reports a fault in one at the calling line and names the method (`"in": "@Vec<u32>.remove"`). Native traps print no line yet.
- Elements cannot be arrays; `clone`, user allocators, `Arena`, `slice::from_raw_parts` and documented p99 growth figures are not done.
- `for e in &mut m` is rejected (keys index the table). `Ring` holds integers only.
- cg-thumb copies only uniform-scalar structs (`copy.bytes`), so fixed collections of mixed-width structs do not lower on Thumb yet.

Documented costs (`n` = length, `N` = capacity; S6, A2). Growth is the only spike: one `heap.alloc_n` of twice the capacity (at least 4), a move of all `n` elements, one `heap.free`.

| Operation | Worst case | Allocates |
|---|---|---|
| `Vec::push`, `try_push` | O(n) when it grows (p99 spike: the copy of `n` elements at the largest size reached), O(1) otherwise | at growth |
| `Vec::reserve(k)`, `try_reserve`, `with_capacity`, `try_with_capacity` | O(n) | once, if needed |
| `Vec::insert(i, x)`, `remove(i)` | O(n - i) (plus growth for `insert`) | `insert` at growth |
| `Vec::pop`, `get`, `v[i]`, `swap`, `swap_remove`, `len`, `capacity` | O(1) | no |
| `Map::entry_at`, `len` | O(1) | no |
| `Vec::truncate(k)`, `clear`, drop | O(dropped elements), plus what their destructors push | no (drop frees) |
| `Map::get`, `contains_key` | O(1) expected, O(n) worst (a probe sequence of the index table, at most half full) | no |
| `Map::insert`, `try_insert` | as `get`, plus the entry store's and the index table's growth: O(n) rehash when the table doubles | at growth |
| `Map::remove` | O(n): the last entry moves into the hole and the index is rebuilt | no |
| `FixedVec` / `FixedString` push, pop, `push_str(t)` | O(1) / O(`t.byte_len()`) | never |
| `FixedVec::insert`, `remove` | O(N) | never |
| `FixedMap::insert`, `get`, `remove`, `contains_key` | O(N) key comparisons (linear search; no hash, no seed) | never |
| `Ring::push`, `pop`, `len` | O(1), atomic accesses only | never |

### Open points recorded, not decided here

Section 8's items stay open for Lumina unless ADR-0005's "conservative option" settles them; this implementation records which way it went:

1. **`Vec` vs SIMD vector names (GPU, G4): open.** The growable array is spelled `Vec<T>` as the RFC text writes it, and nothing in v0 claims `Simd`, `f32x4` or `vecN`. Renaming it (option b, `List<T>`) is a mechanical change in `colls.rs` and the tests if G4 decides so.
2. **Arenas:** not shipped (conservative). The allocator set is `Heap` only; `new_in(Heap)` keeps the A1 spelling ready for `Arena`.
3. **One code body across `N` (embedded): open.** Fixed types are monomorphized per `(T, N)` today; `FixedVec` keeps no `N`-dependent code besides the capacity constant, so passing `N` as a value later is local to `colls.rs`.
4. **Seed source:** `getrandom` on x86-64, a fixed seed in the interpreter (`interp::MAP_SEED`, so runs replay); `FixedMap` is not seeded (linear search, bounded probes). Writing the seed to a trace waits for a trace format that has a place for it.
5. **IR allocation failure:** settled as above (`heap.alloc*` trap; `heap.try_alloc_n` flag plus out-pointer).
6. **`clone` for resource elements: open;** no `clone` at all yet.
7. **Iteration:** `for` over `&v`, `&mut v`, `&m` of fixed collections of plain data, through RFC-0009's closed list; `Vec` and `Map` by position (section 11); no iterator protocol.

## 11. Stage 1 restriction: no views into growable storage

**Decision (Lumina, 2026-12-02, after PR #71's review stop line).** Stage 1 ships `Vec` and `Map` without any reference, slice or iterator into their buffers. Views into growable storage are deferred to stage 2, where the borrow check runs over the IR or a typed HIR instead of the syntax.

**Rationale.** In v0 the borrow check is a syntactic pass that runs before a block is lowered. Three fix rounds on PR #71 each closed the reported cases, and each independent review then found new programs that compiled and read or wrote a freed buffer (natively: wrong values or heap corruption, no trap). Round 4 found 13, all inside one expression: a view is formed, then an index, a range bound or an argument in the same expression grows the `Vec` (`v.as_slice()[h(&mut v)]`, `&v[0..h(&mut v) + 1]`). Each round showed another construct the syntactic pass does not model. Removing what can dangle is sound by construction. Patching the pass again is not. A borrow check over the IR sees every evaluation order and every path, so stage 2 can bring the views back.

**The rule.** No reference or view may point into collection storage that can be freed, moved or dropped while the pointer is held. That storage is:

- the buffer of a `Vec` or `Map` (growth reallocates it; `clear`, `truncate` and `remove` drop elements in it);
- an element of any collection whose elements are not plain data (a resource, a nested collection): `pop` or `remove` moves it out, and a view could see it after its drop. This also covers a `global` `FixedVec` of resources that a callee pops (PR #71's g1).

So `as_slice`/`as_mut_slice` of a `Vec`, `&v`/`&v[a..b]` views of a `Vec`, `for x in &v`, `for x in &mut v` and `for e in &m` of a `Vec` or `Map`, and `&v[i]`/`&mut v[i]` (also as a `&`/`&mut` argument, a `match` scrutinee or a returned reference, through fields and nested indexes) are compile errors. The views of fixed collections of plain data (`FixedVec<u32, N>::as_slice`, `FixedString::as_str`, `for e in &fixed_map`) stay. Their storage is inline and never freed, and a stale view sees only plain data, as with arrays.

**What stage 1 offers instead.** Each of these copies a value out, moves it, or uses a place at once:

| Need | Stage 1 form |
|---|---|
| read an element | `v[i]` (a copy of plain data, bounds-checked), `v.get(i) -> Option<T>` |
| write an element or a field of one | `v[i] = x`, `v[i] op= x`, `v[i].f = x` (the right side runs first) |
| take a movable element | `pop`, `remove(i)`, `swap_remove(i)`; reorder with `swap(i, j)` (new) |
| walk a `Vec` | `for i in 0..v.len() { … v[i] … }` |
| walk a `Map` | `for i in 0..m.len() { match m.entry_at(i) { Some(e) => … } }` (new: a copy of entry `i` in insertion order, `None` past the end; plain `K` and `V`) |
| read a map value | `m.get(&k) -> Option<V>` (a copy) |
| call a method of a nested collection | `vv[i].push(x)`, `vv[i].len()`, `vv[i][j]` |
| pass a plain-data element | `f(ps[i])`, `f(&ps[i])` for a `&P` parameter (a copy taken at that argument) |
| pass elements to code that takes `&[T]` | copy them into a `FixedVec` or an array and pass that |

**Evaluation order.** A place in collection storage is computed only when nothing that runs after it, before it is used, can change that storage:

- An index into a collection reached by a plain path (a name, its fields, a dereference) runs before the collection's buffer is read, so `v[f(&mut v)]` cannot leave the address dangling. It stays rejected as overlapping access.
- When the base itself lies in collection storage (`vv[i][j]`, `ws[i].a[j]`), the later index must be a simple expression.
- The same holds for the arguments of a method called on such a place (`vv[i].push(x)`) and for the right side of an assignment whose place is computed first.
- A simple expression (`Fx::pure`) is one of: an integer, float, `bool` or text literal; a name; `&x` or `*x` of a simple `x`; a field or an element read of simple parts; `!`, `-`, a binary operator or a cast of simple parts; `len()`, `capacity()` or `byte_len()` with no arguments on a simple receiver; a struct literal or an enum variant (`Some(x)`, `E::A(x)`) whose parts are simple; and the constructors of an empty collection (`Vec::new()`, `Map::new()`, `Map::new_unseeded()`, `Vec::new_in(Heap)`, `FixedVec::new()`, `FixedMap::new()`, `Ring::new()`, `FixedString::new()`), which write only the new value (`Map::new()` also reads the seed from the host). Calls, `?`, `await`, `unsafe { }` blocks, `with_capacity` and every other method are not simple.

These are rules on the syntax of the later expression, not on what it borrows, so they do not depend on the syntactic borrow check. A program that needs more binds the value with `let` first.

**Known limitations (stage 1, recorded, not fixed).**

- A method on a collection that is a field of a `Vec` element (`ss[i].v.push(x)` for `Vec<S>` with `S { v: Vec<u32> }`) is rejected ("cannot move a resource out of a field"): the receiver is not recognized as a collection place. Move the element out, change it, and put it back.
- A `match` whose scrutinee is a method call on a place in collection storage (`match vv[i].get(k(0))`) follows the simple-argument rule like any other such call, so a call in the argument is rejected even where it would be safe. Bind it with `let` first.
- `gpu::atomic_add(place, v, …)` computes its place before `v` (`front/lower.rs`, the `gpu::atomic_add` arm), and the simple-expression rule is not applied there. R2 keeps `Vec` and `Map` out of `gpu` code, so no growable buffer can be reached; a fixed collection's inline storage is not freed.
- `addr_of(x)` inside `unsafe { }` takes a raw pointer to any `var` place, including one in collection storage. It is outside the rule by design: raw pointers are `unsafe`.
- Unbounded recursion (for example a destructor that, at every drop, creates and drops another value of its own type) overflows the interpreter's host stack and aborts the process instead of trapping. This holds for any unbounded recursion in v0, not only for destructors; the oracle runs the interpreter on a large stack, and native code faults on its stack guard.

**Not changed.** References to a collection itself (`&v`, `&mut v`, `&s.v` as an argument) are ordinary references to a resource, checked as before. The borrow rules for views of arrays, text and fixed collections are those of v0.

**Stage 2.** It brings back `as_slice`, `&v[i]`, `get -> Option<&T>`, `get_mut`, `for x in &v` and `for e in &m` together with a borrow check over the IR or a typed HIR. The PR #71 reproducers (`interp/tests/collections.rs`, `pr71_round4_reproducers_are_compile_errors`) are its first regression tests.
