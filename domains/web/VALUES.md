# Web — VALUES

**Scope:** browser and Node.js programs as WebAssembly modules, reached from JS through a compiler-generated shim (CONSTITUTION 2.3, 2.4). The DOM is the first platform API. Stage 2 builds `cg-wasm` (RFC-0010 §3.4); Node.js is the gating runtime (ADR-0010 decision 3).
**Baseline languages:** TypeScript (what web code is written in today); Rust with `wasm-bindgen` (the size and speed reference for Wasm, ADR-0010 decision 9; never part of the toolchain, CONSTITUTION 2.5).

## Tier

Web is an **advisory domain** (CONSTITUTION 6.3, RFC-0010 §3.1). The rows below are called hard constraints because the Web lane's own criteria (ADR-0010 criteria 2a–2e) gate on them: Web does not ship a backend or a shim that breaks one. Against a core decision they are **not a veto basis**. A core decision that breaks one is recorded as Web's dissent in its ADR, with the ID and the failing check (CONSTITUTION 6.4). Web recording "cannot use this" on two or more stage-2 core decisions triggers the promotion stop line (ADR-0010 decision 6).

## What we optimize (ranked)

1. Small download and instant start: bytes on the wire and no work before the first event
2. A responsive main thread: no blocking, no collector pauses, no work the program did not ask for
3. Exact values at the JS boundary: text and 64-bit integers arrive unchanged
4. A thin JS boundary: the CONSTITUTION 2.4 exception stays as small as it was granted
5. Platform reach: DOM and Web APIs without a library in another language

## Hard constraints (advisory: dissent, not veto)

| ID | Constraint | Check |
|---|---|---|
| W1 | **Event-loop citizen.** A program runs only inside export calls that return. It never blocks or spins waiting for an event, and it has no loop of its own on the main thread. Async work is RFC-0003 tasks that the host polls; nothing needs JS Promise Integration or a whole-program transform such as Asyncify. | Stage 0: L1 and L2 have no `#[entry]`; the host drives them only through `Machine::call_export`, and every call returns (`interp/tests/web_l1.rs`, `web_l2.rs`). Stage 2: the same through the shim on Node.js (2c) |
| W2 | **No start-function work.** A module that uses no runtime feature has no start function. Instantiating it runs no instruction and calls no import; the first code to run is the first export call. | Stage 0: `no_start_work` — no `#[entry]`, `Machine::new` makes 0 import calls and all counters stay 0. Stage 2: the L1 `.wasm` has no start section, and the shim calls no export before the page's first `init` (2e) |
| W3 | **Thin, generated shim** (CONSTITUTION 2.4 as read by ADR-0010 decision 10). The JS is generated per program from the module's imports and exports, never written by hand per program. It holds only: import and export glue, the text conversion DOM calls need, and scheduling on the JS event loop (listeners, timers, polling tasks). No program logic, no runtime, no library. Handles to JS objects live in one table indexed by `i32` until the boundary types RFC decides otherwise (externref). | Stage 0: each `host.web` import (`interp/src/web.rs`) stands for one DOM call plus its text conversion; the host holds no program state beyond the DOM. Stage 2: a shim-generator test lists every function in the generated shim and finds each one in those three kinds; L1's shim ≤ 4 KiB (2e). Needing more is the "JS shim" stop line |
| W4 | **Exact text at the boundary.** A well-formed JS string reaches Onuri as the same scalar values, and Onuri text reaches the DOM unchanged; the A5 corpus of `domains/android/VALUES.md` (precomposed and conjoining Hangul, an IME composition sequence, non-BMP) round-trips. Text going out is always valid UTF-8, because only `&str` goes out. Lone surrogates follow the boundary types RFC; never a trap, never a silent drop. Until that RFC: each lone surrogate becomes U+FFFD (`TextEncoder` behaviour). Text sizes are bytes in Onuri and scalars where a user sees "characters", never UTF-16 units. | Stage 0: `text_round_trip`, `lone_surrogates_become_replacement_characters` (L2). Stage 2: criterion 2d on Node.js |
| W5 | **64-bit integers stay exact.** `i64` and `u64` cross as `BigInt`, never through a JS `Number` (`f64`). `i32`, `u32`, `f32`, `f64` and `bool` cross as `Number`/`boolean`. | Stage 0: L1's `clicks` export is `i64` (`exports_and_imports`) and gives the exact count. Stage 2: 2d — an `i64` export and import with values past 2^53 on Node.js |
| W6 | **No collector dependence.** Cleanup is deterministic: no Wasm GC proposal, no `FinalizationRegistry`, nothing that waits for a JS or Wasm collector. DOM nodes the program drops are removed by the program. Heap memory an event allocates is freed before its export call returns, unless the program keeps it on purpose. | Stage 0: L2 has 0 live heap slots after every event; `WebHost::finish` finds no live node outside the document (`a_node_left_detached_is_caught`). Stage 2: the same counters through the shim's handle table |
| W7 | **Deterministic.** The same export calls with the same arguments and the same import results give the same DOM calls in the same order. A program has no clock or random source unless it imports one by name; hash seeds never change what a program shows. | Stage 0: `deterministic` (L1, L2): two runs give the same trace and counters; L1's imports are DOM calls only. Stage 2: the Node.js trace equals the interpreter's (2c) |
| W8 | **Size budgets.** The L1 `.wasm` is at most 8 KiB and its generated shim at most 4 KiB. Code the program does not reach is not shipped. | Stage 2: criterion 2e, measured by `cg-wasm`'s tests. Known gap: the v0 frontend links the whole RFC-0006 text library into any program that uses text (L1: 21 IR functions, 6 reached from its exports; the 15 text functions are all unreached, `unused_text_library_is_linked`); removing unused items is RFC-0010 §3.7 ("No guaranteed removal of unused items") |
| W9 | **No markup injection path.** Text reaches the DOM only as text (`textContent`, `value`). A shim import that parses markup (`innerHTML`, `insertAdjacentHTML`, `document.write`) is not generated from program text; markup, when it comes, is a typed domain extension (server S8, CONSTITUTION 4.6). | Stage 0: the `host.web` import set has no markup call (`interp/src/web.rs`). Stage 2: the shim-generator test of W3 rejects these names |
| W10 | **Portable Wasm.** Modules use Wasm 1.0 plus only features that Node.js LTS ships, listed in the first module-writer PR. No threads or `SharedArrayBuffer` (they need cross-origin isolation headers a page may not have). | Stage 2: every module passes `WebAssembly.validate` on Node.js (2b); the module writer emits only the listed features |

