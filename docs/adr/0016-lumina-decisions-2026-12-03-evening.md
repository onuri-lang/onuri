# ADR-0016: Lumina's evening decisions on #87, #94 and #109 (2026-12-03)

- **Status:** Accepted
- **Date:** 2026-12-03
- **Decided by:**
  - Lumina (owner), on the evening of 2026-12-03: "셋 다 추천대로 해" ("do all three as recommended"), for decisions 1–3.
  - Agents, marked "(agent)" where they appear: the pass-6 rules applied to RFC-0011 (the coordinator's, ADR-0011 decision 12; Lumina decided to apply them and accept); keeping #121's and #122's rules beside #100's (decision 2); the M3 condition (decision 2); the benchmark redesign (decision 4); token control (decision 5).
- **Amends:** ADR-0015 decision 1 (#109's rebase base), decision 2 (#87's merge condition) and decision 3 (RFC-0013's global rules)
- **Applies to:** PR #87 (RFC-0011, ADR-0011), PR #94 (RFC-0013, ADR-0013), PR #109 (ADR-0012 step 2); the stage-2 benchmark and `bench/stage2/README.md`; the status page `docs/status/2026-12-02.md`

## Context

ADR-0015 sent each of the three PRs back to Lumina on a new blocking finding. Each one came back:
- **#87 RFC-0011.** Pass 6 (a fresh reviewer, on 098e5e2) found 2 blocking items:
  - B6-1: a failed `JNI_OnLoad` on HotSpot `dlclose`s the library while a thread is still running in it (a registered native, a thread started by `#[jni_on_load]`, or after class-loader unload). Fix: the generated `.so` sets `DF_1_NODELETE` in `DT_FLAGS_1`.
  - B6-2: the address of a public `std` C import is a safe `fn`, so safe code can call, for example, `ANativeWindow_release` twice. Fix: the address of any C import is an `unsafe fn`, taken only inside `unsafe`.
  - Medium items M6-1 (clear or rethrow the pending exception around `UnregisterNatives` on the failure path), M6-2 (the loader-check mechanism and a fuller deny list), M6-3 (`throw_new` against the `std_jni_dynamic_name` exemption), and minor items.
  - The pass-5 fixes (B5-1, B5-3, M5-2, U5-1, m1–m9) were verified closed.
  - Recommendation: apply these short fixes, accept RFC-0011, and move further soundness checking to the implementing PRs instead of more text-only passes.
- **#94 RFC-0013.** Pass 5 (a fresh reviewer, on 2bbd159) found blocking holes, all in the coarse global rules G1–G3 and in one unstated invariant (a self-referential holder blocked only by #100's `view_store_escape`). V1–V4 for local and parameter owners held. `main` already rejects holes 1–3 and 5 with #100's rules. Hole 4 (`f(&mut G)` with `x[0].clear()` in the callee) is rejected on `main` too: "v0 passes a global collection to a function only as a view (…) or element by element, not as `&G` or by value". Two stage-1 bugs the pass found on `main` were fixed by #121 (`global_reentrant_drop`, `global_whole_value`). Recommendation: keep #100's rules unchanged, have RFC-0013 add V1–V4 on top instead of replacing them, then run one more pass.
- **#109 global state.** The independent review after the rebase (f74fea3) found two blocking holes, H1 (a resource bound in a `for` body is dropped each iteration without a check against the loop's borrow of `G`) and H2 (a holder of a view of `G` whose destructor changes `G`). Both were live on `main` too; #122 fixed them there (`for_body_drop`, `view_holder_drop`). #122's own review found H3: a resource bound after a view holder in the same scope is dropped first, and its destructor changes `G` before the holder's destructor reads the view. #122's second commit (fbdc274, squashed into fa0a81c) fixed it under `view_holder_drop` (repros h15, g01, g02, c06). Recommendation: merge #109 after rebasing onto #121/#122 and re-running the repros, the same as the #113 pattern.
- **Stage-2 benchmark.** The ceiling and floor guard (ADR-0010 decision 5) stopped the run: the smaller model solved all 8 build tasks (8/8). `guard.json` says "ceiling: make the tasks harder and run the guard again". The benchmark token was used once, for that run.

## Decision

### 1. #87 RFC-0011: apply the pass-6 rules, accept, check soundness in the implementing PRs

- The pass-6 rules are the coordinator's (ADR-0011 decision 12, under ADR-0007 principle 2): B6-1 (`DF_1_NODELETE`), B6-2 (the address of any C import is an `unsafe fn`), M6-1 to M6-3 and the minor items. Lumina decided to apply them and to accept RFC-0011. (agent) #87 merges after its normal review of those edits.
- No more text-only soundness passes on RFC-0011. Further soundness checking moves to the implementing PRs (RFC-0011 §8), each with its own adversarial review and device tests. The fix-attempts stop line (ADR-0010 §6) applies to each implementing PR as to any PR.
- This amends ADR-0015 decision 2: "#87 merges only on a pass with no blocking finding" no longer applies.

To revert: put RFC-0011 back under text-only passes; ADR-0015 decision 2's merge condition applies again. If #87 has merged, a new ADR says which parts wait for a clean text pass before they are implemented.

### 2. #94 RFC-0013: keep `main`'s rules, add V1–V4 on top, one more pass

- `main`'s rules stay as they are: #100's `global_loan_across_call` and `view_store_escape`. (agent, ADR-0007 principle 2) So do the drop rules of #121 (`global_reentrant_drop`, `global_whole_value`) and #122 (`for_body_drop`, `view_holder_drop`). RFC-0013 does not replace them with G1–G3.
- RFC-0013 cites #100's `global_loan_across_call` in G2's place, so pass-4 finding 1 stays closed.
- RFC-0013 adds only V1–V4, the rules for views whose owner is a local or parameter collection (the admissible owners of RFC-0013 §7.3).
- (agent) Migration step M3 removes the stage-1 checker only once RFC-0013's check rejects every must-reject program of those rules' corpora. The rule names stay.
- One more adversarial pass runs on the revised text. A blocking finding in that pass goes back to Lumina (as ADR-0015 decision 3).
- This amends ADR-0015 decision 3's "stage-1 forms on globals are protected by the coarse rules G1–G3 (new §8.3.2), and G2 closes pass-4 finding 1".

To revert: RFC-0013 again specifies its own global rules (G1–G3, with pass 5's holes fixed) and its own adversarial passes; `main`'s rules stay in the compiler until RFC-0013's check is shown to reject their corpora. Before #94 merges, reverting puts #94 back at the stop line.

### 3. #109 global state: rebase onto #121/#122, re-run every corpus, independent review, merge

- Rebase #109 onto `main` at or after fa0a81c (#121, #122). RFC-0012 §10.11 is renumbered where it collides with #118.
- (agent) Re-run every repro corpus: `interp/tests/data/global_state` with `verdicts.txt`, `global_loans`, `expr_drops`, `scope_drops`, `global_drops`, and the repros of H1, H2 (#109's review) and H3 (#122's review: h15, g01, g02, c06). Each must-reject program is rejected, and every earlier verdict stays.
- An independent review of the rebased PR, the same as the #113 pattern. If it finds no blocking issue, #109 merges. A new blocking hole goes back to Lumina.
- This amends ADR-0015 decision 1's rebase base (390bc2b → fa0a81c). Its "no fourth fix attempt" and "new hole → Lumina" stand.

To revert: if #109 has not merged, nothing changes. If it has, revert its merge commit, as in ADR-0015 decision 1.

### 4. Stage-2 benchmark: redesign the build tasks (agent, ADR-0007 principle 4)

The guard result is a ceiling, so the build tasks are redesigned to be harder and the guard runs again, as ADR-0010 decision 5 and `guard.json` say.

To revert: none needed while the guard rule stands; a new ADR that changes ADR-0010 decision 5's guard would let the current tasks run.

### 5. Token control (agent, ADR-0007 principle 2)

- The official Claude Code documentation gives no way to revoke a `claude setup-token` token, so "revoke after each run" is not a control this design relies on.
- Each benchmark run records evidence that the token stayed inside the sandbox: proxy logs showing only `api.anthropic.com`, and a search over the scratch and results directories for the full token and for every 24-byte piece of it, with no match. The local token file is emptied after the run. Both were done for the 2026-12-03 run.
- Recommendation to Lumina: reuse the one token already issued. It never left the sandbox and cannot be revoked anyway; minting more adds live credentials. Lumina pastes it again when the guard reruns.

To revert: restore "revoke after each run, new token per run" once a revocation path is documented or confirmed by Anthropic support.

## Consequences

- **#87:** the pass-6 rules and this decision are recorded in ADR-0011 and RFC-0011 §10 (done in #87: 1be35c8, then 8ab4097). ADR-0015's "one more independent soundness read before the first implementing PR" was met by passes 5 and 6.
- **#94:** RFC-0013 and ADR-0013 are revised so that V1–V4 sit on top of `main`'s rules; then pass 6 runs.
- **#109:** rebased and reviewed under decision 3.
- **ADR-0015** decisions 1–3 get notes pointing here (this PR).
- **`bench/stage2/README.md`** ("The token" and the run status) follows decision 5 and the guard result (this PR).
- **Status page:** "Decided by Lumina" lists these decisions. "Waiting on Lumina" holds one item: the guard rerun needs the token.

Dissent: none recorded.
