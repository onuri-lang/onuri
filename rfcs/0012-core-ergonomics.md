# RFC-0012: Core ergonomics from stage-2 friction

- **Status:** Decided ([ADR-0012](../docs/adr/0012-core-ergonomics.md), 2026-12-02); not implemented yet (section 11)
- **Author:** core lane (drafted for Lumina)
- **Reviewers:** core domains with veto (Android, embedded, server, AI/GPU; CONSTITUTION 6.3); Web (advisory); security (6.6)
- **Depends on:** RFC-0001 (candidate A, ADR-0003), RFC-0003 (a2), RFC-0004, RFC-0005, RFC-0006, RFC-0007, RFC-0008, RFC-0010; RFC-0011 (draft, PR #87) for the boundary forms it mentions
- **Decides:** ten points of language friction that agents reported while writing real Onuri in stage 2: which of them enter stage 2, their meaning and spelling, their capability rules, what they cost each backend, and how they are tested. Syntax is temporary (CONSTITUTION 4.1); examples use spec/syntax-v0.md.

Citations are at `96c5848` (the `main` this RFC starts from) unless noted. PR #88 is the Thumb-2 encoder in Onuri (`feat/selfhost-thumb2-encoder`); PR #89 is Web's VALUES and litmus (`web/values-litmus`).

## 1. Summary

Two stage-2 programs were written in Onuri by agents: a Thumb-2 encoder and assembler (PR #88, about 1,700 inputs byte-identical to Rust) and the Web L1 and L2 litmus programs (PR #89). Both worked, and neither needed a hack. Both PRs list the same friction: the long forms that the v0 frontend forces (spec/syntax-v0.md@96c5848 §5, "Not in the v0 frontend").

This RFC takes each item and decides it:

| # | Friction | Decision | Spelling |
|---|---|---|---|
| 1 | No `const` | **In** | `const N: u32 = 16;` (Rust) |
| 2 | No list literals, no `Vec` repeat | **In** | `[a, b, c]`, `vec![a, b, c]`, `vec![x; n]` (Rust) |
| 3 | `if`/`match` are not expressions | **In** | `let k = if c { a } else { b };`, `match t { A => 1, B(x) => x }` (Rust) |
| 4 | No tuples | **In** | `(u32, u32)`, `(a, b)`, `t.0`, `let (a, b) = f();` (Rust) |
| 5 | `&f(x)` rejected with a wrong message | **In** | `&f(x)` borrows a temporary (Rust) |
| 6 | No integer built-ins | **In** | `x.count_ones()`, `x.rotate_left(n)`, … (Rust names) |
| 7 | No good home for state between export calls | **In** | `global var v: Vec<T> = Vec::new();`; `Vec` in task state; E8 needs `critical` only for shared globals |
| 8 | `&str` cannot go to an extern | **In** | `s.as_ptr()` with `s.byte_len()` (Rust) |
| 9 | Unused items are not removed | **In** | Guaranteed removal by reachability from roots (RFC-0008 §9.5) |
| 10 | No views into `Vec` sub-ranges | **Out** | Criterion 3c (RFC-0007 §11, ADR-0010 decision 3) |

Every form is the most common spelling in the languages agents know best; most are Rust exactly. The RFC uses **no novelty budget** (section 6). It adds two IR changes (section 5): integer bit operations, and typed read-only arrays. The rest is frontend work.

## 2. Motivation

ADR-0007 principle 1 says "AI agents write it correctly". Principle 3 says a checker that rejects safe code must become precise. Every item below is one of these two.

- **Long forms cost first-try success.** An agent that writes `let k = match t { … };` or `[1, 2, 3]` gets a compile error. It then writes a longer form, which has more places for a bug. In PR #88 the opcode tables became chains of `if`s that assign a `var` (PR #88 body, friction 2). Each chain is a place where one arm can be wrong and still compile.
- **Imprecise checkers reject safe code.** A `global var v: Vec<u32> = Vec::new();` is rejected citing A6, but `Vec::new()` allocates nothing (interp/src/front/lower.rs@96c5848 `global_init`). A `global var` `FixedVec` needs `critical { }` even when no interrupt handler exists (syntax-v0 §3: "The v0 frontend applies this to every `global var`, whether a handler shares it or not"). Web L2 therefore keeps its state in fixed arrays, element by element (PR #89 body, friction 1).
- **Size gates.** ADR-0010 criteria 1d (L1 `.so` ≤ 16 KiB) and 2e (L1 `.wasm` ≤ 8 KiB) cannot be met while the whole text library is linked into a program that uses none of it (PR #89, `unused_text_library_is_linked`; RFC-0010 §3.7).
- **The benchmark.** Stage-2 tasks are multi-file programs of 600+ lines (ADR-0010 decision 5). That is where these long forms pile up.

## 3. Requirements

| Requirement | Source |
|---|---|
| One canonical form per construct; the form agents already write | CONSTITUTION 4.2, 4.3; ADR-0007 principle 1 |
| Safe code that a checker cannot prove safe is allowed by a more precise checker, not by a looser rule | ADR-0007 principle 3 |
| Nothing allocates unless a heap type is named; everything allocating is rejected under `no_heap` and `gpu` | E1, E2, G1, R2 (RFC-0007 §4.4) |
| No work before `entry`, `onCreate` or the first export call | A6, W2, E4 |
| Interrupt-shared state stays checked | E8 |
| No data race and no use-after-free in safe code | S1, RFC-0001 decision 7 |
| Defined integer results at every width, no undefined input | E6 |
| Code not reached is not shipped | RFC-0008 §9.5, W8, ADR-0010 1d and 2e |
| Every backend agrees with the interpreter | CONSTITUTION 5.3 |

## 4. Design

### 4.1 `const` items (friction 1)

```
const MAX_TOKENS: u32 = 4096;
pub const ERR_RANGE: u32 = 3;
const OPS: [u16; 3] = [0x4000, 0x4300, 0x4040];
const ORIGIN: Point = Point { x: 0, y: 0 };
var buf: [u8; MAX_TOKENS] = [0u8; MAX_TOKENS];
```

- **Form.** `const NAME: T = e;` at item level. The type is always written (as in Rust). `pub const` is visible to the package (RFC-0008 visibility) and is part of the module interface.
- **Types.** Integers, floats, `bool`, arrays of these, plain copyable structs, tuples (4.4) and enums of these, `&str` (a text literal). Not: resources, collections, references other than text literals, raw pointers, function pointers (directly or in a field). So no const or global initializer holds a code address: no table that `ir::prune` cannot see, and no load-time relocation (A6). A function-pointer table is built at run time, or waits for RFC-0011 §9 item 11.
- **Constant expressions.** Literals; other `const` items; arithmetic, bit, comparison and logical operators; `as` casts; array list and repeat literals (4.2); struct, tuple and enum literals; the integer built-ins of 4.6; `if` and `match` expressions (4.3) over constant parts. No function calls. Evaluation follows the run-time rules exactly: an operation that would trap (overflow of `+`, division by zero, shift past the width) is a compile error that names the operation. Cycles between consts are errors that name every const in the cycle.
- **Use.** A const is a value, not a place. It has no address of its own: `&N` on a scalar const borrows a temporary (4.5), as in Rust. `&OPS` and `&OPS[a..b]` of an array const of plain scalars are views of read-only static data, like a text literal: `'static`, usable across `await` (the a2 literal rule extends to them).
- **Consts of text (B4).** A const of type `&str` is a text literal and folds like one. A const that holds `&str` anywhere other than as the elements of an array (a struct, tuple or enum field) is an error in stage 2. `[&str; N]` is a type only as the type of a `const` (and of an array or struct field inside a const). Anywhere else, an array element may not be a reference: no `let`, `var`, parameter, field, list literal or `Vec` holds `[&str; N]` or `&str` elements. A const whose elements are `&str` (or hold any reference) is read only by index: `NAMES[i]` rebuilds the `&str` from the blob and the offset table, bounds-checked. `&NAMES`, `&NAMES[a..b]`, `NAMES.as_ptr()`, `for s in &NAMES` and passing `NAMES` to an array parameter are errors (`const_of_views`), with the fix "index it: `for i in 0..N { let s = NAMES[i]; … }`". The stored form is offsets, not views, so no view of the table itself may exist. More generally, a const that holds a reference at any depth is used only as a path ending in an index (`C.names[i]`) or as a read of a plain field (`C.n`). Any whole use (`let`, an argument, `return`, `match`, `&`) is `const_of_views`.
- **Exact folding.** Float operations fold bit-exactly by the run-time rules of the target width (IEEE 754, round-to-nearest-even, no fast-math, G4). A float const used under `gpu` folds by the device target's rules, including its denormal mode: if the device flushes denormals, folding flushes too, so a folded constant equals the device's own run-time result. A length or capacity from a const whose object would not fit the target's 32-bit sizes (`[u64; N]` past 2^31 bytes, `#[tasks(N)]` with too large a state) is a compile error. `&mut CONST` is an error (it would change a copy); `&CONST` is allowed.
- **Array lengths and capacities.** A `u32` const may be used where a length is written: `[u8; N]`, `FixedVec<T, N>`, `FixedString<N>`, `Ring<T, N>`, `#[tasks(N)]`. This is the main reason for consts on embedded.
- **Lowering.** A scalar const is folded into each use. An array, struct or tuple const lowers to one read-only static (IR `rodata`, generalized in section 5), and a use reads it. Address identity of a const is not promised, so identical array consts may be merged (embedded preference: flash). An array or struct const that holds `&str` values lowers to one byte blob plus a table of offsets and lengths, so it needs no load-time relocation (A6, Android). Under `gpu` a const array lowers to the device's constant data, and `&OPS` there has that address space (G2); a host `rodata` pointer is never valid on the device.
- **Immutable globals.** Today an immutable `global x: T = lit;` is how agents wrote constants (PR #88: error kinds are `pub global`; PR #89: codes are immutable globals). With `const`, that form has no remaining purpose and is two ways to do one thing (CONSTITUTION 4.3). A `global` that is neither `var` nor `Atomic<T>` becomes an error with the fix "write `const NAME: T = …;`". The first implementation PR converts every existing source file. `global var`, `Atomic` globals and RFC-0011's UI slots are unchanged.

### 4.2 List literals and `Vec` construction (friction 2)

```
let ops: [u16; 3] = [0x4000, 0x4300, 0x4040];
var seen = vec![false; n];          // Vec<bool> of n copies
let codes = vec![0x10u8, 0x20, 0x30]; // Vec<u8>
```

- **Array list literal** `[e1, …, en]` with `n ≥ 1`: type `[T; n]`. Elements may not be references or views (B4), except inside a `const` initializer. Every element has the same type; the first element with a known type (or the context) gives `T`, as for other literals. It may appear wherever the repeat literal `[x; N]` may: a `let`/`var` initializer, an assignment to a whole array, a `const`, a `global var` initializer (constant elements only), and an argument to an array parameter. Elements are evaluated left to right. A movable element is moved in. `[]` is an error ("an array needs at least one element").
- **`Vec` literals** reuse the two array forms with `vec!` in front, exactly as Rust writes them:
  - `vec![e1, …, en]` (`n ≥ 1`): a `Vec<T>` of these elements in order. Movable elements are moved in.
  - `vec![x; n]`: a `Vec<T>` of `n` copies of `x`. `n` is a `u32` expression evaluated once. When `n` times the element size overflows or passes the buffer limit, it traps (F3); it never wraps. `x` must be copyable (there is no `clone`); a movable `x` is an error that suggests a `for` loop with `push`.
  - `vec![]` is an error with the fix `Vec::new()` (one way to make an empty `Vec`).
  - In `vec![a, f()?]` the elements are evaluated into the new buffer and the length is set only after the last store; on an early exit (`?`, `return`, `break`, `continue`) the elements already written are dropped in reverse order and the buffer is freed (M1). A trap ends the program and runs no drop.
  - Both allocate once, the exact length (`with_capacity` then stores). They trap when allocation fails, like `with_capacity` (F3). There is no `try_` form; write `Vec::try_with_capacity(n)?` and `push` for that.
  - `vec!` is not a general macro facility. It is one built-in literal form, written like Rust's so that agents need no new spelling. `vec` stays a usable identifier; only `vec!` followed by `[` is the literal.
- **`v.resize(n, x)`** (Rust) is added: grow with copies of `x` or truncate to `n`. `x` must be copyable, as for `vec![x; n]`; a movable `x` is an error that suggests a `for` loop with `push` (pass 3, F1: copies of a movable value would be dropped more than once). Growth follows `push`'s rules; truncation drops like `truncate`.
- **Capabilities.** Array literals never allocate and are allowed everywhere. `vec!` names a heap type and is rejected under `no_heap` and `gpu` (R2), with the fix "use an array literal or `FixedVec`".

### 4.3 `if` and `match` as expressions (friction 3)

```
let width = if imm < 8 { 16u32 } else { 32u32 };
let op = match kind {
    Kind::Add => 0x1800u16,
    Kind::Sub => 0x1A00u16,
    Kind::Mov(r) => { let base = 0x2000u16; base | (r << 8) }
};
return match s.get(0..3) { Some(t) => t.byte_len(), None => 0 };
```

`if` and `match` statements exist today (RFC-0004 §4.4; syntax-v0 §5). Only their expression forms are missing; this section adds them and changes no statement.

- **Blocks have values.** A block whose last item is an expression without `;` has that value. A block that ends in `;` or a statement has type `()`. This is Rust's rule.
- **`if c { a } else { b }`** is an expression when both branches have a value. `else` is required in expression position. `else if` chains work as in Rust.
- **`match`.** An arm is `P => e,` where `e` is any expression, a block included. The comma after a block arm is optional (Rust). So `P => { … }` arms, the only form today, keep their meaning: a block ending in a statement has type `()`.
- **Type join.** All branches have the same type. A branch that cannot finish (`return`, `break`, `continue`, a `trap`, `?` on a path that returns) has no type and joins with anything. A mismatch names both types and both lines. An untyped literal takes its type from context or from another branch with a type (`if c { 1 } else { n }` is `n`'s type); with neither, it is `i32` as today. `Some`/`None`/`Ok`/`Err` in branches take their type from the context (a `let` type, a parameter, a return type), as they do today.
- **Positions.** Anywhere an expression is allowed: initializers, assignments, `return`, arguments, operands, struct fields. As a statement (`if c { f(); } else { g(); }`, `match … { }`) nothing changes.
- **Ownership.** A movable result is moved out of the branch that produced it. Values that a branch moves from outside follow the existing join rule (moved in all branches that finish, or in none). A result that holds a reference or view **at any depth** (a view itself, or a struct such as `Scan { data: &str, at: u32 }`) carries its borrows: it borrows from every place that any branch's value borrows from, and the borrow check treats it as live borrows of all of them (pass 3, F2). This is sound and simple; it is stricter than Rust only where branches borrow different places.
- **Must-use.** A `Result` value from a branch must be used like any other (S4).
- **Literal views and `await`.** A view joined from two different text literals or consts (`if c { "on" } else { &OPS_TXT[..] }`) is not a literal view under the a2 rule (syntax-v0 §5): the task state keeps only offsets, so it could not recover which object the view was in. Using it after an `await` is the ordinary a2 error. A view joined from the same literal on every path stays a literal view.
- **Diverging expressions after a move (M1).** syntax-v0 §5 rejects `?` after a move earlier in the same statement (`take(c, f()?)`), because the early exit would leak `c`. The rule extends to every diverging expression in expression position: `return`, `break`, `continue`, `?`, and an `if`/`match` branch that ends in one of them (`take(c, if bad { return; } else { 1 })` is an error). Bind the diverging part with `let` first.
- **Partly built aggregates (M1).** A tuple literal, array list literal or `vec!` whose later element diverges owns the elements already evaluated: they are dropped in reverse order on that exit, each once, and nothing is leaked. Elements moved in from names are moved at the point their element is evaluated. So `(r1, f()?)` drops `r1` when `f()?` returns early.
- **Async and sections.** `await` stays a statement and is not allowed inside a branch of an expression `if`/`match` (as today for `match` arms). `?` is allowed.
- **Lowering.** A result slot (or a block parameter for a scalar) and the same branches as the statement form. No IR change.

Literal and or-patterns (`0 => …`, `1 | 2 => …`) are still RFC-0004 open question 2. They are not in this RFC: list literals and `const` arrays already replace the opcode-table chains of PR #88.

### 4.4 Tuples (friction 3 of PR #88)

```
fn b_t4(off: i32) -> (u16, u16) { return (hi, lo); }
let (hw1, hw2) = b_t4(off);
let pair = b_t4(off); emit(pair.0); emit(pair.1);
var m: Map<(u32, u32), u32> = Map::new();
match (a, b) { (Some(x), Some(y)) => x + y, _ => 0 }
```

- **Types** `(T1, …, Tn)` with `n ≥ 2`. In stage 2 an element never holds a reference or a view, at any depth (`(&mut x, 0)` and `(scan, 1)` with a `Scan` holding `&str` are errors): a copyable tuple would otherwise copy a `&mut` (soundness review, finding 6). Return the values, or a struct with a view field under syntax-v0 §6. `()` is the existing unit type. A one-element tuple `(T,)` is an error ("use the value"): it has no use that a plain value lacks.
- **Values** `(e1, …, en)`, elements evaluated left to right. A tuple is a plain struct with fields `.0`, `.1`, …: copyable when every element is copyable, movable otherwise, with RFC-0004 §4.1's rules for both.
- **Destructuring** `let (a, b) = e;` and `var (a, b) = e;` with names and `_`, nested (`let ((a, b), c) = …`). This is the only irrefutable pattern form added. A movable tuple moves its elements into the names; `_` follows RFC-0004's rule (it may not stand for a movable element).
- **Patterns in `match`.** A tuple pattern `(P1, …, Pn)` nests like a variant's payloads. Exhaustiveness treats a tuple as a type with one constructor (Maranget 2007 handles this directly).
- **Map keys.** A tuple of `Key` types is a `Key` (RFC-0007 `Key` already covers plain structs of keys).
- **Not boundary types.** Tuples never cross an `extern`, an `#[export]` or an RFC-0011 import. Their layout is not fixed, so they are also not allowed as kernel parameters or as element types of buffers shared between host and device (G5). A `#[layout(c)]` struct does all of that.
- **Lowering.** An anonymous IR `struct` per tuple type (`tuple.u16.u16`), returned through the caller's slot like a struct. No IR change.

### 4.5 Borrowing a temporary: `&f(x)` (friction 4 of PR #88)

```
let len = text_len(&make_label(i));    // make_label returns a plain struct
let r = &compute();                    // r lives to the end of its block
```

- **Rule.** `&e` where `e` is a value, not a place (a call, a literal, an operator, a struct literal, a `const`), and `&mut e` for the same forms except a `const` (§4.1), make a hidden temporary that holds the value and borrow it. This is Rust's rule.
- **No temporaries of view-holding values in stage 2 (pass 3, F2).** `&e` and `&mut e` are errors when the type of `e` holds a reference or view at any depth (`&f_view(&FS)`, `&Scan { … }`): the temporary is never named, so per-statement liveness by name could lose its borrows. Bind it: `let s = f_view(&FS); … &s`. The IR borrow check (criterion 3c, RFC-0013) may lift this by tracking the temporary's loans.
- **Lifetime.** The temporary lives to the end of the enclosing statement. In `let r = &e;` and `let r = &mut e;` it lives as long as `r`'s scope (Rust's temporary lifetime extension, its simplest case only). In every other position the temporary dies at the end of the statement, and a reference to it used later is an error that names the temporary. So `let r = if c { &f() } else { &x }; use(r);` and `let (a, b) = (&f(), &g()); use(a);` are both errors (the second is accepted by Rust; Onuri is stricter, never looser). A hidden temporary is in the `private` address space (G2). A movable temporary is dropped at that point, latest first, like a named binding.
- **Conditions and scrutinees (M2, Rust's rules).** A temporary made in the condition of an `if` or `while` dies when the condition has been evaluated, before a branch or the body runs. A temporary made in the scrutinee of a `match` or `if let` lives until the end of the whole `match`, so bindings that borrow it stay valid in every arm.
- **Conditional temporaries (M2).** A temporary made in a part that may not run (the right side of `&&` or `||`, one branch of an `if`/`match` expression) is dropped at its normal point only if it was made. The frontend keeps a drop flag (a `bool` stack slot) for it. A temporary made on every path needs no flag.
- **Must-use.** A must-use temporary (`&f()` where `f` returns `Result`) is used only if something matches or propagates it. `match &f() { … }` uses it. `g(&f())` does not: it is `unused_result`, as for a named binding that is only borrowed (S4).
- **Messages.** The message "pass a resource by its name or field" (lower.rs@96c5848 line 1662) is replaced. When a by-reference argument still cannot be formed, the error says what the expression is ("`f(x)` is a call that returns `Header`, a plain value") and the fix (`let h = f(x);` then `&h`). A conformance test pins each message.
- **Lowering.** One `stack.alloc` per temporary, counted in the E3 bound. No IR change.

### 4.6 Integer built-ins (friction 5 of PR #88)

Methods on every integer type, named and typed as in Rust:

| Method | Result | Meaning |
|---|---|---|
| `x.count_ones()`, `x.count_zeros()` | `u32` | set (clear) bits |
| `x.leading_zeros()`, `x.trailing_zeros()` | `u32` | zero bits above the highest (below the lowest) set bit; the width for `0` |
| `x.leading_ones()`, `x.trailing_ones()` | `u32` | the same for one bits |
| `x.rotate_left(n)`, `x.rotate_right(n)` | `T` | `n: u32`, taken modulo the width (Rust); never traps |
| `x.swap_bytes()`, `x.reverse_bits()` | `T` | byte order reversed; bit order reversed |
| `x.is_power_of_two()` | `bool` | unsigned types only |
| `x.min(y)`, `x.max(y)` | `T` | |
| `x.abs()` | `T` | signed types only; `MIN.abs()` follows `-` (traps; write `0 -% x` for a wrapping negation, E6) |
| `x.checked_add(y)`, `checked_sub`, `checked_mul`, `checked_div`, `checked_rem` | `Option<T>` | `None` if and only if the exact result is outside `T` or the divisor is 0 (so `MIN.checked_div(-1)` and `MIN.checked_mul(-1)` are `None`) |
| `x.to_be()`, `x.to_le()`, `T::from_be(x)`, `T::from_le(x)` | `T` | for wire formats until byte-order types (N5) exist |

- Every result is defined for every input, at every width (E6). There is no undefined `clz(0)`.
- **Operand width (M3).** Each operation is defined at the operand's own type width, never at a register's width. `(-1i8).count_ones()` is 8; `(-1i8).leading_zeros()` is 0; `0x81u8.rotate_left(1)` is `0x03`; `1u16.swap_bytes()` is `0x0100`. A signed operand is taken as its two's-complement bits. A backend that keeps a narrow value in a wider register normalizes it first (masks or extends it to the type's bits) and normalizes the result back to the type (sign-extends a signed result), so no bit of the register outside the type reaches the result.
- All are allowed under `no_heap` and `gpu`. All are constant expressions (4.1).
- The set is closed. It is the Rust set minus the forms that need generics or traits (`overflowing_*` returns a tuple and is left for later).
- **Lowering.** New IR operations (section 5): `popcnt`, `clz`, `ctz`, `bswap`, `bitrev`, `rotl`, `rotr`. The rest are frontend compositions (`count_zeros` is `popcnt` of `not`; `min` is a compare and select; `checked_*` uses the existing trap-free compare forms). `to_be`/`from_be` are `bswap` on the little-endian targets that exist (x86-64, Thumb, A64, wasm32) and nothing on a big-endian one.

### 4.7 State between calls (friction 7)

Three changes give persistent state a good home. Together they make one rule: a program's long-lived state lives in a `global var` of any non-resource type, and needs `critical` only when an interrupt handler shares it.

#### 4.7.1 Heap collections in `global var`

```
global var BLOCKS: Vec<Block> = Vec::new();
global var INDEX: Map<u32, u32> = Map::new();

#[export("on_input")]
pub fn on_input(node: i32) { BLOCKS.clear(); … BLOCKS.push(b); }
```

- **Allowed where the heap is allowed.** A `global var` may be a `Vec<T>` or `Map<K, V>` (and a struct, tuple or enum holding one). The only initializer is the empty constructor: `Vec::new()`, `Map::new()`, `Map::new_unseeded()`.
- **Const-evaluated, no load-time work (A6, Android condition).** The initializer is evaluated by the compiler to static zero data. It allocates nothing and calls nothing (below). No constructor, `DT_INIT_ARRAY` entry, Wasm start function or lazy-init check is emitted for it, so nothing runs before `entry`, `onCreate` or the first export call (A6, W2, E4). Any other initializer is a compile error.
- **No moves out of a global (B1).** A `global var` place (the global, a field, an element, a payload) is never moved from. Each of these is the error `move_out_of_global`: `let x = G;`, `f(G)` to a by-value parameter, `x = G;`, `let (a, b) = G;`, `match G { … }` by value, `vec![G]`, `(G, 1)`, `f::start(slot, G)`. A copyable value is copied, as today; the rule is about movable values (a `Vec`, a `Map`, a struct holding one). The fix names the right form:
  - `G.clear()`, or assign a new value (`G = Vec::new();`; the old value is dropped in place; where the old value owns resources, as a global `FixedVec` of resources does, the assignment is a borrow of `G` across their destructors under rule B, so a destructor that uses `G` makes it the error `global_reentrant_drop`: #187, ADR-0040);
  - `match &mut G { … }` to work on it in place;
  - `mem::take(&mut G)`, which returns the value and leaves the type's empty value behind, for `Vec`, `Map`, `FixedVec`, `FixedMap`, `FixedString`, `Ring` and `Option` (a closed list: no traits);
  - `mem::replace(&mut G, v)`, which returns the old value and stores `v`, for any movable type.
  `mem::take` and `mem::replace` are new std functions (Rust's names). They work on any place, not only globals. In stage 2 they are errors on a type that holds a reference or view at any depth (pass 3, F2): their result would lose what the old value borrowed. `mem::take` of a `Map` keeps the place's `unseeded` flag in the empty value it leaves. Their `&mut G` argument is a borrow of `G` for the call, under rule B.
- **Elements** are plain data or collections of plain data, not resources or values holding one. Globals hold no resources (syntax-v0 §3), apart from RFC-0011's `ui_thread` UI slots, which are unchanged.
- **Capabilities.** A function that names such a global names a heap type, so R2 rejects it under `no_heap` and `gpu`, with the same message and fix. A `#![cap(no_heap)]` module cannot declare one. cg-thumb already rejects every `heap.*` instruction, so it never reaches an embedded image.
- **Interrupt context.** A heap-collection global touched from interrupt context is an error (`heap_global_in_interrupt`): the allocator is not interrupt-safe, and `critical` around a growth would be an unbounded pause (E5). This is already implied by R2 for `no_heap` handlers; the rule covers a handler without the attribute.
- **`Map::new()` does not read the seed.** Today `Map::new()` calls `@rand_seed` at construction (colls.rs@96c5848, `Kind::Map` arm). It changes for every `Map`, global or local: the seed is read when the index table is first allocated. An empty map has no entries to hash, so this changes no result (W7 holds: the seed never reaches the output, which is in insertion order). `Map::new_unseeded()` is also evaluated at compile time: its static data is zero except an `unseeded` flag, so it too needs no load-time work. A seeded map's flag is 0 and its seed is read at first allocation; an unseeded map never reads it.
- **Never dropped.** A global is never dropped, as in Rust. Its buffer is reclaimed with the program: process exit (native), instance discard (Wasm), process end (Android; an app's `.so` is not unloaded in practice). Because elements cannot be resources, no destructor is skipped, so the difference is not observable. There is no exit-time work (A6, E5). A program that wants the memory back earlier calls `clear()` or assigns `Vec::new()`.
  - On Android a `global var` outlives an Activity: after destroy and a new create in the same process, the old state is still there. Android L1 gets a variant that tests this (destroy, create, check the state the program chose to keep or reset).
  - The interpreter reports heap slots that a global still holds at the end of a run as `heap_held_by_globals`, separately from leaks. W6's check ("0 live heap slots after every event", PR #89) becomes "0 live heap slots not held by a global": W6 already allows memory "the program keeps on purpose".
- **Lowering.** IR `global @BLOCKS: Vec<Block> = 0`. IR v0's literal fills every scalar field; this RFC adds that a pointer field starts unset: uninitialized in the interpreter, zero bits in native images (section 5). The generated methods already never read the buffer pointer while the capacity is 0 (`Vec::new()` stores only the length and capacity, colls.rs@96c5848).

#### 4.7.2 Heap collections in async task state

- An `async fn` that is not `no_heap` may hold `Vec` and `Map` values across `await`, like any other owned value. They live in its task slot (a static global, RFC-0003); `f::state_bytes()` counts the collection's header, not its buffer.
- `f::cancel(slot)` drops them like every other live owned value (S3). Normal completion drops them at scope end.
- **Task pools are globals (B5).** `f::start`, `f::poll` and `f::cancel` touch the pool global `@f.tasks` for rule S, as any other access does. If the any-thread context reaches one of them, the pool is shared with no lock, and the error is `global_thread_shared` with the fix "make the pool's operations `#[cap(ui_thread)]`: the executor runs on the UI thread; a background thread posts its result there". This is RFC-0011 §4.8's rule ("task pools only on the UI thread when such entries exist"), stated in RFC-0012's terms.
- This was rejected only because task pools are globals and heap types could not be globals. 4.7.1 removes that reason.

#### 4.7.3 E8: `critical` only for shared globals

Today the frontend asks for `critical { }` around every borrow of every `global var` (syntax-v0 §3). The IR checker is already precise: it applies E8 only "when any `handler(interrupt(n))` exists", to globals reached from both contexts (spec/ir-v0.md@96c5848 §6). The frontend rule is replaced by a precise one, checked on the whole program (code generation is whole-program, RFC-0008 U3).

**Call edges.** Reachability, here and in rule B, follows every edge on which code can run, not only written calls (soundness review, finding 1):
- direct calls; an indirect call reaches every address-taken function whose type can coerce to the pointer's type, `no_heap` and other capability variants included (RFC-0011 §4.2);
- **implicit drops**: a `drop` at scope end, at `return`/`break`/`continue`/`?`, at the end of a temporary's statement (§4.5), at an assignment over a place whose old value needs a drop, and the drop glue of a type, which reaches its destructor;
- **drops inside generated methods**: a generated collection method is a function like any other, with call edges to the element type's drop glue wherever it drops (`clear`, `truncate`, `resize`, `pop`/`remove` results dropped, assignment over a value, the collection's own drop). For elements with a user destructor, those edges reach user code, and rule B checks them;
- **task operations**: `f::start`, `f::poll` and `f::cancel` reach the body of `f` and the drop glue of its state.

**Contexts.** Every function belongs to the contexts it is reachable from over these edges:

| Context | Roots | Concurrency |
|---|---|---|
| main | `#[entry]`; `#[handler(event(..))]`; an `#[export]` only when it is `#[cap(ui_thread)]` or the target declares one thread (Wasm, W10); NativeActivity callbacks (UI thread only, declared `ui_thread`) | one at a time, on one thread |
| interrupt *n* | `#[handler(interrupt(n))]`, one context per *n* | preempts main and lower priorities |
| any thread | every `#[export]` that is not main by the row above (B2: a C or JNI export on a native target can be called from any thread, RFC-0011 §4.8 "Concurrent entries"); a `#[jni_on_load]` function; on native targets, every address-taken function, whether or not its address is seen to reach foreign code (RFC-0011 §4.8: "handed to foreign code" means every address-taken function; on Wasm such a function is `ui_thread`, RFC-0011 N11) (a `pthread_create` start routine, a callback a C library may call from its own thread), unless it is `#[cap(ui_thread)]`; any root that a runtime may run on more than one OS thread (tasks of a multi-threaded scheduler, a glue-style `android_main` on its own thread) | may run on several threads at once |
| kernel | `#[handler(kernel)]` | many lanes at once |

**Foreign callbacks are roots.** Every address-taken function (the any-thread row) is a root: of the main context if it is `#[cap(ui_thread)]` (a NativeActivity callback in `ANativeActivityCallbacks`, a `ui_thread` comparator passed to C, RFC-0011's JS callback trampoline), of the any-thread context otherwise; a root for guard placement (below); and a root for §4.9.

A runtime may not run main-context roots in parallel. A scheduler that spreads tasks over several threads (for S2) puts those roots in the any-thread context.

**Kernel context (G1, G6, G7).** Functions reachable from a kernel root, or under `gpu`, may not name any global, `Atomic` globals included (error `global_in_kernel`), until device-scoped atomics exist. Device data moves only through kernel parameters and explicit transfers. Device-scoped atomic globals may come in a later RFC.

**Whole-program, never per module (embedded condition).** Contexts and rule S are computed on the whole program after every module is lowered (RFC-0008 U3). A module never decides on its own that a global is unshared: a module without handlers can still be linked with one that has them. The only other source of "no interrupts" is a target that declares it (Wasm without threads, W10); it gives the same answer as the whole-program computation, since such a target rejects `#[handler(interrupt(..))]`.

**Rule S (sharing).** A `global var` is **shared** when functions of two different contexts touch it, or when any function of the any-thread context touches it.
- A shared global keeps today's rule exactly: every access is atomic or inside `critical`, and its address never escapes a function or a section (IR v0 §6, E8).
- A shared global touched from the any-thread context must be `Atomic<T>`. `critical` masks interrupts; it is not a lock between threads. The error `global_thread_shared` gives the fixes: make the export `#[cap(ui_thread)]`, use `Atomic<T>`, or keep the state in task slots.
- A global that is not shared needs no `critical` for any access, borrows included, subject to rule B.

When any interrupt handler is present, E8 keeps failing exactly as today for every global it shares with another context; the conformance test of embedded L1's unprotected variant stays and must still fail. So a program with no interrupt handler and no any-thread export (every stage-2 Web and NativeActivity program, every server and compiler program) never needs `critical`. Embedded L1 and L2, which have handlers, are unchanged.

**Rule A applies to globals (pass 3, M-c).** A `global var` place is a place like a local for candidate A's rule A (syntax-v0 §6): in one function, while a `&mut` to it is live it is not used, and while a `&` to it is live it is not changed (`match &mut S { Some(v) => { S = None; v.push(1); } }` is an error). Rule B adds the calls that rule A cannot see.

**Rule B (no hidden alias).** A reference to a non-shared `global var`, or into it (`&G`, `&mut G`, `&G.f`, `&mut G[a..b]`, passing it by reference, a `for` over it), must not be live across a call that can touch `G`:
- a direct call to a function whose reachable set touches `G`: error `global_borrow_call`, naming the call, the global and the borrow's line, with the fix "pass the reference on (`render(&mut G)`, when `render`'s reachable set does not touch `G` by name), or end the borrow before the call";
- an indirect call, through the same reachable set;
- an implicit drop or a task operation (the edges above), through the reachable set of the destructor or task body; the error names the dropped value;
- a **foreign-reaching call** (B3): an import; a call through a function pointer that can come from foreign data (an `unsafe fn` value, a pointer read from foreign memory, a `JNIEnv` table entry, any `call_indirect` whose target set is not closed in Onuri); every `std::jni` and `std::js` call; and a call to a function whose reachable set contains one of these (a callee that calls an import while the caller's borrow is live, including `jni::with_local_frame(env, n, obj, &mut G, visit)`). Foreign code may re-enter the program during such a call. If `G` is touched by any **enterable root** (an export, a foreign callback, an address-taken function), the borrow is a compile error `foreign_call_under_global_borrow`, as RFC-0011 N9 names it. The one exception is a **deferring root** (below): it runs no user code when entered during another entry, so it does not count. A function that is also exported or address-taken is never a deferring root, and a guarded root's check is in its own prologue, not only in the queue wrapper.
  - **Runtime imports that cannot re-enter** are not foreign-reaching: `@rand_seed`, the allocator, and the other imports the Onuri runtime itself defines and lists per backend (they call no program code). A user `extern fn` is always foreign-reaching.

**Consistency with RFC-0011 N9 (B3).** RFC-0011 N9 says: while a borrow of a `global` is live, a call that can reach foreign code is an error; an implicit drop counts as a call; and on hosted targets a global is borrowed only inside `unsafe`. RFC-0012 keeps the first two parts unchanged and counts at least the same calls (imports, `std::jni`/`std::js`, pointer calls from foreign data, implicit drops), so it is never weaker. It **supersedes** only the last part: rules S and B make a safe borrow of a non-shared global sound, so `unsafe` is no longer needed for it (ADR-0007 principle 3). RFC-0011's `thread_shared_global` and RFC-0012's `global_thread_shared` are one error; the implementation uses RFC-0011's name.

**Deferring roots and the entry guard.**
- On Wasm, every `#[handler(event(..))]` root is entered through **generated Wasm code** (M5): if another entry is active, it appends the event to a queue and returns at once, running no user code. At enqueue, the event's JS values are copied from the scoped table into the **owned** table (RFC-0011 §4.6); the queue in linear memory holds those owned slot numbers, never scoped ones, so no slot is nulled or reused under it (pass 3, F3). An owned slot is freed after its event is delivered, or when the event is dropped because its listener is gone. The queue has a fixed capacity; overflow traps with `event_queue_full`. At delivery the generated code opens a scoped mark, copies each owned slot of the event into a new scoped slot, calls the handler with those, then frees the owned slots and closes the mark; a handler only ever sees scoped slots (RFC-0011 §4.6). Every Wasm entry (`#[entry]`, an export, a trampoline, an event root) marks the program active; the outermost entry, of whatever kind, delivers the queue before it returns, in arrival order and until the queue is empty, including events queued during delivery. Each event is delivered only if its listener is still live (its node not removed, the listener not removed). A handler that fires its own event on every delivery keeps the outermost entry delivering forever, as any loop would; this is a liveness limit, documented, not a safety one. The shim only forwards calls; the queue is not JS, so the shim stays within ADR-0011 decision 6 and RFC-0011 §9 item 12.
- **Known Web limit (W-limitation, reported to the Web lane).** A queued event is delivered after the JS dispatch has finished, so `preventDefault()` and `stopPropagation()` cannot apply to it. A listener that needs them must not be reached while another export runs. This is recorded as a limitation of W1, not a hidden behavior.
- **The precise entry guard** is a backstop for entries the compiler cannot see (a symbol found by `dlsym`, a pointer forged in `unsafe`). The program has one guard word, zero-initialized, with no init step (A6, W2). It is set only around a foreign-reaching call that is made while a borrow of a non-shared global is live (possible only through deferring roots), and cleared after it. Every root that touches such a global checks it on entry, `#[entry]` included, and traps with `reentrant_entry` naming the global. Roots that touch no such global have no check; a program with no such borrow (Web L1) has no guard code at all. The compiler reports each guarded root as a note.

**Global borrows stay local.** A reference to or into a non-shared `global var` may not be returned, stored in a struct, tuple, collection or task state, or be live across `await` (another entry can run during the suspension). The error is `global_borrow_escapes`. Shared globals keep IR v0 §6's rule that their address never escapes a function or a section. So rule B, which checks calls within one function, sees every live borrow of a global.

**A trap ends the instance.** The guard word and the event queue are not reset after a trap. The host makes no further export call: the shim reports the trap and drops the instance; on Android the process ends (RFC-0005 K1). A later event can therefore never see a stale guard.

**Accesses to a global collection are borrows for their whole statement part** (soundness review, finding 4). In `G[i] = e`, `G[i] op= e`, `G[i].f = e` and a method call `G.m(args)`, the global is borrowed from the first evaluation in that access (the receiver or the index) to the store or the method's return. Every call in the index, the arguments or the right side is checked by rule B. So `G[i] = grow();` and `G.push(f());`, where `grow` or `f` touches `G`, are `global_borrow_call` errors with the fix "bind the value first: `let x = f(); G.push(x);`". **Evaluation order is the same as for locals (M4).** The right side runs first, then the place (syntax-v0 §5, Rust's order); arguments run left to right before the method's body reads the buffer. The borrow span is a **checking span only** (like Rust's two-phase borrows): it decides which calls rule B checks, and the compiler never hoists an address computation to its start. A read-only method of the same global inside the access is not a rule-B call. The list is closed: `len`, `capacity`, `byte_len`, `is_empty`, `contains_key`, `get` (which returns a copy), and a `G[j]` read of plain data. It excludes every method that returns a view (`as_str`, `as_slice`, `chars`) or may allocate, so `G.push(G.len())`, `G[G.len() - 1] = x` and `M.insert(k, M.len())` are accepted, as in Rust. A method that changes `G` there (`G[i] = G.pop()`) stays an error. Rejecting `G.push(f())` is conservative: with this order it is safe today. It is kept because, once criterion 3c brings views back, a callee that changes `G` by name is the case the borrow check must see; the IR borrow check may relax it (§9 item 4).

Generated methods do run drop glue (above). For a **global** collection that glue reaches no user function and no import (only the allocator), because a global's elements hold no resource (4.7.1); this is a consequence of the call-edge rule, not an exception to it. Their only implicit edges are drops of plain data and nested collections, which run no user code. A local collection of resources is different: its `clear` runs user destructors, which are edges above.

Why rule B: rule A of candidate A says a place is not changed while a `&` to it is live, and is not used while a `&mut` to it is live (syntax-v0 §6). For a local, the borrow check sees every use. For a global, a callee can use it by name, out of sight. Rule B closes exactly that gap. It is needed for memory safety once criterion 3c brings views into `Vec` buffers back: a view into `G`'s buffer, then a callee's `G.push`, would dangle. In stage 2 before 3c, no such view exists (RFC-0007 §11), so rule B there protects the `&mut` exclusivity that the language promises (and that a later optimizer may rely on).

The entry guard is the same trade that Rust programs make on the Web with `thread_local!` and `RefCell` ("already borrowed" panics on re-entry), but placed by the compiler only where it is needed.

**`pub global var`** stays forbidden (RFC-0008 §9.3, S1). A module offers `pub fn` accessors, as today.

**Implementation.** The frontend lowers the whole package before it checks contexts, so the error has the source line. It records each global borrow with the calls made while it is live (the syntactic liveness of syntax-v0 §6, per statement), then checks them against the call graph. When criterion 3c moves the borrow check to IR, rule B moves with it. RFC-0013 (borrow check over IR, PR #94) will compute rule B's live borrows, and so the guard set, from its loans. That is a **refinement** of this rule, not a change: rule B is defined as "no live loan of a non-shared global across a call whose reachable set (over the call edges above) touches it, or across a foreign-reaching call", and only the liveness of a loan becomes more precise (per instruction instead of per statement). A refinement may accept more programs only where a loan is shown dead; it never drops a call edge or a foreign-reaching call. The IR checker's E8 rule gains the any-thread context.

### 4.8 Passing text to an extern (friction 2 of PR #89)

```
extern fn dom_set_text(node: i32, p: *u8, len: u32);
unsafe { dom_set_text(label, s.as_ptr(), s.byte_len()); }
```

- **`as_ptr()`** (Rust) on `&str`, `&[T]`, `&mut [T]`, arrays, `FixedString` (through `as_str()`) and `&CStr` (RFC-0011 §7 adds `CStr::as_ptr`). It returns `*T` (`*u8` for text) in the view's address space. It is safe to call, as in Rust: making a raw pointer is safe; reading through one or passing one to an extern is `unsafe`, as today.
- **Never traps.** For an empty view it returns the view's start address. That address may be one past the end of an object, so it is never read; a host that takes `(ptr, 0)` reads nothing. This removes the empty-text branch PR #89 needed: `addr_of(buf[len])` traps because `buf[len]` is a bounds-checked place.
- **`addr_of`** is unchanged (a raw pointer to a `var` place). Its error for a non-`var` place, a view or a text literal now suggests `as_ptr()`.
- **Read-only.** A pointer from `as_ptr()` on a text literal or a const array points into `rodata`. A store through it is rejected by the IR verifier (the existing rodata rule) or, when the store is in foreign code, is outside Onuri's checks, as for any pointer handed to C.
- **Relation to RFC-0011.** RFC-0011's JS imports take `&str` directly and its C imports do not (§4.1: "pass `c.as_ptr()`"). `as_ptr()` is the one form for plain `extern fn` declarations. When RFC-0011 lands, the litmus programs move to its typed imports and need neither form.

### 4.9 Guaranteed removal of unused items (friction 9; RFC-0008 §9.5)

RFC-0008 §9.5 promises: "every item not reachable from `#[entry]`, a handler or an export is absent from the image." Nothing implements it today. The frontend prunes unused generated collection functions only (colls.rs@96c5848), and no backend removes anything. This section makes the promise exact.

**Where.** One IR pass, `ir::prune`, in the `interp` crate (the IR is the contract, CONSTITUTION 4.5). It runs after the frontend, the verifier and the capability checker, and before every consumer: the interpreter, `cg-x64`, `cg-thumb`, `cg-a64`, `cg-wasm`. Errors in unused code are still reported, because checking runs first: an agent sees every error in its program, used or not.

**Roots.**
1. The `#[entry]` function.
2. Every `#[handler(..)]` function (interrupt, event, kernel).
3. Every `#[export]` function (RFC-0008 §9.1; RFC-0011's `jni =` exports and `JNI_OnLoad`).
4. Every address-taken function (§4.7.3, "Foreign callbacks are roots").
5. The panic hook, when `#![panic(..)]` names one (it belongs to every context, since it runs wherever a trap happens, interrupt context included; its whole reachable set may name only `Atomic` globals and is `no_heap`; a trap in device code does not run the host's hook), and every symbol that a backend or the generated shim references (trampolines, the JS callback trampoline, glue).
6. Functions and globals the target's runtime names (`front::modules::RESERVED_SYMBOLS`: `_start`, `reset`, `fault`, …). Each backend lists its own: the Thumb vector table and every handler it names; on Android `ANativeActivity_onCreate`, `JNI_OnLoad` and `android_main`.

**Reachability.** From the roots, follow every reference in a kept function:
- `call` targets, `func.addr` targets (RFC-0011; so an address-taken function is kept even if only a table holds it), and `call_extern` targets;
- `global.addr` targets (globals and `rodata`);
- the destructors that a kept `drop` or a kept type's drop glue can run;
- the generated functions of a std collection instance that kept code calls.

**Hard failure.** After pruning, the pass checks that no surviving function, global or `rodata` initializer refers to a removed item. The same check covers every IR symbol that a backend or the generated shim references (runtime glue, trampolines, the event-queue code): each must be a root or survive. If one does not, compilation fails with an internal error that names both. A miss in the root list is then a build failure, never a call to removed code.

**What is removed.** Every function, global, `rodata` object and `extern fn` declaration not reached. Type definitions are not emitted as code, so they need no rule. A removed `extern fn` emits no import: no Wasm import entry, no `.dynsym` entry and no `DT_NEEDED` for a library that only it used. The survivors keep their original order, so the output stays deterministic. The Wasm shim is generated from the pruned module, so a removed `extern fn` has no shim function. The `@rand_seed` import exists only if a `Map`'s first allocation is reachable.

**Guarantee.** This is a language rule, not an optimization. A program's image size does not depend on code it does not reach. Tests (section 7) pin it, so a later change that links something back fails.

**A core guarantee, not a size-over-speed setting.** Removing code that no root can reach never makes the program slower, so it is not a trade and is the same on every target. Choices that do trade size against speed (inlining, a SWAR sequence or a table for `popcnt`, loop unrolling, alignment padding) stay per-target code-generation settings, chosen by each backend and its domain, not core defaults (AI/GPU condition).

**Not here.** Splitting `std` into modules (RFC-0008 §9.5, second bullet) is a compile-time saving. Once pruning exists, it no longer affects image size. It stays a later step. Pruning inside a function (unreachable blocks) and unused struct fields are not covered.

### 4.10 Views into `Vec` sub-ranges (friction 10): out

Views into growable storage return with the borrow check over IR or typed HIR (ADR-0010 criterion 3c, RFC-0007 §11). This RFC adds no view. Two notes for that work:
- Rule B (4.7.3) must hold for views into a global's buffer: a view into `G` is a borrow of `G`.
- An `if`/`match` that yields a view borrows from every branch's place (4.3).

## 5. IR changes (CONSTITUTION 4.5)

| Change | Why | Backends |
|---|---|---|
| Unary `popcnt clz ctz bswap bitrev` on any integer type; binary `rotl rotr` (amount of the same type, its bits taken as unsigned, modulo the width). Each is defined for every input, at the operand type's width (M3): `clz 0` and `ctz 0` give the width, and a backend normalizes narrow values before and after. | 4.6 | all five (section 6) |
| `rodata @name: [T; N] = [lit, …]` for scalar `T` (and nested arrays of them), besides today's `[u8; N] = b"…"`. Same read-only rule in the verifier. Each `rodata` object is aligned to its element type's natural alignment (the same alignment as a `global` of that type); backends must not pack it below that (E10). | `const` arrays (4.1) | each emits the bytes in the target's byte order |
| A `global`'s literal leaves pointer fields unset (uninitialized in the interpreter, zero in native images). | 4.7.1 | native: none (`.bss` is zero); interpreter: slot state |
| `ir::prune` (an IR-to-IR pass, not a format change) | 4.9 | all, before lowering |

Nothing else changes in the IR. `if`/`match` expressions, tuples, temporaries, list literals and `vec!` lower to existing instructions.

## 6. Effect on the interpreter and backends

| Item | Interpreter | `cg-x64` | `cg-thumb` | `cg-a64` | `cg-wasm` |
|---|---|---|---|---|---|
| 1 `const` | typed `rodata` | typed `rodata` in the data segment | typed `rodata` in flash (never copied to RAM) | typed `rodata` | data segment (read-only by the verifier; Wasm has no read-only memory) |
| 2 literals, `vec!` | none (frontend) | none | none (`vec!` is heap: rejected) | none | none |
| 3 `if`/`match` expressions | none | none | none | none | none |
| 4 tuples | none | none | struct copies: cg-thumb copies only uniform-scalar structs today (RFC-0007 §10), so mixed-width tuples wait for that limit | none | none |
| 5 temporaries | none | none | none | none | none |
| 6 bit operations | direct | `bsr`/`bsf` with a zero test (`lzcnt`, `tzcnt` and `popcnt` are not baseline x86-64, so no CPU feature is assumed); `popcnt` as a fixed SWAR sequence; `rol`/`ror`; `bswap` | `CLZ`, `RBIT`, `REV`, `ROR` (ARMv7-M); `popcnt` as a fixed SWAR sequence; `ctz` as `RBIT`+`CLZ` | `CLZ`, `RBIT`, `REV`, `ROR`; `popcnt` through `CNT` on a SIMD register or SWAR | `i32/i64.clz ctz popcnt rotl rotr` native; `bswap`, `bitrev` as fixed sequences |
| 7 global collections, task state | pointer field unset; `heap_held_by_globals` | none (zero `.bss`) | not reachable (heap rejected) | none | none |
| 7 rule S/B, entry guard | context computation in `check`; the guard is IR the frontend emits (a global flag, `cond_br`, `trap`) | none | none | none | none |
| 8 `as_ptr()` | none | none | none | none | none |
| 9 `ir::prune` | runs the pruned module (counts match native) | called before lowering | called before lowering | called before lowering | called before lowering |

On ARMv6-M (Cortex-M0+, when embedded reopens it), `clz`, `ctz` and `bitrev` are fixed branch-free sequences, and 64-bit forms are fixed two-word sequences. When SPIR-V and PTX backends land, `clz 0` needs a select, because `FindUMsb` returns -1 for 0. Every sequence is fixed-length, with no loop, so the worst-case instruction count of a handler stays computable (E5). Each new IR operation gets an encoding test and oracle programs at every width on every backend that exists when it lands.

## 7. Test plan

Each implementation PR carries its tests. A form is not done until it runs on the interpreter and on every backend on `main`.

- **Conformance (interp/tests).** For each item: programs that must compile and give a stated result, and programs that must fail with a stated error and fix text. Among them:
  - 1: a const overflow is a compile error; a const cycle names every member; `[u8; N]` with a const `N`; an immutable `global` gives the `const` fix; `&OPS[1..3]` used after an `await`.
  - 2: `[]`, mixed element types, `vec![x; n]` with a movable `x`, `vec![]`, `vec!` under `no_heap` (R2 message).
  - 3: a branch type mismatch names both lines; a diverging branch joins; `else` missing in expression position; a view from two branches keeps both borrows; `await` in a branch is rejected.
  - 4: `(T,)` rejected; destructuring a movable tuple; tuple exhaustiveness with a named missing case; a tuple `Map` key; a tuple at an `extern` rejected.
  - 5: `&f(x)` for plain and movable results; drop order of temporaries; `g(&f())` with `f -> Result` is `unused_result`; the new messages.
  - 6: every method at every width with 0, 1, −1 (signed), the maximum and the minimum, against a table computed by Rust in the test (an oracle, CONSTITUTION 2.5).
  - 7: a global `Vec` and `Map` across export calls (`Machine::call_export`); `heap_held_by_globals`; `Map::new()` makes no host call; a task holding a `Vec` is cancelled and frees it; rule S with and without handlers (embedded L1's E8 variant must still fail); `global_thread_shared`; rule B's `global_borrow_call`; an entry the compiler cannot see (a symbol called through `dlsym` in a test host) trips `reentrant_entry`, and a program with no such borrow has no guard at all (count the guard instructions: zero).
  - Review additions: a kernel touching a `global var` (`global_in_kernel`); a tuple as a kernel parameter; a function passed to `pthread_create` that touches a global (any-thread, so `global_thread_shared`); a returned `&G`, a stored `&G` and a `&G` live across `await` (`global_borrow_escapes`); the two must-fail temporaries of 4.5; `let r = id(&G); reset(); use(r);` with `id` returning its reference parameter is `global_borrow_call` (elision keeps `&G` live through `r`, syntax-v0 §6); `vec![x; n]` with an overflowing size traps; `rodata` alignment after an odd-length text literal; the Web event queue (a synchronous `focus()` event is delivered after the export returns, with no trap); a trap ends the instance; `heap_held_by_globals` is reported after every event, and the Web L2 rewrite asserts it does not grow across repeated identical events (W6).
  - Soundness review (§10.4), each as a must-fail program unless stated: a destructor that changes a global `FixedString` while `as_str()` of it is live; an interrupt handler whose local's destructor writes a global (E8 still required); a callee that calls an import while the caller lends it `&G`, with an export `poke` that touches `G` (`foreign_call_under_global_borrow`); a `ui_thread` callback stored in a C table that touches a global borrowed across an import (same error); `G[i] = grow()` and `G.push(f())` with `f` touching `G`; a view joined from two literals used after `await`; `(&mut x, 0)`; a const holding a function pointer; `&mut CONST`; a const length too large for 32-bit sizes; a float const folded bit-exactly; `vec![a, f()?]` on the `Err` path drops `a` once and frees the buffer; prune's hard failure on a deliberately broken root list.
  - Soundness pass 2 (§10.5), must-fail unless stated:
    - B1 `move_out_of_global` for each form: `let x = G;`, `f(G)`, `x = G;`, `let (a, b) = G;`, `match G { … }`, `vec![G]`, `(G, 1)`, `f::start(slot, G)`; and must-pass: `mem::take(&mut G)` leaves `G` empty, `mem::replace(&mut G, v)` returns the old value, `G = Vec::new()` drops the old value once.
    - B2: a C export on `cg-a64` that writes a non-`Atomic` global is `global_thread_shared`; the same export with `#[cap(ui_thread)]`, and a Wasm export, are accepted.
    - B3: a borrow of `G` live across a `std::js` call, a `JNIEnv` table call, and a call through an `unsafe fn` value, with an export touching `G`, is `foreign_call_under_global_borrow`; the same borrow across `@rand_seed` (a `Map`'s first insert) is accepted.
    - B4: `&NAMES`, `&NAMES[0..2]`, `NAMES.as_ptr()`, `for s in &NAMES`, a `let` of type `[&str; 2]` and `["a", "b"]` outside a const are `const_of_views`; `NAMES[i]` is accepted and gives the right text.
    - B5: `f::poll` reached from a non-`ui_thread` C export is `global_thread_shared`.
    - M1: `take(c, if bad { return; } else { 1 })` and, inside a loop, `take(c, if i == 2 { continue } else { i })` are errors; `(r1, f()?)` on the `Err` path drops `r1` once (a destructor counter); an array literal of resources likewise.
    - M2: a condition temporary is dropped before the branch runs (destructor order trace); a scrutinee temporary lives through the arms; `a && g(&f())` runs `f`'s destructor only when `a` is true.
    - M3: `(-1i8).count_ones() == 8`, `(-1i8).leading_zeros() == 0`, `(-128i8).trailing_zeros() == 7`, `0x81u8.rotate_left(1) == 0x03`, `0x81u8.rotate_right(9) == 0xC0`, `(-2i16).swap_bytes() == -257`, `1u8.reverse_bits() == 0x80`, on the interpreter and every backend (oracle programs).
    - M4: `G.push(G.len())` and `M.insert(k, M.len())` are accepted; `G.push(G.as_str())`-style view-returning reads inside an access are rejected; the trace of `G[i] = f()` shows `f` before the index's bounds check.
    - M5: on `host.web`, a synchronous event during an export is delivered after it returns; an event whose node was removed meanwhile is not delivered; the queue code is in the module, the shim has none.
    - Minor: prune fails on a shim reference to a removed IR symbol; a float const under a flush-to-zero device mode folds to the flushed value (when a GPU backend exists).
  - Soundness pass 3 (§10.6): `v.resize(3, x)` with a movable `x` is an error; a `Scan` joined from two branches keeps the borrow of `a` (changing `a` then using `s.data` is an error); `mem::replace` and `mem::take` on a view-holding type, and `&f_view(&FS)`, are errors; on Node and `host.web`, an event queued during an export is delivered with its own DOM node (not `null`, not another node), a queue overflow traps `event_queue_full`, and an event queued during a trampoline entry is delivered when that entry returns; `match &mut S { Some(v) => { S = None; v.push(1); } }` is an error; `mem::take` of an unseeded global `Map` leaves it unseeded; `&mut CONST` is an error.
  - 8: `as_ptr()` on empty text passes `(p, 0)` and does not trap.
  - 9: one test per root kind; a function reached only from an unreached function is removed; a `func.addr` target is kept; drop glue is kept; an uncalled `extern fn` emits no import.
- **Oracle.** New programs in the `cg-x64` and `cg-thumb` oracles (and `cg-a64`/`cg-wasm` when they reach the 100-program rule): the bit operations at every width, `const` tables, tuples returned through slots, `if`/`match` expressions in loops.
- **Size gates.** PR #89's `unused_text_library_is_linked` flips: Web L1 contains no `text.*` function. Embedded L1 stays at or under 4 KiB (RFC-0008 §9.5). Android L1 `.so` and Web L1 `.wasm` sizes are measured against 1d and 2e once their backends link them.
- **Litmus rewrites.** The Thumb-2 encoder of PR #88 (consts, list-literal tables, tuples, bit built-ins) and Web L2 (state in a global `Vec<Block>`) are rewritten with these forms. Their outputs must stay byte-identical (3b) and trace-identical (2a). The line counts before and after are recorded, as a measure of the friction removed.
- **Benchmark.** The stage-2 benchmark (ADR-0010 decision 5) counts compile errors per round by kind. Errors that name a form in this RFC are reported as a separate line, so the effect can be seen.

## 8. Novelty budget and alternatives

**Novelty: none used** (CONSTITUTION 4.2). Every form is Rust's, in Rust's spelling: `const`, list and repeat literals, `vec!`, expression `if`/`match` with tail expressions, tuples, temporaries with `let` extension, the integer method names, `as_ptr`, `static` items that are never dropped, link-time dead-code removal. Rules S and B extend the capability checker (IR v0 §6, stage 0's novel feature, already counted). They add no new concept for authors: the rule an author sees is "`critical` only when an interrupt handler shares the global", plus an error that names a call.

| Alternative | Why not |
|---|---|
| Keep immutable `global` beside `const` | Two ways to write a constant (CONSTITUTION 4.3) |
| `Vec::from([a, b])`, `Vec::repeat(x, n)` instead of `vec!` | Valid Rust for the first, but agents write `vec![…]` far more often; `vec!` mirrors the two array forms exactly, so it is one rule |
| A general macro system | Large, novel for Onuri, and only `vec!` is needed |
| `match` arms only as blocks | Keeps today's form but forces `=> { x }` for every value arm; Rust accepts both, and one rule ("an arm is an expression; a block is one") covers both |
| Multiple return values (Go) instead of tuples | Tuples also serve as `Map` keys and in `match`; agents write Rust/Python tuples more often |
| Integer built-ins as library functions in Onuri | Loops on targets with one-instruction forms; no fixed instruction count (E5) |
| Rust's model for globals (`static mut` is `unsafe`; `thread_local!` + `RefCell`) | Pushes ordinary Web and Android state into `unsafe` or into a library type with run-time borrow flags everywhere; rules S and B are precise instead (ADR-0007 principle 3) |
| Drop globals at program end | Exit-time work (A6, E5) for no observable effect, since globals hold no resources |
| Keep the frontend's "`critical` for every `global var`" | Rejects safe code; principle 3 says make the checker precise |
| Prune in each backend | Four copies of one rule; the interpreter would not match native counts |

## 9. Open for decision

1. **Literal and or-patterns** (RFC-0004 open question 2): not in this RFC; the next ergonomics RFC.
2. **`overflowing_*` and `wrapping_*`** integer methods: `overflowing_*` returns a tuple, now possible. `wrapping_*` duplicates `+%` and `0 -% x` (E6); one way says no, so `wrapping_abs` is not added.
3. **`static` with an address** (Rust's `static` vs `const`): `const` arrays already lower to one object. Needed only if code compares addresses.
4. **Rule B precision.** It is per statement, as syntax-v0's liveness is. The IR borrow check (3c) can make it per instruction.
5. **Interrupt-safe heap** (an allocator under `critical`): out; embedded rejects `heap.*` anyway.
6. **Foreign callbacks in interrupt context** (embedded note, round 2): a way to declare that a function handed to a C HAL runs as interrupt *n*, so that `critical` applies instead of `Atomic<T>`.

## 10. Domain review (rounds 1 and 2, 2026-12-02)

**How the round ran.** Paper review: none of these forms is implemented yet. Each reviewer was a fresh agent that read only its domain's `AGENT.md` (harness `agents/expert-*/AGENT.md`; Web: the proposed `docs/proposals/expert-web.md` of PR #89), its `VALUES.md` (Web: PR #89's `domains/web/VALUES.md`) and the first draft of this RFC. Reviewers ran in parallel and did not see each other's opinions (CONSTITUTION 7.2). The RFC author wrote the revisions and this summary.

Before the round, the core-domain review of PR #89 sent three conditions for this RFC, folded into the first draft: embedded, E8 relaxation is whole-program or target-declared, never per module, and E8 keeps failing when an interrupt handler is present (§4.7.3); Android, a `Vec`/`Map` global only with a const-evaluated initializer and no load-time work (§4.7.1); AI/GPU, size-over-speed choices are per-target code-generation settings, not core defaults (§4.9). It also corrected friction 3: `match` and `if` statements exist; only the expression forms are missing (§4.3).

| Domain | Tier | Verdict on the first draft | Blocking conditions | Resolved in |
|---|---|---|---|---|
| Android | core | conditional veto (A7, with S1) | a function whose address goes to foreign code can run on another thread; NativeActivity callbacks are UI thread only | §4.7.3 context table (any-thread row) |
| Embedded | core (maintenance) | conditional veto (E10) | typed `rodata` alignment unstated: a `[u32; N]` const after an odd-length literal can fault | §5 (natural alignment) |
| Server | core (maintenance) | conditional veto (S1) | a global's reference can escape its function (return, store, `await`); temporary lifetimes outside the `let` case undefined; "main" assumes one thread | §4.7.3 ("Global borrows stay local", runtime rule), §4.5 |
| AI/GPU | core (closed) | conditional veto (G6, G7; G5) | no kernel context: a kernel writing a `global var` races across lanes and reads host memory; tuple layout at the device boundary | §4.7.3 (kernel row, `global_in_kernel`), §4.4 |
| Web | advisory | accept with conditions; no "cannot use this" | nested DOM events must be queued, not trapped (W1, W7); a trap ends the instance; the shim is generated from the pruned module; `heap_held_by_globals` must not hide a leak (W6) | §4.7.3, §4.9, §7 |

**Vetoes.** Four conditional vetoes, each with a named hard constraint and a concrete program. None conflicted with another. Each is resolved by the text change the reviewer asked for, nearly word for word. All four were lifted in round 2 (section 10.3).

### 10.1 Reviews

**Android** (core, veto). *"This RFC is good for Android. Startup cost stays at zero, globals cannot hold resources, and no pause is added on the UI thread. My one objection is about threads. A callback handed to C can run on another thread, so it must count as 'any thread'. Otherwise rule S lets a data race through in safe code."*
- Blocking, resolved: the any-thread row now includes functions whose address reaches foreign code (unless `ui_thread`) and roots a runtime may run on several threads; "NativeActivity callbacks (UI thread only)".
- Folded in: the guard word is zero `.bss` with no init step; guarded roots are reported as compile-time notes; a `global var` outlives an Activity, with an L1 variant; `ANativeActivity_onCreate`, `JNI_OnLoad`, `android_main` are prune roots; `&str` in const arrays lowers to a blob plus offsets, with no load-time relocation.
- Litmus (paper): A1, A2, A3, A4, A6 hold; A7 holds after the change; A5 not touched.

**Embedded** (core, veto; maintenance). *"Most of this is good for small parts. `const` lengths, tables kept in flash, and guaranteed dead-code removal are things I have wanted since stage 0. Rule S is computed on the whole program, and the unprotected L1 variant must still fail. Fix rodata alignment, or a const table will HardFault an M0+ on day one."*
- Blocking, resolved: every `rodata` object has its element type's natural alignment (§5).
- Folded in: ARMv6-M sequences for `clz`, `ctz`, `bitrev` (§6); `wrapping_abs` dropped in favor of `0 -% x` (§4.6, §9 item 2); identical array consts may be merged (§4.1); the vector table named as a root (§4.9).
- Litmus (paper): E1–E9 hold; E10 holds after the change.

**Server** (core, veto; maintenance). *"Most of this RFC is boring Rust, and boring is what I want. My concern is rule B. It drops the 'address never escapes' guard without replacing it, and it quietly assumes one thread. Write down that global borrows stay local and that main means one thread, and I lift the veto."*
- Blocking, resolved: (1) `global_borrow_escapes`: no returning, storing or holding across `await` a reference to or into a non-shared global; (2) every temporary outside the `let` case dies at the end of the statement, with both attack programs as must-fail tests; (3) a runtime may not run main-context roots in parallel; a multi-threaded scheduler's roots are any-thread.
- Folded in: the `render(&mut G)` fix text is conditional on `render`'s reachable set; `vec![x; n]` traps on size overflow.
- Litmus (paper): S1 holds after the changes; S2–S7 hold; S8 not touched.

**AI/GPU** (core, veto; closed). *"Almost all of this is good for kernels. Bit built-ins with defined edges, no heap under `gpu`, and address-space-typed `as_ptr` are what I want. But the new global-state rule assumes every context is one thread or one interrupt, and a kernel is ten thousand threads at once. Close that gap and pin tuple layout at the device boundary, and I lift the veto."*
- Blocking, resolved: (1) a kernel context; code reachable from a kernel or under `gpu` may not name a `global var` (`global_in_kernel`); (2) tuples are not kernel parameters or host/device buffer elements; `#[layout(c)]` is the form.
- Folded in: const arrays under `gpu` lower to device constant data with that address space; temporaries are `private`; `clz 0` needs a select on SPIR-V and PTX (§6). Open: f16/bf16 const-folding tests wait for those types in the frontend.
- Litmus (paper): G1, G2, G4 hold; G5, G6, G7 hold after the changes; G3 not touched.

**Web** (advisory). *"This RFC gives Web what we asked for: real state between events, and no bytes for code we never call. The entry guard is a fair trade, but on the Web the shim should never re-enter the program. It should queue the event. And a trap must end the instance cleanly instead of leaving a lock behind."*
- Folded in: DOM events during an export call are queued by the shim and `host.web`; a trap ends the instance; the shim is generated from the pruned module and `@rand_seed` is imported only when reachable; `heap_held_by_globals` after every event, with a no-growth assertion in L2.
- Recorded opinion: RFC-0011's typed JS imports should replace `as_ptr()` in the litmus programs soon. No "cannot use this" (ADR-0010 promotion stop line not touched).

### 10.2 Moderator summary

No veto is open. Every blocking condition had a concrete program and a one-sentence fix, and each fix is in the text. The largest changes are all in §4.7.3: two new contexts (any thread widened, kernel added), the rule that global borrows stay local, and the Web event queue that makes the entry guard a backstop that a DOM program never meets.

### 10.3 Round 2 (2026-12-02)

The same four core reviewers re-read the revised text. All four confirmed their conditions are met and lifted their vetoes: Android (A7), embedded (E10), server (S1), AI/GPU (G5, G6, G7). None found a new blocking issue. Two non-blocking notes:
- Server: `let r = id(&G); reset(); use(r);` must stay rejected through elision; added as a test (§7).
- Embedded: a callback handed to a vendor C HAL is now any-thread, so its shared globals must be `Atomic<T>`; on Cortex-M0+ that fits only word-sized values. A later RFC may let such a callback be declared as interrupt context (§9 item 6).

**No domain veto is open.** Web's advisory conditions are folded in; Web records no "cannot use this".

### 10.4 Soundness review (security, CONSTITUTION 6.6)

One fresh adversarial reviewer tried to build safe programs that the rules accept and that break memory safety, race, or give a silent wrong result. It cast a **security veto** on four findings and asked for three more fixes. Stage 2 has no `Vec` views, but `FixedString::as_str()` on a global already turned each rule-B gap into an invalid `&str` in safe code (RFC-0006's UTF-8 invariant); after criterion 3c the same gaps would be use-after-free.

| # | Finding | Severity | Resolved in |
|---|---|---|---|
| 1 | Implicit calls not seen: destructors at scope end, element drops in `clear`/`truncate`, task `poll`/`cancel`. A destructor that rewrites a global `FixedString` while a view of it is live; an interrupt handler's drop that writes a global bypasses E8 | veto | §4.7.3 "Call edges"; rule B's implicit-drop item; generated-method sentence limited to global collections |
| 2 | Transitive nested entry: `render(&LOG)` where `render` calls an import and JS calls an export that rewrites `LOG`; also `with_local_frame(…, &mut G, …)` | veto | rule B: a call whose reachable set contains an extern call counts as an extern call, for the error and for guard placement |
| 3 | Foreign callbacks that are not roots (`ui_thread` callbacks in C tables, the JS trampoline) get no context and no guard | veto | §4.7.3 "Foreign callbacks are roots"; §4.9 root 4; the any-thread row now covers every escaping address |
| 4 | `G[i] = grow()` where `grow` reallocates `G`: a store into a freed buffer if the address comes first | veto | §4.7.3: an access to a global collection is a borrow for its whole statement part, so calls in it meet rule B |
| 5 | A view joined from two literals is ambiguous for the a2 rule after `await` | must fix | §4.3 "Literal views and `await`" |
| 6 | A copyable tuple holding `&mut` would copy it | must fix | §4.4: no reference elements in stage 2 |
| 7 | Function pointers in consts or global initializers are invisible to `ir::prune`; panic hook and shim symbols not roots | must fix | §4.1 (no code addresses in consts or initializers), §4.9 roots 5–6 and the hard failure |
| 8 | Minor: oversized const lengths, exact float folding, `&mut CONST`, `vec!` with `?`, undecidable "reachable by foreign code", borrow start in `G.push(f())` | minor | §4.1, §4.2, §4.7.3 |

Each finding has a test in §7.

**Re-check.** The same reviewer re-read the revised text: all four veto findings and findings 5–8 are closed, and it **lifted the security veto**. It raised three non-blocking refinements, now in the text: read-only methods of the same global inside an access are not rule-B calls (`G.push(G.len())` is accepted); the any-thread row follows a function address through Onuri parameters instead of treating every argument as escaping; the panic hook belongs to every context and names only `Atomic` globals.


### 10.5 Soundness pass 2 (fix attempt 2 of 3)

A second, independent soundness pass on b477276 found five blocking holes and five must-fix points. The coordinator decided the fixes under ADR-0007 principle 6; each is in the text and has a test in §7.

| # | Finding | Fix | Where |
|---|---|---|---|
| B1 | A movable global could be moved out (`let x = G;`, by-value match, task start, …), leaving a global that is dropped or used again | `move_out_of_global` for every form; `mem::take`/`mem::replace` added | §4.7.1 |
| B2 | Every `#[export]` was main-context, but a native C or JNI export runs on any thread | an export is main only if `ui_thread` or the target declares one thread (Wasm) | §4.7.3 table |
| B3 | Calls through pointers from foreign data and `std::jni`/`std::js` calls were not foreign-reaching; RFC-0012 was weaker than RFC-0011 N9 | all count; a borrow across one is `foreign_call_under_global_borrow` when an enterable root touches the global; explicit consistency note with N9 | §4.7.3 rule B |
| B4 | Views, `as_ptr` and `for` over a const of `&str` would expose a table stored as offsets | `[&str; N]` only as a const type, read only by index | §4.1, §4.2 |
| B5 | Task pool operations did not count as touching the pool | they do; any-thread use is `global_thread_shared` | §4.7.2 |
| M1 | Diverging expressions other than `?` after a move; partly built aggregates | rule extended; reverse-order drops | §4.2, §4.3 |
| M2 | Temporary lifetimes in conditions, scrutinees and conditional parts | Rust's rules, drop flags | §4.5 |
| M3 | Bit operations on narrow values in wide registers | defined at operand width; backends normalize | §4.6, §5 |
| M4 | Order of evaluation vs the borrow span; open read-only list | order as for locals; checking span only; closed list | §4.7.3 |
| M5 | The event queue in the JS shim exceeded ADR-0011 decision 6 | queue in generated Wasm code; deliver only to live listeners; `preventDefault` limit reported | §4.7.3 |

Minor points also fixed: the precise entry guard (set only around foreign-reaching calls under a live global borrow, checked by roots including `#[entry]`); runtime imports that cannot re-enter are named and excluded; prune checks backend and shim references; list-literal elements are not references; `Map::new_unseeded()` wording; the panic hook's whole reachable set; GPU float folding follows the device denormal mode; RFC §11 and ADR-0012 now list the same order.

### 10.6 Soundness pass 3 (fix attempt 3 of 3)

A third independent pass on 276c098 found three blocking holes and eight minor points. This is the last fix round before the stop line (ADR-0010 decision 6: three fix attempts, then needs-human). Pass 4 decides.

| # | Finding | Fix | Where |
|---|---|---|---|
| F1 | `v.resize(n, x)` with a movable `x` copies it: a double drop | `x` must be copyable | §4.2 |
| F2 | Borrows held inside a value were lost at an `if`/`match` join of a view-holding struct, at `mem::take`/`mem::replace`, and at `&e` temporaries | a join result carries every branch's borrows; `mem::take`/`mem::replace` and `&e` are errors on view-holding types in stage 2 | §4.3, §4.5, §4.7.1 |
| F3 | A queued Web event kept a scoped slot that is nulled and reused: the handler gets `null` or another node | the queue holds owned slots; bounded, overflow traps; the outermost entry of any kind delivers until empty | §4.7.3 |

Minor points fixed: `&mut` of a const removed from §4.5; consts with `&str` outside arrays are errors and tuples hold no view at any depth; rule A applies to global places; the panic hook is `no_heap` and a device trap does not run it; `mem::take` keeps a `Map`'s `unseeded` flag; rotate amounts are unsigned modulo the width; indirect-call edges include capability variants; the any-thread examples are placed before "unless".

### 10.7 Soundness pass 4 (decides)

A fourth independent pass on b8c164f checked every fix of §10.4–§10.6 and found them closed. It tried rules A and B with `match &mut G`, nested `mem::replace`, `render(&mut G)` reaching an import, destructors of temporaries and `?` exits, task edges, guard nesting, any-thread exports, interrupt globals, the panic hook, escapes through elision, `Option<&str>`, task state and `await`. **It found no blocking hole: no security veto.** Its eight minor points are in the text: how a queued event's owned slots become scoped slots at delivery; exported or address-taken handlers are never deferring, and the guard check is in the root's prologue; `#[entry]` marks the program active on Wasm; whole uses of a const that holds references are `const_of_views`; assignment drops are call edges; `checked_*` is exact, with −1 in the tests; kernels name no global, `Atomic` included; the delivery loop's liveness limit is documented.

### 10.8 Implementation decisions for item 3 (ADR-0012 step 3, PR #105)

Questions the implementation of §4.3 raised, decided by the core lane:

1. **`loop` stays a statement.** Only `if`, `match` and blocks are expressions; the §7 M1 case that used `loop { break 1; }` now uses `if … { continue } else { … }`. `take(c, loop { break 1; })` is the error "`loop` is a statement".
2. **M1 is stricter than "after a move" in stage 2.** A diverging expression (and `?`) is also an error after a movable value was moved into an earlier call argument or literal part of the same statement (`take(open(4), f()?)` leaked the `Conn` before). Conservative and sound; the §4.3 drops for partly built aggregates still apply to tuples, arrays and `vec!`.
3. **`return`, `break` and `continue` are expressions only as a whole branch** (`None => return 0,`); elsewhere (`x + return 1`) they are an error.
4. **A discarded value is an error.** A `P => e,` arm, or a block tail, of an `if`/`match`/block in statement position (or of a unit function's body) must have type `()`: `match k { A => f(), … }` with a non-unit `f` is `"rule": "discarded_value"`, with the fixes `A => { f(); }` and `let _ = f();`. This keeps statement forms consistent with must-use (principle 1: the AI writes what it means).
5. **Joined views and references come only from borrow forms** (`&x`, `&mut x`, `&x[a..b]`, view names, view-returning calls). A by-value `if`/`match` as a `match` scrutinee is a documented stage-2 limitation.

The adversarial review of #105 (fix attempt 1) found two holes, both closed in the same PR:

- **A part built in place by a join was not owned by the statement.** `take2(if k == 0 { open(1) } else { open(2) }, if k == 1 { return; } else { 5 })` (and the same with `?`, `break`, a struct field or a returned struct) leaked the `Conn`. A movable value that an `if`/`match`/block builds in an argument, field or return slot now counts as moved into the statement, so M1 rejects the later early exit.
- **A joined reference did not borrow a reference parameter.** `let m = if k == 0 { p } else { &mut y };` with `p: &mut P` borrowed only `y`, which gave two live `&mut` and, through `FixedString::as_str`, a view of bytes changed under it. A branch that is a reference name (a reference parameter included) or a part of one now makes the joined binding borrow it.

The second pass found no breaking program. On the rebase over #100 (global loans), joins follow #100's rules: its loan roots go into every branch of an `if`/`match`/block, so a joined view of a `global var` is checked as the view itself would be. That covers an index, range or receiver base followed by a call that changes the global, a `let` held across such a call, and an argument followed by one. A call is found to change a global even when it does so inside a `{ … }` branch value. An awaited scalar as the tail of a function that returns nothing is a `discarded_value` too.

A targeted pass (fix attempt 3) found that the end of an `if`/`match`/block *value* was not treated like the end of a statement scope. When that value scope dropped a resource whose destructor changes a global, the change was missed, including resources consumed by an arm or an `if let`. A view of the global held across that value, or formed earlier in the same expression, then kept the old length; with a `FixedString` it gave an invalid UTF-8 `&str`. An `if`/`match`/block value, and an `unsafe { … }` with statements, is now a scope for the borrow check: when the function may drop something whose destructor changes a global, the value counts as a change to that global. This is the same rule the statement forms follow.

A further pass found that this rule missed a view *formed as the value itself*: in `let s = { let t = Tok { id: 1 }; G.as_slice() };` (and the `if` branch, `match` arm, `if let` and view-holder forms, `Scan { data: G.as_slice(), at: 0 }`) the view is built first and `t`'s destructor then runs `G.clear(); G.push(42)`, so `s` read the new data with the old length on the interpreter and on x64. The conservative rule now: **a block, `if` branch or `match`/`if let` arm whose value holds a view or reference may not drop a resource at its own end** (a binding, a payload the arm consumed, or a value matched by `_`), with `"rule": "value_scope_drop"` and the fix "bind `t` outside the block, or move it out before the block's value". Statement scopes, and values without a view or reference (a scalar is copied, and a struct or resource built in place holds nothing a destructor can change), are unchanged; class releases run no user code and are not affected. No existing program or test is newly rejected.

Two more scope ends ran a destructor under a live view of a `global var` (ADR-0007 principle 2). **`for` bodies:** in `for x in G.as_slice() { let t = Tok { id: 1 }; … }` (also `&mut G`, `&G.as_slice()[a..b]`, `GS.as_str().chars()`, `var t`) the body's own scope drops `t` at the end of each iteration, but the loop's borrow check counted only nested scopes' drops, so `t`'s destructor could clear `G` under the loop. The body's end is now checked like a nested block: a resource the body owns there (one bound in it, or moved into a body binding) whose destructor may change a global the loop views is `"rule": "for_body_drop"`. **View holders:** `let sc = Scan { data: G.as_slice(), at: 0 };` dropped at its scope's end ran `cs(sc)`, which changed `G` and then read `sc.data` stale; a move into a call that changes `G` was already rejected. A holder whose destructor may change a global it views is now `"rule": "view_holder_drop"`, wherever it is dropped. So is a resource bound after a holder in the same scope (a `let` or `var`, a temporary extended to the scope, an `Option`, enum, struct or collection that holds one) whose destructor may change a global the holder views: the scope's end drops it first, latest first, and the holder's destructor then reads a stale view. Both use the destructor's own effects (all destructors this function may run, for drop glue of resource fields or enum payloads) and the scope-end drops `value_scope_drop` uses; in a C library an extern a destructor calls changes what the exports change (RFC-0014 §4 item 3). Outside a C library an extern call was taken to run no Onuri code, main's interim host contract until rule B; since step 2 (§10.12) these drops follow rule B instead: a destructor that may reach foreign code changes what the exports foreign code may re-enter change (`foreign_call_under_global_borrow`), and is guarded when only an entry the compiler cannot see could. No existing program or test is newly rejected.

### 10.9 Implementation decisions for items 1 and 2 (ADR-0012 step 4)

Questions the implementation of §4.1 and the array part of §4.2 raised, decided by the core lane (spec/syntax-v0.md §3 and §5, spec/ir-v0.md §2):

1. **Evaluation is the interpreter's.** A scalar part of a const is lowered to a small program and run on the reference interpreter, so a folded value is the run-time value by construction (floats bit-exact at their width; the integer built-ins of §4.6 join for free in step 7). A trap there is a compile error that names the operation (`"operation"`), an out-of-range index included. A `match` over a const picks its arm at compile time.
2. **A length is a bare `u32` const name** (`[u8; N]`, `FixedVec<T, N>`, `#[tasks(N)]`), not an expression (`[u8; N * 2]`: write another const). The 2^31-byte check covers arrays whose length is a const; `#[tasks(N)]` state size is not known before lowering and is not checked yet.
3. **Struct and enum consts fold into each use** (a struct literal at each use; `C.f` reads the field). Typed `rodata` is scalar-only (§5), so an array const of structs or enums is an error, and a struct const's array field is indexed through a binding (`let c = C; c.tbl[i]`). Identical array consts are not merged (§4.1 allows it; nothing needs it yet).
4. **`&str` in a const** stands only as the const's type or as the elements of a one-level array (`[&str; N]`). §4.1 also mentions "an array or struct field inside a const" of type `[&str; N]`, while B4 makes `&str` in a struct field an error and forbids `[&str; N]` fields outside consts; the stricter reading is taken: no struct holds `[&str; N]`. `NAMES[i]` is a static view (its pointer is derived from the blob's `global.addr`, its offset and length are kept in the task state), so it may be used after an `await`, like `&OPS[a..b]`.
5. **Not in this step:** `Option`/`Result` consts (built-in enums take their type from context in v0; "enums of these" is read as user enums); `&N` of a scalar or struct const (a temporary, step 6: an error that says so); GPU constant memory and device denormal folding (no GPU backend). A local of a const's name hides it, as a local hides any item (Rust would reject `let N = …` as a refutable pattern; v0 has no literal patterns).
6. **List literal positions.** §4.2 says a list literal stands wherever a repeat literal may, and names a whole-array assignment, a `global var` initializer and an array argument. In the v0 frontend a repeat literal stands in none of the first two, and `&[…]` borrows a temporary (step 6). So a list literal is a `let`/`var` initializer, a struct field, a `const` and a by-value argument to an array parameter. A `global var` initializer that is a list literal is an error with the `const` fix: IR v0 starts a global from one literal, and §5 adds no per-element global initializer. Open: per-element global initializers would be an IR change (CONSTITUTION 4.5).
7. **Movable elements.** v0 stores no resource in an array (spec/syntax-v0.md §3, no array drop glue), so an element that owns a resource is an error, and the M1 test "an array literal of resources" (§7, pass 2) waits for array drops. Copyable structs, enums and nested arrays are elements.
8. **Immutable `global`** is unchanged here; step 5 makes it an error with the `const` fix and converts every source.

Review of #114 (decided by the coordinator under ADR-0007 principle 2: a silently wrong result blocks the merge):

9. **Object size in full.** The 2^31-byte limit of §4.1 applies to every object after const lengths are replaced, whatever sized it, at its full size: nested arrays, struct fields with padding, the inline storage of `FixedVec`/`FixedMap`/`Ring`/`FixedString` (so `FixedString<2^31>`, whose length word makes it 2^31 + 4 bytes, is rejected), arrays of structs that hold one, repeat literals and the pool of `#[tasks(N)]` (`"rule": "object_too_large"`). cg-thumb checks every type it lays out against 2^31 bytes before lowering, so its 32-bit size arithmetic cannot wrap (a wrapped frame of 0 bytes for a huge local was silent memory corruption).
10. **A const `match` is checked as at run time.** Its scrutinee is bound and the whole `match` (enum names, patterns, exhaustiveness, every arm's type) goes through the same lowering as run-time code before it is evaluated; no arm is picked by the const pass itself.
11. **`-C` is the run-time negation.** A negated const is not a literal written with a minus sign: `-C` of an unsigned const is "negation needs a signed integer", and `-MIN` is an overflow, in a const and in code alike. No other folded operator accepts what run-time code rejects: every other operator is evaluated by lowered code.
12. **The fix for writing a const compiles.** Assigning to a const or `&mut` of one gives a fix that copies it into a `var` in a form the v0 frontend accepts (a list literal for up to four elements, else a repeat literal and nested `for` loops), naming the const by its source path (`pkg::cfg::T`).
13. **A length never silently means a const a local hides.** Where a length names a const and a local (a parameter included) of that name is in scope, it is an error (`"rule": "length_shadowed"`), in one file and across modules.
14. **Const tables in GPU code** (issue #115): a kernel or `cap(gpu)` function can still read `rodata`, a host address on a real device. No behavior change yet; the `cap(gpu)` rules in `check` name the issue.

### 10.10 Implementation decisions for the migration (ADR-0012 step 5)

§4.1 settles the rule (an immutable `global` is an error with the `const` fix; every source is converted in the same PR). Decided by the core lane for the parts it leaves open (spec/syntax-v0.md §3):

1. **An error, with no warning phase.** §4.1 says error, and the same PR converts every `.onu` source in the repository, so `main` never holds a rejected program; a warning would keep two ways to write a constant for nothing (CONSTITUTION 4.3). The error is raised by the parser: `{"error": "parse", "rule": "immutable_global", "fix": "write `const N: u32 = 7;`"}`, at the item's line, with the file named in a package.
2. **The fix never changes a value.** For a type a `const` can have, it is the item itself as a `const`, built from the item's own tokens: `pub` kept, one space where the source had whitespace, literals in a form the lexer reads to the same value (`0x10u64` becomes `16u64`). An unsuffixed float in an `f32` item is written at `f32` width (`1.1262136101722717285156251` becomes `1.1262137`, the same `0x3F9027C5`), never through `f64`, which would round twice. A float literal that overflows its width (to infinity) has no such text, so that error carries no `"fix"`. For a type a `const` cannot have (a fixed collection, `Volatile`, a raw pointer), the fix is `global var` with the same text; for a `pub` one, whose `pub global var` is an error too (RFC-0008 9.3), the fix says to make it a private `global var` with `pub fn` accessors. A global reference has no fix. Tests paste every paste-ready fix back and compare the values (integer, negative, hex, `f32` and `f64` at their limits, `bool`, arrays, packages, `FixedVec`, `FixedString`) (review of #117).
3. **What stays a `global`:** `global var`, and `global` of type `Atomic<T>` or an array of `Atomic<T>` (no `var`). IR v0's immutable `global` is unchanged: array consts still lower to `rodata` and tables of text to immutable IR globals (§10.9 items 3 and 4).
4. **The conversion.** 378 items in 50 files (pilot references and maintenance starting programs, litmus Android and Web, `selfhost/thumb2`, the module test packages); every one was a scalar (`u32`, `u64`, `i32`), so each now folds into its uses. No program needed any other change, and every grader, litmus and self-hosting test passes unchanged.
5. **Images.** A folded scalar is an immediate instead of a load from a RAM global, so a program that had immutable globals gets a different image. On cg-thumb that is exactly the four programs that had them and lower on Thumb: `interp/tests/modules/calc` and `calc.flat.onu` (3240 to 3228 bytes, one global `SEED`), `pilot/maintenance/billing/a` (22298 to 21772) and `pilot/reference/billing/a` (28216 to 27630). Every other Thumb image (the whole oracle suite with the embedded litmus programs, and every other program in the repository that lowers) is byte-identical.
6. **`&X` of a migrated scalar.** A scalar `global` had an address; a scalar `const` does not, and `&X` borrows a temporary copy (§4.5). Since step 6 (§10.11) `&X` works: `f(&X)`, `let r = &X;` and `&X` of a struct const borrow a copy (across modules too), and `&mut X` stays an error. An array const keeps its `&OPS` (read-only data).

To revert: remove the `immutable_global` check in `interp/src/front/parse.rs`. Nothing else depends on it; the converted sources stay valid, since `const` is the step-4 form.

### 10.11 Implementation decisions for item 5 (ADR-0012 step 6, temporaries)

§4.5 settles the rule; the core lane decided the parts it leaves open (spec/syntax-v0.md §5, "Borrowing a temporary"). Tuples (§4.4), the other half of step 6, are not in this PR: the must-fail `let (a, b) = (&f(), &g());` waits for them (it is rejected today because tuples do not parse).

1. **A temporary is a hidden binding.** A pass over the AST (`interp/src/front/temps.rs`, after the const pass, candidate A) gives each temporary a hidden `let` (named `temp.N`; `.` is never in a source name) in the scope its rule gives it: `g(&f());` becomes `{ let temp.1 = f(); g(&temp.1); }`, `let x = g(&f());` becomes `let x = { let temp.1 = f(); g(&temp.1) };`, `let r = &e;` becomes `let temp.1 = e; let r = &temp.1;`. The existing drops, borrow check, must-use (S4) and value-scope rule (§10.8) then treat it exactly as a named binding, so every exit (`return`, `?`, `break`, `continue`) drops it once and a trap runs no drop. Messages name the temporary by its source form ("the temporary `open(…)`"). No IR change; a program with no temporary lowers to the same IR as before (all 487 modules the repository's `.onu` sources and packages lower to under the three candidates were compared on `main` and on this branch: identical, so every cg-thumb image of a program not using the feature is byte-identical).
2. **Rust's temporary scopes, no drop flags.** A statement; `let r = &e;` (the only extension); the condition of `if`/`while`; each operand of `&&`/`||`; a branch or arm value and a block tail (Rust 2024's tail rule); a scrutinee to the end of the whole `match` (§4.5); a `for` iterable to the end of the loop (Rust). §4.5 says a temporary in a part that may not run is dropped "at its normal point only if it was made", with a drop flag. In Rust that normal point is the end of the part itself (lazy operands and branch bodies are temporary scopes), so the scope that may make the temporary always drops it, and no flag is needed (as for M2 values, syntax-v0 §5). The trace of `a && g(&f())` shows `f`'s destructor only when `a` is true, before the statement's next part.
3. **Positions.** `&e`/`&mut e` of a value form (a call, method call, literal, operator, cast, `?`, struct/enum/array literal, `if`/`match`/block value; a const after folding) makes a temporary as a reference argument of a function or extern, a `let r` initializer, a scrutinee, a `for` iterable and a branch or tail value (which always ends in `temporary_escapes` if the reference is used). `&e` to a `&u32`-style scalar parameter already passed the value and is unchanged (same IR); a `&[T]` parameter takes an array literal (its element type from the parameter). `return &e`, struct fields, `var r = &e` and built-in method arguments keep their errors.
4. **Evaluation order.** A temporary is made before the rest of its statement. The parts written before it that run code, read a `global var` or may trap (calls, indexing, arithmetic that traps, casts) are bound first by hidden `let`s in order; names, literals, plain paths and borrows of plain paths stay, unless a temporary made later in the statement may change them. That is, for every place the temporary's initializer may change (`&mut P`, a name passed to a `&mut` parameter such as a `&mut` reference parameter passed on, the receiver of a changing method, an assignment target in a block), an earlier read of `P`, a field of it or a deref of it is bound first as a copy, left to right as in Rust (review of #118: `let r = a + peek(&mkm(&mut a));` read `a` after `mkm` changed it, 20 instead of Rust's 10; likewise `x = x + …`, `p.a + …`, `*r + peek(&mkm(r))`, an argument and a condition). An earlier borrow of it that would stay in place (`&P`, a method receiver) overlaps the temporary's `&mut` and is `temporary_order` naming both (Rust's E0502; `rd(&b, &mkm(&mut b))`). The same call without a temporary, `rd(&b, inc(&mut b))`, was already rejected ("lent to an earlier argument and changed by a later one"). The rule covers every statement form whose parts run in order, not only single expressions: a `for` range's start is read before its end's temporary (second review of #118: `for i in a..peek(&mkm(&mut a))` ran 0 times instead of 10; also `a..=`, a field start, a deref start). The pass names every `Stmt` form with no catch-all, and a unit test has a sample of each, so a new form cannot skip it. Two more forms cannot be moved and are errors (`"rule": "temporary_order"`, fix: bind the temporary first): a place before the temporary that is indexed (an indexed method receiver), and an `op=` whose target is read first (a `global var`, an indexed place or one reached through a reference). Stricter than Rust, never looser.
5. **Statement-end drops after a view (#113's rule).** A `let` or `return` value that makes temporaries is a value scope, so a temporary with a destructor is never dropped after the value holds a view or reference (`value_scope_drop`, naming the temporary): `let v = sel(idt(&tok(1)), G.as_slice());` is rejected, as the view would be stale once `tok`'s destructor changes `G`. A view formed before the temporary is the global-loan error (the early `let` is held across the destructor). An expression statement or assignment keeps statement scope: its value is used or stored before the drop, and a view stored past it is held by a binding, which the global loan rules check. Proved by construction for plain data: a value whose drop runs no code (no drop glue) cannot change what a view sees, so `value_scope_drop` now skips it (for named bindings too; this only accepts more).
6. **Borrows of temporaries.** `&e` of a value that holds a view or reference is `"rule": "temporary_holds_view"` (pass 3, F2); a value that borrows a temporary outside its scope is `"rule": "temporary_escapes"`. The "pass a resource by its name or field" message now says what the expression is and the fix ("`v[…]` is an element …: pass a resource by its name or field"; for a call, "… is a call that gives `Header` …; or bind it first: `let v = f(…);`, then pass `&v`").
7. **Two precision fixes the rewrite needed.** A nested `if`/`match` value (a block's tail) reads its condition or scrutinee where it is lowered, so `let n = match &f() { … };` uses `f()`'s result (S4). A statement value `{ let temp.N = …; tail }` whose tail type cannot hold a borrow borrows nothing (so `let n = peek(&open(k)) + 1;` may be used after an `await`). Both only accept more.
8. **Hidden temporaries are `var`.** A scalar temporary must be a place in memory to be borrowed (`let r = &5u32;`); nothing can name it to assign it.

Tests: interp/tests/temporaries.rs (§7 item 5, the #118 review repros, the 4.5 review additions, M2, pass 3, §10.10 item 6 across modules, value scopes, every exit, evaluation order, `async`), and the oracle programs `temp_drops.onu`, `temp_exits.onu`, `temp_order.onu` and `temp_for.onu` (drop traces and read order on every path, a trap that runs no drop) on the interpreter, x64, Thumb and AArch64.

To revert: remove the `temps::rewrite` call in `lower_items` (interp/src/front/lower.rs) and restore the `&N` error in `consts.rs`; every other change is inert without hidden names except items 5 (glue) and 7, which only accept more and may stay.

### 10.12 Implementation review of step 2 (PR #109, 2026-12-03)

An adversarial review of the step-2 implementation found that the native heap (a bump pointer and a free list in the runtime) is itself a global without a lock. The coordinator decided, under ADR-0007 principle 6: until a thread-safe allocator exists, a function reachable from the any-thread context (an `#[export]` that is not `#[cap(ui_thread)]` on a target with threads) may not allocate or free; the error is `thread_shared_global` with the global named `heap`. Destructors that reach foreign code count as foreign-reaching for rule B and the entry guard; in a C library no import is exempt as a runtime import; a root the compiler proved only reads a global does not check the guard. The runtime-import exemption is a host contract: outside a C library, a host that implements a runtime import (`input`, `output`, `net_*`, `wfi`, …) must not re-enter the program from it; a host that must call back uses another import name or a C library, where no import is exempt. A second pass found drops emitted on `break`, `continue` and `return` lines unguarded and `Map` values that are plain-data collections wrongly rejected; both are fixed (fix attempt 2). A third pass found that a view formed as the value of a block, `if` or `match` was not checked against that scope's own end-of-scope drops (fix attempt 3 checked them under rule B, by name and for foreign re-entry, with the guard; a fourth pass still found range views `&G[a..b]` and view-holding structs that escaped it). On the rebase onto #113 that check was removed: #113's `value_scope_drop` (§10.8) is the one mechanism. It is decided at lowering by the value's type, rejects any resource drop at the end of a value scope whose value holds a view or reference whatever the destructor does, and so covers every program the rule-B check caught and the ones it missed; no such drop is left to guard. A plain struct of plain data and plain-data collections is a valid global element (ADR-0007 principle 3). On the rebase onto #121 and #122: rule B is attached to #122's scope-end drop rules at one place, `drop_changes` (and `drop_of_touches` for #121's `global_reentrant_drop`), run through rule B's check so that a destructor that changes the global by name keeps its rule (`for_body_drop`, `view_holder_drop`, `global_reentrant_drop`), one that may only through foreign re-entry is `foreign_call_under_global_borrow`, and one an unseen entry could make change it is guarded at the drop (including the function-end drops of a holder bound in the function body); this replaces main's interim host contract for those drops. #121's `global_whole_value` (a whole global collection read as a value) is B1's `move_out_of_global`, the rule for every move out of a global. To revert the heap rule: ship a thread-safe allocator (or a per-thread heap) in every native runtime, then drop the rule in `check::threads`.

## 11. Implementation plan

Each step is one PR with tests. Order follows value and dependency.

1. `ir::prune` and its roots (4.9): unblocks 1d and 2e; independent of the rest.
2. Contexts, rule S, rule B, `foreign_call_under_global_borrow`, the deferring Wasm event queue and the precise guard; global `Vec`/`Map`, no moves out of globals, `mem::take`/`mem::replace`; `Map` seed on first allocation; task state (4.7). Web L2 rewrite.
3. `if`/`match` expressions and block values; diverging expressions after moves (4.3).
4. `const`, typed `rodata`, consts of text read by index; array list literals (4.1, 4.2).
5. Migration PR: immutable `global` → `const` across every existing source (4.1).
6. Tuples (4.4) and temporaries with Rust's condition, scrutinee and drop-flag rules (4.5).
7. IR bit operations at operand width in the interpreter and every backend on `main` (4.6); `as_ptr()` (4.8).
8. `vec!` and `resize` (4.2). Thumb-2 encoder rewrite (byte-identical, criterion 3b).

## 12. References

- CONSTITUTION 2.5, 4.1–4.5, 5.3, 6.2, 6.3, 6.6
- ADR-0007 principles 1, 3 · ADR-0010 criteria 1d, 2e, 3b, 3c; decisions 5, 10
- RFC-0001 decision 7 · RFC-0003 (task slots, a2 literal rule) · RFC-0004 §4.1, §4.4, §9 · RFC-0005 S4 · RFC-0006 (text views) · RFC-0007 §4.4, §4.5, §10, §11 · RFC-0008 §9.1, §9.3, §9.5, U3 · RFC-0010 §3.7 · RFC-0011 (draft, PR #87) §4.1, §4.2, §4.6, §7
- spec/syntax-v0.md@96c5848 §3, §5, §6 · spec/ir-v0.md@96c5848 §3, §4, §6, §8
- interp/src/front/lower.rs@96c5848 (`global_init`; the "pass a resource" message; the E8 borrow error) · interp/src/front/colls.rs@96c5848 (`vec_ty`, `Vec::new` and `Map::new` lowering, pruning of generated functions) · interp/src/check.rs@96c5848 (E8)
- PR #88 body, "Language friction" items 1–6 · PR #89 body, "Language friction found" items 1–4; `domains/web/VALUES.md` W2, W6, W7, W8 and Preferences (PR #89)
- `domains/android/VALUES.md` A2, A4, A6, A7 · `domains/embedded/VALUES.md` E1–E6, E8 · `domains/server/VALUES.md` S1, S3, S5, S6 · `domains/ai-gpu/VALUES.md` G1, G2, G4, G5
- Prior art: Rust reference (constant evaluation, temporary lifetime extension, block expressions, tuples, `vec!`, integer methods, `static` items are not dropped); Maranget, "Warnings for pattern matching" (2007); ARMv7-M Architecture Reference Manual (`CLZ`, `RBIT`, `REV`, `ROR`); WebAssembly 1.0 numeric instructions; Intel SDM (`BSR`, `BSF`, `POPCNT` as a CPUID feature)
