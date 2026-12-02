# RFC-0010: Stage 2 scope

- **Status:** Decided (ADR-0010, 2026-12-02)
- **Author:** coordinator (drafted for Lumina)
- **Decides:** the domains of stage 2, which stage-1 domains move to maintenance (CONSTITUTION 3.1), the order between the two new lanes, and the stage-2 work of the core and measurement lanes

## 1. Summary

Stage 1 graduated on 2026-12-02 (ADR-0009). This RFC proposes the following for stage 2:

1. **Two domains: Android and Web.**
   - Android: an AArch64 native backend that emits an ELF shared library (`.so`) for the NDK, with a JNI boundary.
   - Web: a WebAssembly backend with a JS boundary.
2. **Web's lowering starts after Android's.** Web lowers IR only after the Android lane has landed the AArch64 encoder and calling convention. Until then, Web works on everything that is not lowering.
3. **Embedded and server move to maintenance.** CONSTITUTION 3.1 allows at most two open domains.
4. **A core lane** with three items: a cross-target boundary types RFC; compiler components moving to Onuri (first the Thumb-2 instruction encoder, then the IR parser); a borrow check over IR or typed HIR that lifts the RFC-0007 §11 restriction.
5. **A measurement lane** that redesigns the benchmark so that it can separate the languages (ADR-0009 decision 2), and records the domain measurements.

The plan (budget, agents per lane, graduation criteria, stop lines, CI needs) is in ADR-0010.

## 2. Motivation

- **Android.** Android is a core domain (CONSTITUTION 6.3) with hard constraints already written (`domains/android/VALUES.md` A1–A7). Its stage-0 litmus L1 runs on the interpreter (`interp/tests/android_l1.rs`). Text boundary APIs for JNI exist (RFC-0006 §4.9), and so does the unmangled export form that JNI and NativeActivity need (RFC-0008 §9.1). AArch64 is also the CPU of most phones and of many servers, so the encoder is reused later.
- **Web.** The web reaches the most users after the server. WebAssembly is an official platform execution format (CONSTITUTION 2.3). The JS shim is an accepted exception (2.4), so the boundary must be designed to keep it thin from the start.
- **Order.** Both backends need the same lowering pieces: block order, register or stack allocation, calls. If two lanes change them at once, they conflict. AArch64 is a register machine like the two stage-1 backends, so the Android lane extends the existing shape first. Wasm is a stack machine with structured control flow; it lowers from a stable base.
- **Boundary types.** ADR-0004 named "cross-target boundary types" as part of stage 2. JNI needs function pointers (the `JNIEnv` function table) and opaque handles (`jobject`, `jstring`). The JS boundary needs JS values and text. Neither works with v0 types alone: function pointers are not in the v0 frontend (spec/syntax-v0.md §5).
- **Self-hosting.** RFC-0002 §3.2 moves components to Onuri from stage 2, one at a time, each byte-identical to the Rust one on the oracle suite.
- **Borrow check.** Stage 1 ships `Vec` and `Map` with no views into their buffers (RFC-0007 §11). A compiler written in Onuri needs them. The fix is a borrow check that sees every evaluation order and path, over the IR or a typed HIR.
- **Benchmark.** Both earlier runs hit a ceiling: every language at or near 100% (`bench/results/2026-12-01/`, `bench/results/2026-12-02/`). The benchmark cannot test the core hypothesis (CONSTITUTION 1.2) until it can separate the languages.

## 3. Proposal

### 3.1 Domains

| Domain | Stage 2 state | Tier (6.3) |
|---|---|---|
| Android | open | core (veto) |
| Web | open | advisory |
| Embedded | maintenance | core (veto) |
| Server | maintenance | core (veto) |
| AI/GPU, network, others | closed | unchanged |

Web is an advisory domain under 6.3 and stays one in this RFC. Promoting it to core is a constitution change and is not proposed here.

### 3.2 Maintenance

Embedded and server are in maintenance for stage 2. In maintenance:

