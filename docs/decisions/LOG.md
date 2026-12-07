# Decisions log

The decision agent's decisions, one line each (ADR-0044 decision 6). Nothing here is pushed to anyone: it is read when Lumina asks how much is done. Newest first.

Lumina can revert any line; each ADR has a "To revert" section.

## Waiting on Lumina's hand

Only what a human must physically do (ADR-0044 decision 5). A closed list; nothing else waits on her. No work stops for any of these except the item itself.

| # | What | Why only she can | Waits on it |
|---|---|---|---|
| 1 | **The benchmark token: paste it again.** It was pasted on 2026-12-07, the mini guard ran, and `~/.onuri-bench-token` was emptied after the run (ADR-0016 decision 5). Paste the same token (or, if a run refuses it, a new one from `claude setup-token`) once the #209 fix and the `guard.py` change are merged; one paste covers the probe and the pilot (ADR-0053 decision 5) | A credential (item 1) | The 4b probe and the pilot, then criterion 4 |
| 2 | **Send the two upstream reports**, once each has its package and no `TO FILL FROM THE PACKAGE` mark: `docs/upstream/mesa-lavapipe-crash-seed-16991.md` (a GitLab login at gitlab.freedesktop.org) and `docs/upstream/nvidia-580.178.04-spirv-miscompiles.md` (her mail or forum account; optionally `sudo nvidia-bug-report.sh`). Not ready yet: the packages are builder work (ADR-0051 decision 2) | A login only she can make; her `sudo` password (items 1, 2) | Nothing. The workarounds stay until the drivers are fixed |
| 3 | *Optional:* install the CUDA toolkit (`sudo`), for the CUDA baseline figures of ADR-0025 decision 10 | Her `sudo` password (item 1) | Nothing. A recorded figure, not a gate |

Not on the list, because an agent can do it: every CI change (two approvals, CONSTITUTION 7.4); every decision. Protecting `main` (ADR-0050 decision 8) is not applied until she has seen it (reading 5 below).

## Readings for Lumina to confirm or revert

Readings of her words that a decision rests on. Each stands until she reverts it; nothing here is pushed to her. Her word to any agent is enough to revert one (CONSTITUTION 6.7).

1. "The decision agent is simply me" (answer 7) covers CI and amending the constitution. The coordinator's reading (ADR-0044, RFC-0017 §2.1).
2. "Almost the same authority" (answer 4) leaves the agent's own bounds (CONSTITUTION 6.6, 6.7, 7.3, 7.4, Article 9) with her. The decision agent's reading (ADR-0044, RFC-0017 §3.1).
3. Any agent may write CI changes; a reviewer and the decision agent approve (CONSTITUTION 7.4; RFC-0017 §2.1, third reading of answer 7).
4. The decision agent may amend the rest of the constitution, and may overrule a core-domain veto and a security objection that has no reproducer, never for cost (CONSTITUTION 6.7).
5. ADR-0050 decision 8: protection of `main`. Not applied: it binds her own pushes and rests on a reading of answer 7.
6. ADR-0047: criterion 3a reinterpreted; thread attach, UI slots, `Global::get` and the panic path move to stage 3 (a reading under answer 3).
7. ADR-0049: the static length-loan rule is dropped for v0 in favour of validation.
8. ADR-0048: about 20 ADRs confirmed from digests (marked "Stands (not re-read)"); CONSTITUTION 2.1 read to cover the Vulkan loader.
9. ADR-0046: zeroing at kernel exit left open, with a probe.
10. ADR-0051: two upstream reports, to be sent by her.

## Decisions

