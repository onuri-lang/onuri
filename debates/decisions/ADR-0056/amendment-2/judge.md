```
verdict: refuted
ground: 3
model: claude-opus-5-5
prompt: onuri-lang/harness agents/judge/AGENT.md@0526682
ADR: ADR-0056 amendment 2@1309cd3
security: none
re-check of: none
```

# Judge: ADR-0056 amendment 2 (`nandkv`'s scale, case set and re-gate)

Sources, read as data:
- the amendment and its LOG row: `docs/adr/0056-shape-b-contract-graded-tasks.md@1309cd3`, `docs/decisions/LOG.md@1309cd3`;
- ADR-0056 with amendment 1 and its judge files: `@76229d0` (`origin/main`);
- ADR-0054 (Context item 5, decision 1, the bias list): `docs/adr/0054-grader-limits-per-language.md@76229d0`;
- the design review: onuri #262, issuecomment-7524906384 (it reviewed `0ec87ab`);
- `bench/stage2/shape-b/gate-2.md@5c9ff44`, `DESIGN.md@5c9ff44`, `nandkv-text.md@5c9ff44`, `design/nandkv/nand-cases.json@5c9ff44`, `design/nandkv/nand_ref.py@5c9ff44`, and the two gate programs `gate-2/programs/nandkv-{opus,haiku}/@5c9ff44`.

My measurements: both gate programs and design G (`nand_ref.run`) run on the 40 cases (`visible + hidden`), one process per case, `time.process_time` around the program, every output checked by `nand_check.check`. Unloaded desktop, one run each; the numbers carry about ±10 % noise (the review had 4.1 s where I have 4.47 s).

## The refutation: ground 3

The amendment rests on two claims that its evidence does not show, and that my measurements contradict in part.

### (a) "The scale is fixed before authoring," yet the measurement that decides it comes after the re-gate

Decision 1 says the scale is fixed before authoring by the Python-CPU bar. Then it says that the Onuri port of the search form is measured *in authoring*, and that "that measurement, not the conversion, decides." Decision 2 sends the slot through a fresh gate *because the scale is stated in the text*. So the order is: fix the scale, re-gate, author, then run the decisive test. The amendment gives no branch for these outcomes:

- **The Onuri port exceeds 1.6·10^8 steps.** The scale must then shrink in authoring. By decision 2's own reasoning, that is a different task from the one the re-gate saw. No second re-gate is provided, and nothing says whether it counts against the slot's redesigns.
- **The two rules disagree.** A gate program can be over 0.48 s of Python while the port is under 1.6·10^8 steps, or the other way round. One rule says "must"; the other says it "decides."

So the scale is not fixed before authoring. It is fixed provisionally, and the rule that settles it runs only after the re-gate has been spent.

**The single conversion can err either way on this very program.** ADR-0054's point (Context item 5) is a map-heavy triple loop: about 112 steps per iteration, most of it one `Map::get` at 104. That gives about 3.3·10^8 steps per Python-CPU second.
- On plain arithmetic and indexing, Onuri charges about 1 step where CPython spends tens of nanoseconds. The bar is then pessimistic.
- On work that CPython does in C, Onuri pays per element: `list(...)` copies, `dict(store)` snapshots, sorting. The bar can then be off by more than 10× in the other direction.
- The Opus gate program copies lists for every candidate (`planner.py` lines 31, 106, 178; `chip.py` line 35) and the store at each SNAP (`store.py` line 60). It is the second kind of code.

The amendment is right that the Onuri measurement must decide. It schedules that measurement too late for the decision it is meant to make.

### (b) "Keep the case families the gate's Haiku failed (one erase per command with pinned snapshots), at sizes that meet both rules": the family is misidentified, uncheckable, and not shown to exist under the new rules

**The failing cases do not match the record's description.** `gate-2.md` says Haiku "got stuck with `W` = 1 and with pinned snapshots"; that is the solver's own suspicion, and the review's F5 repeats it. I re-ran Haiku's gate program. It fails cases 25 and 33, both with "no room on the chip", which reproduces the gate. Their parameters:

