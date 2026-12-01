# RFC-0005: Error handling

- **Status:** Decided (ADR-0005, 2026-12-01); partly implemented in the v0 frontend (section 11)
- **Author:** core lane (drafted for Lumina)
- **Reviewers:** core domains (embedded, server; Android and AI/GPU when they reopen) with veto; network advisory
- **Depends on:** RFC-0001 (memory model, candidate A by ADR-0003), RFC-0004 (`struct`, `enum`, `Option`/`Result`, `match`)
- **Decides:** how recoverable errors are written, propagated, converted and checked; what a panic is

## 1. Summary

Recoverable errors are values of `Result<T, E>` (RFC-0004). A postfix `?` returns early with the error, converting it only through a conversion the error type declares. A `Result` must be used: dropping one unexamined is a compile error (S4). Unrecoverable errors are panics. A panic is the IR `trap`, never unwinds, and its behaviour is set by `panic=halt|abort` (E9). The rules need no heap, so they hold unchanged in `no_heap` and `gpu` code.

## 2. Motivation

ADR-0004 makes "a language a compiler can be written in" the goal of the core track. Its litmus is a lexer for Onuri source, written in Onuri. A compiler has two kinds of failure:

- **Expected errors in the input** (bad token, unterminated string, unreadable file). They must carry a span, be reported in a structured form (CONSTITUTION 4.4) and often be *collected* rather than stop the run. These are values.
- **Bugs in the compiler itself** (an invariant broken, an index out of range). They should stop the program at once with a location. These are panics.

Today v0 has only `trap` (spec/ir-v0.md, open question "Is recoverable error handling purely frontend?"), and functions that can fail "return a flag or a sentinel value" (syntax-v0 section 5). A lexer written that way cannot be checked for ignored errors, which S4 requires.

## 3. Requirements

| Requirement | Source |
|---|---|
| An unused error from a fallible call is a compile error | S4 (veto); ADR-0003 server condition "add an S4 conformance test once there are error types" |
| Panic configurable to halt/reset, with no unwinding tables or code | E9 (veto) |
| No unwinding in device code | G1 (veto) |
| Error handling allocates nothing and needs no runtime | E1, E2, E4, A6 |
| No hidden work on the error path | E5, A2 |
| Resources are released on every exit, including early error returns | S5, A4, RFC-0001 4.1 |
| Panics must not cross a C-ABI boundary as unwinding | A1 |
| Errors are structured and machine-readable; one canonical form | CONSTITUTION 4.3, 4.4 |
| No new world-novel feature | CONSTITUTION 3.2, 4.2 |

## 4. Design

### 4.1 Recoverable errors are `Result` values

`Result<T, E>` is the enum from RFC-0004 (`Ok(T)`, `Err(E)`). There are no exceptions and no hidden control flow: an error leaves a function only through its return value. `E` is any type: usually an `enum` of the failure cases, each with plain data (spans, codes, byte offsets).

```
enum LexError { Unterminated { at: u32 }, BadByte { at: u32, byte: u8 } }

fn next_token(src: &[u8], at: u32) -> Result<Token, LexError> { … }
```

### 4.2 Propagation

**Candidates.**

| | Form | For | Against |
|---|---|---|---|
| P1 | postfix `e?` | Rust form, heavy in agents' training data; short in long call chains | a single character hides an exit (mitigated: the formatter keeps it visible, and it is always at an expression end) |
| P2 | prefix `try e` | exit is a keyword, easy to grep | Swift/Zig form with different meanings in each; agents mix them up |
| P3 | none; write `match` | nothing new | a lexer becomes mostly `match` boilerplate; agents give up and `unwrap` |

**Recommendation: P1.** The spelling is provisional (surface syntax is decided last, CONSTITUTION 4.1); the meaning is what this RFC fixes:

- `e?` requires `e: Result<T, E1>` in a function returning `Result<U, E2>`.
- On `Ok(v)` the expression is `v`.
- On `Err(x)` the function returns `Err(conv(x))` (section 4.3). Every live owned value is dropped exactly as for `return` (RFC-0001 4.1, syntax-v0 section 3 "Drops").
- `?` in a function that does not return `Result` is an error. `?` on `Option` is deferred (section 9, item 3).

Lowering: tag test, `cond_br`, and on the error branch the same drop sequence and `ret` as an explicit `return`. **No new IR instruction.**

### 4.3 Conversion rules

**Candidates.**

| | Rule | For | Against |
|---|---|---|---|
| C1 | none: `E1` must equal `E2`; convert by hand with `match` | simplest; nothing hidden | layered errors (lexer → parser → driver) need a `match` at every layer |
| C2 | user-defined conversion through a trait (Rust `From`) | general | needs a trait system, which Onuri does not have; a trait system is a large decision of its own |
| C3 | declared wrapping: a variant marked `#[from]` with one payload of type `E1` | covers the layered case; resolved statically by name; same as Rust's widely used `thiserror` `#[from]` | one more rule |

