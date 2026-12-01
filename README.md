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
| 3. Capability check accepts the 4 litmus programs and rejects a violating program per core domain | Met | `interp/tests/graduation_cap.rs` (`cargo test --test graduation_cap`); litmus checked under candidate A (ADR-0003). The heap variants are caught by the "calls a function not marked `no_heap`" rule; a direct `heap.alloc` under `no_heap` is covered at IR level in `embedded_l1.rs` |

## License

Dual-licensed under MIT or Apache-2.0, at your option. See `LICENSE-MIT` and `LICENSE-APACHE`.
