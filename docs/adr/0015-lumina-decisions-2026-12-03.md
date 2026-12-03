# ADR-0015: Lumina's decisions on the stage-2 stop lines (2026-12-03)

- **Status:** Accepted
- **Date:** 2026-12-03
- **Decided by:** Lumina (owner), on 2026-12-03: every recommendation then waiting on her was accepted as recommended. Parts drafted by agents to carry out her decisions are marked "(agent)": the re-verification steps of decision 1, the itemised shim limits of decision 4 and the criterion 3c reading (ADR-0007 principle 4). ADR-0011 decision 9's rules that close B1 and B2 are the coordinator's, under ADR-0007 principle 2.
- **Applies to:** PR #109 (ADR-0012 step 2), PR #87 (RFC-0011, ADR-0011), PR #94 (RFC-0013, ADR-0013), ADR-0006 decision 3, ADR-0010 decision 10, ADR-0011 decision 6, the cg-wasm shim of #98; the "Waiting on Lumina" list of `docs/status/2026-12-02.md`

## Context

Three PRs stopped at the fix-attempts stop line (ADR-0010 §6), and one reading of the constitution waited for confirmation. A crossed stop line goes to Lumina (CONSTITUTION 3.4), and so does a reading of the constitution (ADR-0010 decision 10; ADR-0007 does not amend the constitution). Each had a recommendation:
- **#109 global state (ADR-0012 step 2).** After fix attempt 3 (7212a46), the 4th adversarial pass still found value scopes whose view-of-global type was not classified before lowering: `&G[a..b]` range views, and structs that hold views, as block/`if`/`match` values (repros att109d f05, f06, j01, j02). End-of-scope destructors could then change the global under a live view. The by-name form was also on `main` (from #105). It was fixed there by #113 with a conservative rule, `value_scope_drop`: a block, `if` branch or `match`/`if let` arm whose value holds a view or reference may not reach its end still owning a resource. Recommendation (PR #109 comment): merge #109 after that fix lands, since the rule closes the whole class.
- **#87 RFC-0011 boundary types.** 3 of 3 fix attempts used; soundness pass 4 found 3 blocking holes (RFC-0011 §10.5, B1–B3), all in typed JNI member access. Recommendation (RFC-0011 §10.5 option 2; status page): drop typed JNI member access from stage 2.
- **#94 RFC-0013 borrow check over IR.** 3 of 3 fix attempts used; pass 4 found 3 blocking findings, all in the cross-call rules for globals and parameters (RFC-0013 §8.3.2, §5.1, §5.6, §5.7, §5.9). Recommendation (ADR-0013 decision 8, option (b)): lift the view restriction only for local and parameter collections.
- **The JS shim reading.** ADR-0010 decision 10 reads CONSTITUTION 2.4; ADR-0011 decision 6 (on #87's branch) adds a closed list of safety checks to it; #98 (merged) generates a shim that enforces Web's W9 allowlist with run-time checks. Work proceeded under all three until Lumina answered.

## Decision

### 1. #109: rebase onto `main`, re-verify, merge if it passes review

The stop line on #109 is lifted for this one path:
- Rebase #109 onto `main` at or after 390bc2b (#113), so that `value_scope_drop` applies to the global-state rules.
- (agent) Re-verify: the pass-4 repros (f05, f06, j01, j02) are added to `interp/tests/data/global_state` with their expected rejection in `verdicts.txt`; every earlier repro keeps its verdict; `cargo test --workspace`, clippy and fmt pass; the cg-thumb images stay byte-identical to `main`.
- An independent review of the rebased PR. If it finds no blocking issue, #109 merges. If it finds a new hole that `value_scope_drop` does not close, #109 stops again and goes back to Lumina; this decision gives no fourth fix attempt (ADR-0010 §6). (agent) Findings that are not holes, such as rebase conflicts, lints or test fixes, are not fix attempts.

To revert: if #109 has not merged, nothing changes. If it has, revert its merge commit; the global `Vec`/`Map`, contexts, rule S and rule B leave `main`, and ADR-0012 step 2 is open again.

Amended by ADR-0016 decision 3: the rebase base is fa0a81c (#121, #122); "no fourth fix attempt" and "new hole → Lumina" stand.

### 2. #87 RFC-0011: drop typed JNI member access, accept the rest

- Typed JNI member access leaves stage 2: typed method and field ids (`MethodId<C, Sig>`, `StaticMethodId<C, Sig>`, `FieldId<C, T>`, `StaticFieldId<C, T>`) and "typed calls and fields on declared classes" in ADR-0011 decision 7. Member access goes through raw `unsafe` JNI until a later RFC adds it back with its own soundness review (RFC-0011 §10.5 option 2).
- The stage-2 `std::jni` surface is strings both ways, primitive arrays, exceptions, global references and local frames, and the VM and threads (ADR-0011 decision 7 as narrowed by decision 9). That still covers criteria 1b and 1c.
- The rest of RFC-0011 and ADR-0011 is accepted. The cut is recorded as ADR-0011 decision 9 (ADR-0011 Accepted; the id items of its decision 7 superseded) and in RFC-0011 §4.3, §4.5, §4.8, §4.12, §10.6 and §11 (#87, 067f911).
- (agent, ADR-0007 principle 2) #87's pass-5 soundness review (on 067f911) found three blocking holes (B5-1 JS reaching Wasm memory via free-form import paths, B5-2 natives left registered after a failed `JNI_OnLoad`, B5-3 unvalidated Modified UTF-8 in `throw_new`) plus medium items, each with a narrow fix; the coordinator applied one round of those fixes and told Lumina (2026-12-03). A pass-6 review that finds any new blocking hole stops #87 and the case goes to Lumina; #87 merges only on a pass with no blocking finding.

To revert: as ADR-0011 decision 9 "To revert" says: a new RFC designs typed member access, meets every item of RFC-0011 §11, passes its own adversarial soundness review, and is decided by a new ADR. If #87 has not merged, reverting this decision puts #87 back at the stop line.

Amended by ADR-0016 decision 1: after pass 6, RFC-0011 is accepted and soundness checking moves to the implementing PRs; "#87 merges only on a pass with no blocking finding" no longer applies.

### 3. #94 RFC-0013: views into local and parameter collections only

- ADR-0013 decision 8 is settled with option (b). RFC-0007 §11 (no views into growable storage) is lifted only for `Vec`/`Map` that are locals or parameters (the admissible owners of RFC-0013 §7.3; collections reached through a reference, nested or boxed stay rejected). Views into global collections stay rejected, so the per-parameter records of the old RFC-0013 §8.3.2 are removed; stage-1 forms on globals are protected by the coarse rules G1–G3 (new §8.3.2), and G2 closes pass-4 finding 1. Pass-4 findings 2 (`&ps[0]`, §5.5) and 3 (a by-value collection parameter, §5.7) and precision findings 4–5 concern local and parameter collections and stay in scope.
- (agent, ADR-0007 principle 2) The narrowed RFC-0013 applies pass 4's fixes 2–5 (#94, 2bbd159). A later adversarial pass that finds a new blocking hole in the local and parameter rules stops #94 again, and the case goes to Lumina.
- This amends ADR-0006 decision 3 ("no views into growable storage in stage 1"): for local and parameter collections, views come back once RFC-0013's check reaches migration step M2 (ADR-0013 decision 3). For global collections the decision stands.
- ADR-0013's status changes to "Accepted" in #94, with decision 8 recording option (b), and RFC-0013 is narrowed to match. ADR-0013 decision 9 (the two stage-1 holes) is unaffected; they were fixed by #100.

To revert: views into local and parameter collections are rejected again (ADR-0006 decision 3 in full), or a later RFC adds views into global collections with its own adversarial review. If #94 has not merged, reverting this decision puts #94 back at the stop line.

Amended by ADR-0016 decision 2: `main`'s rules (#100, #121, #122) stay in place of G1–G3, and RFC-0013 adds V1–V4 on top.

### 4. The constitution reading for the JS shim

Lumina confirms ADR-0010 decision 10, ADR-0011 decision 6 and the W9 checks of #98. The approved reading of CONSTITUTION 2.4 ("a thin, compiler-generated JS shim for web DOM access") is:

A JS shim that `cg-wasm` generates for each program from that program's imports and exports, that contains no third-party code and no code written by hand for the program, and that holds only the parts listed below, is the accepted exception of CONSTITUTION 2.4. It is not a third-party library or build tool under 2.1, and it is not transpilation under 2.2, because the program's logic stays in the Wasm module. Its run-time checks, including the W9 allowlist checks, are part of that exception.

The parts the shim may hold:
1. **Glue** (ADR-0010 decision 10): imports and exports between the module and JS; the text conversion DOM calls need; scheduling on the JS event loop (callbacks, timers, polling RFC-0003 tasks).
2. **Safety checks on the same calls** (ADR-0011 decision 6, a closed list):
   - argument checks of each export (type and range of numbers, exact `BigInt`, strict `boolean`, `null` for a plain handle);
   - result checks of each import (exact integers in range, strict `boolean`, exact `BigInt`, non-`null` for a plain handle), and unsigned passing of `u32`/`u64` arguments;
   - the dead-instance flag, set after a trap or an escaping exception and checked after every import's JS call;
   - `&[u8]` copies into a new JS array for imports.
3. **The W9 allowlist** (#98, `cg_wasm::shim::allow`, `domains/web/VALUES.md` W9), enforced in two places:
   - (agent) at generation: an import may name only an operation in `allow` (DOM calls, methods and properties that cannot run code; `console.log`/`warn`/`error`; `new Uint8Array`), with the fixed signature in `allow::SIGNATURES` where one is given; anything else is rejected when the shim is generated (`routes_to_code_are_rejected_at_generation`). The glue passes `"%s"` as the first argument of every `console` call, so the program never supplies a format string;
   - (agent) at run time, checks on import calls beyond item 2's closed list, accepted with #98: a `createElement` tag not in `allow::TAGS`, or `body`, stops the instance (`js_denied_tag`); a handle from `createElement`, `getElementById` or `querySelector` that is neither `null` nor an XHTML element with an allowlisted tag (or `body`) stops it (`js_denied_element`); `new Uint8Array(n)` over 1 MiB (`NEW_UINT8ARRAY_MAX`) stops it (`js_denied_size`). The built-ins the shim uses are captured once at load.

(agent) The limits that stay:
- Anything else in JS crosses the "JS shim" stop line (ADR-0010 §6): a registry, a queue, a handle table (handles stay in a Wasm `externref` table, RFC-0011 H2), program logic, a runtime, a polyfill, a library, or a shim written by hand for one program.
- The W9 allowlist is extended only by an RFC (W9). *Note:* RFC-0011 §4.6, as amended by ADR-0021, adds `replaceWith` and the listener event types (`allow::EVENTS`).
- The shim stays within criterion 2e (L1's shim at most 4 KiB) and W3 (a shim-generator test finds every emitted function in one of the `ShimKind`s: glue, including the checks of items 2–3; text conversion; scheduling).

To revert: if Lumina reads 2.4 more narrowly, the checks of item 2 move into Wasm as ADR-0011 decision 6 "To revert" says (argument checks into Wasm entry code, the dead flag into a Wasm global, byte copies into a copy loop). The tag and size checks of item 3 move into Wasm too. The element check needs JS reads; if those are out as well, W9 needs a new RFC, and the Web lane is at the "JS shim" stop line until then. If she reads it more widely, this decision and ADR-0010 decision 10 are updated together.

## Consequences

- **#109:** the coordinator rebases, re-verifies and sends #109 to an independent review under decision 1.
- **#87:** the RFC-0011 and ADR-0011 text is edited under decision 2 (067f911, d587c26), and #87 drops `needs-human`. ADR-0011 decision 9 closes pass 4's B1 (only `std` declares `jni_class` types: `jni_class_outside_std`) and B2 (a JNI export's receiver is `&JObject` or `&JClass`: `jni_export_receiver`); B3 goes away with typed ids. RFC-0011 §10.6 lists no open hole. One more independent soundness read of the cut text runs before the first implementing PR.
- **#94:** RFC-0013 and ADR-0013 are narrowed under decision 3, and #94 drops `needs-human`. (agent, ADR-0007 principle 4) Criterion 3c (ADR-0010: "views into `Vec` and `Map` buffers compile again") is checked against local and parameter collections; its other conditions are unchanged (#71's use-after-free programs rejected, then two clean adversarial reviews in a row, no stage-1 program newly rejected unless shown unsafe). ADR-0013 records this reading under ADR-0007 principle 4. Views into global collections are a known limitation until a later RFC adds them.
- **ADR-0006** decision 3 and **ADR-0010** decision 10 get a note pointing here (this PR). ADR-0011 decision 6 got the same note in #87 (d587c26).
- **The shim:** the "tentative" note in `cg-wasm/src/shim.rs` (ADR-0011 decision 6) can be dropped by the next cg-wasm PR. W3 and W9 in `domains/web/VALUES.md` already describe the approved reading.
- **Status page:** "Waiting on Lumina" in `docs/status/2026-12-02.md` is empty. The benchmark token was provided on 2026-12-03, and the CI jobs were added by Lumina on 2026-12-03 (14c223b).

Dissent: none recorded.
