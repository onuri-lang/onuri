# RFC-0009: Loops and iteration

- **Status:** Decided (ADR-0005, 2026-12-01); ranges, views, labels, compound assignment and elision implemented (section 9)
- **Author:** core lane (drafted for Lumina)
- **Reviewers:** core domains (embedded, server; Android and AI/GPU when they reopen) with veto; network advisory
- **Depends on:** RFC-0001 (candidate A, ADR-0003), RFC-0004 (`Option`, `match`), RFC-0006 (text), RFC-0007 (collections, generics G-b)
- **Decides:** the `for` loop, what it can iterate, the iteration protocol (if any), borrowing during iteration, bounds-check elision for counted loops, and compound assignment

## 1. Summary

`for x in e { … }` iterates over a **closed, compiler-known set** of standard-library iterables: integer ranges `a..b` and `a..=b`, views `&[T]` / `&mut [T]` (and arrays and `Vec`s through them), `Map` entries in insertion order, and text as bytes or as scalars. There is no user-visible iterator trait in stage 1. The set is closed for the same reason `Key` is closed in RFC-0007: only the standard library declares generic types. Elements of a shared view are bound by copy when their type is copyable. Ranges and views lower to plain counted loops with no bounds checks. A loop holds its borrow of the iterated value for the whole loop, so mutating the collection inside the loop is rejected by the existing aliasing rule. Nothing in this RFC allocates. Labeled `break` and `continue` reach outer loops. Compound assignment (`+=` and the rest) is added as a statement. The RFC needs no IR change and spends no novelty budget.

## 2. Motivation

The core goal of ADR-0004 is a language a compiler can be written in. Its litmus is the lexer, and after that the Thumb-2 encoder and the IR parser move to Onuri (stage 2). Writing them in v0 today shows two gaps (syntax-v0 section 5, "Not in the v0 frontend"):

- **Whole-sequence traversal.** A compiler walks sequences end to end: tokens in a `Vec<Token>`, keywords in a static table, instructions in a block, symbols in a `Map`, and bytes of an encoded instruction. Each walk is a `while` loop with a hand-kept counter today, and a missing `i = i + 1` is an infinite loop. RFC-0006 4.6 and RFC-0007 8.7 left text and collection iteration to this RFC.
- **Accumulators.** `pos = pos + len`, `count = count + 1` and `mask = mask | bit` are the most frequent statements in a lexer and an encoder. Compound assignment is the obvious fix.

Cursor-style scanning is **not** a `for` job. The lexer's main loop advances by a variable amount per token, so it stays `while pos < n { … }` over `s.as_bytes()` or `text::decode_at`. The rule agents learn is: **`for` visits every element in order; `while` moves a cursor.** Rust and Go draw the same line.

## 3. Requirements

| Requirement | From |
|---|---|
| No hidden allocation; iteration works in `no_heap` | E1, E2 (veto) |
| Static memory bound; no runtime work inserted | E3, E5, A6 |
| No iterator invalidation in safe code | S1, RFC-0001 4.5, RFC-0007 4.2 |
| A sequence of reads from a length-checked region needs no repeated checks | N4 (advisory) |
| Valid in `gpu` code: no heap, no dynamic dispatch; address spaces kept | G1, G2 |
| Deterministic order (oracle and litmus outputs match byte for byte) | RFC-0007 2, RFC-0002 3.2 |
| Novelty budget; one way to do it | CONSTITUTION 3.2, 4.2, 4.3 |
| IR is the contract | CONSTITUTION 4.5 |

## 4. Design

### 4.1 The iteration protocol

| | Protocol | For | Against |
|---|---|---|---|
| P1 | built-in forms only: `for` accepts ranges and views; collections and text are walked with positional calls (`entry_at`, `decode_at`) in `while` loops (Go before 1.23) | smallest; no new types | `Map` and text still need hand-kept cursors, which is the bug class `for` exists to remove |
| P2 | a **closed `next` protocol**: `for` desugars to calls of `next(&mut self) -> Option<T>` on a fixed list of standard-library iterator types; no user trait | covers every iterable the compiler needs; same surface as Rust, so it can open later without source changes; mirrors RFC-0007's closed `Key` bound | users cannot make their own types iterable yet; library iterator types hold views, so their declarations need lifetimes |
| P3 | full Rust `Iterator` trait with adapters (`map`, `filter`, `zip`) | general; agents know it | needs traits and closures, both outside stage 1 (RFC-0007 G-c) |

**Recommendation: P2.** None of the three is new to the world, so this spends no CONSTITUTION 3.2 budget. P2 is chosen because it is small: it adds no trait, no closure and no user generics.

Desugaring (spec text, not new syntax):

```
for PAT in EXPR BODY
  ==>
{ var it = into_iter(EXPR);        // compiler-known; EXPR's type must be on the list in 4.2
  loop { match it.next() { Some(PAT) => BODY, None => break, } } }
```

