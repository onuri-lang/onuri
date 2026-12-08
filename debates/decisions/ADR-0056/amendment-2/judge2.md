```
verdict: not refuted
ground: none
model: claude-opus-5-5
prompt: onuri-lang/harness agents/judge/AGENT.md@0526682
ADR: ADR-0056 amendment 2@f76d787
security: none
re-check of: debates/decisions/ADR-0056/amendment-2/judge.md@b029a65
```

# Judge, re-check: ADR-0056 amendment 2 as revised (`nandkv`'s scale, case set and re-gate)

Sources, read as data:
- the revised amendment and its LOG row: `docs/adr/0056-shape-b-contract-graded-tasks.md@f76d787`, `docs/decisions/LOG.md@f76d787`;
- the first judge: `debates/decisions/ADR-0056/amendment-2/judge.md@b029a65`;
- ADR-0056 with amendment 1: `docs/adr/0056-shape-b-contract-graded-tasks.md@f76d787` (decisions 1, 2, 4, 5 and amendment 1 are unchanged from `origin/main`);
- the design review: onuri #262, its F1/F2 comment;
- `bench/stage2/shape-b/gate-2.md@5c9ff44`, `nandkv-text.md@5c9ff44`, `design/nandkv/{nand-cases.json,nand_ref.py,nand_check.py}@5c9ff44`, and the gate programs `gate-2/programs/nandkv-{opus,haiku}/@5c9ff44`.

My measurements: every one of the 40 cases (`visible + hidden`, indexed 0–39 as the record does) was run through design G (`nand_ref.run`) and through both gate programs. Each program ran in a fresh process with a `host` shim like the gate's, and every output was checked by `nand_check.check`. Haiku's program fails cases 25 and 33 with "no room on the chip" and passes the other 38, which reproduces the gate.

## Does the revision answer the first refutation?

Yes. The first judge's cure had five items, and each one is adopted:

| Cure item | In the revision |
|---|---|
| 1. The Onuri measurement goes before the re-gate. The Python bar is a screen, and the Onuri count wins. A rule for a later breach. | Item 1. A port is measured before the re-gate, and the bar is at most 1.6·10^8 steps for the whole grade. The Python bar is a screen only. A later breach means the scale shrinks and the slot gets one more re-gate, outside the redesign count. A second breach goes to the decision agent. One branch is picked. |
| 2. The family is defined by parameters from cases 25 and 33, with a minimum count and recorded membership. The "`W` = 1" note is corrected. | Item 2. The family is the cure's predicate, or a sharper one that is shown to separate. The set holds at least 4 such cases and at least 10 %, and membership is recorded. Item 6 corrects `gate-2.md`. |
| 3. A rule for when the family cannot be kept. | Item 2. Family cases may use 224 words. If even that fails, the slot goes to the decision agent before the re-gate. |
| 4. Whether a Haiku pass after the cut is amendment 1's "Haiku passes". | Item 4 picks one answer, with a reason: the second redesign is given back, and it is the slot's last. |
| 5. Revert lines for every item, and the cost. | There is a revert line for each of items 1–6, and the cost is stated, including a possible extra re-gate. |

The two gaps of ground 3 are closed:
- **(a)** The decisive measurement now runs before the re-gate is spent, and the two rules no longer conflict.
- **(b)** The family is now a checkable predicate on case parameters, and it has a fallback.

## Every ground again, with the caller's points of attack

### (1) "A Haiku pass after a cut gives the redesign back": bounded? A dodge? Against the stop rule?

**It is bounded.**
- ADR-0056 decision 2 caps a slot at two redesigns. `nandkv` is the slot's first.
- Amendment 1 item 2 had made the second redesign conditional. Item 4 restores it once, under the original cap, and says that this redesign is the slot's last.
- Item 4 can fire only once: when it fires, `nandkv` is retired for that slot's last redesign.
- Item 1's breach re-gate can happen at most once. A second breach goes to the decision agent.

So the worst path for the slot is:
1. the re-gate;
2. at most one breach re-gate;
3. at most one more redesign and its gate;
4. then decision 2's end of the road: the last draft is authored and goes to the mini guard, or the slot goes to the decision agent.

There is no loop. The amendment is about `nandkv` only, so the last redesign does not inherit item 4.

