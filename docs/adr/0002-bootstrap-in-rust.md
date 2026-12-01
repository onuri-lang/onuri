# ADR-0002: Bootstrap compiler and reference interpreter in Rust

- **Status:** Accepted
- **Date:** 2026-11-30
- **Required by:** CONSTITUTION 2.6

## Context

The first Onuri compiler must be written in an existing language until Onuri can compile itself (CONSTITUTION 2.6). The IR reference interpreter is the source of truth for every backend (CONSTITUTION 5.3) and is needed first, in stage 0.

## Decision

1. **The bootstrap compiler and the IR reference interpreter are written in Rust.**
2. **Self-hosting happens after 1.0**, once syntax and IR are frozen. Before that, every language change would also force a compiler rewrite.
   **Amended 2026-12-01 (RFC-0002, ADR-0004):** self-hosting is progressive. From stage 2, compiler components move to Onuri one at a time. Each moved component must produce output identical to the Rust one on the oracle suite. The full procedure below applies once every component has moved; no version is fixed for it.
3. **Self-hosting procedure:**
   - stage1: the Onuri compiler, written in Onuri, compiled by the Rust compiler
   - stage2: stage1 compiles itself
   - Self-hosting is reached when stage1 and stage2 produce identical output
   - After that, each release is built by the previous Onuri release
4. **After self-hosting, the Rust compiler is retired from the build** but kept as the independent second compiler for diverse double-compiling (DDC) checks at release time (design note section 12).
5. **The IR reference interpreter stays in Rust** as a test-only oracle (CONSTITUTION 2.5). An oracle should be independent of the compiler it checks.

## Consequences

- Rust and its toolchain (including LLVM, used inside rustc) are build dependencies of the bootstrap compiler only. They must never be dependencies of compiled Onuri programs (CONSTITUTION 2.6).
- Onuri must grow strings, collections, file I/O and error handling before self-hosting is possible. These belong in the 1.0 core anyway.
- Keeping the Rust compiler for DDC means maintaining it in step with the language until DDC is replaced or dropped by a later ADR.

## Alternatives considered

| Option | Why not |
|---|---|
| Python | Faster to start, but slow for benchmarks and weak for modeling the memory model debate |
| C | No dependency risk, but slow to write and easy to get memory bugs in a compiler |
| Self-host early (before 1.0) | Every syntax or IR change would also require changing the compiler written in Onuri |

## Precedent

Rust (first compiler in OCaml), Go (C until 1.5), Zig (C++ until 2022).

## Dissent

None recorded yet.
