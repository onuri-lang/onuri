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
- Text literals: `"한글 ok\n"` (type `&str`, section 5). `//` inside one is not a comment.

Keywords: `fn extern global const let var if else while loop for break continue return unsafe critical struct resource as inout sink class mod self Self shared Some None Ok Err enum match async await pub use`. `in` is special only after the `for` variable.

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
- A `global` is `var` state or an `Atomic` cell (`global flag: Atomic<bool> = false;`). A `global` that is neither is an error (`"rule": "immutable_global"`, RFC-0012 4.1, ADR-0012 step 5) whose `"fix"` is the same item as a `const`, ready to paste, with every value unchanged: `global N: u32 = 4;` gives ``write `const N: u32 = 4;` `` (`pub const` for a `pub global`; an unsuffixed float of an `f32` item is written at `f32` width). A type a `const` cannot have (a fixed collection, `Volatile`, a raw pointer) gets the `global var` fix instead (for a `pub` one: a private `global var` with `pub fn` accessors). A float literal that overflows to infinity gives no `"fix"`. An array of `Atomic` is an `Atomic` global.
- **`const` items (RFC-0012 4.1, ADR-0012 step 4).** `const NAME: T = e;` (`pub const` in a package: part of the module interface, which holds the folded value). The type is always written. A const is a value, not a place:
  - **Types.** Integers, floats, `bool`, `&str` (a text literal), arrays of scalars (nested included), `[&str; N]`, plain structs and enums whose fields and payloads are of these (no `&str` inside them). Not: resources, collections, `Option`/`Result` (not in the v0 frontend yet), `Atomic`, raw pointers, references other than `&str`, function pointers (`const F: fn() = …` is an error: no const or global initializer holds a code address), arrays of structs or enums (an array const is typed read-only data of scalars, IR section 2).
  - **Constant expressions.** Literals; other consts, their fields (`C.f`) and elements (`C[i]`, `C.tbl[i]`); arithmetic, bit, comparison and logical operators; `as`; list and repeat literals; struct and enum literals; `if` and `match` over constant parts. No function or method calls, no globals. A scalar part is evaluated by the run-time rules: the frontend lowers it to a small program and runs it on the reference interpreter, so floats fold bit-exactly by the type's width. An operation that would trap (overflow of `+ - *` or a negation, `/ %` by zero, `MIN / -1`, a shift past the width, an `as` that does not fit, an index out of bounds) is a compile error naming the operation (`"operation": "+"`). A `match` over a const is checked like any `match` (patterns, exhaustiveness, arm types) and then evaluated. `-C` is the run-time negation: an error on an unsigned const, an overflow on `MIN`. A cycle between consts is an error that names every const in it (`"cycle": "A, B, C"`).
  - **Lengths and capacities.** A `u32` const may stand where a length is written: `[T; N]`, `[x; N]`, `FixedVec<T, N>`, `FixedMap<K, V, N>`, `Ring<T, N>`, `FixedString<N>`, `#[tasks(N)]`. Any other const there is an error naming its type, and so is a length whose name a local (a parameter included) also has in scope (`"rule": "length_shadowed"`: rename one). Any object, however it is sized, that takes more than 2^31 bytes in full (the targets' 32-bit sizes: nested arrays, struct fields with padding, fixed collections' inline storage, a task pool) is an error (`"rule": "object_too_large"`).
  - **Uses.** A scalar, text, struct or enum const is replaced by its value at each use (`ORIGIN.x` reads the field; `match MODE { … }` binds the value first). An array const of scalars is one typed `rodata` object (IR section 2, aligned to its element type), read like a global array: `OPS[i]`, `&OPS`, `&OPS[a..b]`, `for x in &OPS`, passing it to an array parameter. A view of it is static, like a text literal's, so it may be used after an `await`. Identical array consts are not merged (address identity is not promised either way).
  - **Consts of text.** `[&str; N]` is only the type of a const. It lowers to one byte blob `@NAME.text` plus `@NAME`, a `[u32; 2N]` of offsets and lengths (no load-time relocation, A6), and is read only by index: `NAMES[i]` (bounds-checked) gives a static `&str`. `&NAMES`, `&NAMES[a..b]`, `NAMES.as_ptr()`, `NAMES.len()`, `for s in &NAMES`, `let x = NAMES;`, passing or returning it, and `[&str; N]` anywhere but a const's type (a `let`, a parameter, a field, `["a", "b"]` outside a const) are errors with `"rule": "const_of_views"` and the fix "index it".
  - **Not places.** Assigning to a const or a part of it, `op=` on one and `&mut C` are errors ("a const is a value, not a place"), with a fix that copies it into a `var`. `&N` of a scalar, struct or enum const borrows a temporary copy of its value (RFC-0012 4.5; section 5, "Borrowing a temporary"). A local of a const's name hides the const, as any local hides an item.
