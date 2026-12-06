# Onuri

Onuri (`.onu`) is a general-purpose programming language designed to be written mainly by AI agents and reviewed by humans. Its own compiler is meant to emit native code for every platform, without depending on another language or toolchain.

**Status:** stage 2 — Android (AArch64) and AI/GPU (SPIR-V) are the open domains; embedded, server and Web (Wasm) are in maintenance (rfcs/0010-stage-2-scope.md, docs/adr/0010-stage-2-plan.md, docs/adr/0025-open-ai-gpu-domain.md). Stage 1 graduated on 2026-12-02, stage 0 on 2026-12-01. Nothing here is usable yet.

## What we are testing first

Whether AI agents write correct Onuri more reliably than they write existing languages, and whether agents working from a precise spec and oracle tests can build domain libraries quickly. See `CONSTITUTION.md` article 1.

## Layout

| Path | Contents |
|---|---|
| `CONSTITUTION.md` | Project rules. Highest-ranking document |
| `docs/adr/` | Decision records |
| `docs/decisions/` | The decision agent's log: one line per decision, and what waits on Lumina's hand (ADR-0044) |
| `rfcs/` | Proposals for core changes |
| `spec/` | Language and IR specifications |
| `domains/<domain>/VALUES.md` | What each domain needs from the core, with litmus programs |
| `interp/` | Frontend and IR reference interpreter (Rust) |
| `cg-x64/` | IR → x86-64 static Linux ELF backend, no libc (server lane) |
| `cg-thumb/` | IR → ARMv7-M Thumb-2 bare-metal image backend (embedded lane) |
| `thumb-sim/` | Thumb-2 subset simulator, the local runner for `cg-thumb` |
| `litmus/` | Litmus programs per domain, and the compiler litmus (`litmus/compiler/lexer.onu`) |
| `pilot/` | Benchmark tasks, graders and reference solutions |
| `bench/` | Benchmark results |
| `docs/status/` | Stage status notes |

## Try it

```
cargo test
cargo run --bin oir -- run litmus/embedded/l1-blink.oir --ticks 6
```

## Stage 2 graduation criteria status