- `PAT` is a name or `_`. Destructuring patterns wait for RFC-0004's later patterns. The binding is a fresh `let` in each iteration, and assigning to it is an error. To skip ahead, use `while`.
- `break` and `continue` act on the innermost loop, as they do on `while`. A label names an outer one: `'blocks: for b in &f.blocks { for i in &b.insts { if hit(i) { break 'blocks; } } }`. Labels work on `for`, `while` and `loop`; a label that no enclosing loop carries is an error. `EXPR` is evaluated once. The label spelling is provisional, like all surface syntax (CONSTITUTION 4.1).
- Iterator types are ordinary standard-library code under G-b and are monomorphized, with no dynamic dispatch. **Ranges and views are lowered directly to a counted loop** (`i < end`, then `elem.addr` without `bounds.check`), so they need no iterator struct and no `next` call. This is guaranteed (section 4.4).
- A type that is not on the list gets a structured error: `{"error": "not_iterable", "type": "Tokens", "at": "lex.onu:40:14", "fix": "iterate a slice field, or use while"}`.

### 4.2 What `for` iterates

| `EXPR` | Element | Notes |
|---|---|---|
| `a..b` (any integer type, both ends the same type) | the integer, by value | half-open; empty if `a >= b`; `b` evaluated once; the counter never overflows, because `i < b <= MAX` |
| `a..=b` (same) | the integer, by value | inclusive; empty if `a > b`; **never overflows at the upper limit**: `0..=255u8` runs 256 times and stops, because the exit test comes before the increment (E6 conformance test) |
| `xs: &[T]`, `&arr`, `&arr[a..b]` | `T` by copy if `T` is copyable, else `&T` | |
| `xs: &mut [T]`, `&mut arr`, `&mut arr[a..b]` | `&mut T` | |
| `&v`, `&mut v` for `Vec<T>` / `FixedVec<T, N>` | as the two rows above | same as `v.as_slice()` / `as_mut_slice()` |
| `&m`, `&mut m` for `Map<K, V>` / `FixedMap` | the entry type of `entry_at` (RFC-0007 4.2), with `&mut V` in the `mut` form | insertion order, so deterministic; keys are never mutable |
| `s.as_bytes()` | `u8` | a view; same as the `&[T]` row |
| `s.chars()` for `&str`, `String`, `FixedString` | `char`, by value | decodes like `decode_at`; the boundary check is done once per scalar; yields **Unicode scalars, not graphemes** |

Every element bound from a view keeps that view's **address space** (`&shared [f32]` yields elements in `shared`). Converting between address spaces is an error, as anywhere else (G2).

`chars()` never composes: a Hangul syllable written as separate jamo is several scalars. Text that needs user-perceived characters goes through RFC-0006's grapheme module, which the docs for `chars()` point to.

Range expressions appear only in `for` heads and in slice indices in stage 1. They are not values (`let r = 0..n;` is rejected).

### 4.3 Borrowing under candidate A

No new rule is needed. A `for` over a borrowed value creates the borrow once, and the borrow lasts for the whole loop statement (syntax-v0 section 6 A: a loop statement that mentions a reference counts entirely). So:

- `for t in &v { v.push(x); }` is rejected: `push` needs `&mut v` while `&v` is live. The error names both places: `{"error": "borrow", "conflict": "v", "held_by": "for at lex.onu:12:5", "use": "lex.onu:13:9", "fix": "collect into a second Vec, or iterate 0..v.len() by index"}`.
- `for x in &mut v { v.len(); }` is rejected, the same way as reading `v` while `&mut v` is live.
- `for i in 0..v.len() { v.push(x); }` is allowed. The range copies `v.len()` once and holds no borrow, so the loop runs over the original length, and each `v[i]` stays bounds-checked.
- Under `&mut [T]`, each element `&mut T` lives for one iteration only, so two elements are never aliased.

### 4.4 Bounds-check elision (N4)

These forms are **guaranteed** to emit no `bounds.check`, also under `cap(gpu)`. The interpreter's check counter enforces this in a conformance test, which must exist before this RFC is accepted:

1. `for x in xs` over any view, array or `Vec` (rows 3–5 of section 4.2). The loop bound is the length.
2. `for i in a..xs.len()` with each `xs[i]` in the body, where `xs` is a view or an array binding. A view's length cannot change during its lifetime (views are `let`, never `var`), and an array's length is part of its type.

Everything else keeps its check, for example `xs[i + 1]`, an index into a `Vec` inside a counted loop (the body may shrink it), or a range end that is not `xs.len()`. The frontend may still drop checks it can prove redundant (syntax-v0 section 7). That is allowed, but not promised. In particular, stage 1 gives **no elision guarantee for an index into a `Vec`**, even when the body takes no `&mut` of it.

