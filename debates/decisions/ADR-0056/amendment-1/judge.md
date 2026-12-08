verdict: refuted
ground: 3
model: claude-opus-5-5
prompt: onuri-lang/harness agents/judge/AGENT.md@0526682
ADR: ADR-0056 amendment 1@99e6f24
security: none
re-check of: none

# Judge: ADR-0056 amendment 1 (gate results, redesign direction, cheaper mini guard)

Sources: `docs/adr/0056-shape-b-contract-graded-tasks.md@99e6f24` (the amendment) and `@06d6919`
(as merged), `docs/decisions/LOG.md@99e6f24`, `debates/decisions/ADR-0056/judge.md@06d6919` and
`judge2.md@06d6919`; on `main` at `06d6919`: ADR-0008 (decision 2), ADR-0010, ADR-0053, ADR-0054,
ADR-0055 (decision 2 item 3), `bench/stage2/sandbox.py`, `interp/src/bench.rs`; onuri #262
(`bench/shape-b-design`, `gate/gaterun.py`, `gate/build_gate.py`); harness #25
(`shape-b-design@36a233d`).

**The gate record is cited nowhere.** I found it on the coordinator's machine, outside both
repositories: the four solver directories, the private bundles and the four subagent transcripts.
What I checked there:
- **Regrade.** I ran each final bundle against each solution. All four pass every case, with the visible-grade rounds the amendment states for the public draft
  [per-draft rounds of the hidden draft redacted by the coordinator, ADR-0008].
- **Models and times.** The transcripts show the Opus and Haiku model ids. Their start and end
  timestamps match the amendment [per-solve times redacted by the coordinator, ADR-0008].
- **Outside reads.** None of the Haiku solvers' tool calls touch a path outside its own directory.
  I found no read of the bundle, the checker, a repository or `~`.

So the record's figures hold. But the ADR must cite a durable record (cure 5).

## Ground 3: unsupported (two counts)

### Count 1. The cheaper mini guard's "too easy" feeds the stop rule, and its basis is not shown to be the mini guard's

Item 3 says that "such a draft's mini guard only confirms 'too easy'". That is the reason the
amendment gives for grading it with the Python prototype checker. The reasoning runs the wrong way.
- **What the verdict does.** Under decision 4 and amendment item 4, this verdict is the fifth
  ceiling. Two of them end task-shape attempts and open a 4b revision.
- **Which error matters.** A false "too easy" comes only from the checker **accepting** wrong
  outputs. That is the side the cheaper checks guard least.
- **The safe side costs little.** A checker that wrongly rejects gives "not too easy", and then
  full authoring follows. So the cheaper checks are fine on that side. They are not enough on the
  side that leads to a stop.

**(i) The evidence is common-mode with the gate.** The gate's Haiku pass, the 3 mistakes, the fuzz
and the cheaper mini guard all rest on one author's reading of the text:
- that author wrote the prototype checker, the brute force and the Python reference;
- that author also chose the mistakes and the fuzz's corruptions.

If that reading is laxer than the text, everything agrees and every check passes:
- the brute force enumerates the same lax relation;
- the fuzz finds 0 divergences;
- the mistakes, chosen by the same author, still fail;
- every Haiku attempt whose output violates the text but meets the lax reading passes.

Full authoring has two independent readers of the text that this path drops: the independent
review, and four references written by fresh agents from the text alone (decision 2 item 3). The
"too easy" would then come from one checker whose agreement with the text no independent reader
ever checked. The gate's own Haiku pass already came from that checker, so the mini guard would
not even be independent of the gate it confirms.

**(ii) The instrument is not stated, and the existing grader cannot be it.**
- **The benchmark's mini guard** (ADR-0055 decision 2 item 3, as run on 2026-12-08) works like this:
  - `claude -p --model haiku` runs in the bubblewrap sandbox;
  - the frozen `interp` grader binary grades it under ADR-0054's limits, with flags and failure
    kinds.
- **That grader only compares bytes.** `bench::Task` has `expected` and no `check`
  (`interp/src/bench.rs@06d6919`, line 215). The grader mode is not built.
- **So a mini guard graded by a Python checker runs some other path,** and the amendment does not
  say which. The gate's runner, `gaterun.py`, is the only one that exists. Its only limit is a
  10 s wall clock per case: it has no ADR-0054 CPU limit relative to a reference, no 2 GiB data
  limit, no flags and no saved per-case outputs.
- **Looser limits push toward "too easy".** A slow design that is not a middle form would pass
  under 10 s, though it fails the limits the run would use.
- **Decision 6 cannot apply.** It needs saved per-case outputs (rule 3) and one checker version
  with a regrade (rule 1). `gaterun.py` saves no output. So "decision 6's fault rules apply" is
  not something the named grader can do.

