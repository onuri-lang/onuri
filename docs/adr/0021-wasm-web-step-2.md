# ADR-0021: Wasm lowering step 2: heap, handle tables, L1 and L2 through the shim

- **Status:** Accepted
- **Date:** 2026-12-03
- **Decided by:** the Web lane under ADR-0007 principles 2 and 6 (choices inside RFC-0010 §3.4, RFC-0011 §4.4–§4.9 and the VALUES.md constraints; no core decision)
- **Required by:** ADR-0010 criteria 2c (L1 and L2 on Node.js through the generated shim) and 2d (JS round trip); ADR-0019 "Next steps"
- **Scope:** `cg-wasm/src/{lower.rs,rt.rs,web.rs,shim.rs}`, the `cg-wasm` tests

## Context

ADR-0019 lowered the IR subset of L1 and ran it on Node.js with a test host that called the module directly, not through the shim. Three things were missing for 2c: the allocator (L2 keeps its state in global `Vec`s), the `externref` handle tables of RFC-0011 §4.6, and a binding from the litmus programs' imports to the shim's allowlisted JS operations. The frontend has no RFC-0011 typed handles yet: `extern type`, `&JsValue` and `#[import(js…)]` are core-lane steps 2–3 (RFC-0011 §8), and core steps 1–2 are open in #131.

The attack list of the PR (handle forging, reuse after release, slot reuse, stale scoped handles after a callback, a page hook during an import, `null`/`undefined` handles, re-entrant exports, oversize allocations, lone surrogates, bad frees) was written before the code; each row is a test.

## Decisions

Each decision can be reverted by a later ADR.

1. **`heap.*` is lowered with a generated allocator** (`cg-wasm/src/rt.rs`), the same design as `cg-a64`: a block has an 8-byte header (size, and a tag `p ^ LIVE` while live); `heap.free` pushes it on a free list; allocation is first fit, else a bump of the heap top with `memory.grow`. A size past `0x7fff_fff0` bytes, or memory that cannot grow, traps `out of memory` (`heap.alloc*`) or gives `false` and writes nothing (`heap.try_alloc_n`), as RFC-0007 F3 says. `heap.free` of anything but a live block (interior, stack, global, second free) traps `heap.free`, so a double free never corrupts the free list. The heap starts after the globals; a module with no `heap.*` has no allocator (W8). *To revert:* a size-class allocator if heap-heavy programs fragment, or reject `heap.*` again.
2. **Handle tables as RFC-0011 §4.6 recommends (H2)**, generated Wasm only, placed only when a binding uses them:
   - **Scoped:** slot 0 is `ref.null`; the top is a global; with a scoped table every export goes through a wrapper that saves the top, puts handle arguments in slots, and on return nulls its slots (`table.fill`) and resets the top. A slot of 0 where `None` is not allowed, or at or above the top, traps `js_bad_handle`. A stale slot below a later entry's top is not detected at run time: it can only name a value the current entry stack already holds, and the compile-time rule (`boundary_handle_escapes`) is what keeps scoped handles from escaping.
   - **Owned:** a handle is `(generation << 16) | slot`, the generation (15 bits, odd while live) kept per slot in linear memory with the free list. A forged number, a released handle and an old handle to a reused slot all trap `js_bad_handle`. Capacity `Options::owned_slots` (default 8192); one more traps `js_table_full`. A handle table that cannot grow traps `js_table_full` too.
   *To revert:* other encodings change only `rt.rs` and the glue.