- Borrowing a `global var` (`&g`, `&mut g`, `&mut g[a..b]`, `&g[i]`) or passing it to a reference or array parameter is allowed only inside `critical { }` or `unsafe`, so no reference to it outlives the section (E8). Reading or writing one element (`g[i]`, `g[i] = v`) is not a borrow. The v0 frontend applies this to every `global var`, whether a handler shares it or not. If a handler does share the global, the IR checker also rejects a borrow inside `critical`, because the address escapes into a call (IR v0 section 6).
- `mod m { … }` is an inline module (one file still). Used by candidate C.
- Attribute `#[export("sym")]` on a `pub fn` (RFC-0008 9.1): its IR name and image symbol are exactly `sym` (a C identifier), never mangled; the signature uses C-ABI types only (integers, floats, `bool`, raw pointers). `export_addr(f)` (built-in, safe; RFC-0014, interim until RFC-0011) gives the C address of such a function as a `u64`, which a program stores into a foreign callback table (with `Volatile<u64>::at`, until RFC-0011's `#[layout(c)]` structs and function-pointer types exist); `f` must name an `#[export]` function in scope (not a local), and nothing in Onuri can call the address. **C libraries** (`front::compile_library`, IR `c_library`, required by `cg_a64::lower::lower_so`): every extern call, every `Volatile` `read`/`write`, and every pointer-sized result (64-bit integer or raw pointer) of an `#[export]` (`return unsafe { … };`) must be inside `unsafe`, because the C host owns the memory and handles and trusts every value it receives (RFC-0014 §3.2); other programs keep the rules above. File attribute `#![panic(halt)]` / `#![panic(abort)]` comes first in the file and is allowed only in `main.onu`, the file that holds `#[entry]` (one panic strategy per image, RFC-0008 9.4).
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

### Packages and modules (RFC-0008)

```
onuric/                 the package directory; `oir check onuric/`, `front::modules::compile_dir`
  main.onu              `pkg` (a library has `lib.onu` instead; exactly one of the two)
  lexer.onu             `pkg::lexer`
  backend/x64.onu       `pkg::backend::x64`; `backend/` with no `backend.onu` is only a path segment
```

```
#![cap(no_heap)]                         // file attributes first
use pkg::lexer;                          // a module: `lexer::next(&mut l)`, `lexer::Tok::Num(n)`
use pkg::lexer::{Tok, next as lex_next}; // items, optionally renamed
use pkg::backend::x64 as x64;

pub struct Node { kind: u32 }            // `pub`: visible to the whole package
fn helper() { }                          // private to this file
pub fn run() -> u32 { return pkg::backend::x64::emit(1); }   // a full path needs no `use`
```

- A file is a module; the directory tree is the module tree. File and directory names are identifiers. Single-file programs (`front::compile_with`) are unchanged: `pub` is accepted and changes nothing, and `use` is an error there. The build reads only regular `.onu` files under the package directory and never follows a symbolic link; a link that would be a module (a `.onu` file or a directory) is an error.
- Paths are absolute: a `use` starts with `pkg::`; there is no `super`, `self::`, glob or `pub use`. In code, a path starts with an item, an imported name or `pkg`: `m::f(x)`, `m::E::V(p)` (also in patterns), `m::T` in types, `pkg::a::G`. A struct literal names an imported type: `use pkg::a::P;` then `P { … }`.
- Items (`fn`, `struct`, `resource struct`, `enum`, `global`, `const`) are private unless `pub`. Enum variants are as visible as their enum. Using a private item from another module is an error that names its file and asks for `pub`. A `pub` function or global may not name a private type of its module; a `pub` type may contain one (its layout is part of the interface).
- One namespace per module: two items with one name, an import that collides with an item, and an item with the name of a child module are errors. Bare names resolve as: local bindings, items of the module, imports, then built-ins. `pkg` is reserved: it is not an item, inline module or import name. A name that is not in scope but is a `pub` item of another module is reported with the `use` that brings it in. The root module's types are visible to another module only through `use` or a `pkg::` path, even where their layouts reach its check. Names repeat freely across modules.
- `extern fn` is never `pub` and never imported: each file that calls an extern declares it. Every declaration of one extern has the same parameter types and modes, return type, `#[must_use]` and capability; parameter names do not matter. The capability counts however it is written: an extern in a `#![cap(no_heap)]` file is `no_heap`, so a declaration of it in a file without that attribute needs `#[cap(no_heap)]` (the program has one IR declaration per extern, and the capability checker reads it). The error names both files and says which part differs. An extern may not have the name of a function or global of `pkg` (the root module, whose IR names are unmangled) or of an export: that is one symbol, an error naming both files.
- `pub global var` is an error (RFC-0008 9.3): a module offers `pub fn` accessors, a `pub const` or an `Atomic` `pub global`.
- Imports form a DAG; a cycle is an error naming every module and file in it. A module depends on the modules its `use` lines and code paths name (`use pkg::{a, b};` depends on `a` and `b`); a path that names no module or item is "no module" with candidates. Each module is checked against the **interfaces** of the modules it imports: `pub` signatures with capabilities and address spaces, `Result` returns, type layouts, `pub` globals and exports.
- `#![cap(no_heap)]` covers its own file only. A `no_heap` (or `gpu`) function calling another module's function needs the callee's capability in that module's interface; the error names the callee's file and the attribute to add.
- Program-wide: one `#[entry]`, and only in `main.onu` (ADR-0006: an `#[entry]` in any other file, `lib.onu` included, is a `module` error), one handler per `interrupt(N)`, one function per exported symbol, and an exported symbol is no other item's or extern's name. An export may not use a symbol the backends' runtimes define (`front::modules::RESERVED_SYMBOLS`: `_start`, `dec`, `prepend`, and on Thumb `reset`, `fault`, `systick`, `uart_rx`, `wfi`, `timer_start`, `uart_start`, `mul64u`, `mul64s`, `divmod64u`, `divmod64s`), nor the name of a built-in function (`front::lower::BUILTIN_FNS`: `addr_of`, `export_addr`); no root function or extern takes a built-in function's name either, and no root type takes the name of a built-in type (`front::lower::BUILTIN_TYPES`: `Waker`; a submodule's type or a single file's type may). Collision errors give the line in each file.
- Lowering: the whole package is one IR module. Items of `pkg` keep their names (`@main`); the others become `@pkg.a.b.name` (types `pkg.a.b.T`); exports are `@sym`. Modules are lowered in path order. Diagnostics carry `"file"` (relative to the package root) with the line.
- v0 limits: inline `mod m { … }` items still share their file's namespace (candidate C only); struct fields are not yet private to their module; `pub async fn` cannot cross modules; `std` is not split into modules (`use std::…` is an error) and there are no other packages (`--dep`).

## 4. Types

| Syntax | Meaning | Lowers to (IR v0) |
|---|---|---|
| `i8 … u64`, `bool` | | same |
| `f16 bf16 f32 f64` | IEEE 754, no fast-math (G4) | same |
| `be_u16 be_u32 le_u16 le_u32 …` | byte-order integers for wire/register layout (N5) | `be.u16` … |
| `[T; N]` | fixed array | `[T; N]` |
| `Option<T>` | built-in enum (RFC-0004): `Some(x)`, `None`; read with `match` or `if let Some(x) = e { }`; `o.is_some()`, `o.is_none()` test it without consuming it | `u32` tag slot + payload slots |
| `Result<T, E>` | built-in enum (RFC-0004): `Ok(v)`, `Err(e)` | `u32` tag slot + payload slots |
| `()` | unit: the type of a function with no result, and a payload type (`Result<(), E>`) | an empty payload slot |
| `fn(T, U) -> V` | function pointer (rejected under `cap(gpu)`; not in the v0 frontend yet) | `fnptr` |
| `Atomic<T>` | atomic cell (globals and shared data); `T` is a scalar | plain slot, accessed with `atomic.*` |
| `Volatile<T>` | device register | `ptr<volatile T, private>` |
| `*T`, `*shared T`, `*global T` | raw pointer with address space (default `private`), `unsafe` only | `ptr<T, space>` |
| `Box<T>` | heap allocation (needs no `no_heap`; not in the v0 frontend yet) | `heap.alloc` / `heap.free` |
| `&str`, `&CStr` | text view, C-string view (RFC-0006; candidate A) | `ptr<u8>` + `u32` length |
| `Vec<T>`, `Map<K, V>` | std heap collections (RFC-0007), candidate A; heap types (section 5) | IR `struct` + generated functions, `heap.alloc_n` |
| `FixedVec<T, N>`, `FixedMap<K, V, N>`, `Ring<T, N>`, `FixedString<N>` | fixed-capacity collections and text (RFC-0007), no heap | IR `struct` with an inline array |

Candidate-specific types are in section 6. Generic user types are not in v0; `Atomic`, `Volatile`, `Box`, `Option`, `Result`, `Rc`, `Arc`, `Weak` are built-ins, and the RFC-0007 collections are the only generic std types (G-b: monomorphized per instance; user code only instantiates them). `Some`/`None`/`Ok`/`Err` take their type from context (a `let` type, parameter, field or return type): `let x: Option<u32> = None;`, not `let x = None;`.

- **Unit (RFC-0005).** `()` is the unit value, written only as the payload of a variant whose payload type is `()`: `return Ok(());` in a function returning `Result<(), E>`, `Err(())` for `Result<T, ()>`. `()` is also a pattern there (`Ok(()) => { … }`), equivalent to `_`. `f()?;` on a `Result<(), E>` is a statement. v0 has no other unit values: `let u = ();`, `()` as an argument and `()` for another payload type (`Some(())` for `Option<u32>`) are errors; a function without a result returns with `return;`. A struct or resource field and a parameter (`u: ()`, `&()`) cannot have type `()`. A `()` payload takes no memory (a zero-sized slot, also in a task's state).
- **Plain data (RFC-0004 4.3).** An `Option`, `Result` or enum whose payloads are all plain data is itself plain data: copied, never moved, usable as a `Vec` element, a field and a `v[i]` copy. `o.is_some()` / `o.is_none()` read only the tag and give a `bool` that borrows nothing, so they also work on an `Option` of a resource (a name, field, element or `*r`); on a call they need plain data (bind a movable result with `let` first). Other methods on structs and enums are errors that name the way to read them.

## 5. Statements and expressions

```
let x: u32 = 5;          // immutable binding
var buf: [u8; 67] = [0u8; 67];   // array repeat literal
let ops = [0x4000u16, 0x4300, 0x4040];   // array list literal (RFC-0012 4.2)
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
let f: u64 = export_addr(on_resume);       // C address of an #[export] fn, for a C callback table (IR func.addr)
let led = unsafe { Volatile<u32>::at(0x40020014) };
led.write(1);            // volatile.store
flag.load() / flag.store(v)   // atomic, relaxed/system scope in v0
critical { … }           // critical section (E8)
// GPU: intrinsics inside #[cap(gpu)] functions; `shared var` only in a #[handler(kernel)] function
shared var tile: [f32; 256];     // workgroup-shared memory
gpu::local_id(0); gpu::workgroup_id(0); gpu::barrier();
gpu::atomic_add(out[0], v, relaxed, device);   // atomic add, gives the old value
match s {                // must be exhaustive (RFC-0004); arms are `P => e,` (a block arm needs no comma)
    Shape::Dot => { … }
    Shape::Circle(r) => { … }
    Shape::Rect(w, _) => { … }
}
match &mut s { Shape::Circle(r) => { *r = 2; } _ => { } }   // bindings borrow the payloads
if let Some(i) = find(&buf, 9) { … } else { … }             // `match` with one arm and `_`
```

**Errors (RFC-0005, candidate A only).**

- `e?` on `e: Result<T, E1>` in a function returning `Result<U, E2>` gives the `Ok` payload, or returns `Err` early after the same drops as `return`. When `E1` differs from `E2`, `E2` must be an enum with exactly one variant marked `#[from]` whose single payload is `E1` (`enum ParseError { #[from] Lex(LexError), … }`); the error is wrapped in it. No other conversion, no chains. `?` in a function that does not return `Result`, `?` on `Option` (deferred) `?` inside `critical`, and `?` after a move earlier in the same statement (`take(c, f()?)`, which would leak `c` on the early return) are errors; so is `?` after a movable value was moved into an earlier call argument or literal part of the same statement (`take(open(4), f()?)` would leak the `Conn`). The rule covers every diverging expression (section "`if` and `match` as expressions"). v0: the operand is a name, a field or a call.
- **Must use (S4).** A `Result` value, a struct or enum holding one, and the result of a `#[must_use] extern fn` must be used: matched, propagated with `?`, returned, passed, stored, copied to another binding, or discarded with `let _ = e;`. Otherwise the error is `unused_result`: for an expression statement (`f();`), and for a binding that reaches the end of its scope, an early `return`/`break`/`continue`/`?`, or an assignment over it without being used on every path. Writing a place, borrowing it (`&r`, `&mut r`) and reading a part that is not itself must-use (`p.a`) are not uses; matching by reference (`match &r`) is. A by-value `Result` parameter must be used like a `let`. Copying a `#[must_use]` extern result to another binding moves the obligation to it. Assigning over a `Result` part (`p.r = …`) is rejected. v0 approximation (stricter): a use inside a loop body does not count after the loop.
- `#[entry] fn main() -> Result<T, E>` (scalar or unit `T`): `Ok(v)` returns `v`; `Err` traps with code 1 (`trap 1`), which is a non-zero exit under `panic=abort` and the panic path under `panic=halt`. Handlers cannot return `Result`.

**Collections (RFC-0007, candidate A only).** The type comes from context, like `None`: `var v: Vec<u32> = Vec::new();`.

- `Vec<T>` stores its allocator (A1): `Vec::new()`, `Vec::new_in(Heap)` (the allocator set is closed: `Heap`, the default), `Vec::with_capacity(n)`, `Vec::try_with_capacity(n) -> Result<Vec<T>, AllocError>`. Methods: `len`, `capacity`, `push`, `try_push -> Result<(), AllocError>`, `pop -> Option<T>`, `get(i) -> Option<T>` (plain `T`: a copy), `insert(i, x)`, `remove(i) -> T`, `swap_remove(i) -> T`, `swap(i, j)`, `truncate(n)`, `clear`, `reserve(n)`, `try_reserve(n) -> Result<(), AllocError>`, and `v[i]` (bounds-checked). Stage 1 has no `as_slice`/`as_mut_slice` (RFC-0007 section 11). Growth doubles (minimum 4) and shows up as `heap.*` and copy work. A buffer stays below 2^31 bytes; past that, and when allocation fails, the plain form traps (F3) and `try_*` gives `Err(AllocError)` and leaves the collection unchanged (IR `heap.try_alloc_n`).
- `Map<K, V>`: insertion-ordered hash map (dense entries plus an index table at most half full). `Map::new()` / `new_in(Heap)` / `with_capacity(n)` are seeded (SipHash-1-3 keyed by `@rand_seed`); `new_unseeded()` / `with_capacity_unseeded(n)` use seed 0. Methods: `len`, `capacity`, `insert(k, v) -> Option<V>`, `try_insert(k, v) -> Result<Option<V>, AllocError>`, `get(&k) -> Option<V>` (plain `V`), `entry_at(i) -> Option<Entry<K, V>>` (a copy of entry `i` in insertion order; plain `K`, `V`), `contains_key(&k)`, `remove(&k) -> Option<V>` (the last entry moves into the hole; the index is rebuilt, O(len)), `reserve`, `try_reserve`. `K: Key`: integers, `bool`, and plain structs and arrays of them; floats never.
- `FixedVec<T, N>` (inline `[T; N]` plus a `u32` length), `FixedMap<K, V, N>` (a `FixedVec` of entries, searched linearly: at most `N` key comparisons) and `Ring<T, N>` (integer `T`, power-of-two `N`, SPSC). Full is an expected condition: `push`/`insert` return `Result<(), T>` / `Result<Option<V>, Entry<K, V>>`, giving the element back (spelled as the element itself, not a `Full<T>` wrapper). `Ring` has `push(x) -> Result<(), T>`, `pop() -> Option<T>`, `len()`; every access is an `atomic.*`, so an interrupt handler may push into a `global var` ring that main code pops, with no `critical`. A `global` fixed collection starts empty: `global var q: FixedVec<u32, 8> = FixedVec::new();` (integer elements in v0); using a `global var` one is an E8 borrow (inside `critical`), except `q[i]`.
- `FixedString<N>`: at most `N` bytes of UTF-8 text inline (a `FixedVec<u8, N>` layout), no heap. `FixedString::new()`, `push_str(t: &str) -> Result<(), ()>` (`Err` when the text does not fit; nothing is written), `byte_len()`, `capacity()`, `clear()`, `as_str() -> &str` (a shared view: `==`, `chars()`, `as_bytes()`, passing as `&str`). Text only goes in as `&str`, so the content is always valid UTF-8; there is no `len()`, indexing, `as_slice` or `for` over it (RFC-0006 L2, S7). Usable as a `global` (`= FixedString::new()`).
- A collection is a movable value. Dropping one drops its elements in index order (maps: insertion order), then frees its buffer. Methods that change it (`push`, `insert`, `remove`, `pop`, `swap`, `clear`, …) need a `var` or `&mut` and count as writes for the borrow rules (rule A): no `push` while a `for` or a slice borrows it. `for x in &v`, `for x in &mut v` and `for e in &m` (`e.key`, `e.value`; never `&mut m`) iterate the fixed collections of plain data; the element binding follows the view rules. Reading `v[i]` (or `s[i]` of a view) as a value or a `match` scrutinee copies it, so it needs plain data; a movable element (a resource struct, a nested `Vec`) is taken out with `remove`/`pop`/`swap_remove`. A method on a nested collection is called on the place: `vv[i].push(x)`.
- **Stage 1: no views into growable storage (RFC-0007 section 11).** No reference, slice or `for` may point into a `Vec` or `Map` buffer, or into a collection whose elements are not plain data: `v.as_slice()`, `&v[a..b]`, `for x in &v`, `for e in &m`, `&v[i]`, `&mut v[i]` (also as an argument, a `match` scrutinee or a returned reference, through fields and nested indexes) are errors. Walk a `Vec` with `for i in 0..v.len()` and `v[i]`, and a `Map` with `m.entry_at(i)`. An index into a collection reached by a plain path (a name, its fields, `*r`) is evaluated before the collection's buffer is read. When the place already lies in collection storage (`vv[i][j]`, `vv[i].push(x)`, an assignment whose place is computed first), the later index, the method's arguments or the right side must be simple: names, literals, `&x`, `*x`, arithmetic, comparisons, casts, field and element reads, `len()`/`capacity()`/`byte_len()`, struct literals and enum variants of simple parts, and empty-collection constructors (`Vec::new()`, `FixedVec::new()`, …). `clear` and `truncate` drop from the back like repeated `pop`, so a destructor that reaches the same collection sees only the elements not yet dropped.
- **R2.** A `no_heap` or `gpu` function may not name a heap type (`Vec`, `Map`, or a type holding one: a field, a payload, a type argument) anywhere: parameter, local, return or temporary. A `#![cap(no_heap)]` module also may not name `Vec`, `Map` or `Box` in a `struct`, `resource` or `enum` it declares, used or not. The error is `{"error": "capability", "cap": …, "fn": …, "type": "Vec<Token>", "fix": "use `FixedVec<Token, N>`, or take `&[Token]` and pass an array"}`. Heap types cannot be globals.

`match` (candidate A only): patterns are `_`, a name, or a variant with one pattern per payload, nested (`Tree::Pair(Shape::Circle(r), _)`); an arm starts with a variant or `_`; a name is bound at most once per pattern. A non-exhaustive match is an error that names a missing value, and so is an unreachable arm. The scrutinee is a name, a field, an element (`v[i]`, `p.items[k].kind`), `&place`, `&mut place`, a reference name or a call. A plain-data element (or a field inside collection storage) is matched on a copy taken before the arms run, so an arm may change the collection (`push`, `clear`) while its bindings stay valid. A movable value in collection storage is rejected (stage 1 has no `&v[i]`, RFC-0007 section 11): take it out with `let x = v.remove(i);` (or `pop`, `swap_remove`) and `match x`. By value, copyable payloads are copied and a movable scrutinee is consumed: its payloads move into the bindings (dropped at the arm end unless moved on), a `_` arm drops the whole value, and `_` may not stand for a movable payload inside a variant (bind it, or match by reference). Through `&` / `&mut`, bindings are references (`*r`) under section 6 A's rules, live while the arm uses them. A movable value in a field or behind a reference is matched by reference only.

**`if` and `match` as expressions (RFC-0012 4.3, candidate A).**

```
let width = if imm < 8 { 16u32 } else { 32u32 };
let op = match kind { Kind::Add => 0x1800u16, Kind::Mov(r) => { let base = 0x2000u16; base | (r << 8) } };
return match s.get(0..3) { Some(t) => t.byte_len(), None => 0 };
fn sq(x: u32) -> u32 { x * x }          // a function body's tail is its result
```

- **Blocks have values.** A block whose last item is an expression without `;` has that value; a block that ends in `;` or a statement has type `()` (Rust). `{ … }` is also an expression (`let k = { let a = 3u32; a * a };`). The tail of a function body is its result (`return` is still allowed). `;` may be left out after `return`, `break` and `continue` before a `}`.
- **Forms.** `if c { a } else { b }` (with `else if` chains) and `if let P = e { a } else { b }`; `else` is required where a value is needed. A `match` arm is `P => e,` with any expression `e`; the comma after a block arm is optional. As a statement (`if c { f(); }`, `match … { P => { … } }`, `P => f(),` with a unit `f`) nothing changes; an `if`/`match` that is the last item of a block and has a branch value is the block's value. In statement position (and in a unit function's body) an arm or block tail must have type `()`: `P => f(),` with a non-unit `f` is an error (`"rule": "discarded_value"`); write `P => { f(); }` or `let _ = f();`.
- **Positions.** Anywhere an expression is allowed: initializers (`let`/`var`), assignments and `op=`, `return`, arguments (by value, and views to `&[T]`/`&str` parameters), operands, conditions, struct fields (view fields included). A joined struct, enum or resource needs a place to be built in: a `let` (whose type comes from a branch, or from the written type for `Some`/`None`/`Ok`/`Err` branches), a `return`, a by-value argument, a field, or an assignment.
- **Type join.** All branches have one type. A branch that cannot finish (`return`, `break`, `continue`, a branch ending in one of them, `?` on the error path) has no type and joins with anything. A mismatch names both types and both lines (`"rule": "branch_type_mismatch"`). An untyped literal takes its type from the context or from another branch with a type (`if c { 1 } else { n }` has `n`'s type), else it is `i32`. `return`, `break` and `continue` are expressions only as a whole branch (`None => return 0,`); `loop` is not an expression.
- **Ownership.** A movable result is moved out of the branch that made it; values a branch moves from outside follow the join rule (moved in every branch that finishes, or in none). A branch's own bindings are dropped when the branch ends, after its value is taken. **A value scope that gives a view drops no resource:** a block, `if` branch or `match`/`if let` arm whose value holds a view or reference (a view, `&x`, or a struct or resource with a view field) may not reach its end still owning a resource (a binding, a payload the arm consumed, or the value matched by a `_` arm), because its destructor would run after the value is built and could change a `global var` the value views (ADR-0007 principle 2). The error is `"rule": "value_scope_drop"` and names the binding: bind it outside the block, or move it out (pass it on, or call its destructor) before the value. Statement scopes, values without a view or reference (scalars, structs and resources of plain data), and value scopes whose resources are moved out are unchanged.
- **Borrows.** A result that holds a reference or view at any depth (a view, `&x`, `&mut x`, or a resource with a view field) borrows every place any branch's value borrows, and the borrow check treats it as live borrows of all of them (pass 3, F2): changing `b` while `let r = if c { &a[..] } else { &b[..] };` is in use is an error, as for a resource `Scan` built in either branch. A branch that is a reference name (a reference parameter `p` included) borrows what that name borrows: `let m = if c { p } else { &mut y };` keeps `p` borrowed while `m` is in use. A joined view of a `global var` follows the global loan rules as the view itself does (`(if c { G.as_slice() } else { L.as_slice() })[bump()]` is an error when `bump` may change `G`). The end of an `if`/`match`/block value is a scope end, as for the statement forms. If a destructor this function may run changes a `global var`, the value counts as a change to it, so a view of it held across the value, or formed earlier in the same expression, is an error. A branch value may not borrow a binding declared inside its branch (`"rule": "branch_borrow_escapes"`). A view joined from two different text literals is not a literal view (using it after an `await` is the a2 error); one joined from the same literal on every path stays one. A function returning a reference may `return if …`/`return match …` (each branch returns its borrow).
- **Diverging expressions after a move (M1).** An `if`, `match` or block in expression position that may leave the statement (`return`, `?`, or a `break`/`continue` of an enclosing loop, anywhere in its branches) is an error after a name was moved, or a movable value was moved into a call argument or literal, earlier in the same statement (`take(c, if bad { return; } else { 1 })`; `take(open(1), if i == 2 { continue } else { i })`; `"rule": "diverge_after_move"`). Bind the diverging part with `let` first. A movable value an `if`/`match`/block builds in an argument, field or return slot counts as moved into the statement. Moves inside a branch are owned by that branch and dropped on its way out.
- **Values in conditions and scrutinees (M2).** A value made while a condition is evaluated (a movable scrutinee of a `match` in the condition, its bindings) is dropped at the end of its arm, before a branch or loop body runs. A movable scrutinee of a `match` lives through the arm that consumes it. A value made in one branch (or on the right of `&&`/`||`) is dropped only on that path. Every such value is owned by a branch scope, so v0 needs no drop flags; `&e` temporaries follow the same scopes (below).
- `await` is not allowed in a branch of an `if`/`match` expression; `?` is.

**Borrowing a temporary (RFC-0012 4.5, candidate A).**

```
let len = text_len(&make_label(i));    // make_label returns a plain struct
let r = &compute();                    // r lives to the end of its block
out(sum(&[1, 2, 3]) + rd(&N) + bump(&mut open(4)));
```

- **Forms.** `&e` and `&mut e` where `e` is a value, not a place (a call, a literal, an operator, a cast, `?`, a struct, enum or array literal, an `if`/`match`/block value, a `const`), make a hidden temporary that holds the value and borrow it. This applies to an argument for a reference parameter of a function (`&[T]` takes an array literal; a `&u32`-style scalar parameter already takes any `&e` by value, so nothing changes there), to `let r = &e;` and `let r = &mut e;`, to a `match`/`if let` scrutinee, to a `for` iterable and to a branch or block value. `&mut C` of a const is an error (it would change a copy). Elsewhere (`return &e;`, a struct field, `var r = &e;`, built-in method arguments) `&e` of a value is an error, as before.
- **Lifetime (Rust's temporary scopes).** A temporary lives to the end of its statement and is dropped there, latest first. In `let r = &e;` it lives as long as `r` (the only extension). A condition of `if`/`while`, each operand of `&&`/`||`, a branch or arm value and a block's tail are scopes of their own: their temporaries are dropped when that part ends, so a temporary in a part that does not run is never made or dropped and v0 needs no drop flags. A scrutinee's temporaries live to the end of the whole `match`, a `for` iterable's to the end of the loop. Every exit (`return`, `?`, `break`, `continue`) drops the temporaries made so far exactly once; a trap runs no drop.
- **Borrows.** A value that borrows a temporary may not outlive the temporary's scope (`let q = id(&f());` then `q.x` is `"rule": "temporary_escapes"`, which names the temporary; so is `let r = if c { &f() } else { &x };`). A temporary may not hold a view or reference (`&first(&a)`, `&Scan { data: &a, at: 0 }`: `"rule": "temporary_holds_view"`; bind it). A `let` or `return` value whose statement makes a temporary with a destructor may not hold a view or reference (`value_scope_drop`, naming the temporary): the drop runs after the value is built. A temporary of plain data (no destructor) is not affected. `g(&f())` with `f` returning `Result` is `unused_result`, as for a name that is only borrowed; `match &f() { … }` uses it.
- **Order.** The temporary is made before the rest of its statement, and the parts written before it that run code, read a `global var` or may trap are evaluated first, in order (`pair(N, set_n(&open(3)))` reads `N` before `open`). So is an earlier read of a place the temporary changes (`let r = a + peek(&mkm(&mut a));` reads `a` before `mkm`, as Rust); an earlier borrow of such a place (`rd(&b, &mkm(&mut b))`) is `"rule": "temporary_order"`. A place written before a temporary that is indexed (`w[i].push(f(&g()))`) and an `op=` whose target is a `global var`, indexed or reached through a reference are errors with `"rule": "temporary_order"`: bind the temporary with `let` first.
- **Lowering.** One stack slot (task-state field in an `async fn`) per temporary, counted in the E3 bound; no IR change. A program without temporaries lowers exactly as before.
- **Lowering.** The branches lower as the statement forms. A scalar or view result is a parameter of the join block (pointer and length for a view); a struct, enum or resource is built in its destination by every branch. No IR change.

`gpu::atomic_add(place, v, order, scope)` (`cap(gpu)` only) lowers to IR `atomic.rmw add`. `place` is a mutable integer or float place: an element of a `&mut [T]` buffer (`inout` in B and C), a `var` or a `shared var`. `v` has the place's type. Order (`relaxed acquire release acq_rel seq_cst`) and scope (`workgroup device system`) must both be written (G7). It is the only read-modify-write atomic in v0.

Operators: `+ - * / % +% -% *% << >> & | ^ ! == != < <= > >= && ||`. Casts: `x as u32` (zext/sext/trunc by type).

**v0 frontend rules** (the frontend that runs programs today is stricter than the full design):

- Integer types are not inferred across statements. `let`/`var` without a type or suffix is `i32` (`var i = 0;` is `i32`); write `var i = 0u32;`. A literal inside an expression takes the type of the other operand (`n + 1`, `a[2]`).
- Array indexes and `.len()` are `u32`. Both operands of a binary operator, shifts included, must have the same type; convert with `as`.
- Parameters are read-only; copy one into a `var` to change it.
- Arrays are not values: `let b = a;` / `var b = a;` on an array and returning an array are rejected. Pass arrays to parameters instead.
- `.len()` works on local arrays, rows and `[T]` parameters, not on a field (`r.data.len()`); use the array's size.
- A `global`'s initializer is one literal of its type. An array global takes `[literal; N]` (`global var buf: [u8; 8] = [0u8; 8];`) and is used element by element (`buf[i]`), never as a whole value. A list literal is not a global initializer (IR v0 starts a global from one literal); a table that never changes is a `const`.
- **Array list literals (RFC-0012 4.2).** `[e1, …, en]` with `n >= 1` has type `[T; n]`; `[]` is an error ("at least one element"), and a trailing comma is allowed. The written type gives `T`, else the first element with a known type (all untyped literals: `i32`, or `f64` with a fraction). Every element has type `T`; mixed types are an error. Elements are evaluated left to right. A list literal stands where a repeat literal does: a `let`/`var` initializer, a struct field, a `const` (where its elements may be `&str`), and a by-value argument to an array parameter (`sum3([1, 2, 3])`, a new stack array). Elements are plain data: scalars, plain structs, enums and nested arrays. A reference or view element (`[&x]`, `["a", "b"]` outside a const) is `const_of_views`; a resource element is an error (v0 stores no resource in an array). `vec![…]`, `vec![x; n]` and `v.resize(n, x)` are ADR-0012 step 8.
- A slice needs both ends: `a[i..n]`.
- A `var` needs an initializer.
- `for` (RFC-0009) iterates a closed list: integer ranges `a..b` and `a..=b` (both ends the same type; the end is evaluated once; `a..=b` stops at the type's upper limit without overflowing), and, in candidate A, views: `&arr`, `&mut arr`, `&arr[a..b]`, `&mut arr[a..b]` and `&[T]`/`&mut [T]` names. Scalar elements of `&` views are bound by copy, struct and resource elements as a borrowed `&T` (never moved out); elements of `&mut` views bind `&mut T` (`*x += 1`, `p.f = v`) for one iteration. The variable is a name or `_`, a fresh `let` each iteration. Text joins as `s.as_bytes()` (bytes) and `s.chars()` (RFC-0006: one Unicode scalar value per iteration, as a `u32` until `char` exists; scalars, not graphemes); a bare `&str` is not iterable. `&v`/`&mut v` for `Vec`/`FixedVec` and `&m` for `Map`/`FixedMap` join with RFC-0007; anything else is a `not_iterable` error (use `while`).
- A `for` over a view holds its borrow for the whole loop: the body may not change the iterated value (or use it at all, for `&mut`). `for i in 0..v.len()` holds no borrow. The body is a scope dropped at the end of every iteration (and at `continue`): a resource it still owns there may not have a destructor that changes a `global var` the loop views (`"rule": "for_body_drop"`), as a nested block's drops may not. A resource that holds a view of a `global var` lends that view to its destructor when it is dropped, at the end of its scope or wherever it is moved: its destructor may not change that global, and neither may the destructor of a resource bound after it in the same scope, which is dropped first (`"rule": "view_holder_drop"`). In a C library a destructor that calls an extern changes what any export may change (RFC-0014 §4 item 3). Outside a C library an extern call is taken to run no Onuri code: this is main's interim host contract, superseded by the foreign-reaching call rules of RFC-0012 §4.7 (rule B).
- Assignment order (Rust's): in `p = e` and `p op= e`, `e` runs first, then the place `p` (its index expressions and bounds checks) is evaluated once; for `op=` it is then read, combined and written. So `v[0] = g(&mut v)` is safe even when `g` grows `v`: the element's address is taken after the buffer moved. Exception: in candidate C, a place inside a class object is chosen first (section on candidate C, "Assignment order"). Where the place's type cannot be known before lowering it, the place goes first and an `e` that changes a collection the place indexes is rejected. Arguments run left to right, and a later argument may not change (`&mut`, move, mutating method, anywhere inside it) what an earlier argument or the method's receiver lends; nor may an index change the collection it indexes.
- Compound assignment `p op= e` is a statement; overflow and zero division behave exactly as `op`. It is rejected on `Atomic` and `Volatile` (use their methods), and on a `global var` shared with an interrupt handler it is a read and a write (E8).

**Not in the v0 frontend** (write the long form instead): `vec![…]` (step 8; use `Vec::new()` and `push`), byte literals such as `b'G'`, tuples, `loop` as an expression (`break v`), literal and struct patterns, `Box`, `Rc`, function pointers, `#![panic(..)]`, `#[layout(..)]`, `#[handler(event(..))]`, `f16`/`bf16`, byte-order types (`be_u16` …). Functions that may report "nothing" or a failure return `Option<T>` or `Result<T, E>`.


### Text (RFC-0006, candidate A only)

Bytes and text are different types (S7). `&str` is a view of UTF-8 text (pointer and byte length, like `&[u8]`); `&CStr` is a view of bytes that end in exactly one NUL.

```
let s = "let 한글 = 1;";             // &'static str: read-only static data, one copy per distinct literal
fn word(s: &str, a: u32, b: u32) -> &str { return &s[a..b]; }   // byte offsets; traps off a character boundary
s.byte_len(); s.count_scalars();     // no bare `len()` on text (L2)
s.as_bytes()                         // &[u8], read-only; text has no `s[i]`
match s.get(0..3) { Some(t) => { … } None => { … } }    // checked slice: Option<&str>
if s == "fn" { … }                   // byte-exact; `==` between text and bytes is a type error
match text::from_utf8(&buf) { Ok(t) => { … } Err(e) => { e.valid_up_to; e.error_len; } }
let t = unsafe { text::from_utf8_unchecked(&buf) };
text::utf16_to_utf8(&u16s, &mut bytes)    // Result<u32, TranscodeError>, no_heap
text::utf8_to_utf16(s, &mut u16s)         // Result<u32, TranscodeError>
text::from_mutf8(&jni, &mut bytes)        // Modified UTF-8 → UTF-8, Result<u32, TranscodeError>
match CStr::from_bytes_with_nul(&b) { Ok(c) => { c.to_bytes(); } Err(e) => { … } }  // CStrError::{NoNul, InteriorNul(u32)}
```

- Literals: escapes `\n \r \t \\ \" \0`, `\u{…}` (a scalar value: no surrogates, at most `10FFFF`) and `\xNN` up to `\x7F`. Source is UTF-8, so a literal is always valid text.
- `&str` and `&CStr` work as parameters, `let` bindings (`let t: &str = …` must get text), return values (elision as for `&[u8]`; a function with no reference parameter may return text literals only), resource fields and shared `Option`/`Result` payloads. Pass a text literal, `s.as_bytes()` or a stored view `tok.text` without `&`.
- The only safe way from bytes to text is `text::from_utf8`. `&mut str` gives no `&mut [u8]`. `Utf8Error`, `TranscodeError` (`kind: TranscodeErrorKind::{Invalid, DstFull}`, `at`: input offset) and `CStrError` are library types; a program that uses text cannot define these names or `text`. v0 has no safe way to produce a `&mut str` yet.
- An `Option`/`Result` holding a view comes from `text::from_utf8`, `CStr::from_bytes_with_nul`, `s.get(a..b)` or `Some("literal")`. It borrows what its view borrows. It is bound with `let` (not `var`), matched, or passed. It cannot be returned, stored in a field or assigned over in v0. Calling one of these and dropping the result is an error (RFC-0005 S4); `let t = text::from_utf8(&b)?;` binds the view.
- The text functions are v0 source (`interp/src/front/text.onu`), linked into a program that uses text. `for c in s.chars()` gives scalar values as `u32` (section 5); the `char` type and `decode_at` are not in v0 yet. Owned growable `String` and formatting are not in v0 yet; `FixedString<N>` (RFC-0007) is the bounded owned text.

**Async (RFC-0003 candidate a2; candidate A only; the stage-1 slice that server L2 needs):**

- `#[tasks(N)] async fn f(params) { … }` declares a task type and a pool of N slots for it (a static global `@f.tasks`; no heap). Parameters are plain values or owned resources (a task outlives its caller, so it holds no borrow); it returns nothing. `f(…)` is not a value: calling it directly is an error.
- Task operations, written like a path: `f::start(slot, args…)` (`f` must be an `async fn` of the file; any other `x::y` is an enum path) moves the arguments into an empty slot (a slot that holds a task traps: it would leak that task); `f::poll(slot, w: Waker) -> bool` runs the task until an `await` that is not ready (`false`) or to its end (`true`; the task has dropped what it held and the slot is empty); `f::cancel(slot)` destroys the task where it stopped: the owned values live there are dropped once, latest first, and the slot is empty (decision 4); `f::state_bytes() -> u32` is the size of one slot. Polling or cancelling an empty slot, or a slot outside the pool, traps. While a task is being polled or cancelled its slot is marked running, so a `poll`, `cancel` or `start` of that slot from inside the poll (the task itself, a leaf future, a destructor) or from a destructor run by the cancel traps too.
- `Waker` is a built-in plain struct `{ slot: u32, gen: u32 }` (decision 8; the function-pointer part is the task type, implicit while a program has one pool per task type). The executor (ready queue, generations, bounded steps, wakers, timers) is program code: see litmus/server/l2-async.a.onu.
- `await f(args)` is a statement: `let x = await f(…);` or `await f(…);`. `f` is a leaf future: a plain `fn f(w: Waker, …) -> Option<T>` with plain-value parameters and a scalar `T`. It gives `None` until it is ready, after arranging for `w` to be woken, then `Some(v)`. The arguments are evaluated once; each poll calls `f` again. Awaiting another `async fn` is not in this slice.
- a2 rule: a reference that is still used after an `await` is an error (a task never borrows its own state across a suspension; keep bytes in a pool slot and pass its index). The exception is a view of a text literal (RFC-0006): a literal is read-only static data that outlives every task, so `let s = "…";`, a copy of it, `s.as_bytes()`, and slices `&s[a..b]` of these (at any offsets, also run-time ones) may be used after an `await`. The check follows the value, not the name, on the lowered code: a view counts as one of a literal only if its pointer is computed from the literal's address by element and field offsets alone. A view that comes out of a call (even of a function that only returns literals) or that may be a literal on one path and something else on another is rejected like any other reference; bind it again after the `await` (shadowing the name is fine), or keep its length or an index. The task state still holds no pointer: the frontend computes such a view's pointer again after the `await` and keeps only its plain-integer offsets and length in the state (they count in `f::state_bytes()`). `await` is not allowed inside a `match` arm, a `for` body, `critical` or `unsafe`.
- Under `cap(gpu)`, an `async fn`, a `Waker` parameter and a task operation are capability errors (decision 12).
- Lowering: every local of an `async fn` is a field of its state struct `f.state` (field 0 is the state tag: 0 empty, 1 not started, k + 1 suspended at the k-th `await`). `@f.poll` and `@f.cancel` switch on the tag; they carry `cap(nonblocking)` (decision 13).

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
  - References are parameters, `let` bindings (`let r = &x;`, `let r = &mut a[1..3];`, `let r = f(&a);`, `let r = &f();` of a temporary, section 5) and return values. They are not `var`, and cannot be stored in globals or arrays.
  - A `resource struct` field may hold a view: `resource struct Scan { data: &[u8], at: u32 }`, built with `Scan { data: &bytes, at: 0 }` (or `&bytes[a..b]`, `&mut …` for a `&mut [T]` field, a view parameter, or a call returning a view). Use it as `s.data[i]`, `s.data.len()`, `&s.data[a..b]`. The value borrows what its views borrow, for as long as it is used. Such a resource cannot be returned or stored in another resource (that needs lifetime annotations, which v0 does not have). Other references in fields (`&T`, `&mut T`) are not supported. The views stored in one value may not overlap when one of them is `&mut`, also when earlier `let`s hold them: after `let a = &mut arr[..]; let b = &a[0..2];`, `H { a: a, b: b }` is an error (as `H { a: a, b: &a[0..2] }` was). Moving a `&mut` reference name (into a value, another binding, a field or a branch value) is a unique access to what it borrows, so a loan derived from it may not be in use across the move (`"rule": "move_while_borrowed"`, Rust's E0505).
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

Generics beyond the built-ins and std collections above, traits, closures, owned text (`String`, RFC-0007), dependencies on other packages (RFC-0008 section 8). The pilot tasks are chosen to fit inside v0.

**Deferred from stage 0:** S8 (typed query/markup boundaries) needs its own RFC. S7 (text vs bytes) is in the v0 frontend through RFC-0006 (section 5). Server L1 in stage 0 parses bytes and reports responses through `@net_emit`.
