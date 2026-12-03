# ADR-0016: Lumina's evening decisions on #87, #94 and #109 (2026-12-03)

- **Status:** Accepted
- **Date:** 2026-12-03
- **Decided by:** Lumina (owner), on the evening of 2026-12-03: "셋 다 추천대로" ("all three as recommended"). Parts that agents drafted to carry out her decisions are marked "(agent)".
- **Amends:** ADR-0015 decision 2 (#87 merge condition), decision 3 (#94 scope of RFC-0013 against `main`'s rules) and decision 1 (#109 rebase base)
- **Applies to:** PR #87 (RFC-0011, ADR-0011), PR #94 (RFC-0013, ADR-0013), PR #109 (ADR-0012 step 2); the status page `docs/status/2026-12-02.md`

## Context

ADR-0015 sent each of the three PRs back to Lumina on a new blocking finding. Each one came back:
- **#87 RFC-0011.** Pass 6 (a fresh reviewer, on 098e5e2) found 2 blocking items:
  - B6-1: a failed `JNI_OnLoad` on HotSpot `dlclose`s the library while a thread is still running in it (a registered native, a thread started by `#[jni_on_load]`, or after class-loader unload). Fix: the generated `.so` sets `DF_1_NODELETE` in `DT_FLAGS_1`.
  - B6-2: the address of a public `std` C import is a safe `fn`, so safe code can call, for example, `ANativeWindow_release` twice. Fix: the address of any C import is an `unsafe fn`, taken only inside `unsafe`.
  - Medium items M6-1 (clear or rethrow the pending exception around `UnregisterNatives` on the failure path), M6-2 (the loader-check mechanism and a fuller deny list), M6-3 (`throw_new` against the `std_jni_dynamic_name` exemption), and minor items.
  - The pass-5 fixes (B5-1, B5-3, M5-2, U5-1, m1–m9) were verified closed.
  - Recommendation: apply these short fixes, accept RFC-0011, and move further soundness checking to the implementing PRs instead of more text-only passes.
- **#94 RFC-0013.** Pass 5 (a fresh reviewer, on 2bbd159) found blocking holes, all in the coarse global rules G1–G3 and in one unstated invariant (a self-referential holder blocked only by #100's `view_store_escape`). V1–V4 for local and parameter owners held. `main` already rejects most of these programs with #100's rules. Two stage-1 bugs it found on `main` were fixed by #121 (`global_reentrant_drop`, `global_whole_value`). Recommendation: keep #100's rules unchanged, have RFC-0013 add V1–V4 on top instead of replacing them, then run one more pass.
- **#109 global state.** The independent review after the rebase (f74fea3) found two blocking holes, H1 (a resource bound in a `for` body is dropped each iteration without a check against the loop's borrow of `G`) and H2 (a holder of a view of `G` whose destructor changes `G`). Both were live on `main` too; #122 fixed them there (`for_body_drop`, `view_holder_drop`). #122's second commit (fbdc274, squashed into fa0a81c) also fixed H3: a resource bound after a view holder in the same scope is dropped first, and its destructor changes `G` before the holder's destructor reads the view; `view_holder_drop` now covers it (repros h15, g01, g02, c06). Recommendation: merge #109 after rebasing onto #121/#122 and re-running the repros, as with #113.

## Decision

### 1. #87 RFC-0011: apply the pass-6 fixes, accept, check soundness in the implementing PRs

- The pass-6 fixes are applied to RFC-0011: B6-1 (`DF_1_NODELETE`), B6-2 (the address of any C import is an `unsafe fn`), M6-1 to M6-3 and the minor items. RFC-0011 is then accepted, and #87 merges after its normal review of those edits.
- No more text-only soundness passes on RFC-0011. Further soundness checking moves to the implementing PRs (RFC-0011 §8), each with its own adversarial review and device tests. (agent) A blocking finding there is fixed in that PR under ADR-0007 principle 2, as for any memory-safety hole.
- This amends ADR-0015 decision 2: "#87 merges only on a pass with no blocking finding" no longer applies.

To revert: put RFC-0011 back under text-only passes; ADR-0015 decision 2's merge condition applies again. If #87 has merged, a new ADR says which parts wait for a clean text pass before they are implemented.

### 2. #94 RFC-0013: keep `main`'s rules, add V1–V4 on top, one more pass

- `main`'s rules stay as they are: #100's `global_loan_across_call` and `view_store_escape`, and the drop rules of #121 (`global_reentrant_drop`, `global_whole_value`) and #122 (`for_body_drop`, `view_holder_drop`). RFC-0013 does not replace them with G1–G3.
- RFC-0013 adds only V1–V4, the rules for views whose owner is a local or parameter collection (the admissible owners of RFC-0013 §7.3).
- One more adversarial pass runs on the revised text. A blocking finding in that pass goes back to Lumina.

To revert: a later ADR returns to RFC-0013's own global rules (G1–G3) in place of `main`'s, with its own adversarial passes. Before #94 merges, reverting puts #94 back at the stop line.

### 3. #109 global state: rebase onto #121/#122, re-run every corpus, independent review, merge

- Rebase #109 onto `main` at or after fa0a81c (#121, #122). (agent) RFC-0012 §10.11 is renumbered where it collides with #118.
- (agent) Re-run every repro corpus (`interp/tests/data/global_state` with `verdicts.txt`, `expr_drops`, `scope_drops`, `global_drops.rs`, and the review repros of H1, H2 and H3, including h15, g01 and g02): each must-reject program is rejected, and every earlier verdict stays.
- An independent review of the rebased PR. If it finds no blocking issue, #109 merges. A new blocking hole goes back to Lumina.

To revert: if #109 has not merged, nothing changes. If it has, revert its merge commit, as in ADR-0015 decision 1.

## Consequences

- **#87:** the coordinator applies the pass-6 fixes and records this decision in ADR-0011 and RFC-0011 §10. The first implementing PRs carry the soundness review.
- **#94:** RFC-0013 and ADR-0013 are revised so that V1–V4 sit on top of `main`'s rules; then pass 6 runs.
- **#109:** rebased and reviewed under decision 3.
- **Stage-2 benchmark.** The ceiling guard (ADR-0010 decision 5) stopped the run: the smaller model solved all 8 build tasks (8/8). (agent, ADR-0007 principle 4) The tasks are being redesigned to be harder, and the guard runs again. The benchmark token was used once, for that run. Lumina is asked to revoke it if claude.ai settings lists it, and otherwise to ask Anthropic support.
- (agent, ADR-0007 principle 2) **Token control.** The official Claude Code documentation gives no way to revoke a `claude setup-token` token, so revoking it after each run is not a reliable control. Each benchmark run therefore records evidence that the token stayed inside the sandbox: proxy logs showing only `api.anthropic.com`, and a search over the scratch and results directories for the full token and for every 24-byte piece of it, with no match. The local token file is emptied after the run. Both were done for the 2026-12-03 run. `bench/stage2/README.md` ("The token") is amended to match in this PR. The harness repository has no such note.
- **Status page:** "Waiting on Lumina" holds only the token revocation; "Decided by Lumina" lists these decisions.

Dissent: none recorded.
