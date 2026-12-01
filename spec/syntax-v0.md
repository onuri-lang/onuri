# Onuri surface syntax — v0 (TEMPORARY)

- **Status:** Temporary. This syntax exists only to evaluate RFC-0001 candidates. It is **not** the Onuri syntax; surface syntax is decided last (CONSTITUTION 4.1).
- **Owner:** `core-language`
- **Used by:** the v0 frontend (parser → ownership checker A/B/C → IR v0), litmus programs written per candidate, the AI pilot tasks.

## 1. Design rule for v0

One shared grammar. The three RFC-0001 candidates differ **only** in the ownership section (section 6). Everything else is identical, so pilot results measure the memory model, not unrelated syntax.

## 2. Lexical

- Comments: `// …` to end of line.
- Identifiers: `[A-Za-z_][A-Za-z0-9_]*`. Keywords are reserved.
- Integer literals: decimal, `0x` hex, optional type suffix (`500u32`, `0xFFu8`). Without a suffix the type comes from context; default `i32`.
- Float literals need a fraction: `1.5`, `2.0f32` (no exponents in v0). Without a suffix the type comes from context; default `f64`. An integer literal is never a float (`x * 2.0`, not `x * 2`).
- `true`, `false`.

- Byte-string literals: `b"GET "` (type `[u8; N]`). Escapes: `\r \n \t \\ \" \xNN` (two hex digits). Other characters are their UTF-8 bytes from the source. `//` inside a byte string is not a comment.

Keywords: `fn extern global let var if else while loop for break continue return unsafe critical struct resource as inout sink class mod self Self shared Some None Ok Err enum match`. `in` is special only after the `for` variable.

- Loop labels: `'name` (RFC-0009), written before `while`, `loop` or `for` (`'rows: for …`) and after `break`/`continue`.

## 3. Items

```
#[cap(no_heap)]
extern fn net_recv(c: i32, buf: *u8, cap: u32) -> u32;

global flag: Atomic<bool> = false;

#[cap(no_heap)] #[entry]
fn main() { … }

struct Header { len: u16, kind: u8 }          // plain data: copied
resource struct Conn { id: i32 }              // owned: moved, destroyed once (RFC-0001 4.1)
enum Shape { Dot, Circle(u32), Rect(u32, u32) }   // tagged union (RFC-0004)
```