**It is not a dodge of a genuine "too easy".**
- Under decision 4, a gate result is never the fifth ceiling. Only an authored mini guard's "too easy" is.
- Item 4 therefore removes no ceiling. It moves the slot's single mini-guard test from `nandkv` to its last redesign. If Haiku passes that redesign's gate, amendment 1 item 2 sends that draft to the full authoring and the mini guard.
- A shape-B slot that really is too easy is therefore still tested by the only instrument that may end the shape. The delay is one redesign, and its cost is stated.

**It does not conflict with the stop rule.**
- The stop rule tries to avoid two errors: a false "too easy" that ends shape B, and endless shape-B attempts.
- The cap of two redesigns per slot bounds the attempts. Item 4 stays inside that cap.
- Its reason is sound. The draft separated at the scale it was gated at, and the cut was made for a speed rule, not for difficulty. A pass after that cut is weaker evidence than a pass on an uncut draft.

**One ambiguity, not a ground.** Item 4 says "after *this* scale cut". It does not say whether a Haiku pass at item 1's breach re-gate (a second cut) also gives the redesign back, or counts under amendment 1. Both readings are bounded, by the reasoning above. The coordinator should apply item 4 to the breach re-gate as well, since that is also a pass after a cut made for speed. A one-line clarification would settle it.

### (2) The family predicate, checked on the 40 cases

`P` ≤ 4 and `M` ≤ `S` + 1 alone admit 15 cases: 0–6, 10, 12, 18, 25, 26, 33, 35, 37.

"A SNAP live while cleaning runs" needs a reading, because "cleaning" depends on the design. I tried three:

| Reading of the SNAP clause | Family | Haiku fails | Haiku passes |
|---|---|---|---|
| Design G's output has an ERASE while a snapshot is live | 9 cases | 25, 33 | 5, 10, 12, 18, 26, 35, 37 |
| Structural: a snapshot is live once the writes exceed `(P−1)·S` | 8 cases | 25, 33 | 10, 12, 18, 26, 35, 37 |
| Any SNAP in the case | 10 cases | 25, 33 | 1, 5, 10, 12, 18, 26, 35, 37 |

**It holds both failures, and it is much tighter than the previous family:** 2 failures in 9 cases, against 2 in 22. It does not separate: 7 of its 9 members are cases Haiku's gate program passes.

**I looked for a sharper parameter predicate and found none.** Here is one I tried: the slack, `P·S − S` minus the peak count of needed versions (current plus live snapshots). Both failures have slack 3, and 12 passing cases have slack 3 or less. The two failures come from that one greedy program's policy, not from a parameter region. So no predicate on parameters is likely to separate 2 from 20 cleanly.

**Why this is not a refutation:**
- The amendment does not claim the family separates. It claims the family is taken from the parameters of cases 25 and 33, and that holds.
- The first judge's caution against filtering cases by re-running the old Haiku program is respected.
- The family keeps the parameter region where the failures occurred. It cannot guarantee the failures themselves, and item 4 is the backstop if a cut eases them away.
- Its looseness is a weakness of the safeguard, not a false claim.

**Two notes for whoever applies it:**
1. **Pin the reading of "cleaning".** Case 5 is in or out depending on it. I suggest the first row's reading, "the reference design's output erases a page while a snapshot is live", because it is mechanical.
2. **On the current case set, the 224-word fallback would not trigger.** Seven family members already fit in 192 words under G (5, 10, 12, 18, 26, 33, 37). Case 25 (240 words) and case 35 (203 words) would be excluded under the 192-word rule. Case 25 is one of the two failures, so the general rule does drop a failing instance while the family minimum is still met. That is the looseness noted above. It is not a breach of the amendment's text.

### (3) A length asymmetry: family cases at 224 words, the rest at 192

I compared the word counts of the two independent gate programs with design G on all 40 cases:

| Where | Largest excess over G |
|---|---|
| Family members | Opus +6 (case 26), Haiku +0. Every other member is below G, by up to 75 words. |
| Outside the family | Haiku +45 (case 34: 183 against 138), Opus +29 (case 27), +28 (case 9), +26 (case 20) |

