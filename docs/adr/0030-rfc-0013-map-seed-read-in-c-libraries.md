# ADR-0030: RFC-0013: the `Map` seed read re-enters nothing in a C library (R4, seed 30009323 class)

- **Status:** Accepted
- **Date:** 2026-12-04
- **Decided by:** the core-lane author of RFC-0013's R4 items under ADR-0007 principles 3 and 6 (agent); reported after the fact (ADR-0017)
- **Applies to:** RFC-0013 §8.3.3 and §14.4 (items 8 and 11); ADR-0023 decision 4; syntax-v0 §3's host contract for runtime imports (RFC-0012 §4.7.3)
- **Required by:** RFC-0013 R4 and §10 M1's exit: the borrow fuzzer's C-library program of seed 30009323 was accepted by the old checker and rejected by the IR check

## Context

In a C library (RFC-0014), `f0(&mut G)` calls `M.insert`, whose generated `Map<K, V>.rebuild` reads the hash seed with `call_extern @rand_seed`. ADR-0023 decision 4 gives a runtime import an empty summary only outside a C library, so the IR check gave `@rand_seed` the foreign summary there: the union of every export's summary (§8.3.3). An export truncates `G`, so the IR check reported rule B (`f0` is lent `&mut G` and may change `G` by name). §14.4 item 11 recorded this as relying on RFC-0012's entry guard. It does not: the frontend never treats `@rand_seed` as foreign-reaching, in any module (`global_touches` counts only user `extern fn`s, and `@rand_seed` is in `guard_calls`' exempt set unconditionally), so no guard brackets that call. The old checker's acceptance rests on the host never calling back from `rand_seed`.

§8.3.3 offered two ways out: (a) model the entry guard in the IR check, leaving a guarded root's effects out of the summaries, or (b) give generator-inserted runtime host calls such as `@rand_seed` a trusted empty summary in a C library.

## Decision

(b). In the IR check, a `call_extern @rand_seed` whose extern has the runtime signature `() -> u64` and whose caller is a `Map`'s generated function (`@Map<…>`) re-enters nothing, in a C library as elsewhere: its summary is empty, and it adds no dependency on the exports (`loans::no_reentry`). A call of `rand_seed` that the source wrote (`extern fn rand_seed() -> u64;` in a C library) keeps the foreign summary, as the frontend treats it.

**Host contract** (syntax-v0 §3, rule B, amended): a host that gives an Onuri C library its `rand_seed` import must return a seed and call nothing in the library from it (no export, no callback). The interpreter's hosts answer it themselves (`interp::MAP_SEED`), and `cg-a64` executables call `getrandom`; no stub library of the Android hosts defines it yet, so a C library with a seeded `Map` needs a host that adds it under this contract.

## Why (b) and not (a)

- (a) would not accept the program. The guard is set only around calls the frontend counts as foreign-reaching, and the seed read is not one of them, so a guard model would still see an unguarded extern call with the foreign summary. Making (a) work means also bracketing `@rand_seed` with the guard: a run-time cost on every first insert into a seeded `Map` (R5), to protect against a host that breaks a contract the frontend already relies on.
- (b) is the trust the frontend and the guard placement already have, written down once and shared by both checkers. It is narrow: one generated call with one signature, from functions the source cannot name or write. The rest of `insert` keeps its summary: a destructor that `insert` runs when it replaces a value, and that calls a host extern, still makes `insert` foreign-reaching (`a55`).
- It is as sound as the host contract, which is the same footing as `#[no_reentry]` (§8.3.3) and the runtime imports outside a C library (ADR-0023 decision 4). The seed is a number for SipHash: a host has no reason to run program code to make one.

Tests: `interp/tests/borrowck/shadow/a53` (seed 30009323's shape: `f0(&mut G)` with `M.insert`, an export that truncates `G`; accepted), `a54` (a view of `G` live across `M.insert`; accepted), `a55` (the replaced value's destructor calls a host extern while a view of `G` is live; rejected), and `borrowck_shadow.rs::only_the_generated_seed_read_is_trusted_in_a_c_library` (the source's own `rand_seed` call keeps the export's write of `G` in its summary in a C library; `rebuild`'s summary is empty).

## Revert

In `loans::no_reentry`, drop the `@rand_seed` case, so only `runtime_import` decides (ADR-0023 decision 4). `a53` and `a54` then flip to `reject`, the seed 30009323 class is again old-accepts / IR-rejects, and M3 is blocked under R4 unless the frontend is made to agree, either by treating the seed read as foreign-reaching in a C library (stricter for every program with a global `Map`) or by bracketing it with the entry guard and modelling the guard as in (a).

Dissent: none recorded.