- Attributes: `#[cap(no_heap)]`, `#[cap(gpu)]`, `#[entry]`, `#[must_use]` (on an `extern fn`; RFC-0005 S4), `#[from]` (on an enum variant; RFC-0005 C3), `#[handler(interrupt(N))]`, `#[handler(event(name))]`, `#[handler(kernel)]`, `#[bound(N)]` — same meaning as IR v0 attributes. File/module attributes: `#![panic(halt)]` / `#![panic(abort)]` (E9).
- `#![cap(no_heap)]` at the start of the file, or right after `mod m {`, makes every `fn` **and every `extern fn`** in that file or module (nested modules included) `no_heap`. Writing it asserts that the host does not allocate in those externs; an extern is never `no_heap` without an attribute. It cannot apply to a `#![memory(rc)]` module (section 6). The v0 frontend accepts only `#![cap(no_heap)]` at file level (`#![memory(rc)]` stays inside `mod`).
- `#[layout(c)]` / `#[layout(packed)]` on a struct fix its layout (E10, G5, N5).
- `global var x: T = e;` is a mutable non-atomic global. Accessing it from both interrupt and main context outside `critical { }` is rejected (E8, same rule as IR v0).
- Borrowing a `global var` (`&g`, `&mut g`, `&mut g[a..b]`, `&g[i]`) or passing it to a reference or array parameter is allowed only inside `critical { }` or `unsafe`, so no reference to it outlives the section (E8). Reading or writing one element (`g[i]`, `g[i] = v`) is not a borrow. The v0 frontend applies this to every `global var`, whether a handler shares it or not. If a handler does share the global, the IR checker also rejects a borrow inside `critical`, because the address escapes into a call (IR v0 section 6).
- `mod m { … }` is an inline module (one file still). Used by candidate C.
- `struct` (RFC-0004; candidate A only in the v0 frontend): fields are plain values, arrays of them, structs, enums or resources. It is **copyable** when every field is copyable; otherwise it is **movable** and follows the move, drop and field rules of `resource struct` below, without a destructor of its own (dropping it drops its fields in declaration order). Built with a literal like a resource; read and assign fields (`p.x`, `p.x = 1`). A copyable struct is also assigned whole (`p = q;`, `p = Point { x: p.y, y: p.x };`) and copied out of a field (`let a = t.at;`).
- `enum E { A, B(T, U) }` (RFC-0004; candidate A only): payloads follow the struct field rules; at least one variant; copyable when every payload is. Built with `E::B(x, y)` / `E::A` wherever a struct literal may appear, and also as a by-value argument (`area(Shape::Circle(2))`). Dropping a movable enum drops the active variant's payloads. Recursive enums are rejected (no `Box` yet).
- `resource struct`: non-copyable; fields are plain values, arrays or other resources (structs and enums included).
  - Destructor: `#[drop(f)] resource struct R { … }` with `fn f(sink x: R)` in candidates B and C, or `fn f(x: R)` in candidate A (a by-value resource parameter moves). Inside `f`, `x` itself is not dropped again.
  - Construction only as a binding initializer: `let r = R { a: 1, b: 2 };` (every field exactly once).
  - Moves: `let b = a;` and passing to a `sink` parameter (B, C) or a by-value parameter (A). Use after a move is an error; so is moving in only one branch of an `if`, or moving a resource declared outside a loop inside that loop.
  - Drops: every owned resource still live at the end of its scope, or at `return`/`break`/`continue` out of its scope, is dropped once, latest first.
  - Returning: a function may return a resource (`fn open(id: u32) -> File`). `return` takes a literal, a call that returns one, or an owned name (which is moved). The caller binds the result with `let`/`var` or puts it straight into a field; a call whose resource result is not bound is an error.
  - Nesting: a resource field may hold another resource: `resource struct Session { conn: Conn, n: u32 }`. The field is filled by a literal, a call or an owned name (moved in). Destroying the outer value runs its destructor first, then destroys its resource fields in declaration order. A resource field can be lent (`peek(s.conn)`, `bump(&s.conn)`), but not moved out.
  - A move into a field or out of a function copies the value's memory; it is counted as an explicit copy (`copy.bytes`) when the source was a named binding.
  - v0 limits: resources cannot be assigned over (`b = a`), moved out of a field, stored in arrays or globals, or declared inside an `unsafe { … }` value block. Structs and enums cannot be stored in arrays or globals either.
- Candidates B and C write parameter modes before the name: `fn f(inout x: T, sink r: R)`. Candidate A has no modes (section 6).

## 4. Types

| Syntax | Meaning | Lowers to (IR v0) |
|---|---|---|
| `i8 … u64`, `bool` | | same |
| `f16 bf16 f32 f64` | IEEE 754, no fast-math (G4) | same |
| `be_u16 be_u32 le_u16 le_u32 …` | byte-order integers for wire/register layout (N5) | `be.u16` … |
| `[T; N]` | fixed array | `[T; N]` |
| `Option<T>` | built-in enum (RFC-0004): `Some(x)`, `None`; read with `match` or `if let Some(x) = e { }` | `u32` tag slot + payload slots |
| `Result<T, E>` | built-in enum (RFC-0004): `Ok(v)`, `Err(e)` | `u32` tag slot + payload slots |
| `fn(T, U) -> V` | function pointer (rejected under `cap(gpu)`; not in the v0 frontend yet) | `fnptr` |
| `Atomic<T>` | atomic cell (globals and shared data); `T` is a scalar | plain slot, accessed with `atomic.*` |
| `Volatile<T>` | device register | `ptr<volatile T, private>` |
| `*T`, `*shared T`, `*global T` | raw pointer with address space (default `private`), `unsafe` only | `ptr<T, space>` |
| `Box<T>` | heap allocation (needs no `no_heap`; not in the v0 frontend yet) | `heap.alloc` / `heap.free` |
| `Vec<T>`, `Map<K, V>` | std heap collections (RFC-0007), candidate A; heap types (section 5) | IR `struct` + generated functions, `heap.alloc_n` |
| `FixedVec<T, N>`, `FixedMap<K, V, N>`, `Ring<T, N>` | fixed-capacity collections (RFC-0007), no heap | IR `struct` with an inline array |