Criteria are in `docs/adr/0010-stage-2-plan.md` (decision 3); group 5 is in `docs/adr/0025-open-ai-gpu-domain.md` (decision 5). Each open domain graduates on its own criteria (CONSTITUTION 3.1); stage 2 graduates on groups 1–4. Stage 2 started on 2026-12-02. Checked against `main` at e9e67d4 (#198); the latest completed CI run is 47679156418 at 2287067, the run at e9e67d4 (47687462017) was still in progress; details in `docs/status/2026-12-07.md`.

| Criterion | Status | Evidence |
|---|---|---|
| **1. Android** (`cg-a64`, `.so`, JNI) | Not met (1b's run on the arm64 runner is missing) | 1a: met natively: the `a64-native` job runs on `ubuntu-24.04-arm`: `151/151 programs pass on native arm64`, `0 programs skipped`, `122 passing programs make calls`, 9/9 function-pointer programs; the same corpus on `a64-sim`. 1b: partly: L1 (#104) and L2 (#154, ADR-0026) as `.so` files through the NativeActivity callback table, traces equal to the interpreter's with the A4 destroy variants, on `a64-sim` in the `test` job (`cg-a64/tests/android_so.rs`); A7 is a compile error (ADR-0026 decision 3). The native test host exists (`cg-a64/tests/android_native.rs`). Missing: its run on the arm64 runner (a step in the `a64-native` job, human-owned CI); it has passed only locally under `qemu-aarch64`. 1c: met on CI: `jvm_round_trip` in `a64-native` on OpenJDK 17 prints `onuri jni round trip: PASS 26 cases on aarch64` and `cg-a64 jni round trip: PASS on a real JVM`; the library goes through `#[export(jni = …)]` (#171, ADR-0031) and `std::jni` (#188, ADR-0037) with no `unsafe` (#188); its handles are interim structs, not `extern type` (open reading, `docs/status/2026-12-07.md`). 1d: met: `l1_so_has_the_1d_form`, `l2_so_has_the_1d_form`. 1e: met: `l1_touch_callback_runs_no_runtime_routine`, with a negative test |
| **2. Web** (`cg-wasm`, JS shim) | Criteria met (all 2a–2e); in maintenance (ADR-0025). The move to maintenance is listed for Lumina to confirm or revert. | 2a: met (`domains/web/VALUES.md`, core-domain review, #89). The Web gate is met and the IR lowering runs (ADR-0019, ADR-0021). 2b: met: 151/151 programs on Node.js, 0 rejected, every module through `WebAssembly.validate`, in the `wasm-node` job (`cg-wasm/tests/oracle.rs`). 2c: met: L1 and L2 through the generated shim and a test DOM host on Node.js, traces equal to the interpreter's (`cg-wasm/tests/litmus.rs`, #137). 2d: met at the IR level (ADR-0021 Consequences, an agent reading Lumina has not yet confirmed; ADR-0025 depends on it): the A5 round trip, lone surrogates (checked and lossy) and `i64` as `BigInt` pass on Node.js (`cg-wasm/tests/roundtrip.rs`, `litmus.rs`) with IR-level bindings; it counts against 3a once the frontend's RFC-0011 typed handles produce the bindings. 2e: met: L1 `.wasm` 2466 bytes, shim 3635 bytes without the stack guard (guard 1178 B, own cap 1280 B), no start function |
| **3. Core** (boundary types RFC, Thumb-2 encoder in Onuri, borrow check) | Not met | 3a: partly: RFC-0011 accepted (#87, ADR-0011, ADR-0016); core steps 1–2 (#128, #131), step 3 export (#171, ADR-0031) and import (#198, ADR-0043), step 4 `host.jni` (#180, ADR-0034) and step 5's JNI part `std::jni` (#188, ADR-0037, ADR-0041) are on `main`; open: the items of #185 (thread attach, `Global::get`, state across native calls, `std::js`, `extern type` handles), RFC-0016 (#199, draft), and 2d going through typed handles. 3b: met: the `selfhost-thumb2` job matches the Rust back end's image files on 1742 images of 359 oracle programs, on the interpreter in full and on x86-64 (`cg-thumb/tests/selfhost.rs`). 3c: not met: RFC-0013 stages 1–3 are on `main` in shadow mode (M1) and the old checker still decides every program (`interp/tests/borrowck_shadow.rs`): stage 3 (#178, ADR-0032: `old accepts / IR rejects 0` on 2,214 programs), the dynamic loan tracker (#182, ADR-0035; blind spots #201); a hole on `main` (#187) is fixed by #189 (ADR-0040); gap #200 open. Stage 4 (views into `Vec`/`Map`) is not started: it needs length loans (#174; #186 is in rework), and two clean adversarial reviews of the implementation are missing. In review: IR verifier type rules (#194), interpreter meter (#197) |
| **4. Benchmark** (redesigned run) | Not met | Sandbox and visible-only grader on `main` (#93). 4a–4c not met: the first stage-2 run stopped at the ceiling guard (the smaller model solved 8/8 build tasks, ADR-0016 decision 4); the redesign is ADR-0020 (#127, on `main`, with the candidate `kvlog`); its mini guard has not run |
| **5. AI/GPU** (`cg-spirv`; ADR-0025 decision 5; not part of stage 2's graduation) | Not met | No CI job runs Vulkan or `spirv-val` yet (`gpu-lavapipe`, human-owned CI), so the following are local runs (#158, #184, #193; records in `bench/results/2026-12-06/`). 5a: not started. 5b: partly: the `irsmith` `gpu` profile is on `main` (#184, ADR-0033): 10,000 kernels on lavapipe, 10000 agree, all valid under `spirv-val`; two NVIDIA driver defects found on the GTX 1050 Ti are worked around (#193, ADR-0039); the oracle corpus is 45 kernels of the 100 needed, and the CI smoke run does not exist; #196 open. 5c: partly: L1's `i32` variant matches on both devices; `f32` L1 and L2 need RFC-0015 (#157, draft). 5d: not started; it counts only after Lumina confirms ADR-0025 decision 10's reading of CONSTITUTION 2.1. 5e: not met (the device rules are RFC-0015's) |

## Stage 1 (graduated 2026-12-02)

Criteria are in `docs/adr/0004-stage-1-plan.md`. Checked against `main` at e54fcee (#74), rows 3, 3a' and 4 at 1d573ce (#82); statuses for rows 1, 1a and 3a as read by ADR-0006 (2026-12-02), row 4 as scored by ADR-0008. All four criteria are met; stage 1 graduated on 2026-12-02 (ADR-0009). QEMU items run only in CI (job `qemu-thumb`; last main run 46740295271).

| Criterion | Status | Evidence |
|---|---|---|
| **1. Embedded** | **Met** | All three items below, as read by ADR-0006 (`docs/adr/0006-stage-1-decisions.md`): Cortex-M3 only (M0+/RV32 later), L2 "same trace" = echoed bytes and `dropped` count, handler timing deferred to stage 2 |
| 1a. L1 and L2 on QEMU, same trace as the interpreter | Met | `cg-thumb/tests/qemu.rs`: L1 (`l1_blink_ir`, `l1_blink_onu`) is in the oracle, `qemu_matches_the_interpreter` compares output trace and status. L2: `l2_on_qemu_matches_the_interpreter` (10,000 bytes, plus an overflow run with 8 echoed, 12 dropped). L2 compares the echoed bytes and the `dropped` count, which ADR-0006 accepts as "same trace" |
| 1b. Oracle ≥ 100 programs, every supported instruction, 100% on sim, QEMU and interpreter | Met | `cg-thumb/tests/qemu.rs`: `oracle_has_at_least_100_programs` (331 programs), `oracle_covers_every_supported_instruction`, `simulator_matches_the_interpreter` (1609/1609 images), `qemu_matches_the_interpreter` (1619/1619 on QEMU in CI). #68, #72 |
| 1c. L1 image ≤ 4 KiB, no runtime steps in the main loop | Met | `l1_image_is_at_most_4_kib` (1760 B `.oir`, 1772 B `.onu`), `l1_main_loop_has_no_runtime_steps` (16 instructions per iteration) |
| **2. Server** | **Met** | All three items below |
| 2a. L1 HTTP serves the 204-request corpus over real sockets, same responses as the interpreter | Met | `cg-x64/tests/net.rs`: `native_server_l1` ("204 native responses match the interpreter") |
| 2b. Oracle ≥ 100 programs, 100% | Met | `cg-x64/tests/oracle.rs`: `oracle_has_at_least_100_programs` (118 programs), `oracle_programs_cover_every_supported_instruction`, `native_oracle` (1971 native runs agree). #52 |
| 2c. L2 on the interpreter and natively (async RFC decided) | Met | RFC-0003 a2 decided (ADR-0005). Interpreter: `interp/tests/server_l2_async.rs` (`small_l2_passes`, `medium_l2_passes`, source `litmus/server/l2-async.a.onu`, #63). Native: `cg-x64/tests/net.rs` `native_server_l2_async_matches_interpreter`, `native_server_l2_poll_matches_interpreter` |
| **3. Core** | **Met** | All items below |
| 3a. RFCs (1)–(5) decided, no unresolved veto | Met | ADR-0006 accepts RFC-0004 (data types) as implemented; domain review waived by ADR-0006. ADR-0005 decides RFC-0005 (errors), 0006 (text), 0007 (collections), 0008 (modules). No veto |
| 3a'. RFCs implemented | Met | On main: data types #42 (`interp/tests/data_types.rs`), errors #62 (`errors.rs`), text #64 (`text.rs`), modules #75 (`modules.rs`), collections #71 (`collections.rs`). Collections are without views into growable storage, as ADR-0006 decided for stage 1 (the borrow check over IR/typed HIR moves to stage 2) |
| 3b. Compiler litmus: Onuri lexer = Rust lexer on every `.onu`, interpreter and x86-64 | Met | `interp/tests/litmus_lexer.rs`: `lexer_on_the_interpreter_matches_rust`, `lexer_on_x86_64_matches_rust` (203 files, plus lexical-error cases). Float literals are compared as their digit strings. #74 |
| **4. Benchmark** | **Met** | `bench/results/2026-12-02/`: 10 public stage-1 tasks of 150+ lines (#69) and 5 hidden ones (ADR-0008) × 4 languages × 3 runs, run at e6c3e83; the 30 public Onuri attempts regrade 30/30 at 1d573ce. First try: Onuri 45/45, Python 45/45, TS 45/45, Rust 44/45, so Onuri is not more than 20 points below the worst baseline. Ceiling again: no separation shown (ADR-0008) |

## Stage 0 (graduated 2026-12-01)

Criteria are in `docs/adr/0001-stage-0-plan.md`. All four met; Lumina started stage 1 (ADR-0004).

| Criterion | Status | Evidence |
|---|---|---|
| 1. Memory model ADR accepted, no core-domain veto | Met | `docs/adr/0003-memory-model.md` (candidate A, provisional) |
| 2. Interpreter runs each core domain's L1 | Met | `interp/tests/embedded_l1.rs`, `server_l1.rs`, `android_l1.rs`, `gpu_l1.rs` |
| 3. Capability check accepts the litmus, rejects one violation per domain | Met | `interp/tests/graduation_cap.rs` |
| 4. Benchmark: 20 tasks x 4 languages x 3 runs | Met | `bench/results/2026-12-01/` (Onuri 90/90, Python 90/90, TS 90/90, Rust 89/90; ceiling effect) |

## License

Dual-licensed under MIT or Apache-2.0, at your option. See `LICENSE-MIT` and `LICENSE-APACHE`.