3. **The `host.web` binding** (`cg-wasm/src/web.rs`, `Options::host_web`). L1 and L2 stay the stage-0 sources. Each `host.web` extern is lowered to a small Wasm glue function that calls one allowlisted shim operation (`document.querySelector("body")`, `createElement`, `appendChild`, `replaceWith`, `remove`, `textContent`/`value` set, `value` get with the lossy text read, a listener) and keeps nodes in the owned table; `dom_release` frees the slot. Tag and event codes become their names in Wasm data. This is the forwarding `host.web`'s own documentation describes ("one import that the shim forwards to one DOM call"); the shim stays generated and thin (W3). *To revert:* once the frontend has typed handles, the litmus programs can be rewritten against `std::js`, and this binding removed.
4. **Typed bindings as the IR contract** (`Options::bindings`, `Options::exports`; `Binding::{Js, TextIn, Keep, Get, Release}`). The frontend is not changed in this PR: typed handles need `extern type`, `#[import(js…)]` and the escape rule of the borrow checker (core lane, RFC-0011 §8 steps 2–3, after #131), and a partial surface would ship handles without that rule. The lowering takes, per extern, the binding the frontend will emit, with handles as 32-bit integers in IR; it is checked against the IR signature. The 2d round trip (`tests/roundtrip.rs`) is an Onuri source program compiled by the frontend with its bindings given by the test. *To revert:* when the frontend emits IR `import("js", …)` attributes, derive the bindings from them (ADR-0019 decision 6's revert path).
5. **Two additions to the W9 allowlist** (`cg_wasm::shim::allow`), recorded in RFC-0011 §4.6: the method `replaceWith` (ChildNode, like the allowlisted `remove`; `host.web`'s `dom_replace` has no parent to call `replaceChild` on), and the event types `click` and `input` (`allow::EVENTS`) for the listener of decision 6. Neither can run code: `replaceWith` inserts nodes or text, and a listener is a closure the shim makes. *To revert:* drop them; `dom_replace` then needs a `parentNode` getter instead.
6. **Listeners as scheduling** (`JsOp::Listen`, `ShimKind::Scheduling`). The shim makes a named closure that calls one export through its glue (`$x`: the dead flag first) with arguments the program fixed when it listened, and adds it with `addEventListener`; the event type is checked at run time. The shim keeps no registry, and the event object never reaches the program. Removal (the `Listener` resource) comes with typed handles. *To revert:* the trampoline form of RFC-0011 §4.6 with a funcref table.
7. **Test-only exports** (`Options::test_exports`): the handle tables and the heap top, so a Node.js test can check W6 through the module's own table ("Stage 2: the same counts through the module's handle table"). The shim never wraps or exposes them, and shipped builds do not set the option. `release` lines of the trace are read from the owned table per step. *To revert:* drop the option and check W6 another way.

## Measurements (Node.js v24.11.1)

- **2c:** L1 and L2 run through the generated shim with a test DOM host in `tests/litmus.rs`; each step's DOM trace equals the interpreter's after first-use renumbering, `release` lines included. L2's run covers the stage-0 scenario, the A5 corpus, lone surrogates, CR/LF, markup as text, too-long input, 70 blocks and the clear button; W6 holds after the run (no detached node held, the owned table holds as many nodes as the interpreter's host) and the heap top does not grow across repeated identical events.
- **2e:** L1 `.wasm` **2436 bytes** (limit 8192), no start section, no DOM call before `init`. L1 shim **4813 bytes**, of which the stack guard is 1178, so **3635 bytes** count against the 4096 limit.
- **L2:** `.wasm` 12814 bytes; shim 5459 bytes (4281 without the guard; L2 has no size criterion).
- **Oracle (2b):** with `heap.*` lowered, **150/150** corpus programs pass on Node.js and **0** are rejected (ADR-0019 had 139 and 11).
- **2d groundwork:** `tests/roundtrip.rs` round-trips the A5 corpus (with a leading U+FEFF) through the checked read (`read_units` + `text::utf16_to_utf8`) and `&str` out, identical on Node.js; each lone-surrogate case gives `Err` with its UTF-16 index and writes nothing; `i64` crosses as `BigInt` past 2^53 both ways, with `RangeError`/`TypeError` for out-of-range and non-`BigInt` arguments.
- **Re-entrancy (A6):** an `input` event fired inside L2's DOM calls either completes with a consistent page, or (inside `replaceWith`/`remove`) stops with `js_bad_handle` when the nested render released a node the outer one still uses: the generation check turns a use after release into a stop.

## Consequences

- Criterion 2c is met on Node.js. 2e is met for L1. 2b has a full-corpus oracle; it counts once the `wasm-node` CI job runs it.
- 2d is met at the IR level; it counts against criterion 3a's "1c and 2d use it" once the frontend's typed handles produce the bindings of decision 4.
- A web program that uses `Map` imports `rand_seed`, which has no allowlisted binding yet (W7 says no program output depends on it). The oracle runner gives the interpreter's fixed seed.

To revert: revert the PR; ADR-0019's state comes back.