Candidate-specific types are in section 6. Generic user types are not in v0; `Atomic`, `Volatile`, `Box`, `Option`, `Result`, `Rc`, `Arc`, `Weak` are built-ins, and the RFC-0007 collections are the only generic std types (G-b: monomorphized per instance; user code only instantiates them). `Some`/`None`/`Ok`/`Err` take their type from context (a `let` type, parameter, field or return type): `let x: Option<u32> = None;`, not `let x = None;`.

## 5. Statements and expressions

```
let x: u32 = 5;          // immutable binding
var buf: [u8; 67] = [0u8; 67];   // array repeat literal
var i = 0u32;            // mutable binding
i = i + 1;               // `+ - *` trap on overflow; `+% -% *%` wrap (E6); `/ %` trap on zero; `<< >>`
if a < b { … } else { … }
while i < n { … }
loop { … break; }
for i in 0..n { … }      // RFC-0009: also `a..=b`, `&arr`, `&mut arr`, `&arr[a..b]`, a view name
'rows: for r in 0..h { for c in 0..w { if c > r { continue 'rows; } } }
sum += x;                // compound assignment, a statement: += -= *= /= %= &= |= ^= <<= >>= +%= -%= *%=
return x;
buf[i]                   // bounds-checked index (traps), lowers to bounds.check + elem.addr
unsafe { … }             // raw pointers, extern calls that take pointers, Volatile::at, addr_of
let p: *u8 = unsafe { addr_of(buf[3]) };   // raw pointer to a place (for FFI such as net_recv)
let led = unsafe { Volatile<u32>::at(0x40020014) };
led.write(1);            // volatile.store
flag.load() / flag.store(v)   // atomic, relaxed/system scope in v0
critical { … }           // critical section (E8)
// GPU: intrinsics inside #[cap(gpu)] functions; `shared var` only in a #[handler(kernel)] function
shared var tile: [f32; 256];     // workgroup-shared memory
gpu::local_id(0); gpu::workgroup_id(0); gpu::barrier();
gpu::atomic_add(out[0], v, relaxed, device);   // atomic add, gives the old value
match s {                // a statement; arms are blocks; must be exhaustive (RFC-0004)
    Shape::Dot => { … }
    Shape::Circle(r) => { … }
    Shape::Rect(w, _) => { … }
}
match &mut s { Shape::Circle(r) => { *r = 2; } _ => { } }   // bindings borrow the payloads
if let Some(i) = find(&buf, 9) { … } else { … }             // `match` with one arm and `_`
```

**Errors (RFC-0005, candidate A only).**

- `e?` on `e: Result<T, E1>` in a function returning `Result<U, E2>` gives the `Ok` payload, or returns `Err` early after the same drops as `return`. When `E1` differs from `E2`, `E2` must be an enum with exactly one variant marked `#[from]` whose single payload is `E1` (`enum ParseError { #[from] Lex(LexError), … }`); the error is wrapped in it. No other conversion, no chains. `?` in a function that does not return `Result`, `?` on `Option` (deferred) `?` inside `critical`, and `?` after a move earlier in the same statement (`take(c, f()?)`, which would leak `c` on the early return) are errors. v0: the operand is a name, a field or a call.
- **Must use (S4).** A `Result` value, a struct or enum holding one, and the result of a `#[must_use] extern fn` must be used: matched, propagated with `?`, returned, passed, stored, copied to another binding, or discarded with `let _ = e;`. Otherwise the error is `unused_result`: for an expression statement (`f();`), and for a binding that reaches the end of its scope, an early `return`/`break`/`continue`/`?`, or an assignment over it without being used on every path. Writing a place, borrowing it (`&r`, `&mut r`) and reading a part that is not itself must-use (`p.a`) are not uses; matching by reference (`match &r`) is. A by-value `Result` parameter must be used like a `let`. Copying a `#[must_use]` extern result to another binding moves the obligation to it. Assigning over a `Result` part (`p.r = …`) is rejected. v0 approximation (stricter): a use inside a loop body does not count after the loop.
- `#[entry] fn main() -> Result<T, E>` (scalar or unit `T`): `Ok(v)` returns `v`; `Err` traps with code 1 (`trap 1`), which is a non-zero exit under `panic=abort` and the panic path under `panic=halt`. Handlers cannot return `Result`.