| Case | `P S W M` | SNAPs | G's output (words) | Haiku gate program |
|---|---|---|---|---|
| 22 | 5 2 **1** 7 | 6 | 225 | passes (204 words) |
| 25 | 3 3 3 4 | 4 | 240 | **fails** |
| 33 | 4 4 2 2 | 1 | 183 | **fails** |
| 36 | 5 4 3 4 | 6 | 225 | passes |

Neither failing case has `W` = 1. The case with `W` = 1 and six SNAPs (22) is one Haiku passes.

**"One erase per command" names no case parameter.** `M` is actions per command, and `W` is the wear gap. The closest checkable reading is "the budget covers at most one page clean" (`M` ≤ `S` + 1) with a live snapshot. That reading covers 22 of the 40 cases (indexes 1, 5, 9, 10, 12, 14–16, 18, 21, 24–30, 33, 35–37, 39), and Haiku passed 20 of them. A family that holds 20 passes and 2 failures does not identify what Haiku failed. So the "must stay, and not be dropped" rule cannot be checked by anyone: neither the designer, nor the reviewer, nor a later judge.

**The two acceptance rules push straight at the failures, and the amendment does not show the family survives them.**
- Case 25 is excluded outright by the 192-word rule: G writes 240 words.
- Cut to its first 75 % of commands, case 25 fits (G 167 words), and Haiku's gate program **passes** it.
- Case 33 fits at full length (G 183 words), but Opus's program alone spends 0.28–0.42 s on it, most of the 0.48 s budget for the whole grade. Cut to 75 % of its commands, Haiku's program **passes** it too.

| Case, length | Haiku | Opus (CPU) | Opus words | G words |
|---|---|---|---|---|
| 25, 100 % | fail | 0.118 s | 165 | 240 |
| 25, 75 % | pass | 0.094 s | 117 | 167 |
| 25, 50 % | pass | 0.051 s | 74 | 91 |
| 33, 100 % | fail | 0.415 s | 114 | 183 |
| 33, 75 % | pass | 0.254 s | 82 | 114 |
| 33, 50 % | pass | 0.039 s | 45 | 67 |

Truncation is only one lever, and other seeds at the same `P S W M` might keep a failure at a shorter length. But the amendment claims the families can be kept "at sizes that meet both rules" with nothing to support it, and the only instances on record lose their failure exactly where the rules send them. There is also no branch for the case where the families cannot be kept.

## The other grounds, and the caller's points of attack

**(1) Is the 0.48 s Python bar principled?** It is a tenth of the pool by a single, workload-specific conversion (see (a)). As a *screen* it is reasonable. As a *must* it is not principled, and the amendment itself says the Onuri measurement decides.

- **Can the Onuri bar be met before the primary model writes?** Yes. A port by an authoring agent does not depend on the run.
- **Does one port protect against the real risk?** Only partly. The real risk is the primary model's own Onuri search spending the pool, an Onuri-only failure. One port with 10× margin covers a primary-model program up to 10× slower than the port. Anything beyond that is the residual, and ADR-0056 decision 5 already routes it to the bias list and to the decision agent ("an Onuri attempt whose output passes the checker but whose pool ran out").
- **So the bias list does not replace the scale rule.** ADR-0056 decision 1's 10× rule binds every plausible middle form, and the Opus gate program is one. The rule is a pre-run safeguard, and the bias list is the run-time backstop. The amendment needs both, in the right order.

**(2) A hidden easing?** The re-gate catches an easing: if fresh Haiku passes, the slot's fate is visible. So easing cannot produce a false verdict on 4b; it can only waste a slot. But that waste is costly, and it follows from the amendment itself. Under amendment 1's routing, which this amendment adopts, a re-gate where Haiku passes means "no second redesign; author in full for the mini guard." A "too easy" mini guard is the fifth ceiling (ADR-0056 decision 4).