- **Allowed:** bug fixes; oracle upkeep (keeping `cg-thumb` and `cg-x64` and their oracles green when the IR or the frontend changes); CI upkeep that a human makes.
- **Not allowed:** new domain features, new targets (Cortex-M0+, RV32), new litmus programs.
- **Core work that touches them** stays allowed. The Thumb-2 encoder moving to Onuri reads `cg-thumb`. IR changes must keep both backends passing (CONSTITUTION 5.3).
- Their hard constraints (`VALUES.md`) keep their veto (6.3). A stage-2 RFC that breaks E1–E8 or S1–S8 is still vetoed.

To revert: a later ADR reopens embedded or server as an open domain. Under CONSTITUTION 3.1, that needs one of Android or Web to meet its criteria or to move to maintenance first.

### 3.3 Android lane

Crate `cg-a64`:
- an A64 instruction encoder;
- lowering from IR v0 with the AAPCS64 calling convention;
- an ELF64 writer with two outputs:
  - static Linux executables with raw syscalls, for the oracle suite (the `cg-x64` shape);
  - a position-independent shared library (`ET_DYN`) with `.dynsym` exports, `DT_NEEDED` imports and load segments aligned for 16 KiB pages, for the NDK.
- the JNI boundary: `JNI_OnLoad` and `Java_…` exports through `#[export]` (RFC-0008 §9.1), calls through the `JNIEnv` function table, text through RFC-0006 §4.9;
- the NativeActivity boundary: `ANativeActivity_onCreate` and its C-ABI callback table (A1).

No NDK toolchain, linker or `libc` header is used to build. Platform libraries are reached only through dynamic imports (CONSTITUTION 2.1).

The local runner is `a64-sim`, an A64 subset simulator in Rust, as `thumb-sim` was for stage 1. An arm64 CI runner, or the `qemu-aarch64` fallback, confirms its results (ADR-0010 decision 7).

APK packaging (zip, binary XML manifest, signing) is not in stage 2. The `.so` is the deliverable. The VALUES.md rows that need an APK or an emulator are deferred to stage 3 (ADR-0010 decision 8).

### 3.4 Web lane

Crate `cg-wasm`:
- a Wasm binary module writer (sections, LEB128, validation by construction);
- lowering from IR v0 to structured control flow on the Wasm stack machine;
- a compiler-generated JS shim (CONSTITUTION 2.4): imports and exports, the text conversion DOM calls need, scheduling on the event loop, and nothing else (ADR-0010 decision 10). The shim is generated per program, never hand-written per program, and kept as small as possible;
- `domains/web/VALUES.md` with hard constraints and two litmus programs. Web has none today.

Web uses Wasm 1.0 plus only features that Node.js LTS ships. Node.js is the gating runtime; a headless browser run is an optional measurement. The lane lists the features in its first PR. Async uses RFC-0003 tasks polled by the host, so it does not need JS Promise Integration.

**Order.** Before the gate in ADR-0010 is met, the Web lane works only on: `VALUES.md` and the litmus programs on the interpreter; the module writer; the shim generator; the test host. IR lowering in `cg-wasm`, and any change to shared lowering code, starts after the gate.

### 3.5 Core lane

1. **Cross-target boundary types RFC.** At least:
   - function pointer types in the frontend (`fn(T) -> U`, IR `fnptr`), for JNI and A1 callbacks;
   - C-ABI struct layout (`#[layout(c)]` or similar);
   - opaque platform handles (`jobject`, `jstring`, JS values);
   - text at the boundary: the open item 9 of RFC-0006 (lossy UTF-16, a Modified UTF-8 encoder for `NewStringUTF`) and JS strings with lone surrogates;
   - 64-bit integers to JS (`BigInt`);
   - optionally, the server/app shared-types preference of Android.

   Android reviews with veto, Web as advisory, the other core domains for conflicts with their hard constraints.
2. **Compiler components in Onuri.** First the Thumb-2 instruction encoder, then the IR parser (RFC-0002 §3.2, ADR-0004 "Consequences"). Each must give output identical to the Rust component on the oracle suite.
3. **Borrow check over IR or typed HIR.** It brings back views into growable storage (RFC-0007 §11) soundly. It is a core change, so it comes with an RFC or an amendment to RFC-0007.