**Collections (RFC-0007, candidate A only).** The type comes from context, like `None`: `var v: Vec<u32> = Vec::new();`.

- `Vec<T>` stores its allocator (A1): `Vec::new()`, `Vec::new_in(Heap)` (the allocator set is closed: `Heap`, the default), `Vec::with_capacity(n)`, `Vec::try_with_capacity(n) -> Result<Vec<T>, AllocError>`. Methods: `len`, `capacity`, `push`, `try_push -> Result<(), AllocError>`, `pop -> Option<T>`, `get(i) -> Option<T>` (plain `T`: a copy), `insert(i, x)`, `remove(i) -> T`, `swap_remove(i) -> T`, `truncate(n)`, `clear`, `reserve(n)`, `try_reserve(n) -> Result<(), AllocError>`, `as_slice() -> &[T]`, `as_mut_slice() -> &mut [T]`, and `v[i]` (bounds-checked). Growth doubles (minimum 4) and shows up as `heap.*` and copy work. A buffer stays below 2^31 bytes; past that, and when allocation fails, the plain form traps (F3) and `try_*` gives `Err(AllocError)` (only for the size limit in v0: a failed allocation traps in both forms).
- `Map<K, V>`: insertion-ordered hash map (dense entries plus an index table at most half full). `Map::new()` / `new_in(Heap)` / `with_capacity(n)` are seeded (SipHash-1-3 keyed by `@rand_seed`); `new_unseeded()` / `with_capacity_unseeded(n)` use seed 0. Methods: `len`, `capacity`, `insert(k, v) -> Option<V>`, `try_insert(k, v) -> Result<Option<V>, AllocError>`, `get(&k) -> Option<V>` (plain `V`), `contains_key(&k)`, `remove(&k) -> Option<V>` (the last entry moves into the hole; the index is rebuilt, O(len)), `reserve`, `try_reserve`. `K: Key`: integers, `bool`, and plain structs and arrays of them; floats never.
- `FixedVec<T, N>` (inline `[T; N]` plus a `u32` length), `FixedMap<K, V, N>` (a `FixedVec` of entries, searched linearly: at most `N` key comparisons) and `Ring<T, N>` (integer `T`, power-of-two `N`, SPSC). Full is an expected condition: `push`/`insert` return `Result<(), T>` / `Result<Option<V>, Entry<K, V>>`, giving the element back (spelled as the element itself, not a `Full<T>` wrapper). `Ring` has `push(x) -> Result<(), T>`, `pop() -> Option<T>`, `len()`; every access is an `atomic.*`, so an interrupt handler may push into a `global var` ring that main code pops, with no `critical`. A `global` fixed collection starts empty: `global var q: FixedVec<u32, 8> = FixedVec::new();` (integer elements in v0); using a `global var` one is an E8 borrow (inside `critical`), except `q[i]`.
- A collection is a movable value. Dropping one drops its elements in index order (maps: insertion order), then frees its buffer. Methods that change it (`push`, `insert`, `remove`, `pop`, `clear`, …) need a `var` or `&mut` and count as writes for the borrow rules (rule A): no `push` while a `for` or a slice borrows it. `for x in &v`, `for x in &mut v` and `for e in &m` (`e.key`, `e.value`; never `&mut m`) iterate; the element binding follows the view rules.
- **R2.** A `no_heap` or `gpu` function may not name a heap type (`Vec`, `Map`, or a type holding one: a field, a payload, a type argument) anywhere: parameter, local, return or temporary. The error is `{"error": "capability", "cap": …, "fn": …, "type": "Vec<Token>", "fix": "take `&[Token]` and pass `v.as_slice()`, or use `FixedVec<Token, N>`"}`. Heap types cannot be globals.