So a scale cut made to fit one slow Opus program could end shape B, even though the draft at the old scale did separate. That is not a fault in shape B's bet. The "must stay" rule was meant to prevent this, and (b) shows it has no checkable form. This is part of the ground-3 refutation, not a separate one.

**(3) Selection on outcome.** It does not bias 4b, so this ground fails:
- the gate is selection on a Haiku outcome by design (ADR-0056 decision 2);
- the re-gate, the mini guard, the probe and the run all draw fresh attempts from both models;
- keeping a family because one Haiku run failed it raises the *expected* separation, but it does not bias the *measured* separation, which is taken on new draws as on a hold-out set;
- Opus is graded on the same cases, so the selection cannot favour one side unseen.

There is one caution. If the cure filters individual cases by whether the *old* Haiku program fails them, the case set overfits one program. Keep the family by parameters, as the cure below says, not by re-running the old program as a case filter.

**Ground 1 (scope):** not refuted. Nothing needs Lumina's hand, no protected article or security veto is touched, and the author neither builds nor merges.

**Ground 2 (principle):** not refuted. Nothing ships a silent wrong result. The cost of a too-small scale is a wasted slot, not a false grade.

**Ground 4 (veto or RFC):** not refuted. No core change and no open veto.

**Ground 5 (revert):** not refuted, but the revert is incomplete. It reverts items 1–2 only.
- Items 3–5 (the size rule, the text wording, the record) have no revert line.
- They are small and revertible by restoring the text, so this is not a refutation. The revision should add one line.

**Ground 6 (one recommendation):** it is one recommendation. The unresolved conflict between the "must" bar and the "decides" measurement is covered under (a).

**Leak check (ADR-0008 decision 2):**
- no hidden slot's name, text, method or per-task result appears in the amendment or the LOG row;
- the PR names only the public `nandkv`, its public review and its public gate record.
- Clean.

**Cost:** not stated. It is two cold solves plus an Onuri port, and the possible second re-gate in (a) is not costed. Minor, and not a ground.

**CI at the time of judging:** five jobs pass, and `test` and `selfhost-thumb2` are still running. The PR changes only documentation.

## Cure

The revision should answer both parts of the ground:

1. **Move the decisive measurement ahead of the re-gate.** Before the re-gate, port the Opus gate program's search (or an equivalent search-style middle form) to Onuri and measure its steps on the candidate case set.
   - The scale is fixed when that port is at most 1.6·10^8 steps for the whole grade, and design G and design O pass the 192-word rule.
   - Keep the Python bar only as a screen, and state that the Onuri measurement wins any disagreement.
   - State what happens if a later measurement in authoring breaks the bar. Either the scale shrinks and the slot is re-gated once more, outside the redesign count, or the program goes on the bias list under decision 5. Pick one.
2. **Define the Haiku-failed family by checkable parameters taken from cases 25 and 33,** not from the solver's self-report. That is `P` ≤ 4, `M` ≤ `S` + 1, and at least one SNAP whose snapshot is live while cleaning runs, or a sharper predicate the designer shows separates the 2 failures from the 20 passes.
   - Require the admitted set to hold at least a stated number of such cases, and record each case's membership.
   - Correct the "`W` = 1" description in `gate-2.md` (item 5).
3. **Say what happens if the family cannot be kept under both rules.** For example: the 192-word rule yields to a stated smaller headroom for those cases only, or the slot returns to the decision agent before the re-gate.
4. **If the re-gate's Haiku passes after a scale cut,** state whether that counts as amendment 1's "Haiku passes" (no second redesign, mini guard, possible fifth ceiling). The alternative is to give the slot its second redesign back, because the draft at the gated scale did separate. Pick one, with the reason.
5. Add a revert line for items 3–5, and the re-gate's cost.

## Routing

The decision agent revises the amendment once, answering ground 3, and a fresh judge re-checks it. #266 does not merge until the re-check does not refute it.
