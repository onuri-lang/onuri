```
verdict: not refuted
ground: none
model: claude-opus-5-5
prompt: onuri-lang/harness agents/judge/AGENT.md@85e6d60
ADR: ADR-0056 amendment 5 (revision)@a751614
security: none
re-check of: debates/decisions/ADR-0056/amendment-5/judge-1.md@a751614
```

# Judge (re-check): ADR-0056 amendment 5, revision

Sources, read as data:
- the revision, its LOG row, the PR body and its one commit: `docs/adr/0056-shape-b-contract-graded-tasks.md@a751614`, `docs/decisions/LOG.md@a751614`, onuri #285;
- the first judge: `debates/decisions/ADR-0056/amendment-5/judge-1.md@a751614`, compared line by line with the file in closed #284 (`6ed76b5`);
- ADR-0007, ADR-0008 decision 2, ADR-0010, ADR-0044, ADR-0053, ADR-0054, ADR-0055, ADR-0056 decisions 1–6 and amendments 1–4 with their judge files, `bench/stage2/README.md` ("The gate mode") and `bench/stage2/shape-b/design/gate/limits-para.md`, all at `origin/main@bbbab93`;
- in the harness, read and not quoted: the wave-1 gate record and its private gate runner, the runner re-gate record, the shape-B mini-guard results (all `harness@85e6d60`).

CI on #285 at `a751614`: `native-x64`, `qemu-thumb`, `a64-native`, `wasm-node`, `gpu-lavapipe` green; `test` and `selfhost-thumb2` still running when read. Docs only.

## Does the revision answer judge-1?

Yes, item by item.

