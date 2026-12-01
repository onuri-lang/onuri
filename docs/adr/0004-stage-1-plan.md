# ADR-0004: Stage 1 plan, budget and stop lines

- **Status:** Accepted
- **Date:** 2026-12-01
- **Decided by:** Lumina (RFC-0002)
- **Required by:** CONSTITUTION 3.3 (amended to v0.2 by this ADR)

## Context

Stage 0 met all four graduation criteria. RFC-0002 sets the scope of stage 1:
- embedded and server in parallel;
- direct machine-code backends written in Rust;
- a core-language track whose goal is a language a compiler can be written in;
- self-hosting brought forward.

## Decision

### Amendments

- **CONSTITUTION 3.1** now reads "At most two domains at a time" (RFC-0002 §3.1). The constitution is now v0.2.
- **ADR-0002 decision 2** becomes progressive self-hosting (RFC-0002 §3.2).

### Tracks

Each track is one lane of agents.

| Lane | Deliverable |
|---|---|
| **Embedded** | `cg-thumb` crate: IR → ARMv7-M Thumb-2 → bare-metal ELF image (vector table, startup). Interrupts, `critical` (PRIMASK), atomics (LDREX/STREX), volatile MMIO. A Thumb-2 subset simulator in Rust as the local runner. QEMU (`qemu-system-arm`, CI only) as the ground truth. |
| **Server** | `cg-x64` crate: IR → x86-64 → static Linux ELF, with no libc (raw syscalls). A heap allocator through `mmap`. Sockets through syscalls mapped to the `host.net` externs. The async RFC and the server L2. CI (ubuntu) runs the binaries natively. |
| **Core** | RFCs, each implemented in the frontend and interpreter, for candidate A: (1) plain `struct`, `enum`, `Option`/`Result`, `match`; (2) error handling; (3) text and byte strings; (4) collections with explicit allocators (`Vec`, `Map`), which makes heap use explicit (E2); (5) modules and multiple files. |

Both backends consume IR v0 (spec/ir-v0.md). IR changes go through the core lane and must keep the interpreter as the oracle.

### Budget

| Item | Value |
|---|---|
| Money | USD 0, unchanged |
| Compute | One Claude Max subscription |
| Parallel agents | **At most 4 at once per lane** (embedded, server, core) |
| CI | GitHub Actions ubuntu-latest: QEMU from apt, native x86-64 |

### Graduation criteria (all required)

1. **Embedded.**
   - L1 and L2 compile to Thumb-2 and run on QEMU in CI. L1 gives the same MMIO trace as the interpreter (it is in the oracle suite). L2 gives the interpreter's echoed byte sequence and final `dropped` count, compared rather than the full trace: how many main-loop passes (and so status writes) a run makes depends on where the interrupts land, and the image's `@wfi` also returns once more per wake-up than the interpreter's. L2 runs 10,000 bytes at varied pacing on QEMU and on the simulator, and its overflow run holds main in a busy loop so that bytes are dropped on every run.
   - An oracle suite of at least 100 IR/source programs, covering every IR instruction the backend supports, gives identical results on the simulator, on QEMU and on the interpreter. Required pass rate: 100%.
   - The L1 image is at most 4 KiB of flash and 1 KiB of RAM (static RAM plus the stack high-water mark measured on the simulator), and its main loop has no runtime steps (E5, A6). The target is Cortex-M3 (`mps2-an385`); domains/embedded/VALUES.md asks for these limits on Cortex-M0+ or RV32, which stage 1 does not target, so the M3 figures stand in for them.
   - L2's worst-case handler time is measured on the simulator, in steps from UART receive exception entry to the return of the program's handler. QEMU's Cortex-M3 has no working DWT cycle counter (CYCCNT reads 0), and QEMU is not cycle-accurate anyway.
2. **Server.**
   - L1 (HTTP) compiles to x86-64 Linux, serves the 204-request corpus over real sockets in CI, and gives the same responses as the interpreter.
   - The same 100-program oracle rule applies (100%).
   - L2 (one `await`, a 2 s timeout, half the connections cancelled; domains/server/VALUES.md) runs on the interpreter and natively. This requires the async RFC to be decided first.
3. **Core.**
   - RFCs (1)–(5) are decided. Core domains review them; no veto may be unresolved.
   - The compiler litmus: a lexer for the Onuri source syntax, written in Onuri, tokenizes every `.onu` file in the repo with output identical to the Rust lexer, on the interpreter and on the x86-64 backend.
4. **Benchmark.** Re-run, extended with at least 10 tasks of 150 lines or more that separate the languages. Onuri's first-try success must not be more than 20 points below the worst of Python, TS and Rust.

### Stop lines

| Signal | Threshold | Action |
|---|---|---|
| Lane progress | 40 agent work sessions in a lane with no graduation item of that lane met | Stop the lane; write a new ADR |
| Oracle mismatch | The same backend/interpreter mismatch is unresolved after 3 fix attempts | needs-human |
| Usage | Weekly limit reached before half the week, 2 weeks in a row | 2 agents per lane |
| Core hypothesis | Benchmark rule in criterion 4 broken | No stage 2 until a design-review ADR |
| Constitution | A lane needs an amendment not covered here | needs-human |

## Consequences

- Stage 2 (Android or web, plus cross-target boundary types) opens only after one of the two domains graduates.
- From stage 2, components start moving to Onuri: first the Thumb-2 instruction encoder, then the IR parser.
- The v0 frontend keeps candidates B and C as records only. New work targets candidate A.
