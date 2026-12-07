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

Criteria are in `docs/adr/0010-stage-2-plan.md` (decision 3); group 5 is in `docs/adr/0025-open-ai-gpu-domain.md` (decision 5). Each open domain graduates on its own criteria (CONSTITUTION 3.1); stage 2 graduates on groups 1–4. Stage 2 started on 2026-12-02. Checked against `main` at ee1cf64 (#241); the CI lines are from the newest completed run on `main`, 47888727203 at ee1cf64 (#241), all seven jobs green. Progress (percent, each with its basis): group 1 100% (5 of 5 criteria), group 2 100% (5 of 5), group 3 29% (4 of 14 counted items), group 4 88% of its pre-probe build list (7 of 8 items; 0 of 3 criteria; 4a to 4c not reached), overall about 79% (an estimate: equal-weight average of the four groups, 100, 100, 29 and 88). Details in `docs/status/2026-12-07.md`; open decisions for Lumina are in `docs/decisions/LOG.md`.

| Criterion | Status | Evidence |
|---|---|---|
| **1. Android** (`cg-a64`, `.so`, JNI) | Met on the records (1a to 1e); 1c's reading is open (`docs/status/2026-12-07.md`) | 1a: met natively: the `a64-native` job runs on `ubuntu-24.04-arm`: `151/151 programs pass on native arm64` (run 47888727203); the same corpus on `a64-sim`. 1b: met: L1 (#104) and L2 (#154, ADR-0026) as `.so` files through the NativeActivity callback table, traces equal to the interpreter's with the A4 destroy variants, on `a64-sim` in the `test` job (`cg-a64/tests/android_so.rs`); A7 is a compile error (ADR-0026 decision 3); the native test host (`cg-a64/tests/android_native.rs`) runs in the `a64-native` job since #206 (ADR-0050 decision 2) and run 47888727203 on `main` prints `cg-a64 android native host: L1 PASS (2 scripts) on native arm64`, `cg-a64 android native host: L2 PASS (3 scripts, 7 background threads) on native arm64` and `cg-a64 android native host: attacks PASS (20 cases) on native arm64`. 1c: met on CI: `jvm_round_trip` in `a64-native` on OpenJDK 17 prints `onuri jni round trip: PASS 26 cases on aarch64` and `cg-a64 jni round trip: PASS on a real JVM`; the library goes through `#[export(jni = …)]` (#171, ADR-0031) and `std::jni` (#188, ADR-0037) with no `unsafe` (#188); its handles are interim structs, not `extern type` (open reading, `docs/status/2026-12-07.md`). 1d: met: `l1_so_has_the_1d_form`, `l2_so_has_the_1d_form`. 1e: met: `l1_touch_callback_runs_no_runtime_routine`, with a negative test |
| **2. Web** (`cg-wasm`, JS shim) | Criteria met (all 2a–2e); in maintenance (ADR-0025, confirmed by ADR-0048). | 2a: met (`domains/web/VALUES.md`, core-domain review, #89). The Web gate is met and the IR lowering runs (ADR-0019, ADR-0021). 2b: met: 151/151 programs on Node.js, 0 rejected, every module through `WebAssembly.validate`, in the `wasm-node` job (`cg-wasm/tests/oracle.rs`). 2c: met: L1 and L2 through the generated shim and a test DOM host on Node.js, traces equal to the interpreter's (`cg-wasm/tests/litmus.rs`, #137). 2d: met at the IR level (ADR-0021 Consequences; confirmed by ADR-0048 decision 1): the A5 round trip, lone surrogates (checked and lossy) and `i64` as `BigInt` pass on Node.js (`cg-wasm/tests/roundtrip.rs`, `litmus.rs`) with IR-level bindings; through the frontend's typed handles it is item 3 of 3a (ADR-0047), which waits on `std::js`. 2e: met: L1 `.wasm` 2466 bytes, shim 3635 bytes without the stack guard (guard 1178 B, own cap 1280 B), no start function |
| **3. Core** (boundary types RFC, Thumb-2 encoder in Onuri, borrow check) | Not met (3a 2 of 5 items, 3b met, 3c 1 of 8 M2 conditions; 29% of 14 counted items) | 3a: partly, read as the five items of ADR-0047 decision 1: item 1 (RFC-0011 decided, ADR-0011, ADR-0016) met; item 2 (1c through `std::jni`, no `unsafe`, real JVM in CI) met; item 3 (2d through typed handles on Node.js in CI) not met (`std::js` is not on `main`); item 4 (every specified part built or a named error with a §10.7 row and an issue) not verified from records; item 5 (no stack bound that leaves foreign re-entry out, RFC-0016 Part C, #199 draft) not met. On `main`: core steps 1–2 (#128, #131), step 3 (#171, #198), step 4 (#180), step 5's JNI part (#188, #195); thread attach, UI slots, `Global::get` and the panic path move to stage 3 (ADR-0047). 3b: met: the `selfhost-thumb2` job matches the Rust back end's image files on 1742 images of 359 oracle programs, on the interpreter in full and on x86-64 (`cg-thumb/tests/selfhost.rs`). 3c: not met: RFC-0013 stages 1–3 are on `main` in shadow mode (M1) and the old checker still decides every program (`interp/tests/borrowck_shadow.rs`): stage 3 (#178, ADR-0032: `old accepts / IR rejects 0` on 2,214 programs), the dynamic loan tracker (#182, ADR-0035; blind spots #201); a hole on `main` (#187) is fixed by #189 (ADR-0040); gap #200 open. Stage 4 (views into `Vec`/`Map`, M2) is not started: ADR-0049 drops the static length-loan rule (#186 closed, ADR-0036 withdrawn) and lists eight M2 entry conditions; 1 of 8 is met, the dynamic tracker (#182). The model validation is on `main` and in CI (#208, #222, ADR-0045) but its bar of 0 unkilled behaviour-changing mutants is not reached (20 per seed); the claim test covers the six unsafe programs (#208) and not yet the two `Fixed` forms; #200, #201 and the RFC-0013 amendment are open. Two clean adversarial reviews of the implementation are missing. IR verifier type rules (#194, ADR-0038) merged, with follow-ups #217 and #225; the interpreter meter merged (#197, ADR-0042), as did #219 (stack objects given back) |
| **4. Benchmark** (redesigned run) | Not met (88% of the pre-probe build list, 7 of 8; 4a to 4c not reached) | Sandbox and visible-only grader on `main` (#93). The mini guard of 2026-12-07 was a ceiling, 2 of 2 (after 8 of 8 on 2026-12-03). ADR-0053 (#210) replaces the Python guard with a four-language probe of the 12 active tasks (ceiling if fewer than 6 can separate) and ADR-0054 (#227) sets the grader limits per language (three judge verdicts, an idea round, security answers); the probe is 48 new attempts. ADR-0054 now has amendments 1 to 7 (#233 to #236, #238, #240). Build list before the probe (ADR-0054 decision 4): 7 of 8 items done (#219, #232, #230 and #237, #231, the private harness's hidden texts, #224, and the preflight, which passed on this host on 2026-12-08); only the token, pasted by Lumina, remains (`docs/decisions/LOG.md`). The real probe is 48 new attempts with the smaller model, estimated at USD 5 to 8. The public residual-bias list: one variant passes in every native language and fails in Onuri, none runs toward Onuri; the hidden set: none in either direction. 4a to 4c not reached: no probe, pilot or full run has run |
| **5. AI/GPU** (`cg-spirv`; ADR-0025 decision 5; not part of stage 2's graduation) | Not met | The `gpu-lavapipe` job (#206, ADR-0050 decision 3) runs on `main`; run 47888727203 prints `cg-spirv spirv-val: 44 modules, 44 valid`, `cg-spirv vulkan oracle (llvmpipe (LLVM 20.1.2, 256 bits)): 45 kernels PASS`, `cg-spirv gpu smith spirv-val: 200 modules, 200 valid` and `cg-spirv gpu smith (llvmpipe (LLVM 20.1.2, 256 bits)): 200 kernels, 200 agree, 0 mismatches`. 5a: not started. 5b: partly: validation and the 200-kernel smoke run are shown by CI; the oracle corpus is 45 kernels of the 100 needed; the 10,000-kernel campaign is a local record (#184, ADR-0033; two NVIDIA defects worked around, #193, ADR-0039), and whether it counts without CI is an open reading (`docs/status/2026-12-07.md`); #196 open. 5c: partly: L1's `i32` variant matches on both devices (local; CI not verified from records); `f32` L1 and L2 need RFC-0015 (#157, draft). 5d: not started; ADR-0048 decision 2 confirms the reading of CONSTITUTION 2.1 (Vulkan loader, drivers and dynamic linker are platform interfaces), so it can count once built. 5e: not met (the device rules are RFC-0015's) |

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