| Cure | Applied? |
|---|---|
| 1. Count limit failures | Yes. A failure is any final-grade failure under the gate's fixed limits, timeouts and memory included, given item 2's 10× margin. Only harness and checker faults are excluded; an excluded attempt is rerun once outside the 3. |
| 2. Spec ambiguity | Yes, dropped as an exclusion. |
| 3. Size by the search the smaller model writes | Yes. Distinct states of a memoised search; a blind memoised DFS with the obvious prunes, under the gate's native limits, in Python, TypeScript and Rust, failing ≥ 30% of hidden cases in each. "O(n³) only for n up to about 64" is adopted. |
| 4. Open branches of item 3 | Exhaustion: yes, both branches (Opus side failed everywhere → decision agent; otherwise the first registered Opus-passing variant → amendment 3's exhausted path). The confirmation branch: **not filled but removed.** See below. |
| 5. The Opus instrument | Yes: fresh Claude Code subagent solves, no gate-mode change; cost line "within the Max plan". |
| 6. Leaks | Yes. Fresh branch, none of #284's commits; the three sentences are gone; the old branch is deleted from the remote. |
| (a) advice | The reversal of amendment 3 item 2 is named with a per-variant table (I recomputed every cell: 61/39/49/21/3% are right); 4b disclosure; shape A's 6/6 is cited as contrary evidence. |
| (f) revert gap | Yes: a variant already in authoring finishes and enters the probe. |

## The change beyond the cure: the confirmation run removed

Judge-1 called false separation "controlled" *because of* the confirmation, and offered two ways to fill its failure branch. The revision took neither: it removed the confirmation. That is a third option, so it was not judged. I judge it here.

**Recomputed.** Per variant, accept = P(Haiku passes ≤ 1 of 3 | p) · P(Opus passes ≥ 2 of 3 | q). Per slot, K = 3 variants at the same rates, the first passing in order taken: 1 − (1 − s)³. The baseline is amendment 4 item 2's rule (one Opus pass; Haiku sequential, rejected only if two pass), which governs one draft per redesign and was judged and merged.

| `p` (Haiku) | `q` (Opus) | per variant, no confirmation | **per slot, no confirmation** | per slot, with judge-1's confirmation | amendment 4 rule, one draft |
|---|---|---|---|---|---|
| 0.5 | 0.9 | 0.49 | 0.86 | 0.55 | 0.68 |
| 0.6 | 0.9 | 0.34 | 0.72 | 0.31 | 0.58 |
| 0.7 | 0.9 | 0.21 | 0.51 | 0.13 | 0.46 |
| 0.8 | 0.9 | 0.10 | 0.27 | 0.03 | 0.32 |
| 0.9 | 0.9 | 0.03 | 0.08 | 0.00 | 0.17 |
| 0.7 | 0.7 | 0.17 | 0.43 | 0.08 | 0.36 |
| 0.8 | 0.7 | 0.08 | 0.23 | 0.02 | 0.25 |

**What it shows.**
- Removing the confirmation raises per-slot false separation about 4–9× over the version judge-1 saw (0.13 → 0.51 at `p` 0.7, 0.03 → 0.27 at `p` 0.8, `q` 0.9). The first-passing-variant selection is now uncorrected.
- But the per-slot rate is about the same as the rule already in force for one redesign: a little looser for `p` ≤ 0.7, stricter for `p` ≥ 0.8, and half as loose at `p` = `q` = 0.9 (0.08 against 0.17). The case that ends shapes, a near-ceiling task (`p` ≥ 0.9), is filtered better than under amendment 4.
- A `p` 0.7 / `q` 0.9 task is not a harmful accept by amendment 3's own outlook (4b passes about 79% of the time at those rates); the screen errs toward the region that amendment 3 called the useful range.
- The winner's curse on the accepted variant's screen counts does not reach 4b: the set's probe and the run use fresh attempts, and gate results are never tallied, so the permutation test stays valid conditional on the chosen tasks ("The probe of the full set is the measurement that counts" is right).

**Within the cure, or unjudged?** Unjudged, but it answers judge-1's attack (a), which faulted the two-draw design for false rejects about six times stricter than amendment 3 wanted. Dropping the second draw is a direct response to that point, and it lands at the false-acceptance level of the judged amendment 4 rule. So it is not a refutation.

**What the text gets wrong, as advice, not a ground.** "This screen is stricter" holds per variant. Per slot it is not stricter for `p` ≤ 0.7, and "Three variants per slot raise these chances per slot" leaves the number out. The per-slot row of the table above (or its own) belongs in the ADR. The same applies to wave 2, where two screens of 3 variants give a slot up to 6 tries.

## Grounds tried

**1. Scope: not refuted.** No human step is treated as done. Nothing in 6.6, 6.7, 7.3, 7.4 or Article 9 is amended. The gate-mode change for Opus is explicitly not made (it would need a builder and a 6.6 review). The decision agent builds and approves nothing of its own.

**2. Principles: not refuted.** Gate results are never tallied. No benchmark result is made silently wrong by the screen.

**3. Unsupported: not refuted.** Attacks tried:
- **Timeouts counted, and the 10× margin.** It is checkable before the gate: item 2's committed script runs the intended solution and a plain correct design on the hidden cases under the gate's limits (Python 100 s of CPU per case, 2 GiB, 2,700 s per grade; `limits-para.md@bbbab93`) and must show ≥ 10× margin. With that in place, a Haiku timeout means the program is either the search the cases defeat or an implementation more than 10× slower than a plain correct one. Either is the program's fault. Residual noise (machine variance under a CPU-time limit) is well inside 10×. Two wording points, not grounds:
  - item 1's "every plausible correct design stays at most 1.6·10^8 steps" must mean every plausible design *of the intended insight* (the middle forms of decision 5). Read literally, it contradicts item 2, because the blind memoised DFS is a correct design and must fail;
  - item 2 should say in which languages the plain design is measured natively. For the gate, Python is the one that matters.
- **The blind naive reference.** Who writes it: a fresh agent, from the text alone, blind to the intended solution. Under which limits: the gate's native ones. In which languages: Python, TypeScript, Rust. The bar: ≥ 30% of hidden cases failed in each. Committed: yes, in the per-draft script, public or harness by slot. Two gaps, as advice:
  - the model is not named;
  - **a failure should count toward the 30% only by limit,** with the reference correct on every case it finishes and on the visible cases. Otherwise a misread rule meets the bar by wrong output and shows nothing about size.

  Neither is a ground: the screen measures Haiku directly, so a spurious pass of the pre-check costs one screen, a few cents, and no false result.
- **O(n²) / O(n³ ≤ 64) against inputs of at most 256 words.** n² at 256 is about 6.6·10^4 operations a case. Even at `Map::get`'s 104 steps per operation, about 35 cases stay near the 1.6·10^8 grade budget, and item 2's measured Onuri port decides it. Consistent.
- **The Opus instrument.**
  - It is consistent with amendment 4's floor. Two of three passing is stricter than one pass, and the text says it replaces amendment 4 item 2's pass rule for these slots.
  - It is reproducible to the degree earlier gates were: a fresh directory, the text, a `grade` wrapper, and the scaffold recorded.
  - Its cost is within the Max plan. Wave 1 is up to 27 solves.
  - **One reading binds, and the screen's record must show it.** "What counts as a failure ... under the gate's fixed limits" applies to the Opus solves too. Their final grade must therefore run under the gate's limits (100 s CPU per case for Python), not the earlier subagent gates' own wrapper, which used a different per-case timeout (harness record).
  - The Opus scaffold should also be written into each slot's registration before its first screen. Only the Haiku side is frozen in code, and a pre-registered screen should not leave its other instrument open.
  - Read so, the claim holds.
- **Exhaustion branches.** Complete:
  - no variant meets the Opus side → the slot is too hard and goes to the decision agent (decision 2);
  - otherwise, the first registered variant that met the Opus side is authored on amendment 3's path. It is chosen by order among those meeting a necessary floor, never by gap.
  - An excluded attempt is rerun once, so no branch is left open.
- **4b-record disclosure.** Stated ("The screening is disclosed in the record of the 4b run"; every variant logged). The disclosure must keep hidden slots' screen counts in the harness, or give them only in aggregate (ADR-0008 decision 2). The text's split, public record for public slots and harness for hidden ones, already implies this.
- **Cost.** "About USD 0.1–0.3 per variant" fits the re-gate's quick attempts. The public `nandkv` mini-guard attempts, on a task of the kind item 1 aims at, cost up to about USD 0.4 each, so up to about USD 1.3 per variant is more realistic. Still small; advice.

**4. Veto or RFC: not refuted.** No open veto. No core change. Amendment 4's fixed gate settings are kept.

**5. Revert: not refuted.**
- Item 1 → amendment 1's direction.
- Items 2–3 → one draft per redesign under amendment 4 item 2's rule, with no mechanical checks. That also restores amendment 4's failure counting.
- A variant in authoring finishes and enters the probe.
- Item 4 → amendment 3's wave plan. Item 5 records only.
- Following these restores the earlier state.

**6. One recommendation: not refuted.** One direction, one screen, one selection rule, one branch per exhaustion case, one instrument per side.

## Leak check (ADR-0008 decision 2)

Checked: the ADR text, the LOG row, `judge-1.md`, the PR body and the commit message.
- No hidden name, domain, text, case, approach or per-task result appears.
- The hidden slots appear only as "in the harness".
- The public evidence cited is true by the records:
  - the greedy-planner failure is `nandkv`'s;
  - both public wave-1 drafts fell to exhaustive search under the runner.
- `judge-1.md` differs from #284's only in the four withheld passages.
- Its remaining sentence about the memoised-failure search the smaller model writes is supported by public material alone: amendment 4's "What happened" already says the public Haiku solves wrote exhaustive search with memoised failures.
- The withheld recommendation at the end of judge-1's leak check still stands. It belongs in the harness, and this file does not restate it.
- #284's commits stay readable through GitHub's view of the closed PR, as #263's did. That is the accepted precedent, and nothing in #285 adds to it.

## Whether #285 may merge

Yes, as far as this judge is concerned. It is not refuted, and `security: none`. The revision answers judge-1's refutation. The removal of the confirmation run is judged above: false separation per slot is about that of the rule already in force, and near-ceiling tasks are filtered better. Advice that does not block:
- a per-slot row in the trade table;
- the Opus solves graded under the gate's fixed limits, with their scaffold registered with each slot;
- the naive reference's failures counted by limit only;
- a realistic per-variant cost.

CI `test` and `selfhost-thumb2` were still running when read.