## Preferences (no veto)

- JS handles as Wasm `externref` once the boundary types RFC allows it, so the shim needs no handle table
- Long-lived program state in globals of any type: today a `global var` cannot hold a `Vec` or `Map` (rejected for A6, although `Vec::new()` allocates nothing), and a `global var` fixed collection or `FixedString` is an E8 borrow that needs `critical { }` even in a program with no interrupt handler. State that lives across export calls is therefore fixed arrays only (see L2)
- Declarative UI as a domain extension (CONSTITUTION 4.6), not in the core; shared with Android
- One async model shared with server and Android (RFC-0003), bridged to JS promises by the shim
- Small binaries over peak speed

## Litmus programs

Both run on `host.web` (`interp/src/web.rs`), a simulated DOM. Each `host.web` import stands for one DOM call that the generated shim will forward; the program's exports are `init()` and `on_event(node: i32, kind: u32)`, which the shim's listeners call.

### L1 — Click counter
A label shows "횟수: N"; a "+1" button adds one, a "초기화" button sets it back to 0. An `i64` export `clicks` gives the total number of clicks.

| Stage | Pass criteria |
|---|---|
| 0 | `interp/tests/web_l1.rs` on `litmus/web/l1-counter.onu`: the exact DOM trace for init, "+1" ×3, "초기화", "+1"; `clicks` = 5; no heap operations and no runtime steps; W1, W2, W5, W7 checks |
| 2 | The `.wasm` through the generated shim on Node.js with a test DOM host (no third-party packages): same trace as the interpreter (2c); `.wasm` ≤ 8 KiB, shim ≤ 4 KiB, no start function (2e) |

### L2 — Live preview
A textarea, a "지우기" button, a status line and a preview. On each input event the program reads the whole text, splits it into lines and shows each non-blank line as `<h1>` ("# x"), `<li>` ("- x") or `<p>`. The status line counts words and Unicode scalar values. The preview is updated in place: an unchanged block gets no DOM call, a changed text one `textContent` write, a changed kind one node replacement, and blocks past the end are removed. The blocks of an event are parsed into a `Vec`, freed before the event returns; what lives between events (the text last shown and, per block, its node, kind and byte range) is in fixed global arrays.

| Stage | Pass criteria |
|---|---|
| 0 | `interp/tests/web_l2.rs` on `litmus/web/l2-preview.onu`: the exact DOM trace for typing, editing one block, changing a kind, removing blocks and clearing; the A5 corpus round-trips (W4); lone surrogates become U+FFFD; input over 2048 bytes is reported and keeps the preview; at most 64 blocks; 0 live heap slots after every event and no detached node (W6); deterministic (W7) |
| 2 | Same on Node.js through the shim (2c); the JS round trip of 2d on the same corpus |

## Review (criterion 2a)

2a asks the other core domains to review this file for conflicts with their own hard constraints. Requested from embedded, server, Android and AI/GPU. Points the reviewers may check first:
- W2 is the Web form of A6 and of embedded's no-startup rule; W6 is the Web form of S5 and A4.
- W7 (hash seeds never change what a program shows) agrees with RFC-0007's seeded `Map`: its iteration order is insertion order, so the seed does not reach the output.
- W3 asks nothing of the core: it limits the shim generator.

## Red flags

- A JS runtime, polyfill or library in the shim, or a shim written by hand for one program
- Work at instantiation: a start function, static constructors, runtime initialization
- Cleanup that waits for a collector, or a DOM node that only a collector could reclaim
- `i64` through a JS `Number`; text measured or cut in UTF-16 units
- Blocking the main thread, or async that needs JSPI or Asyncify
- Markup built from program text with `innerHTML`