`match` (candidate A only): patterns are `_`, a name, or a variant with one pattern per payload, nested (`Tree::Pair(Shape::Circle(r), _)`); an arm starts with a variant or `_`; a name is bound at most once per pattern. A non-exhaustive match is an error that names a missing value, and so is an unreachable arm. The scrutinee is a name, a field, `&place`, `&mut place`, a reference name or a call. By value, copyable payloads are copied and a movable scrutinee is consumed: its payloads move into the bindings (dropped at the arm end unless moved on), a `_` arm drops the whole value, and `_` may not stand for a movable payload inside a variant (bind it, or match by reference). Through `&` / `&mut`, bindings are references (`*r`) under section 6 A's rules, live while the arm uses them. A movable value in a field or behind a reference is matched by reference only.

`gpu::atomic_add(place, v, order, scope)` (`cap(gpu)` only) lowers to IR `atomic.rmw add`. `place` is a mutable integer or float place: an element of a `&mut [T]` buffer (`inout` in B and C), a `var` or a `shared var`. `v` has the place's type. Order (`relaxed acquire release acq_rel seq_cst`) and scope (`workgroup device system`) must both be written (G7). It is the only read-modify-write atomic in v0.

Operators: `+ - * / % +% -% *% << >> & | ^ ! == != < <= > >= && ||`. Casts: `x as u32` (zext/sext/trunc by type).

**v0 frontend rules** (the frontend that runs programs today is stricter than the full design):