What this shows:
- A valid design can exceed G by more than 32 words, so the 224-word headroom could in principle be tripped.
- On the family's own cases, both observed programs were more economical than G, not less.
- The rule is measured against the larger of designs G and O, not against G alone.
- The fallback only applies when the family cannot meet 192 words, and on the current set it can.

So the asymmetry is real but narrow, and no evidence shows it binding. ADR-0056 decision 2 item 3 already records under the limits every program that passes the checker, so a length failure on a family case would be seen in authoring.

**Suggested, not a ground:** if any program that passes the checker in the gate or in authoring is over 256 words on a 224-admitted case, that case leaves the set before the mini guard.

### (4) Is a builder's Onuri port of a search program representative?

**Partly. The rule is an honest pre-run safeguard, with a stated backstop.**
- The port starts from a real program that the primary model wrote, its own gate solution, so its algorithm is a plausible primary-model approach.
- The bar is a tenth of the pool, the 10× rule of decision 1.
- A primary model writing natively in Onuri might search wider, retry longer (its own report says about 40 s on a case it cannot solve), or copy more. That residual is what decision 5 sends to the bias list and to the decision agent. The first judge accepted that split, and I agree.

**One loophole.** The phrase "or an equivalent search-style middle form" lets the builder choose a lighter search than the one Opus actually wrote. The port should be the Opus gate program itself, translated faithfully: the same beam width, the same retry schedule, and the same copies. Any "equivalent" form should be used only in addition, never instead.

This is a precision gap in how the rule will be applied, not an unsupported claim. I record it as a recommendation, and the coordinator should hold the builder to it.

### Ground 1 (scope)

Not refuted.
- No human step is needed.
- No protected article is touched, and no security objection is waived.
- The author neither builds nor merges.

### Ground 2 (principle)

Not refuted.
- No result is silently wrong. A too-small or too-large scale costs a slot or goes on the bias list; it never produces a false grade.
- Item 4 errs toward avoiding a false "too easy", in line with principle 1.

### Ground 3 (unsupported)

Not refuted.
- The "Why" facts check out:
  - case 25 is `3 3 3 4` with 4 SNAPs, and case 33 is `4 4 2 2` with 1 SNAP;
  - neither has `W` = 1;
  - the case with `W` = 1 and 6 SNAPs (22) passes;
  - G reaches 240 words on case 25.
- One figure is high: "about 160 times the reference" is the review's ratio, taken against a 25 ms run. I measure G at 46–53 ms for all 40 cases, so the ratio is nearer 80–100×. Nothing depends on this. The Python bar is now only a screen, and the Onuri count decides.

### Ground 4 (veto or RFC)

Not refuted. There is no core change and no open veto.

### Ground 5 (revert)

Not refuted.
- Each item has a revert line, and following them restores the drafted scale, the 256-word cap, no re-gate, and amendment 1's routing.
- One residual: if item 4's redesign has already begun when item 4 is reverted, that draft is simply abandoned, and `nandkv` goes to authoring and the mini guard under amendment 1. That is implied, not stated. It is small.

### Ground 6 (one recommendation)

Not refuted. Each branch is chosen, and none is left open.

### Leak check (ADR-0008 decision 2)

Clean.
- The amendment and the LOG row name only the public `nandkv`, its public review and its public gate record.
- No hidden slot's name, text, method or result appears.

### Cost

Stated and plausible: one builder session for the port, two cold solves for the re-gate, and the same again for a possible breach re-gate.

Not stated: the extra redesign that item 4 may give back. That is one design run plus a gate, and it was already within decision 2's original budget.

### CI at the time of judging

`native-x64`, `wasm-node` and `gpu-lavapipe` pass. `test`, `qemu-thumb`, `a64-native` and `selfhost-thumb2` are still running. The PR changes only documentation.

## Recommendations (not grounds)

1. Port the Opus gate program faithfully. Use an "equivalent" form only in addition to it.
2. Pin the reading of "live while cleaning runs" (I suggest: an ERASE in the reference design's output while a snapshot is live), and record it with the membership.
3. Say that item 4 also covers a Haiku pass at item 1's breach re-gate.
4. A case admitted at 224 words leaves the set if any program that passes the checker exceeds 256 words on it.

## Routing

Not refuted, and `security: none`. Amendment 2 is accepted, and #266 may merge once its CI is green.
