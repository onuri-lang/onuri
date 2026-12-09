```
verdict: refuted
ground: 3
model: claude-opus-5-5
prompt: onuri-lang/harness agents/judge/AGENT.md@bbc83aa
ADR: ADR-0056 amendment 4@d238892
security: item 1 puts a Python prototype checker (and its case set) in the grading view; Python cannot be bound exec-only, so the #230 oracle (V1, round 2) returns unless the checker and cases are outside every case's view and the checker runs in a step where no program runs; see "Security"
re-check of: none
```

# Judge: ADR-0056 amendment 4

Sources, read as data:
- the amendment, its LOG row, the PR body and its one commit: `docs/adr/0056-shape-b-contract-graded-tasks.md@d238892`, `docs/decisions/LOG.md@d238892`, onuri #277, `d238892`;
- ADR-0056 (decisions 1–6), amendments 1–3 and their judge files, ADR-0008 decision 2, ADR-0010, ADR-0053, ADR-0054, ADR-0055, `bench/stage2/README.md`, `bench/stage2/guard.py`, all at `origin/main@05bb6f1`;
- the wave-1 gate's working record (the coordinator's, not committed anywhere): the public drafts' solve directories, their `grade` round counts, and the prototype graders. Read to check the amendment's claims and to build the counterexample below.
- in the harness (read, not quoted), to know what must not leak: `origin/main@bbc83aa`, and the hidden slot's draft in the coordinator's working record.

CI on #277: all completed checks green (`native-x64`, `qemu-thumb`, `a64-native`, `wasm-node`, `selfhost-thumb2`, `gpu-lavapipe`); `test` still running when read. Docs only.

## The refutation: ground 3, item 3's redesign direction and its pre-gate proof are already met by a wave-1 draft that Haiku passed

Item 3 says: under H2, "the burden moves into the validity predicate ... Then search of any kind helps only if the predicate it tests is right", and "the design agent shows, before the gate, that a brute-force solver built on a predicate with any one rule left out or misread fails at least one hidden case". The last redesign of every slot is spent on this direction.

The premise the direction depends on is that the smaller model gets such a predicate wrong. Nothing cited shows that, and the wave-1 record shows the opposite.

**The counterexample (public draft `clearing`).** I took the first Haiku gate solve's own program (an exhaustive search over a hand-written validity predicate, the program that passed every case on its first grade round) and removed or misread one rule at a time, ten mutants in all, then graded each on the draft's full case set with the draft's prototype grader:

| Mutant of Haiku's predicate (one rule each) | Cases passed of 37 | Visible failed | Hidden failed |
|---|---|---|---|
| per-payer order rule omitted | 13 | 0 | 24 |
| its overtaking exception omitted | 29 | 0 | 8 |
| the balance condition on one payment class omitted | 30 | 0 | 7 |
| the fee omitted | 30 | 0 | 7 |
| the fee's credit to the collector omitted | 33 | 0 | 4 |
| the floor omitted | 6 | 0 | 31 |
| the floor misread (credit ignored) | 15 | 0 | 22 |
| the time window omitted | 3 | 1 | 33 |
| the per-step cap omitted | 7 | 1 | 29 |
| the fee misread (also charged to the collector account) | 37 | 0 | 0 |

Nine of ten single-rule omissions or misreadings fail at least one hidden case, most while passing every visible case; the tenth may be a no-op reading. So `clearing` already essentially meets item 3's bar, including "the visible cases exercise only part of [the rules]". Haiku passed it twice, in one grade round each, in 1–2 minutes. The proof item 3 requires is a property of the task (it is *sensitive* to a wrong predicate); it says nothing about whether the smaller model *writes* a wrong predicate, and on this draft it did not, twice.

**The rest of the record points the same way.** ADR-0056's Context and decision 4 list "rule-dense" among the shapes that ceilinged ("Rules spelled out in the text ... have failed to separate the models"), and decision 1 says shape B's difficulty is "not a list of rules to transcribe". With small cases and exhaustive search, item 3 makes the task exactly that: transcribe the rules into a predicate and enumerate. Amendment 1's direction ("many interacting obligations") already governed wave 1, so item 3 adds only the proof, and the proof is met by a rejected draft. The amendment does not amend decision 1 or name this evidence against its direction.

**Why it matters.** Item 3 spends the last redesign of every slot. A direction that a rejected draft already satisfies predicts more Haiku passes, then the exhausted-slot path (full authoring, a 3-attempt guard, retirement), and item 5's named risk that shape B yields fewer than eight.

## The other grounds

1. **Scope: not refuted.** No human step: the benchmark token is kept between runs by Lumina's decision (ADR-0056 decision 6). Nothing in 6.6, 6.7, 7.3, 7.4 or Article 9 is amended; item 1 orders the 6.6 review rather than waiving it. The decision agent builds nothing.
2. **Principles: not refuted.** Gate results are never tallied and never count toward a ceiling, so no benchmark result is made silently wrong by item 1 or 2.
4. **Veto or RFC: not refuted.** No open veto; no core change.
5. **Revert: not refuted, with gaps.** Item 1's revert should say the gate mode is removed or left unused. Item 5 records only and needs none (say so). If item 2 has already let a draft into authoring, its revert should say whether that authoring stops.
6. **One recommendation: not refuted.** Item 2's branches are each determined by a stated result.

## Attacks (a)–(e)