- Integer types are not inferred across statements. `let`/`var` without a type or suffix is `i32` (`var i = 0;` is `i32`); write `var i = 0u32;`. A literal inside an expression takes the type of the other operand (`n + 1`, `a[2]`).
- Array indexes and `.len()` are `u32`. Both operands of a binary operator, shifts included, must have the same type; convert with `as`.
- Parameters are read-only; copy one into a `var` to change it.
- Arrays are not values: `let b = a;` / `var b = a;` on an array and returning an array are rejected. Pass arrays to parameters instead.
- `.len()` works on local arrays, rows and `[T]` parameters, not on a field (`r.data.len()`); use the array's size.
- A `global`'s initializer is one literal of its type. An array global takes `[literal; N]` (`global var buf: [u8; 8] = [0u8; 8];`) and is used element by element (`buf[i]`), never as a whole value.
- A slice needs both ends: `a[i..n]`.
- A `var` needs an initializer.
- `for` (RFC-0009) iterates a closed list (RFC-0007 adds `&v`/`&mut v` for `Vec`/`FixedVec` and `&m` for `Map`/`FixedMap`): integer ranges `a..b` and `a..=b` (both ends the same type; the end is evaluated once; `a..=b` stops at the type's upper limit without overflowing), and, in candidate A, views: `&arr`, `&mut arr`, `&arr[a..b]`, `&mut arr[a..b]` and `&[T]`/`&mut [T]` names. Scalar elements of `&` views are bound by copy, struct and resource elements as a borrowed `&T` (never moved out); elements of `&mut` views bind `&mut T` (`*x += 1`, `p.f = v`) for one iteration. The variable is a name or `_`, a fresh `let` each iteration. `Vec`, `Map` and text (`chars()`, `as_bytes()`) join the list when RFC-0006/0007 are implemented; anything else is a `not_iterable` error (use `while`).
- A `for` over a view holds its borrow for the whole loop: the body may not change the iterated value (or use it at all, for `&mut`). `for i in 0..v.len()` holds no borrow.
- Compound assignment `p op= e` is a statement: the place `p` (its index expressions) is evaluated once, then read, then `e` runs; overflow and zero division behave exactly as `op`. It is rejected on `Atomic` and `Volatile` (use their methods), and on a `global var` shared with an interrupt handler it is a read and a write (E8).

**Not in the v0 frontend** (write the long form instead): `const` items (use a literal or a `global`), array list literals such as `[1, 2, 3]` (use `[0u32; N]` and assign elements), byte literals such as `b'G'`, tuples, `match`/`if` as expressions, literal and struct patterns, `Box`, `Rc`, function pointers, `#![panic(..)]`, `#[layout(..)]`, `#[handler(event(..))]`, `f16`/`bf16`, byte-order types (`be_u16` …). Functions that may report "nothing" or a failure return `Option<T>` or `Result<T, E>`.

## 6. Ownership (the part RFC-0001 decides)

Shared rules for all candidates: plain types copy; `resource` types move; a moved-from binding cannot be used; a `resource` value is dropped exactly once at end of scope unless moved (RFC-0001 4.1).

### Candidate A — references with lifetimes

- Types `&T` and `&mut T`. Expressions `&x`, `&mut x`, `*r`.
- References may be returned and stored in struct fields. Lifetimes are written `&'a T` when the checker cannot infer them. (v0 frontend: no lifetime annotations; only the elision rule below.)
- Elision: a function with exactly one reference parameter returns references tied to it.
- Rule: while a `&mut` to a place is live, no other reference to it is used; while a `&` is live, the place is not mutated. (v0 frontend: a whole array or resource is one place, so `&mut a[0..2]` and `&a[2..4]` conflict, as in Rust without `split_at_mut`.) **Liveness is non-lexical:** a reference is live from where it is created to its last use.
- By-value passing of a `resource` moves it (section 3).
- Slices: `&buf[a..b]`, `&mut buf[a..b]` → `&[T]`, `&mut [T]`.
- v0 frontend scope and approximations:
  - References are parameters, `let` bindings (`let r = &x;`, `let r = &mut a[1..3];`, `let r = f(&a);`) and return values. They are not `var`, and cannot be stored in globals or arrays.
  - A `resource struct` field may hold a view: `resource struct Scan { data: &[u8], at: u32 }`, built with `Scan { data: &bytes, at: 0 }` (or `&bytes[a..b]`, `&mut …` for a `&mut [T]` field, a view parameter, or a call returning a view). Use it as `s.data[i]`, `s.data.len()`, `&s.data[a..b]`. The value borrows what its views borrow, for as long as it is used. Such a resource cannot be returned or stored in another resource (that needs lifetime annotations, which v0 does not have). Other references in fields (`&T`, `&mut T`) are not supported.
  - Without lifetime annotations, a view returned from a function is tied to the function's reference argument: `let w = take(&mut s);` keeps `s` borrowed while `w` is used, even if the view really borrows from what `s` holds.
  - Returning a reference needs exactly one reference parameter, and the result must borrow from it directly (`return &s[i];`; not through a local reborrow such as `let t = s; return &t[0];`). A function may return a view: `fn tail(xs: &[u8], i: u32) -> &[u8] { … return &xs[i..xs.len()]; }`; the caller binds it with `let`, indexes it, takes `.len()` or passes it on (`count(tail(&b, 2))`), and it borrows what the reference argument borrows.
  - Liveness is approximated per statement: a reference is live from its `let` to the last statement of the same block that mentions it; a loop or block statement that mentions it counts entirely. Conflicts are checked per statement, so `x = *r + 1` on the last use of `r = &mut x` is rejected (stricter than Rust, never less strict).
  - Scalar references are read with `*r`; arrays, views and resources are indexed or accessed through the reference directly (`r[i]`, `r.f`).

### Candidate B — parameter modes, no reference types

- No reference types. Parameters take a mode: `let` (default, read-only view), `inout` (exclusive mutable view), `sink` (takes ownership).
- **Only `sink` moves.** Passing a `resource` to a default (`let`) parameter lends it; this overrides the "by-value passing moves" rule of section 3 for B and C.
- Slice parameters: `[T]` may be a parameter type in `let` or `inout` mode; `.len()` gives its length. `[T]` is not allowed anywhere else (no locals, fields or returns). In v0, `T` may not itself be an array (no views of rows).
- For plain (non-`resource`) types, `sink` behaves like `let`.
- Call site marks `inout` arguments with `&`: `fill(&buf)`. No other use of `&`.
- Views cannot be returned or stored. A function returns values only. To give back part of a buffer, give back its position and length (for example through `inout` parameters or a returned `resource struct` holding them).
- Projections: `buf[a..b]` may be passed as an argument (`let` or `inout`); it lives only for the call.
- Rule: within one call, an `inout` argument may not overlap any other argument. (v0 frontend: arguments from the same variable always count as overlapping, even disjoint ranges such as `&a[0..2]` and `a[2..4]`.)
- Long-lived sharing: `Rc<T>` (library type, `heap`), or arrays with index handles. (v0 frontend: `Rc` is not available; use arrays with index handles, or pass the shared value to each call.)

### Candidate C — B plus per-module reference counting

- Everything in B.
- A module (file) may start with `#![memory(rc)]` (v0 frontend: only inside `mod m { #![memory(rc)] … }`, see below). Inside it, `class` types are reference-counted: assignment shares, the last owner drops. Weak references: `Weak<T>`.
- A `#![memory(rc)]` module cannot contain `#[cap(no_heap)]` or `#[cap(gpu)]` functions.
- **Boundary rule:** a function outside an `rc` module may not take, return or store a `class` type. `rc` modules expose only plain, `resource` or built-in types at their boundary.
- Reference counts are **non-atomic** (`add.wrap` on a count slot). Sharing a `class` value across threads is not allowed in v0.
- Modules use `mod m { #![memory(rc)] … }` inside the single file.
- v0 frontend scope:
  - Item names stay global (no `m::f` paths); modules only mark the `rc` boundary.
  - `class` fields are plain values, arrays or other classes. A class object is created only by a literal in a `let`/`var` initializer, an assignment, a field initializer or a `return`; a call returning a class must be bound the same way (temporaries would leak a share).
  - Parameters of class type borrow the caller's share (no count change); `let b = a`, storing into a field and returning take one more share; scope end, reassignment and `return`/`break`/`continue` give shares back; at zero the object's class fields are released and the object is freed.
  - Class arguments hold a share for the duration of the call. `inout` class parameters and class values in `extern` signatures are not allowed (objects are shared; pass the object and change its fields).
  - Assignment order: in `a.b.c = rhs`, the object that receives the write (`a.b`) is chosen before `rhs` runs and is kept alive until the store. If `rhs` replaces `a.b`, the write goes to the replaced object and is not visible through `a.b` afterwards. (Defined and memory-safe; a likely surprise worth measuring in the pilot.)
  - `Weak<T>` is not implemented. Without `Option`, a class field must always hold an object, so cycles cannot be built in v0.

## 7. Lowering notes

- Every bounds-checked index lowers to `bounds.check` + `elem.addr` + `load`/`store`; the frontend may drop a check it can prove redundant (N4).
- `for` lowers to a counted loop (a counter slot, `lt` at the head, the step before the body so `continue` goes to the head; `a..=b` keeps a `bool` "more" slot instead of comparing past the end). Two forms are **guaranteed** to emit no `bounds.check` (RFC-0009 4.4): the elements of a view or array iterated directly, and `xs[i]` inside `for i in a..xs.len()` where `xs` is a local array or view binding and `i` is the loop variable. Every other index keeps its check.
- Moves of plain-old-data lower to copies of SSA values; moves of `resource` values lower to nothing (ownership is static) plus `drop` at the single destruction point.
- A `let`/`inout` parameter of array type lowers to a pointer parameter; a `sink` parameter lowers to a pointer whose object the callee now owns.
- A plain struct lowers like a `resource struct` (IR `struct`, passed by pointer, returned through the caller's slot); a copy is one `copy.bytes`. An enum lowers to an IR `struct` of a `u32` tag (variant index) and then the payload slots of every variant in order (no overlap: IR v0 has no union); `match` loads the tag and compares, outside in. A movable enum's drop is `@drop.E`, which switches on the tag.
- Candidate C's `class` values lower to a heap object with a count slot; increments and decrements are ordinary IR instructions, so the interpreter counts them as visible work (this is exactly what E2/E5 reviewers will measure).
- A `[T]` slice parameter lowers to two IR parameters: `ptr<T, space>` and `u32` length.
- `Box<T>` lowers to `heap.alloc T` with the default allocator (IR allocator operand omitted).
- `/`, `%`, `<<`, `>>` lower to IR `div rem shl shr`; floats and GPU intrinsics lower to the IR's float types and `gpu.*` instructions. (Interpreter support for these follows the GPU host.)

## 8. Not in v0

Generics beyond the built-ins and std collections above, traits, closures, more than one file, text strings, async. The pilot tasks are chosen to fit inside v0.

**Deferred from stage 0:** server constraints S7 (text vs bytes) and S8 (typed query/markup boundaries) need a text type and are tested after v0. Server L1 in stage 0 parses bytes and reports responses through `@net_emit`.