The guarantee is also checked for soundness: the fuzzed server L1 corpus runs once with elision and once with every elided check forced back in, and both runs must give the same trace with no check failing in the second.

### 4.5 `no_heap` and `gpu`

- Every iterator on the list is a fixed-size stack value (a view and a counter). None allocates, so `for` adds no hidden allocation (E2), and its stack cost is known at compile time (E3). It inserts no runtime steps (E5, A6).
- `for` over `&v` with a heap type is already rejected in `no_heap` by RFC-0007 R2, because the type is named. Under `no_heap` and `gpu`, a function takes the slice and iterates that.
- Under `gpu`, range and view loops are counted loops with no dispatch (G1). A barrier inside a `for` whose trip count depends on the invocation ID is divergent, under the same G3 rule as `while`; the static check for it is still owed (section 8, item 4).
- **`for x in &mut buf` in a kernel is rejected** until ADR-0003's kernel-aliasing rule exists. Loops over read-only `&[T]` views are allowed.
- Every standard-library iterator type is checked as valid under `gpu` and `no_heap`, with one capability test per iterator type.

### 4.6 Compound assignment

**It belongs here.** It is the other v0 long-form gap that loop bodies hit, it is pure syntax, and a separate RFC would cost more than the feature.

| | Rule | For | Against |
|---|---|---|---|
| C1 | none (status quo `i = i + 1`) | nothing to add | noisy; the place is written twice, and `a[f()] = a[f()] + 1` calls `f` twice |
| C2 | `+= -= *= /= %= &= \|= ^= <<= >>=` and wrapping `+%= -%= *%=`, **statements only** | Rust's set; agents know it | 13 new tokens |
| C3 | C2 plus `++` / `--` | shorter counters | two ways to add one (4.3); `for` removes most counters anyway |

**Recommendation: C2.** `p op= e` means `p = p op e` with the place `p` evaluated **once**: index expressions and the receiver object are chosen before `e` runs, the same as the existing `class` field assignment order (syntax-v0 section 6 C). The overflow and zero-division behaviour is exactly that of `op`: `+=` traps on overflow and `+%=` wraps (E6). It is a statement with no value, so `a = b += 1` is a syntax error. `p` must be a mutable place (`var`, a field of one, `*r` for `r: &mut T`, or an element of an indexable place).

- **Not on `Atomic` or `Volatile`.** `op=` on either is an error; the fix names their explicit methods (`fetch_add`, `read`/`write`). A read-modify-write that looks atomic but is not is the bug this prevents.
- **E8.** On a `global var` shared with an interrupt handler, `x += 1` counts as both a read and a write, so outside `critical` it is rejected exactly like `x = x + 1`.

### 4.7 Exclusions (round 1)

- **No blocking or async iterables** (sockets, channels, streams) join the list in section 4.2 until async (RFC-0003) defines what cleanup a `break` out of such a loop runs.
- **No lifetime annotations in standard-library signatures** in stage 1. Iterator types may need them internally (section 8, item 6); users never see or write them.

## 5. What this RFC adds to the IR

Nothing. `for` lowers to existing blocks and branches, and iterator types are ordinary code. Elision is a frontend decision that syntax-v0 section 7 already allows, and compound assignment lowers to load, op and store. The interpreter's bounds-check counter (IR v0) is the N4 measurement.

## 6. Domain check

| Domain | Requirement | How this RFC meets it |
|---|---|---|
| Embedded | E1, E2, E3, E5, E6, E8 | no allocation; fixed-size iterator state; no runtime steps; `+=` keeps `+`'s overflow rule; `a..=b` cannot overflow; `op=` is a read and a write for E8 |
| Server | S1 | invalidation is a compile error through the existing borrow rule; indexed loops over a `Vec` stay checked |
| AI/GPU | G1, G2, G3 | counted loops with no dispatch; elements keep their address space; `&mut` loops gated in kernels; the divergent-barrier rule applies unchanged |
| Android | A6 | no runtime initialization |
| Network (advisory) | N4 | forms 4.4.1 and 4.4.2 are guaranteed check-free, and the interpreter counter proves it |

## 7. Debate record (round 1, 2026-12-01)

Paper reviews only: the v0 frontend has no `for` yet, so no litmus program ran.

| Domain | Verdict | Recommendation | Main conditions |
|---|---|---|---|
| Server | no veto | agrees (P2, C2) | elision checked against the fuzzed L1 corpus with checks forced back in; no blocking or async iterables until async defines `break` cleanup; no lifetime annotations in std signatures in stage 1 |
| Embedded | no veto | agrees | elision conformance test before acceptance, no `Vec` guarantee in stage 1; `a..=b` cannot overflow (E6 test); `op=` rejected on `Atomic`/`Volatile` and a read plus a write for E8; one capability test per iterator type |
| Android | no veto | agrees | docs state that `chars()` yields scalars, not graphemes; Hangul composition goes through RFC-0006's grapheme module |
| AI/GPU | no veto | agrees | elements keep their view's address space, with a G2 test; elision holds under `cap(gpu)`; `for &mut` in kernels gated until the kernel-aliasing rule; static G3 check still owed; std iterators checked as `gpu`-safe |