**(iii) Is ≥1,000-case fuzz plus 3 mistakes enough?**
- **Against coding slips: yes.** The two existing prototypes already exceed it by an order of
  magnitude (onuri #262: 23,628 inputs, 0 divergences; the hidden draft's fuzz is in the harness [size redacted by the coordinator, ADR-0008]).
  The 1,000 floor is low next to decision 2's 10,000, but on these drafts it is not the weak point.
- **Against a misreading of the text: no.** That is the error count (i) names, and the fuzz cannot
  see it.
- **Against large inputs: no.** The fuzz covers only small inputs, and the Haiku attempts are
  graded on full-size cases. Judge2 noted the same gap.

**Counterexample (trace).**
1. A slot's redesign is drafted. Its prototype checker omits one cross-command obligation that the
   text states, because the author reads it as implied.
2. The brute force, by the same author, omits it too. The fuzz shows 0 divergences. The 3 mistakes
   are about other obligations and still fail.
3. The gate's Haiku passes: its output violates that obligation, and the checker accepts it.
4. Under item 2 there is no second redesign. The cheaper mini guard runs and passes 5 of 6, the
   same way.
5. The other slot does the same. Decision 4 fires: no more shapes, and a 4b revision starts.
6. No reader of the text other than the design agent was ever involved. A reference by a fresh
   agent, or a review, would have kept that obligation and shown the checker accepting outputs
   that break it.

### Count 2. "No hidden name or figure is stated here" does not hold (ADR-0008 decision 2)

ADR-0008 decision 2 says: "Nothing about their content goes into this repository: no names,
texts, cases or solutions, and no per-task results."
- **The method.** "What this says, about the drafts" names the hidden draft's method, the
  technique its solution rests on. That is content.
- **The results.** "The gate's record" gives the hidden draft's per-task results: the pass, the
  rounds and the time for each model.
- **The amendment's own claim.** The amendment says no hidden figure is stated, so its claim is
  contradicted by its own text.
- **The cost of the leak.** The draft is rejected and will not run, so the leak costs little.
  But by ADR-0008's retiring rule, the hidden slot's redesign must not reuse that draft or its
  method. The public line breaks the leak rule that decision 2 and the first two judges held to.

I do not repeat the method here.

**A smaller error in the same place.** The LOG line says "both solved first-grade by Opus and
Haiku". Opus used 2 grade runs on `lower`, as the ADR itself says, and as the bundle state shows.

## Grounds tried that did not hold, and the other attacks

### (b) Skipping the second redesign: does not refute

- **Decision 2 sets a ceiling, not a duty.** It says "at most two redesigns", after which "the
  slot comes to the decision agent". Using fewer is inside the decision agent's choice.
- **The skip cannot fire the stop rule alone.** Only the mini guard's "too easy" counts. A slot
  that stops after one redesign goes to the mini guard, as decision 2 already ordered for a slot
  rejected only by (b).
- **What is lost** is one more design attempt before that mini guard.
- **The reason holds only if the two drafts really went in different directions** (see (d)). If
  the redesign quietly returns to "one insight into a known method", the slot has seen one
  direction twice, and the skip cuts the shape short. Cure 3 makes that checkable.
- **A gap in the amendment.** It does not say what happens when the redesign is rejected by (a),
  as too hard. Item 1's "this is the first" implies the second redesign is still available. The
  amendment should say so.

### (c) The scaffold claim: overstated, not load-bearing

- **What is true.** Both runs use the same model id (`claude-haiku-5-5` in the transcripts). Both
  run on Claude Code with tools and at most 5 visible grades. Neither caps thinking.
- **What differs.**
  - **The prompt.** The gate's prompt adds coaching that the benchmark's prompt does not give:
    "work as you would on a hard programming task: think, write tests of your own, then grade".
  - **The runner.** The gate is a Claude Code subagent with no stated turn cap. The benchmark runs
    `claude -p` with 200 turns, in a sandbox.
  - **The limits.** The gate has 10 s of wall clock per case. The benchmark has ADR-0054's CPU and
    data limits.
- **"A fair forecast, neither clearly stronger nor weaker" is not shown.** The amendment itself says
  the difference "is not measured", and no shape has been through both instruments. If anything,
  the coaching and the looser limits make the gate the stronger of the two.
- **Why this does not refute.** A gate that is too strong rejects drafts that the mini guard would
  not call too easy. That wastes redesigns, but it never fires the stop rule, because the mini
  guard still decides. Cure 4 is a wording fix.

### (d) "New direction": aspirational as written

- **What the amendment requires** is a "long contract with many interacting obligations and no
  single known method", together with a note from the design agent on why.
- **Who checks it:** only the author.
- **What already exists to check it.** The gate already asks each solver for its approach in a few
  sentences, and the Opus solver for any cue it names. Those reports are an outside check that
  costs nothing more. A solver that names a single textbook method or reduction as its whole
  approach has found a single known solution.
- Cure 3.

### (e) Leak, revert, cost

- **Leak.** Count 2. The rest names only `lower` (public, #262) and a harness PR number, which is
  not content.
- **Revert.** "Restore decision 2 as written … Drop the direction rule" restores the earlier state
  for items 1–3. Item 4 changes nothing. One gap: if a cheaper mini guard has already given "too
  easy" before a revert, the note should say that verdict is set aside and the draft gets full
  authoring and the full mini guard. Not a refutation on its own (cure 6).
- **Cost.** Not stated. It is plausible within the Max plan:
  - a redesign is one Opus design run and four cold solves;
  - the cheaper mini guard is about USD 0.1–0.4;
  - cure 1's checks add one fresh-agent run and a review per slot, still far below four-language
    authoring.

### Grounds 1, 2, 4, 5, 6

- **1 (scope).** No human-only step is treated as done. No constitution article is touched. The
  author approves nothing of its own.
- **2 (principles).** A false "too easy" is not a shipped wrong result. It is the count-1 risk to a
  stop decision, so it is handled under ground 3.
- **4 (veto or RFC).** No veto or RFC is involved. This is benchmark procedure.
- **5 (revert).** Usable; see (e).
- **6 (one recommendation).** One plan, with fixed conditions.

## Cure (for the revision)

1. **The cheaper mini guard may stay, but a "too easy" from it counts toward decision 4 only after a
   confirmation independent of the design agent.** Both of these are required:
   - **An independent checker.** A fresh agent writes a second checker from the text alone, without
     seeing the prototype checker, the brute force or the design notes. It regrades the saved
     outputs of every attempt the mini guard counted as passing. Any disagreement goes to a review
     against the text before the verdict counts.
   - **A brute-force regrade.** The brute force regrades those saved outputs on every case small
     enough for it.

   A "too easy" that survives both counts. If it does not survive, the verdict is the regraded one.
   Neither check is needed for "not too easy", which already leads to full authoring.
2. **Name the instrument.** The cheaper mini guard is ADR-0055's mini guard in every other respect:
   - `claude -p --model haiku` in the benchmark sandbox, with 5 rounds and 200 turns;
   - the benchmark's prompt and notes;
   - ADR-0054's Python limits, from the Python reference by amendment 6's rule;
   - flags;
   - every case's output saved, so that decision 6's rules 1 and 3 can be met.

   State how the sandbox's `grade` runs the Python checker while keeping it unreadable from the
   agent view. A hidden slot's checker and outputs stay in the harness. If no such path is
   built, use the full mini guard.
3. **Make the direction checkable.** A redesign counts as a "changed direction" for item 2 only if
   neither gate solver's approach report names a single textbook method or reduction as its whole
   approach. The decision agent records this from the reports, without the design agent. If the
   redesign fails this test, item 2's skip does not apply, and the second redesign is used.
   Also state that a redesign rejected by (a) keeps the second redesign.
4. **The scaffold.** Replace "a fair forecast, neither clearly stronger nor weaker" with what is
   known:
   - the same model and tools, with at most 5 grades;
   - the gate's prompt coaches self-testing, and its limits are looser;
   - its strength against the benchmark's agent is not calibrated.

   Give the gate's Haiku the benchmark's prompt words from the next gate on.
5. **Leak and record.**
   - Remove the hidden draft's method and its per-task figures from the amendment. Say only that
     both drafts passed for both models, with details in the harness.
   - Commit the gate record (directories' grades, scaffold, transcripts' outside-read search) to
     the harness and cite it as `document-id@commit`.
   - Record that the hidden slot's redesign must not reuse the rejected draft or its method.
   - Correct the LOG line: Opus needed 2 grade runs on `lower`.
6. **Revert note.** Add that a cheaper mini guard's verdict given before a revert is set aside, and
   the draft goes through full authoring and the full mini guard.

## Routing

Refuted on ground 3 (count 1: the basis of a stop-rule verdict; count 2: the leak contradicts the
amendment's own claim and ADR-0008 decision 2). No security concern. The decision agent revises
once, and a fresh judge re-checks. #263 does not merge before that re-check passes.

The redesigns (item 1) and the gate do not depend on the refuted parts. The coordinator may start
the redesign drafts meanwhile, provided the hidden slot's draft does not reuse the rejected one.

CI at review time on #263: all seven checks (`test`, `native-x64`, `qemu-thumb`, `a64-native`,
`wasm-node`, `selfhost-thumb2`, `gpu-lavapipe`) were still in progress. The PR is docs only.
