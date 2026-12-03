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
| W1 | **Event-loop citizen.** A program runs only inside export calls that return. It never blocks or spins waiting for an event, and it has no loop of its own on the main thread. Async work is RFC-0003 tasks that the host polls; nothing needs JS Promise Integration or a whole-program transform such as Asyncify. | Stage 0: L1 and L2 have no `#[entry]`; the host drives them only through `Machine::call_export`, and every call returns within a step budget (`Machine::step_limit`; a spinning export fails: `a_spinning_export_fails_its_step_budget` in `interp/tests/web_host.rs`). Stage 2: the same through the shim on Node.js (2c) |
| W2 | **No start-function work.** A module that uses no runtime feature has no start function. Instantiating it runs no instruction and calls no import; the first code to run is the first export call. | Stage 0: `no_start_work` — no `#[entry]`, `Machine::new` makes 0 import calls and all counters stay 0. Stage 2: the L1 `.wasm` has no start section, and the shim calls no export before the page's first `init` (2e) |
| W3 | **Thin, generated shim** (CONSTITUTION 2.4 as read by ADR-0010 decision 10). The JS is generated per program from the module's imports and exports, never written by hand per program. It holds only: import and export glue, the text conversion DOM calls need, and scheduling on the JS event loop (listeners, timers, polling tasks). No program logic, no runtime, no library. Handles follow RFC-0011 §4.4: a JS object the program keeps is an **owned handle**, a slot in a table the module owns (RFC-0011 recommends a Wasm `externref` table managed by generated Wasm, H2, so the shim holds no handle logic). The program frees the slot explicitly (`dom_release` on `host.web`) when the value that owns the handle is dropped; removing a node from the page does not release its handle. | Stage 0: each `host.web` import (`interp/src/web.rs`) stands for one DOM call plus its text conversion (`dom_release` frees a table slot); the host holds no program state beyond the DOM. Stage 2: a shim-generator test lists every function in the generated shim and finds each one in those three kinds; L1's shim ≤ 4 KiB (2e). Needing more is the "JS shim" stop line |
| W4 | **Exact text at the boundary.** A well-formed JS string reaches Onuri as the same scalar values, and Onuri text reaches the DOM unchanged; the A5 corpus of `domains/android/VALUES.md` (precomposed and conjoining Hangul, an IME composition sequence, non-BMP) round-trips. Text going out is always valid UTF-8, because only `&str` goes out. Lone surrogates follow RFC-0011 §4.9: the default read is checked (`Err` with the UTF-16 index), and replacement with U+FFFD is an explicit choice in source (`read_str_lossy`); never a trap, never a silent change. Going out, the shim decodes with `TextDecoder("utf-8", { fatal: true, ignoreBOM: true })`, so a leading U+FEFF survives. `host.web`'s `dom_get_value` models the lossy read, the one a text field chooses; the checked read comes with the generated shim. A `textarea` value never holds CR (the browser turns CRLF and CR into LF), and `host.web` does the same. Text sizes are bytes in Onuri and scalars where a user sees "characters", never UTF-16 units. | Stage 0: `text_round_trip` (A5 corpus plus a leading U+FEFF), `lone_surrogates_become_replacement_characters`, `more_lone_surrogate_cases` (trailing high, low before high, high before a pair), `newlines_are_normalized_like_a_textarea` (L2); `invalid_utf8_going_out_is_rejected` (`web_host.rs`). Stage 2: criterion 2d on Node.js |
| W5 | **64-bit integers stay exact.** `i64` and `u64` cross as `BigInt`, never through a JS `Number` (`f64`). `i32`, `u32`, `f32`, `f64` and `bool` cross as `Number`/`boolean`. | Stage 0: L1's `clicks` export is `i64` (`exports_and_imports`) and gives the exact count. Stage 2: 2d — an `i64` export and import with values past 2^53 on Node.js |
| W6 | **No collector dependence.** Cleanup is deterministic: no Wasm GC proposal, no `FinalizationRegistry`, nothing that waits for a JS or Wasm collector. A handle the program drops is released by the program, at the drop; a node that leaves the page with its handle still held is the program's to release. Heap memory an event allocates is freed before its export call returns, unless the program keeps it on purpose. | Stage 0: L2 has 0 live heap slots after every event; `WebHost::finish` lists every node not reachable from `body` whose handle was not released (`a_node_left_detached_is_caught`, `a_handle_never_released_is_caught`, `set_text_detaches_children_and_finish_reports_them`). Stage 2: the same counts through the module's handle table |
| W7 | **Deterministic.** The same export calls with the same arguments and the same import results give the same DOM calls in the same order. A program has no clock or random source unless it imports one by name; hash seeds never change what a program shows. | Stage 0: `deterministic` (L1, L2): two runs give the same trace and counters; L1's imports are DOM calls only; `map_seed_does_not_reach_the_dom` (`web_host.rs`) runs a `Map` program under five hash seeds and gets the same DOM trace. Stage 2: the Node.js trace equals the interpreter's (2c) |
| W8 | **Size budgets.** The L1 `.wasm` is at most 8 KiB and its generated shim at most 4 KiB. Code the program does not reach is not shipped. | Stage 2: criterion 2e, measured by `cg-wasm`'s tests. The v0 frontend links the whole RFC-0006 text library into any program that uses text; `ir::prune` (RFC-0012 §4.9) removes what no export reaches before every consumer (L1: 21 IR functions, 6 kept, no `text.*` function; `unused_text_library_is_removed`) |
| W9 | **No markup or code injection path.** Text reaches the DOM only as text (`textContent`, `value`). The JS a program can reach is an **allowlist** of DOM members that cannot run code (`cg_wasm::shim::allow`): a few `document` calls (`createElement` with its tag checked at run time against an allowlist of tags, `createTextNode`, `getElementById`, `querySelector`, …), tree methods (`appendChild`, `removeChild`, `replaceChild`, `insertBefore`, `remove`, `replaceWith`, `classList.add`/`remove`, …) and properties (`textContent`, `value`, `checked`, …). An element handle from a `document` call must be an XHTML element whose tag is allowlisted (or `body`); anything else (`script`, `style`, `xmp`, `iframe`, `noscript`, `object`, `link`, SVG, MathML, a non-element) stops the instance. The `document` calls have fixed signatures (`getElementById` and `querySelector` return an `Option`), `console` calls never take a format string from the program, and `new Uint8Array(n)` is capped at 1 MiB. So `setAttribute`, `innerHTML`, `outerHTML`, `insertAdjacentHTML`, `document.write`, `src`, `href`, `on*` handlers, `location`, `eval`, `Function`, `Reflect`, `open`, `Worker` and `import()` are not reachable. A denylist of names is not a security boundary; the allowlist is, and only an RFC extends it (decided in the review of #98; RFC-0011 §4.6 as amended by ADR-0021 added `replaceWith` and the event types). Event listeners come as a listener resource (RFC-0011 §4.6), not a generic `addEventListener`: a closure the shim makes, for an allowlisted event type (`click`, `input`; ADR-0021). Markup, when it comes, is a typed domain extension (server S8, CONSTITUTION 4.6). | Stage 0: the `host.web` import set has no markup call (`interp/src/web.rs`). Stage 2: `routes_to_code_are_rejected_at_generation` (`cg-wasm/tests/shim.rs`) rejects each blocked route when the shim is generated; `shim_on_node` checks the tag allowlist and the `<script>` refusal at run time |
| W10 | **Portable Wasm.** Modules use Wasm 1.0 plus only features that Node.js LTS ships, listed in the first module-writer PR. No threads or `SharedArrayBuffer` (they need cross-origin isolation headers a page may not have). | Stage 2: every module passes `WebAssembly.validate` on Node.js (2b); the module writer emits only the listed features |

## Preferences (no veto)

- JS handles in a Wasm `externref` table managed by generated Wasm (RFC-0011 H2), so the shim needs no handle logic
- Owned handles stored where long-lived state lives: v0 stores no resource in a global or an array, so L2 keeps its on-screen handles as plain `i32`s and wraps one in an owning `Elem` only when it leaves the screen
- Long-lived program state in globals of any type: today a `global var` cannot hold a `Vec` or `Map` (rejected for A6, although `Vec::new()` allocates nothing), and a `global var` fixed collection or `FixedString` is an E8 borrow that needs `critical { }` even in a program with no interrupt handler. State that lives across export calls is therefore fixed arrays only (see L2)
- Declarative UI as a domain extension (CONSTITUTION 4.6), not in the core; shared with Android
- One async model shared with server and Android (RFC-0003), bridged to JS promises by the shim
- Small binaries over peak speed

## Litmus programs

Both run on `host.web` (`interp/src/web.rs`), a simulated DOM. Each `host.web` import stands for one DOM call that the generated shim will forward; the program's exports are `init()` and `on_event(node: i32, kind: u32)`, which the shim's listeners call. An event goes only to the node it is listened on (no bubbling), and a node has at most one listener per event kind.

**Comparing traces (2c).** The interpreter numbers handles in creation order; on Node.js the numbers are slots in the module's table. The stage-2 test compares the two traces after renaming each handle by its first appearance in the trace (first-use renumbering). So `body 1` / `create 2 span` matches `body 1` / `create 5 span`, and a slot reused after a release is not a difference.

### L1 — Click counter
A label shows "횟수: N"; a "+1" button adds one, a "초기화" button sets it back to 0. An `i64` export `clicks` gives the total number of clicks.

| Stage | Pass criteria |
|---|---|
| 0 | `interp/tests/web_l1.rs` on `litmus/web/l1-counter.onu`: the exact DOM trace for init, "+1" ×3, "초기화", "+1"; `clicks` = 5; no heap operations and no runtime steps; W1, W2, W5, W7 checks |
| 2 | The `.wasm` through the generated shim on Node.js with a test DOM host (no third-party packages): same trace as the interpreter, handles renumbered by first use (2c); `.wasm` ≤ 8 KiB, shim ≤ 4 KiB, no start function (2e) |

### L2 — Live preview
A textarea, a "지우기" button, a status line and a preview. On each input event the program reads the whole text, splits it into lines and shows each non-blank line as `<h1>` ("# x"), `<li>` ("- x") or `<p>`. The status line counts words and Unicode scalar values. The preview is updated in place: an unchanged block gets no DOM call, a changed text one `textContent` write, a changed kind one node replacement, and blocks past the end are removed. A removed or replaced block's handle is released when the `Elem` value that owns it is dropped. The blocks of an event are parsed into a `Vec`, freed before the event returns; what lives between events (the text last shown and, per block, its node, kind and byte range) is in fixed global arrays.

| Stage | Pass criteria |
|---|---|
| 0 | `interp/tests/web_l2.rs` on `litmus/web/l2-preview.onu`: the exact DOM trace for typing, editing one block, changing a kind, removing blocks and clearing; the A5 corpus round-trips (W4); lone surrogates become U+FFFD; input over 2048 bytes is reported and keeps the preview; at most 64 blocks; 0 live heap slots after every event, every removed or replaced node released and no detached node held (W6); markup in the text stays text (W9); deterministic (W7) |
| 2 | Same on Node.js through the shim, handles renumbered by first use (2c); the JS round trip of 2d on the same corpus |

## Review (criterion 2a)

The four core domains reviewed this file, L1 and L2 for conflicts with their own hard constraints (review round of PR #89). None found a conflict. Their notes follow, in each domain's own voice.

**Android (core).** No conflict with A1–A7. W1 is our A3: code lives inside a host-driven event loop and brings no scheduler of its own. W2 is A6 (no startup tax), W6 is A4 (resources tied to a lifecycle, here node handles, are released deterministically), and W4 reuses our A5 corpus, so the two domains test text the same way. We have two cautions. First, lone surrogates: Java strings carry them exactly as JS strings do, so Web must follow the rule JNI follows (RFC-0011 §4.9), never a Web-only variant. Second, handles: `host.web` passes them as `i32`, which is fine for the interpreter and for Wasm. The core must keep handles opaque and pointer-sized, though: a `jobject` or an `ANativeWindow*` is 64 bits on AArch64 and must never be narrowed to fit a Web choice. On the friction Web reports, we would accept a `Vec` or `Map` in a `global var` only with a constant-evaluated initializer and no work at load time, which keeps A6.

**Embedded (core, maintenance).** No conflict with E1–E10. W2 is our E4: startup needs no runtime or scheduler. W6 and W8 match our first priority, every byte of RAM and flash; W7 matches our second, determinism. L1 is `no_heap` and reports zero heap operations, which is consistent with E1. A Wasm trap ends the instance without unwinding, which is compatible with E9. The `critical { }` friction Web reports for `global var` collections comes from our E8. We do not object to relaxing it in programs with no interrupt handler, but only as a whole-program fact or a target declaration, never per module: a module cannot know whether the image it is linked into has handlers.

**Server (core, maintenance).** No conflict with S1–S8. W9 is the Web form of S8 (no string-built markup), and W6 is the Web form of S5 (cleanup independent of collector timing); having no collector at all satisfies S6 trivially. Text going out only from `&str`, so always valid UTF-8, is S7. We have three notes. Under S7, a checked conversion must exist alongside the U+FFFD one, and silent replacement must never be the default. RFC-0011 §4.9 already says so, and `host.web` models the explicit lossy read, which is the right choice for a text field. Under S3, cancelling an RFC-0003 task must survive the bridge to JS promises: a cancelled task releases what it holds whether or not the promise side observes it. Under S1, handles stay typed (`&JsValue`, `JsRef<T>`): a raw `i32` handle is fine for the stage-0 host, but not as the surface type.

**AI/GPU (core).** No conflict with G1–G7. W7, determinism, is a Web value and must not become a language-wide rule: device atomics are nondeterministic within their scopes by design (G7). Likewise, "small binaries over peak speed" is a per-target choice, not a core semantics or a codegen default; GPU targets keep throughput first. W10 limits Web to the features Node.js LTS ships. Where that meets G4 (`f16`, `bf16`), the Wasm backend lowers those types in software or rejects them with a clear error; it never silently widens them.

**Conditions carried forward** (checked when the named work lands):
- Android: handles stay opaque and pointer-sized in the core; JS and JNI share one lone-surrogate rule.
- Embedded: any relaxation of E8 for `global var` is decided for the whole program or declared by the target, never per module.
- Server: a checked text conversion exists alongside the U+FFFD one; cancellation survives the promise bridge.
- AI/GPU: W7 and the size-over-speed priority do not become core semantics or codegen defaults.

## Red flags

- A JS runtime, polyfill or library in the shim, or a shim written by hand for one program
- Work at instantiation: a start function, static constructors, runtime initialization
- Cleanup that waits for a collector, or a DOM node that only a collector could reclaim
- `i64` through a JS `Number`; text measured or cut in UTF-16 units
- Blocking the main thread, or async that needs JSPI or Asyncify
- Markup built from program text with `innerHTML`