**Recommendation: C3.** `?` converts `Err(x: E1)` to `Err(E2::V(x))` only when `E2` is an enum with **exactly one** variant `V` marked `#[from]` whose single payload has type `E1`. Otherwise `E1` must equal `E2`. No other conversion exists: no chains (`A → B → C` needs two `?` layers), no numeric widening, no conversion to a generic "any error" type.

```
enum ParseError {
    #[from] Lex(LexError),
    Unexpected { at: u32, want: TokenKind },
}
fn parse_item(p: &mut Parser) -> Result<Item, ParseError> {
    let t = next_token(p.src, p.at)?;   // LexError -> ParseError::Lex
    …
}
```

The conversion is a plain enum construction, so it allocates nothing and costs a tag write.

### 4.4 Must use (S4)

A value of type `Result` must be **consumed**: matched, propagated with `?`, returned, passed to a function, stored in a field or collection, or explicitly discarded. Explicit discard is `let _ = e;`; it is visible in review and greppable.

**Checked by the frontend as compile errors** (not lints, not warnings; S4 says compile error):

| Rejected | Error code |
|---|---|
| expression statement of type `Result` (`write(fd, buf);`) | `unused_result` |
| a binding of type `Result` that reaches the end of its scope, or is overwritten, without being consumed on every path | `unused_result` |
| a struct holding a `Result` field that is dropped while that field is unconsumed | `unused_result` |

How: the frontend already tracks every `resource` value to its single drop point (syntax-v0 section 3, "a call whose resource result is not bound is an error"). `Result` gets the same tracking with one difference: where a `resource` would be dropped implicitly, a `Result` is an error instead. For `Result<T, E>` with plain `T` and `E` this is a pure check; nothing is emitted.

Methods that consume without inspection (`unwrap`, `expect`) count as consuming: they panic on `Err`, so the error is not silent.

The ADR-0003 S4 conformance test becomes: `fn f() -> Result<u32, IoError>`; `f();` must fail with `unused_result`; `let _ = f();`, `f()?` and `match f() { … }` must compile. The same cases are repeated inside a C-ABI callback (Android).

The structured error follows the IR checker's format:

```
{"error": "unused_result", "type": "Result<u32, IoError>", "at": "lex.onu:41:5", "fix": "use `?`, `match`, or `let _ =`"}
```

**Fallible externs.** An `extern fn` returns IR scalars and cannot return `Result`. The standard library wraps each host call (`host.net`, files) in a function that returns `Result`. Safe code cannot ignore a raw fallible I/O result: either it cannot call the raw extern at all, or the extern is must-use (S4; which of the two is section 9, item 1).

### 4.5 Panics

A panic is unrecoverable and lowers to the IR `trap`. Sources: an explicit `panic("msg")`, a failed bounds check (RFC-0001 4.5), integer overflow in trap mode and divide by zero (E6), `unwrap`/`expect` on `Err` or `None`, and an allocation failure (RFC-0007).

**Candidates.**

| | Model | For | Against |
|---|---|---|---|
| K1 | trap only, never unwind; `panic=halt` or `panic=abort` per module | meets E9 and G1 directly; no tables, no landing pads; matches IR v0 | a server cannot catch a panic in one request handler |
| K2 | K1 plus opt-in `panic=unwind` on hosted targets | servers can isolate a failing request | unwind tables and landing pads in every function of the build; destructors on the panic path; a second error channel next to `Result`; G1 forbids it on GPU anyway |

