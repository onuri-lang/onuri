# RFC-0004: Data types: `struct`, `enum`, `Option`/`Result`, `match`

- **Status:** Decided ([ADR-0006](../docs/adr/0006-stage-1-decisions.md), 2026-12-02); implemented in the v0 frontend (section 10)
- **Author:** `core-language` (core lane, stage 1)
- **Reviewers:** core domains (embedded, server, Android, AI/GPU) with veto
- **Depends on:** RFC-0001 and ADR-0003 (memory model, candidate A)
- **Decides:** the meaning of plain structs, enums with payloads, the built-in `Option<T>` and `Result<T, E>`, and pattern matching. Syntax in this RFC is temporary (CONSTITUTION 4.1); examples use spec/syntax-v0.md.

## 1. Summary

Four constructs, all under candidate A's ownership rules:

1. A plain `struct` is copyable when all its fields are copyable; otherwise it moves like a `resource`, but it has no destructor of its own.
2. An `enum` is a tagged union: one of a fixed set of variants, each with zero or more payload values.
3. `Option<T>` and `Result<T, E>` are built-in generic enums. User-defined generics stay out of scope.
4. `match` selects a variant. It must be exhaustive. Its bindings copy, move or borrow payloads under A's rules. `if let` is a `match` with one arm plus `_`.

## 2. Motivation

ADR-0004 gives the core track one goal: a language a compiler can be written in. A lexer needs tokens with payloads (`Ident(span)`, `Int(value)`); a parser needs trees; every fallible step needs a result type. In v0 none of this can be written:
- functions that may fail return a flag or a sentinel;
- data with several shapes is spread across parallel arrays.

The benchmark (bench/results/2026-12-01) shows both workarounds as a source of first-try errors. RFC-0005 (error handling) builds on `Result` from this RFC.

## 3. Requirements

| Requirement | Source |
|---|---|
| No hidden heap: every value in this RFC has a size known at compile time and lives inline | E1, G1, A6 |
| No hidden work: copies, moves and drops are visible in IR (`copy.bytes`, `drop` calls) | E5, N1 |
| Data layout can be fixed for wire and register formats | E10, G5, N5 |
| Forms an AI agent has seen many times: Rust-like `enum`/`match`, ML-style exhaustiveness | CONSTITUTION 4.2 (novelty budget) |
| A missed case is a compile error, never a runtime surprise | CONSTITUTION 4.4 (structured, early errors) |

## 4. Design

### 4.1 Plain `struct`

```
struct Point { x: u32, y: u32 }
struct Tagged { at: Point, shape: Shape }
```

- A field is any sized type: a scalar, an array, a struct, an enum or a `resource`.
- A struct is **copyable** when every field is copyable (scalars, arrays of copyable values, copyable structs and enums). Otherwise it is **movable**.
- **Copy.** `let b = a;`, passing by value and returning make an independent copy. `a` stays usable.
- **Move.** A movable struct follows RFC-0001 4.1 exactly like a `resource`: moved on `let b = a;`, on by-value passing and on return; use after move is an error; it is dropped once. Dropping a movable struct drops its fields that need it, in declaration order.
- A plain struct has no destructor (`#[drop(f)]` stays on `resource struct`). It holds a resource only to own it.
- A copyable struct may be assigned as a whole (`p = q;`) and field by field (`p.x = 1;`). A movable struct is assigned field by field only, and fields that need a drop cannot be assigned over. This is the same rule as `resource`.
- Layout is unspecified by default; `#[layout(c)]` and `#[layout(packed)]` fix it (E10, G5). The layout attributes are already in the syntax spec and are not decided here again.

### 4.2 `enum`

```
enum Shape { Dot, Circle(u32), Rect(u32, u32) }
enum Token { Ident(u32, u32), Int(u64), Eof }
```

