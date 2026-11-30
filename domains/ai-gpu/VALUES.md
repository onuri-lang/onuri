# AI / GPU — VALUES

**Scope:** GPU compute kernels emitted as SPIR-V and PTX; host code that launches them.
**Baseline language:** CUDA C++.

## What we optimize (ranked)

1. Throughput: memory bandwidth and arithmetic utilization
2. Explicit control of the memory hierarchy (global, shared, private)
3. Numeric control: precision, layout, vector types
4. One language for host and device code

## Hard constraints (veto basis)

| ID | Constraint | Check |
|---|---|---|
| G1 | A device code subset. Code marked for the GPU (capability `gpu`) rejects heap allocation, recursion, exceptions/unwinding, and dynamic dispatch. | Capability check rejects each construct under `gpu` |
| G2 | Explicit address spaces. Pointers/references carry global/shared/private address space in their type; mixing them is a compile error. | Conformance tests |
| G3 | Barriers and workgroup-shared memory are expressible, and a barrier in divergent control flow is rejected or flagged. | L1 uses shared memory + barrier; divergent-barrier variant fails |
| G4 | Numeric types: f16, bf16, f32, f64, fixed-width ints, vector types; float semantics (no implicit fast-math) are defined. | Conformance tests per type |
| G5 | Exact data layout shared between host and device (no hidden padding differences). | Layout test: host struct and device struct match byte for byte |
| G6 | No implicit host-device transfer. Moving data between host and device is explicit in source. | Interpreter trace: transfers appear only where written |
| G7 | Memory model covers device scopes (workgroup, device, system) for atomics. | Memory model ADR names these scopes |

## Preferences (no veto)

- Kernels and host code in the same file, same types
- Compile-time tiling parameters
- Tensor/array operations as a library or domain extension, not core syntax

## Litmus programs

### L1 — Tiled matrix multiply
C = A × B for f32 matrices using workgroup tiles in shared memory and barriers.

| Stage | Pass criteria |
|---|---|
| 0 | Interpreter simulates workgroups and shared memory; result matches naive multiply for 64×64 and 257×129 (non-multiple of tile); G1–G3, G5, G6 pass |
| 1+ | SPIR-V (Vulkan) and/or PTX run on a real GPU; GFLOPS vs CUDA baseline recorded |

### L2 — Parallel reduction
Sum of 1,000,000 f32 values with a two-level workgroup reduction.

| Stage | Pass criteria |
|---|---|
| 0 | Result within defined float tolerance; atomics use declared scope (G7) |
| 1+ | Bandwidth vs CUDA baseline recorded |

## Red flags

- A single global memory model with no device scopes
- Implicit fast-math
- Device code that silently falls back to host when a construct is unsupported