### 3.6 Measurement lane

1. **Benchmark redesign** (ADR-0009 decision 2): multi-file tasks much longer than 150 lines, a smaller model as well as the current one, and measures beyond first-try success. The design is in ADR-0010.
2. **Domain measurements:** `.so` and `.wasm` sizes, startup work (A6), and anything VALUES.md asks to be "recorded".
3. **Optional:** embedded interrupt handler timing (deferred to stage 2 by ADR-0006). It is a measurement, not a feature, so maintenance does not forbid it. It is not a stage-2 criterion.

### 3.7 Known limitations carried from stage 1

| Limitation | Source | Stage 2 |
|---|---|---|
| No views into growable collections | RFC-0007 §11, ADR-0006 | core item 3 |
| Interrupt handler timing not measured | ADR-0006 decision 2 | optional measurement (3.6) |
| Cortex-M0+ and RV32 not supported | ADR-0006 decision 2 | deferred until embedded reopens |
| Function pointers not in the v0 frontend | spec/syntax-v0.md §5 | boundary types RFC |
| Lossy UTF-16 and Modified UTF-8 encoder missing | RFC-0006 §8 item 9 | boundary types RFC |
| No guaranteed removal of unused items | RFC-0008 §9.5 | needed by the size criteria; the lane that needs it first does it, through the core lane |
| No read-only memory for `rodata`; the IR verifier is the guard | RFC-0006 §10 | unchanged; the new backends map `rodata` read-only where the target allows it |
| The benchmark does not separate the languages | ADR-0009 decision 2 | measurement lane |

## 4. Ideal check (ADR-0007 principle 1)

| Part of the ideal | How stage 2 serves it |
|---|---|
| AI agents write it correctly | The benchmark is redesigned so that the claim can be tested at all; the core-hypothesis stop line stays. |
| Own native code, no external toolchain | Both backends emit machine code and container formats directly: no NDK linker, no LLVM, no `wasm-ld`, no Emscripten. Official tools are used only as oracles (2.5). |
| Fast progress | Two lanes run in parallel. The Web gate prevents conflicts in shared code, the most likely cause of rework. |
| Small and fast binaries | Size limits and "no startup work" criteria for the `.so` and the `.wasm`. Reference sizes and a speed figure from outside toolchains (NDK C, `clang`/`rustc` Wasm) are recorded for comparison, never used to build (ADR-0010 decision 9). |

None of the four is traded away. The one cut in scope, APK packaging, is deferred, not dropped.

## 5. Alternatives considered

- **Android only.** It keeps Web's design risk out, but takes about twice the wall-clock time for two domains.
- **Web and Android with no order.** It is faster on paper. Two lanes reshaping the same lowering code at once is the conflict ADR-0004's lanes avoided by having separate crates.
- **Keep embedded or server open.** CONSTITUTION 3.1 allows two. Keeping one would mean only one new domain.
- **A C or LLVM path for Android.** NDK `clang` would give a `.so` quickly. It breaks CONSTITUTION 2.1.
- **APK in stage 2.** Packaging and signing (APK Signature Scheme v2/v3) are large and do not test the language. They come after the `.so` works.
- **AI/GPU instead of Web.** It is a core domain, but SPIR-V/PTX backends carry the highest design risk (RFC-0002 §4), and there is no simple way to run them in CI.

## 6. References

- CONSTITUTION 2.1–2.5, 3.1, 3.3, 3.4, 6.3, 7.6
- RFC-0002 §3.2 · ADR-0004 · ADR-0006 · ADR-0007 · ADR-0008 · ADR-0009
- RFC-0003 (async) · RFC-0006 §4.9, §8 item 9 · RFC-0007 §11 · RFC-0008 §9.1, §9.5
- `domains/android/VALUES.md` · `bench/results/2026-12-02/README.md`
- spec/ir-v0.md (`fnptr`, `call_indirect`) · spec/syntax-v0.md §5