- A value is exactly one variant plus that variant's payloads. Payload types follow the field rules of 4.1.
- Variants are named through the enum (`Shape::Circle(2)`). An enum has at least one variant.
- An enum is copyable when every payload of every variant is copyable; otherwise movable. Dropping a movable enum drops the payloads of the **active** variant only.
- Construction is total: the variant and all its payloads are given at once. There is no way to observe an enum with a missing payload.
- **Recursive enums** (a variant that holds its own enum, directly or through a struct) are rejected. They need indirection (`Box<T>`), which needs the collections and allocator RFC (RFC-0007). Without that, an enum would have no finite size.
- **Representation** is not part of the semantics. The tag size, the payload layout and niche optimizations (such as `Option<&T>` as a nullable pointer) are free. Section 6 gives the v0 lowering.

### 4.3 Built-in `Option<T>` and `Result<T, E>`

```
enum Option<T> { Some(T), None }
enum Result<T, E> { Ok(T), Err(E) }
```

- These are the only generic enums. Their variants are written without the enum name: `Some(x)`, `None`, `Ok(v)`, `Err(e)`.
- Each use with concrete arguments is its own type (`Option<u32>` and `Option<Conn>` are different). Copyability follows 4.2: `Option<u32>` is copyable, and `Option<Conn>` is movable and drops its `Conn` when it is `Some`.
- A variant without an enum name needs its type from context: a `let` type, a parameter, a field or a return type. `let x = None;` is an error that names the fix.
- User-defined generic types and functions are out of scope. They need their own RFC, after modules (ADR-0004 core item 5).
- How `Result` is used for errors (`?`, must-use) belongs to RFC-0005.

### 4.4 `match` and `if let`

```
match s {
    Shape::Dot => { … }
    Shape::Circle(r) => { … }
    Shape::Rect(w, h) => { … }
}
if let Some(i) = find(&buf, 9) { … } else { … }
```

**Patterns.** A pattern is `_`, a name, or a variant with one pattern per payload (`Tree::Pair(Shape::Circle(r), _)`). A name binds a payload, and a name may appear only once in one pattern. At the top of an arm, a pattern is a variant or `_`. An arm that can never run, because the arms before it already match everything it matches, is a compile error.

**Exhaustiveness.** Every value of the scrutinee's type must match some arm. A missing case is a compile error that names one value which is not covered, for example "`Tree::Pair(Shape::Rect(_, _), _)` is not covered". Arms are tried in order; the first that matches runs.
- Exhaustiveness is checked by the usefulness algorithm (Maranget 2007), as in Rust and OCaml.
- Non-enum payloads match only `_` or a name. Literal and range patterns are deferred (open question 2).

**Bindings under candidate A.** The scrutinee decides how bindings hold payloads:

| Scrutinee | Bindings | Effect on the scrutinee |
|---|---|---|
| `match x` (by value), copyable type | copies of the payloads | none: `x` stays usable |
| `match x` (by value), movable type | own the moved payloads; each binding is dropped at the end of its arm unless moved on | `x` is consumed in every arm, and later use is "moved" |
| `match &x` | `&T` borrows of the payloads | `x` is borrowed while a binding is live |
| `match &mut x` | `&mut T` borrows of the payloads | `x` is mutably borrowed while a binding is live |

Rust reaches the reference rows through "default binding modes" (match ergonomics). Here the `&` on the scrutinee is written out, and no `ref` keyword is needed. A scrutinee that is itself a reference behaves like the matching `&`/`&mut` row.

- A binding of a borrowed payload is a reference under ADR-0003's rules. It is live from the start of the arm to its last use (non-lexical). While a `&mut` payload binding is live, the scrutinee may not be used. While a `&` payload binding is live, the scrutinee may not be changed.
- When a by-value match consumes a movable value, a `_` arm takes the whole value and drops it at the end of the arm. Inside a variant pattern, `_` may not stand for a payload that is not copyable. It would be dropped silently, so the program must bind it (and may move it on) or match by reference. This is stricter than Rust, which leaves such a payload in a partially moved scrutinee; v0 has no partial moves.
- A movable value inside a field or behind a reference cannot be matched by value (that would move out of a place that keeps it). Match on `&x.f` instead.
- The arms join like the branches of an `if`: a resource from outside the `match` must be moved in all arms that fall through, or in none.

