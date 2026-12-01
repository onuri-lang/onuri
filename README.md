# Onuri

Onuri (`.onu`) is a general-purpose programming language designed to be written mainly by AI agents and reviewed by humans. Its own compiler is meant to emit native code for every platform, without depending on another language or toolchain.

**Status:** stage 0 — design and the IR reference interpreter. Nothing here is usable yet.

## What we are testing first

Whether AI agents write correct Onuri more reliably than they write existing languages, and whether agents working from a precise spec and oracle tests can build domain libraries quickly. See `CONSTITUTION.md` article 1.

## Layout

| Path | Contents |
|---|---|
| `CONSTITUTION.md` | Project rules. Highest-ranking document |
| `docs/adr/` | Decision records |
| `rfcs/` | Proposals for core changes |
| `spec/` | Language and IR specifications |
| `domains/<domain>/VALUES.md` | What each domain needs from the core, with litmus programs |
| `interp/` | IR reference interpreter (Rust) |

## Try it

```
cargo test
cargo run --bin oir -- run litmus/embedded/l1-blink.oir --ticks 6
```

## Graduation criteria status

Stage 0 criteria are in `docs/adr/0001-stage-0-plan.md`.

| Criterion | Status | Evidence |
|---|---|---|
| 1. Memory model ADR accepted, no unresolved core-domain veto | Met | `docs/adr/0003-memory-model.md` (candidate A, provisional; reviews by all 4 core domains, no veto) |
| 2. Interpreter runs the L1 litmus program of each core domain | Met | `interp/tests/embedded_l1.rs`, `server_l1.rs`, `android_l1.rs`, `gpu_l1.rs`. L2 tracked: embedded and GPU done (`embedded_l2.rs`, `gpu_l2.rs`); server and Android wait for async and threads |
| 3. Capability check accepts the 4 litmus programs and rejects a violating program per core domain | Met | `interp/tests/graduation_cap.rs` (`cargo test --test graduation_cap`); litmus checked under candidate A (ADR-0003). The heap variants are caught by the "calls a function not marked `no_heap`" rule; a direct `heap.alloc` under `no_heap` is covered at IR level in `embedded_l1.rs` |
| 4. Benchmark: 20 tasks x 4 languages x 3 runs, recorded | Met | `bench/results/2026-12-01/`: first-try success Onuri (A) 90/90, Python 90/90, TypeScript 90/90, Rust 89/90 (20 public + 10 hidden tasks; ceiling effect noted) |

All four criteria are met. Starting stage 1, and choosing its domain, is Lumina's decision (ADR-0001).

## License

Dual-licensed under MIT or Apache-2.0, at your option. See `LICENSE-MIT` and `LICENSE-APACHE`.