**Recommendation: K1.** Recoverable failures are `Result`; a panic means a bug. Servers isolate by process or by returning `Result` (Rust's `panic=abort` deployments are the precedent). K2 can be added later by its own RFC without changing any program written under K1.

Semantics under K1:

- **No destructors run** after a trap; the program stops. This answers RFC-0001 open question "panics in destructors": a trap inside a destructor is the same trap.
- `panic=halt` (embedded default): disable interrupts, call the panic hook if one exists, then loop forever (or a reset, chosen by the hook). `panic=abort` (hosted default): write the message and source location to the error stream through the host, then exit with a nonzero code.
- The message is a static text literal (RFC-0006). Panic never formats or allocates. The compiler adds the source location as static data.
- `gpu`: `trap` ends the kernel launch; the host sees a launch error. This is allowed by G1, which forbids *unwinding*, not stopping.
- A1: since nothing unwinds, a panic can never cross a C-ABI boundary.

### 4.6 `no_heap` and `gpu`

Nothing in sections 4.1–4.5 needs the heap:

- `Result<T, E>` is an enum, laid out inline (tag plus the larger payload, RFC-0004). It lives on the stack and is counted in the E3 stack bound.
- There is **no boxed or type-erased error type** (`Box<dyn Error>`) in the language or the standard library, in any capability. Onuri has no trait objects, and `gpu` forbids dynamic dispatch (G1). An application that wants one error type for everything writes an `enum` with `#[from]` variants.
- Error payloads are plain data: integers, spans, byte offsets, `&'static str` messages. A `no_heap` error type cannot hold `Vec` or `String`: the capability check rejects heap types inside `no_heap` code (RFC-0007 section 4.4).
- Large payloads cost stack space, not heap. Keep them small; report detail by span and look up text later.
- Heap code may still put a `String` in its own error enum. That allocation is explicit at the point the string is built (RFC-0007).

### 4.7 Collecting errors (compiler pattern)

A compiler reports many errors per run. That is library code, not language: the lexer returns `Result<Token, LexError>`, and the driver pushes each `Err` into a `Vec<Diagnostic>` (RFC-0007) and resynchronizes. Pushing is a consumption, so S4 holds. A `no_heap` tool collects into a `FixedVec<Diagnostic, N>` instead.

### 4.8 Decisions from round 1

Every reviewer accepted these conditions (section 8); they are part of the proposal.

**Exit paths.**
- `Err` returned from a hosted `main` exits with a non-zero code. `Err` returned from a `no_heap` `#[entry]` takes the panic path.
- Cancellation and timeouts are reported as `Result` values, never as panics (RFC-0003).

**Traps and panics.**
- IR `trap` carries a static code (an index to message and location). Backends and the interpreter report it uniformly (section 5).
- `panic=halt` has a mode with no message text at all: only the trap code is kept, so no message bytes reach the image (E1).
- The panic hook is `no_heap`, cannot panic, and is counted in the E3 stack bound.
- On Android, `panic=abort` writes the message and location to logcat.
- Under `gpu`, panic data (code, location) lives in a typed device address space, and each backend documents how `trap` lowers. Where a backend has no trap (SPIR-V), its fallback is visible in source and in the trace.

**Conformance and litmus.**
- E9: a conformance test checks that an image contains no unwind tables or landing pads.
- Server L1 answers every malformed request with 400 and never traps. It uses only the checked forms (`get`, `try_*`), never `unwrap` or a trapping index on input data.
- A `gpu` conformance suite rejects every construct that RFC-0003, 0005, 0006 and 0007 exclude under `gpu` (shared with those RFCs).

## 5. What this RFC adds to the IR

One operand. `?` and conversion are frontend lowering to `switch`/`cond_br`, enum construction, drops and `ret`. Panic is `trap`, which gains a static code operand (section 4.8). That is an IR change through the core lane.

## 6. Alternatives rejected

- **Exceptions** (C++, Java, Python): hidden control flow, unwinding tables (against E9, G1), and nothing stops an exception from being ignored at compile time (S4).
- **Error codes plus a must-check attribute** (C `warn_unused_result`): the status and the value are separate, so a value can be used without checking the status.
- **Checked exceptions** (Java): checked, but needs unwinding.

## 7. Domain check

| Constraint | How it is met |
|---|---|
| S4 | `unused_result` compile error, section 4.4 |
| E9 | `panic=halt|abort`; no unwinding exists (K1) |
| G1 | no unwinding, no dynamic dispatch, no heap in error handling |
| E1, E2, A6 | `Result` is an inline enum; no runtime |
| S5, A4 | `?` runs the same drops as `return` |
| A1 | nothing unwinds across C ABI |

## 8. Debate record (round 1, 2026-12-01)

| Domain | Verdict | Recommendation | Main conditions |
|---|---|---|---|
| Server | no veto | agrees (P1, C3, K1) | raw I/O externs cannot be ignored (wrappers or must-use); server L1 answers 400 and never traps; `Err` from `main` = non-zero exit; `trap` carries a code; cancellation and timeouts are `Result` |
| Embedded | no veto | agrees | message-free `panic=halt` mode; panic hook `no_heap`, non-panicking, in the E3 bound; E9 test for no unwind tables; `Err` from `#[entry]` = panic path |
| Android | no veto | agrees | `panic=abort` writes to logcat; S4 test inside a C-ABI callback |
| AI/GPU | no veto | agrees | per-backend `trap` lowering, SPIR-V fallback visible; panic data in a typed address space; host/device `Result` layout fixed or forbidden in kernel signatures; per-module wrapping overflow in kernels; `gpu` conformance suite |

**Moderator summary.** All four domains accept the recommendation with no veto. The conditions refine it without contradicting each other; the ones that need no further choice are now section 4.8. Those that need a choice are in section 9: chiefly how raw externs are kept from being ignored, the shape of the trap code, and the GPU host/device layout and overflow questions. None blocks accepting P1 + C3 + K1.

## 9. Open for decision

1. **Raw fallible externs (S4).** Either safe code cannot call a raw I/O extern at all (only the standard-library wrappers), or the extern carries `#[must_use]`. Server accepts either.
2. **`#[must_use]` beyond `Result`.** On user types? Should `Option` be must-use? (Recommended: no; absence is not an error.)
3. **`?` on `Option`.** Allow it in functions returning `Option`? Mixing `Option` and `Result` under `?` should stay an error.
4. **Trap code shape.** Width of the operand, and whether the message table is per module or per image (affects merging under the message-free `panic=halt` mode).
5. **Panic hook syntax.** Its properties are fixed (section 4.8); its spelling is not.
6. **`Result` across host and device (GPU).** A fixed, documented layout, or forbidden in kernel signatures.
7. **Wrapping overflow per kernel module (GPU).** Kernels may choose wrapping arithmetic per module instead of trapping (E6 default). Decide here or in the GPU RFC.
8. **Error context without allocation.** A pattern for adding "while parsing item X" context without strings, e.g. a span stack in the error enum.

## 10. References

- `domains/server/VALUES.md` S4, S5 · `domains/embedded/VALUES.md` E1–E5, E9 · `domains/ai-gpu/VALUES.md` G1 · `domains/android/VALUES.md` A1, A4, A6
- RFC-0001 sections 4 and 8 · ADR-0003 (server condition on S4) · ADR-0004 (core track, compiler litmus) · RFC-0004 · RFC-0007
- spec/ir-v0.md (`trap`, `panic=halt|abort`) · spec/syntax-v0.md sections 3, 5
- Prior art: Rust `Result`, `?`, `#[must_use]`, `panic=abort`; `thiserror` `#[from]`; Swift `throws`/`try`; Zig error unions and `try`

## 11. Implementation record (v0 frontend, candidate A)

**Implemented.**
- P1: postfix `?` on `Result` (section 4.2), with the same drops as `return`. Lowers to a tag load, `cond_br`, copies and `ret`; no new IR instruction. Operand: a name, a field or a call. v0 rejects `?` after a move earlier in the same statement (`take(c, f()?)`): the early return would skip the call or literal that owns the moved value.
- C3: `#[from]` on enum variants (section 4.3). A `#[from]` variant needs exactly one payload; two `#[from]` variants with the same payload type are rejected at the enum (ambiguous). `?` with differing error types and no matching `#[from]` variant is rejected; no chains.
- S4 (section 4.4): `unused_result` for expression statements, unused bindings (end of scope, early `return`/`break`/`continue`/`?`, overwrite, used on only some paths), struct and enum values that hold a `Result`, and must-use payloads bound by `match`. Error JSON: `{"error": "unused_result", "msg": …, "line": …, "fix": "use `?`, `match`, or `let _ =`"}`. Writing a place, borrowing (`&r`) and reading a non-must-use part (`p.a`) are not uses; matching by reference is. By-value `Result` parameters carry the obligation into the callee; copies of must-use extern results carry it to the new binding; assigning over a `Result` part is rejected. v0 approximation, stricter than the RFC: a use inside a loop body does not count after the loop.
- Section 4.8, `Err` from `#[entry]`: `#[entry] fn main() -> Result<T, E>` (scalar or unit `T`) becomes `@main.body` plus an `@main` that returns the `Ok` payload or runs `trap 1`. IR v0 has no exit status, so the hosted non-zero exit is the `panic=abort` trap; under `no_heap` it is the `panic=halt` path.
- Section 4.8 / item 4, trap code: `trap N` with an optional `u32` operand. The interpreter reports it in the `code` field of the `trap` error; cg-x64 and cg-thumb accept it and trap as for a plain `trap`.

**Open items settled here (ADR-0005: toward the conservative option).**
1. Raw fallible externs: `#[must_use]` on `extern fn`. A call whose result is not used is `unused_result`, like a `Result`. v0 has no standard library to hold wrappers; making raw externs private to std wrappers can come with RFC-0008 privacy.
2. `#[must_use]` beyond `Result`: only on externs; `Option` is not must-use.
3. `?` on `Option`: not allowed (deferred); it is an error that points to `match`.
4. Trap code: a `u32`, per module. `0`/absent means no code. Message tables are not emitted yet.

**Not yet.** `panic("msg")`, `unwrap`/`expect`, the panic hook, message tables and the message-free `panic=halt` mode, logcat output, the E9 no-unwind-tables image test, GPU items 6 and 7, and C-ABI callback tables (the S4 callback test uses an interrupt handler body in their place). `Ok(())` cannot be written in v0 (no unit expression), so `Result<(), E>` is only usable as a type.