**`if let P = e { A } else { B }`** is `match e { P => { A } _ => { B } }`.

In v0, `match` is a statement, like `if`. Using it as an expression is open question 1.

## 5. Capabilities

- Nothing here allocates. Every type has a static size, so `no_heap` and `gpu` code may use all of it (E1, G1).
- Copies are explicit IR (`copy.bytes`), counted by the interpreter (N1). Drops are explicit calls (RFC-0001 4.1).
- A drop routine for a movable enum branches on the tag. It inherits `no_heap` only when all the destructors it can reach are `no_heap`.

## 6. Lowering to IR v0 (v0 frontend)

These are lowering choices, not semantics. A backend may use any equivalent layout.
- A struct lowers to an IR `struct` with one slot per field, held in memory (a stack slot, a field or a caller-provided return slot). By-value parameters pass a pointer. For a copyable type the callee cannot change the caller's value, so this is a copy in effect. For a movable type it is a move.
- An enum lowers to an IR `struct` whose first slot is a `u32` tag (the variant's index), followed by the payload slots of **every** variant in order. Payloads do not overlap, because IR v0 has no union type. That wastes space but keeps the IR unchanged. Overlapping payloads need an IR union or a `bitcast` through memory; that is left for IR v1.
- A copy is `copy.bytes` over the whole value. The slots of inactive variants are never written. IR v0's `copy.bytes` therefore copies an uninitialized slot as uninitialized (spec/ir-v0.md section 4); reading it is still an error.
- `match` lowers to a chain of tag loads and `eq` compares, checked from the outside in. A failed test jumps to the next arm. An exhaustive match ends in an unreachable `trap`.
- A movable enum gets a drop routine `@drop.E` (`@drop.Option<Conn>` for a built-in instance). It switches on the tag and destroys the active variant's payloads.

## 7. Alternatives considered

| Alternative | Why not |
|---|---|
| Only `resource struct` plus plain tuples | Leaves tagged data to parallel arrays, the error source this RFC removes |
| Nullable references / sentinels instead of `Option` | Not checked at compile time; most training data agrees that a forgotten null is the commonest bug |
| Exceptions instead of `Result` | Hidden control flow; rejected in RFC-0005 |
| `ref` / `ref mut` pattern keywords (Rust 2015) | Two ways to borrow a payload; writing `&` on the scrutinee is one form, and it reads like A's other borrows (CONSTITUTION 4.3) |
| Implicit default binding modes (`match x` on a non-copy `x` borrows) | Hides whether a value is moved; agents then fail on "use of moved value" in the next statement |
| Non-exhaustive match with a runtime trap | Turns a compile error into a runtime one (CONSTITUTION 4.4) |
| User generics now | Needs a monomorphization or dictionary decision and modules first; two built-ins cover the compiler litmus |

## 8. Novelty budget

None used. Every rule has a direct precedent: Rust (enums, `Option`/`Result`, borrow-on-match) and ML-family exhaustiveness. Rust has a known pitfall, partial moves out of a matched value. This RFC is stricter there (4.4) and so never needs drop flags.

## 9. Open questions

1. `match` and `if` as expressions (`let k = match t { … };`). Agents write them often, and they need a rule for what type the arms join to.
2. Literal, range and or-patterns (`1 | 2`, `b'a'..=b'z'`). A lexer litmus wants them; the exhaustiveness rules extend to them directly.
3. Struct patterns (`Point { x, y }`) and tuples.
4. Niche layout for `Option<&T>` and the tag width (`u8` vs `u32`), together with `#[layout]` on enums.
5. Partial moves out of a matched value, if pilots show that the "bind every movable payload" rule costs first-try success.

## 10. Implementation status (v0 frontend)

Implemented for candidate A in `interp/src/front` (parse.rs, lower.rs), with tests in `interp/tests/data_types.rs`. Candidates B and C reject the new forms with "candidate A only". The v0 limits are in spec/syntax-v0.md section 3.