**Moderator summary.** No domain vetoes and all four accept P2 + C2. The conditions are additive and do not conflict; they are folded into sections 4.2 and 4.4–4.7. Server's answers to the open questions (bind copyable elements by copy, `a..=b` now and `rev` later, labeled `break`/`continue` in, no `Vec` elision guarantee) met no objection and agree with embedded's conditions, so they are now part of the design. Left for Lumina: scalar offsets, the static G3 check, how std iterator types hold views without user-visible lifetimes, and when the protocol opens.

## 8. Open for decision

1. **Offsets with scalars.** Spans need the byte offset of each scalar. Options are `s.char_indices()` yielding `struct CharAt { at: u32, ch: char }`, or the `decode_at` loop only. The answer depends on whether RFC-0004 adds tuples.
2. **`rev()`.** Reverse iteration over ranges and views is deferred (round 1); written with `while` until a user needs it. Which user brings it in?
3. **Opening the protocol.** User-defined iterables arrive with traits. That later RFC is the one that RFC-0007 G-b leaves open, and the compiler's need for, for example, an iterable arena or interner will decide it.
4. **Static G3 check (GPU).** A compile-time check for a barrier inside a loop whose trip count varies per invocation. Here, or in the GPU RFC?
5. **Ranges as values.** Stage 1 rejects `let r = 0..n;`. Revisit with `rev()`.
6. **Library lifetimes.** Iterator types such as `Chars` hold a view and are returned from `chars()`. The v0 frontend does not allow that for user `resource struct`s (syntax-v0 section 6 A). Since no lifetime annotation may appear in std signatures (section 4.7), either `for` constructs these types in place (compiler-known), or std uses annotations internally that its public signatures hide.

Answered in round 1: copyable elements are bound by copy (section 4.2); `a..=b` is in now (section 4.2); labeled `break` and `continue` are in (section 4.1); no `Vec` elision guarantee in stage 1 (section 4.4).

## 9. Implementation status (v0 frontend, candidate A)

Implemented in `interp/src/front` (tests: `interp/tests/iteration.rs`):

- `for` over `a..b` and `a..=b` (any integer type; `0..=255u8` runs 256 times), and over views `&arr`, `&mut arr`, `&arr[a..b]`, `&[T]` / `&mut [T]` names; scalar elements by copy, struct and resource elements as a borrowed `&T` (never moved out), `&mut` elements as `&mut T`, each for one iteration. `not_iterable` error for anything else.
- Labeled `break` / `continue` on `for`, `while` and `loop`; an unknown or repeated label is an error. `break 'outer` may follow a move of a resource declared between the loops.
- Compound assignment C2, statements only, with the place evaluated once; rejected on `Atomic` / `Volatile`; a read plus a write for E8.
- Borrowing (4.3): the loop's borrow lasts for the whole loop.
- Elision (4.4): both guaranteed forms emit no `bounds.check`, checked with the interpreter's counter; seeded programs run with elision and with every elided check forced back in (a test-only switch) give the same results.
- `for &mut` in a kernel is rejected (4.5).

Text (with RFC-0006): `for b in s.as_bytes()` and `for c in s.chars()`; `chars()` steps one scalar value at a time and binds it as a `u32` until the `char` type exists; a bare `&str` is `not_iterable`. Not yet: `Vec`/`FixedVec`, `Map` (RFC-0007), the per-iterator capability tests, the fuzzed server L1 corpus run (L1 has no `for` yet), and the static G3 check. Open items of section 8 stay open.

## 10. References

- `domains/embedded/VALUES.md` E1–E3, E5, E6 · `domains/server/VALUES.md` S1 · `domains/ai-gpu/VALUES.md` G1, G3 · `domains/android/VALUES.md` A6 · `domains/network/VALUES.md` N4
- RFC-0001 4.5 · ADR-0003 (candidate A, kernel-aliasing condition) · ADR-0004 (core track, compiler litmus) · RFC-0004 · RFC-0006 4.6 · RFC-0007 4.2, 4.4 (R2), 4.6 (G-b), 8.7
- spec/syntax-v0.md sections 5–7 · spec/ir-v0.md (`bounds.check`, interpreter counters)
- Prior art: Rust `for`/`IntoIterator` desugaring and compound assignment; Go `range` (built-in forms before 1.23); bounds-check elimination over induction variables (HotSpot, LLVM IRCE)