**(a) Item 2, gate shopping. Not a refutation, but the discipline must be written down.** Changing the instrument after a rejection and gating again without spending a redesign is selection on outcome unless the new instrument is fixed before its results are seen and applied alike. The amendment has the substance: item 1 applies to every future gate, not only to the rejected drafts; the change moves the gate toward the benchmark that decision 2 said it was not; the gate never ends a shape; and the set's probe stays the arbiter (amendment 3 item 1). Amendment 3 item 2's asymmetry (a false accept costs authoring and is caught at the probe; a false reject is silent) also favours it. What is missing:
- the mode's free parameters (prompt template and its SHA-256, max turns, the visible-reply format, the runner's limits) are fixed in the merged mode before any wave-1 re-gate, identical for all three wave-1 slots and later ones; any change after a re-gate result re-runs every slot under the changed mode;
- the subagent results are kept and reported beside the runner results, not replaced;
- the reading is indicative, not "confirmed": at one or two attempts per draft, a runner failure is consistent with noise on a draft Haiku passes most of the time (the benchmark agent's own `nandkv` record is 2 of 3). "Evidence points both ways" also overstates H1: the one paired datum (`nandkv`) goes against H1, as the amendment itself says. Item 1 stands on construct validity alone; say that;
- "A checker fault ... the attempt is run again" is a fresh draw. Decision 6 rule 3 regrades the saved output instead. Rerun only when the fault touched a visible round the agent saw; otherwise fix the checker and regrade the saved output.

**(b) Item 1, does the runner measure what the benchmark measures?** On the agent side, yes: the same sandbox, `claude -p` with the benchmark's tool set, the same model, Python, 5 rounds. On the grading side, no, and the text should say so: a prototype Python checker and a Python case runner instead of the authored Rust checker run by `pilot` under ADR-0054's limits, and a prompt assembled from the draft, not emitted by `pilot` for a registered task ("the benchmark prompt" must mean the same template, recorded by SHA-256). A lenient prototype makes false rejections, a strict one false accepts; that risk already exists in the subagent gate and is not new. The 6.6 risk is real; see "Security".

**(c) Item 3, is the proof well defined and checkable?** "Left out" is defined only against an enumerated rule list; "misread" is open-ended unless the design agent lists the misreadings per rule and the independent review tries to add one (as decision 2 does for middle forms). Which output a brute force returns depends on its enumeration order, so the proof must fix the order(s) tried, or require failure under several. It should be a committed script a reviewer can run, in the harness for a hidden slot. But even well defined, it is necessary, not sufficient, as the counterexample shows.

**(d) Leak check (ADR-0008 decision 2). Clean.** The ADR, the LOG row, the PR body and the commit name only the public drafts and say of the hidden slot only that its record is in the harness. Two points:
- "Its record is in the harness" is not yet true: no wave-1 record is in `onuri-lang/harness@bbc83aa`. Commit it there and cite it as `document-id@commit`, or say, as amendment 1 did, that until then the record is the coordinator's.
- Item 2 states its rule for the public drafts with the premise "their Opus solves passed", then says "the hidden slot follows the same rule". State the rule once for every slot, the Opus floor included, without reference to any slot's record. That is both more complete and reveals nothing.

This judge file names no hidden slot, domain or result; the counterexample uses a public draft only and names its rules generically.

**(e) Revert lines and cost.** Revert gaps are under ground 5. Cost: per attempt USD 0.3–0.6 is plausible (the shape-B mini guard was USD 2.09 for 6). Give the total: one builder session, one 6.6 review, and at most 6 runner attempts for wave 1 (about USD 2–4). Also: the amendment and LOG row are dated 2026-12-10; the commit is of 2026-12-09.

## Security

Item 1 puts the draft's prototype checker in the grading view. `bench/stage2/README.md` records why the grader is bound exec-only (mode 0111) and covered from every case by `CASE_SHIM`: without that, a program read every case's expected output and passed (security review of #230, V1 and round 2; `SecurityReview.test_the_oracle_never_passes`). A Python checker (and its case set) cannot be exec-only: the interpreter must read it. If a case can read it, an agent's program can read the full case set, hidden cases included, and pass the gate by oracle: a false "too easy", the silent error amendment 3 item 2 is built to avoid, and a leak of the hidden slot's cases into an agent's context (ADR-0008 decision 2, "Retiring a task"). The 6.6 reviewer should see, at least: the checker and its cases are not in any case's view (covered as `/opt/grader` is); the checker runs after the program's cases, in a step where no program runs (as `guard.py recheck` does); the visible reply carries no hidden-case detail; and `test_the_oracle_never_passes` is extended to the gate mode.

## Cure

1. **Item 3:** either give evidence that the smaller model misimplements predicates of the kind proposed (the wave-1 record says it does not), or state the direction as a bet, name the evidence against it (the rule-dense ceilings, decision 1's "not a list of rules to transcribe", and the `clearing` counterexample above), and say what the redesign changes *beyond* wave 1, given that a wave-1 draft already meets the proof. Keep the proof only as a necessary condition, with the rule list, the listed misreadings, the enumeration order and a runnable script. If no direction can be supported, consider an idea round before the last redesign is spent.
2. **Item 2:** the four points in (a), and the rule stated for every slot as in (d).
3. **Item 1:** the grading-side differences named in (b); the security points carried into the builder's brief and the 6.6 review.
4. Sources cited as `document-id@commit`; the harness record committed or marked as the coordinator's; the date; the revert gaps; the total cost.
