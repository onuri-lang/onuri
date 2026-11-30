# Embedded — VALUES

**Scope:** bare-metal microcontrollers (ARM Cortex-M Thumb-2, RISC-V RV32), no OS, kilobytes of memory.
**Baseline languages:** C, Rust (`no_std`).

## What we optimize (ranked)

1. Memory: every byte of RAM and flash
2. Determinism: worst-case timing is knowable
3. Direct hardware control: registers, interrupts, exact data layout
4. Correctness without a debugger: failures caught at compile time

## Hard constraints (veto basis)

Each constraint names the check that proves a violation. A veto must cite one of these (CONSTITUTION 6.4).

| ID | Constraint | Check |
|---|---|---|
| E1 | No mandatory heap or garbage collector. A program that never allocates must need no allocator and no GC runtime. | Litmus L1 builds with capability `no_heap`; interpreter reports zero heap operations |
| E2 | No hidden allocation. Any language construct that allocates must be visible in source and rejected under `no_heap`. | Capability check rejects each allocating construct under `no_heap` (test per construct) |
| E3 | Static memory bound. Stack and static memory of a `no_heap` program must be computable at compile time (no unbounded recursion unless declared). | Compiler reports a stack bound for L1; recursion without a bound is rejected under `no_heap` |
| E4 | No mandatory runtime or OS. Startup must not require threads, files, or a scheduler. | L1 runs from a bare entry point in the interpreter with no runtime services |
| E5 | Bounded pauses. No language feature may introduce pauses that the programmer cannot bound (GC cycles, lazy init locks). | Interpreter trace shows no runtime-inserted work between L1 steps |
| E6 | Defined integer semantics. Fixed-width integers; overflow behavior is defined and selectable (wrap / trap). | Conformance tests for wrap and trap at every width |
| E7 | Volatile MMIO. Reads and writes to device registers are never reordered, merged, or removed. | Interpreter MMIO log in L1 matches source order exactly |
| E8 | Interrupt-safe shared state. Data shared between an interrupt handler and main code must use a construct the compiler checks (atomic or critical section). | Unprotected shared access in a variant of L1 is a compile error |
| E9 | Configurable failure. Panic must be configurable to halt/reset without stack unwinding. | L1 variant with panic=halt has no unwinding tables or code |
| E10 | Exact layout. Struct layout, alignment and bit fields can be fixed for register maps. | Layout tests against a reference register map |

## Preferences (no veto)

- Zero-cost abstractions over macros
- Compile-time evaluation for lookup tables and register maps
- Small code over fast code when they conflict
- Clear `unsafe` boundary, kept small

## Litmus programs

### L1 — Blink with a timer interrupt
A timer interrupt fires every 500 ms; the handler toggles a flag; the main loop writes the flag to an LED register (MMIO). No heap.

| Stage | Pass criteria |
|---|---|
| 0 (interpreter) | Simulated timer + MMIO; LED register log toggles at each tick; passes E1–E5, E7–E9 checks |
| 1+ (backend) | Flash ≤ 4 KB, RAM ≤ 1 KB on Cortex-M0+ / RV32; runs in QEMU |

### L2 — Fixed-size ring buffer between interrupt and main loop
UART-style receive interrupt pushes bytes; main loop pops and echoes. Capacity fixed at compile time.

| Stage | Pass criteria |
|---|---|
| 0 | No lost or duplicated bytes across 10,000 simulated interrupts at random points; E8 enforced |
| 1+ | Same, on QEMU, with measured worst-case handler time |

## Red flags (raise in any debate)

- "We'll add a no-GC mode later"
- Features whose cost depends on a runtime the programmer cannot see
- Standard library types that allocate by default with no fixed-capacity twin