| Date | Decision | ADR | PR |
|---|---|---|---|
| 2026-12-07 | ADR-0054 amendment 4: flagged words are recorded per attempt and per language and never change a verdict; no reviewer agent. The word list is narrowed to qualified forms that no honest reference contains (file words and bare `Command`, `spawn`, `process`, `fork` dropped). The sandbox guards, not the words, protect the host; what a review would catch only helps native languages | [ADR-0054](../adr/0054-grader-limits-per-language.md) | (this PR) |
| 2026-12-07 | ADR-0054 amendment 2: every case child, in all four languages, runs with soft and hard `RLIMIT_STACK` 8 MiB. `RLIMIT_DATA` counts thread stacks sized from the inherited limit, so Python's room under 2 GiB depended on the host (CI's `MemoryError`). The texts state the stack and recursion room; Onuri's interpreter is unaffected (its own 512 MiB stack, 65,536 calls) | [ADR-0054](../adr/0054-grader-limits-per-language.md) | (this PR) |
| 2026-12-07 | ADR-0054 amendment 3 (settled after a second refutation and an idea round): each native limit is 2.5 × the largest recorded `S + 1000 × (C − S)` of its cell (all three recorded measurements, gated or not; 2.5 = the largest measured spread), rounded up to the grid 1, 2, 5, ... 500 s. Rust 2–5 s, Python 20–50 s, TypeScript 100–500 s. The cause of the spread is the method, the max over noisy medians and the ×1000 multiplier, not load. PR #231 replaces its limits and grades the variants again | [ADR-0054](../adr/0054-grader-limits-per-language.md) | #235 |
| 2026-12-07 | ADR-0054 amendment 1 (settled after a second refutation and an idea round): no `RLIMIT_AS` in any language. Node.js reserves about 10 GiB per type-stripping isolate, and glibc reserves 64 MiB of arenas per thread, so the net failed honest TypeScript, Rust and Python programs. Host safety stays with the 7 GiB cgroup; shared-mapping words are flagged. Every `S`, `C` and variant is measured again at load below 2, with the load recorded before and after each run, before PR #231 merges | [ADR-0054](../adr/0054-grader-limits-per-language.md) | #233 |
| 2026-12-07 | Grader limits per language (#214), revision 3 after two refutations and an idea round (most revertible standing option): Onuri gets one step pool of 1.6·10^9 per grade; native per-case CPU `S + 1000 × (C − S)`; `RLIMIT_DATA` 2 GiB (TypeScript +1 GiB); all stated in every active text; a shared 2,700 s grade net that counts as a failure (no `over_time` for any language), regraded on an idle machine; per-grade cgroup (7 GiB, 256 tasks), `oom_score_adj`, tmpfs size, `RLIMIT_AS`/`FSIZE` as host nets; process-creation words flagged and reviewed by a fresh agent; the naive-variant bias against Onuri measured and published; 4c computed twice; the probe grades on the agents' machine; #212 can follow; after the third verdict: `/home` sized, `/dev` read-only, an `oom_kill` is the attempt's failure, bias stated both ways, 4c computed three ways, the process and I/O rule stated in the texts | [ADR-0054](../adr/0054-grader-limits-per-language.md) | #227 |
| 2026-12-07 | Stage-2 benchmark after the second ceiling (mini guard 2/2): the Python guard is replaced by a 4b probe (smaller model, 4 languages, the 12 active tasks incl. maintenance; ceiling if fewer than 6 tasks have a failure); a 4b pass carried by one language counts, broken down by language; no new build task before the probe, shape A then B after a probe ceiling; #209 (compile once, timeout recorded as a harness failure, fail closed) blocks every graded Onuri attempt; probe and pilot in one session, one token paste | [ADR-0053](../adr/0053-stage-2-build-tasks-after-the-second-ceiling.md) | #210 |
| 2026-12-07 | CI: #206 (ADR-0050 decisions 2, 3) approved by the decision agent at `f2c8122` after the reviewer; approvals `docs/decisions/approvals/206-f2c8122-reviewer.md` and `206-f2c8122-decision-agent.md` | [ADR-0050](../adr/0050-ci-decisions.md) | #206 |
| 2026-12-07 | CI: #155 (ADR-0050 decision 1) approved at `4e18839` after the reviewer; approvals `docs/decisions/approvals/155-4e18839-reviewer.md` and `155-4e18839-decision-agent.md` | [ADR-0050](../adr/0050-ci-decisions.md) | #155 |
| 2026-12-07 | Model tiers: mechanical work on a smaller model, with three limits (no conflicts in source code; same test results; evidence quoted). Self-attack before a pull request (teeth, mutants, sentences, parity); scoped re-reviews; the small-fix path never for soundness or security fixes | [ADR-0052](../adr/0052-model-tiers-and-self-attack.md) | #205 |
| 2026-12-07 | Upstream: the three NVIDIA 580.178.04 defects and the lavapipe crash are reported, once a standalone package reproduces each; texts in `docs/upstream/`; sending is Lumina's hand | [ADR-0051](../adr/0051-upstream-reports.md) | #205 |
| 2026-12-07 | CI: #155 approved at `9a9917c`; the `a64-native` 1b step approved as written; `gpu-lavapipe` approved with a timeout and a version print; #156 split (`stage2-heavy` approved in principle with a timeout, the `qemu-aarch64` job rejected); workflow hardening approved in principle (read-only permissions, timeouts, actions pinned by hash); no self-hosted GPU runner; `main` protection written down, not applied until Lumina has seen it | [ADR-0050](../adr/0050-ci-decisions.md) | #205 |
| 2026-12-07 | RFC-0013 §5.9: no static length-loan rule in v0; #186 and ADR-0036 withdrawn; generated collection methods validated exhaustively at small scope against a reference model, with mutants; no elided bounds check on a length that may have changed; eight entry conditions for stage 4 (M2) | [ADR-0049](../adr/0049-length-loans-and-m2-entry.md) | #205 |
| 2026-12-07 | The agent decisions that waited "for Lumina to confirm or revert" (ADR-0013 d13, 0019–0043): confirmed, or standing without a re-read where only a digest was read, with conditions on 0020, 0027, 0030, 0031; ADR-0036 withdrawn; ADR-0029's rule confirmed for M1/M2 only, an RFC amendment before M3. CONSTITUTION 2.1 covers the Vulkan loader, drivers and dynamic linker (5d can count). Web's move to maintenance and the 2d reading confirmed | [ADR-0048](../adr/0048-agent-decisions-confirmed.md) | #205 |
| 2026-12-07 | RFC-0016: Parts A (JNI state across calls) and B (typed member access) are outside stage 2; rejecting a global written only at load is correct; Part C proposed: a function that reaches a C import has no stack bound, an error only without a stack guard. Criterion 3a read as five items | [ADR-0047](../adr/0047-rfc-0016-scope.md) | #205, #199 |
| 2026-12-07 | RFC-0015: the five security objections upheld; the global extent is `min(OpArrayLength, len)`; the boundary rows bind the test host now; outbound leftovers open with a per-device probe; ADR-0028 accepted as amended. RFC-0015 itself is not accepted yet | [ADR-0046](../adr/0046-rfc-0015-security-objections.md) | #205, #157 |
| 2026-12-07 | Constitution v0.3: one decision agent stands for Lumina; CI, `CODEOWNERS` and security settings by two approvals; the decision procedure, the closed list for Lumina, this log | [ADR-0044](../adr/0044-decision-agent.md), [RFC-0017](../../rfcs/0017-decision-agent.md) | #202 |
