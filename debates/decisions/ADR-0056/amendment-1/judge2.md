verdict: refuted
ground: 3
model: claude-opus-5-5
prompt: onuri-lang/harness agents/judge/AGENT.md@0526682
ADR: ADR-0056 amendment 1@7f8d088
security: the cheap mini guard needs a new grading path (a Python checker inside the grading view, hidden from the agent view and from the submission's case processes, with ADR-0054 limits, flags and saved outputs); nobody is named to build it and the 6.6 reviewer is not named to see it before first use
re-check of: debates/decisions/ADR-0056/amendment-1/judge.md@7f8d088

# Judge (re-check): ADR-0056 amendment 1, revised (PR #264)

Sources: `docs/adr/0056-shape-b-contract-graded-tasks.md@7f8d088` (amendment 1),
`docs/decisions/LOG.md@7f8d088`, `debates/decisions/ADR-0056/amendment-1/judge.md@7f8d088`; on
`main` at `06d6919`: ADR-0008 (decision 2, "Retiring a task"), ADR-0010, ADR-0053, ADR-0054,
ADR-0055 (decision 2 item 3), ADR-0056 with `judge.md` and `judge2.md`, `CONSTITUTION.md` (5.4,
6.6, 6.7), `bench/stage2/sandbox.py`, `bench/stage2/guard.py`, `interp/src/bench.rs`; onuri #262
(`bench/shape-b-design@9388206`), #263 (closed), #252; harness #25 (`shape-b-design@36a233d`,
the only commit of that PR). PR #264's body, comments (none), reviews (none) and its one commit
`7f8d088` were read. Nothing below names or describes a hidden task.

## Does the revision answer the first refutation?

| First judge's cure | Adopted? |
|---|---|
| 1. Independent confirmation of a cheap "too easy" (second checker from the text alone, brute-force regrade) | **In letter.** The two checks are required. But the second checker is never tested, the reviewer of a disagreement is not named, and the outcome of the review is not stated. See count 1. |
| 2. Name the instrument | **Named, as a requirement.** ADR-0055's mini guard "in every other respect", with a fallback to the full mini guard if the checker cannot be kept unreadable. It is not built, and nobody is named to build it (security line). |
| 3. A checkable new direction; a too-hard rejection keeps the second redesign | **Yes.** The solvers' approach reports decide it. Who reads them is not stated (the cure said the decision agent, without the design agent). |
| 4. The scaffold claim | **Yes.** "Their relative strength is not measured"; the gate's Haiku gets the benchmark prompt. |
| 5. Leak and record | **The ADR text: yes.** No hidden name, method or per-task result is in the amendment, the LOG line, the PR body or the commit message. **The gate record: no.** See count 2. **The carried-over `judge.md`: no.** See "Leak-fix check". The hidden redesign "must not reuse the rejected draft", but "or its method" was dropped. |
| LOG line | **Yes.** Opus needed 2 grade runs on `lower`. |
| 6. The revert sets aside earlier cheap verdicts | **Yes.** |

## Ground 3: unsupported (two counts)

### Count 1. The second checker is never shown to reject anything, so its agreement confirms nothing

The amendment's safety claim is: "its 'too easy' stands only when a second checker agrees". That
is what allows a cheap verdict to fire the stop rule (decision 4).

**What the second checker does.** It regrades "the saved outputs of every passing attempt".
- It sees only outputs the prototype checker accepted.
- On those outputs it can only agree, or reject one.
- So it can lower the count when it is **stricter** than the prototype. It can never show that it
  is **not lenient** itself.

**Nothing in the amendment tests it.** The prototype must accept a reference, reject 3 mistakes
and decision 2's corruptions, and pass a fuzz. The second checker has no such test. A second
checker that accepts every output, or that checks only part of the contract, agrees with every
passing attempt. Then the disagreement review never runs, and "too easy" counts.

**That failure is likely, not contrived.** The second checker is written from the text alone,
with nothing to test it against except the text's examples. Those examples hold only valid
outputs. The obligations that are easiest to leave out are the ones that are also hardest to see
in a short read: a cross-command consistency rule, or one term of a certificate's bound. Those
are the obligations shape B was designed to test (decision 1), and the first judge's trace
turned on one of them.

**Counterexample (trace).**
1. A gate-rejected draft goes to the cheap mini guard. The prototype checker omits one
   cross-command obligation the text states (the first judge's trace, steps 1–3).
2. Haiku's attempts pass 5 of 6 under it.
3. A fresh agent writes the second checker from the text. It checks the output format, the
   per-command statuses and the certificate's arithmetic, and it also leaves out the
   cross-command obligation, or it skips it after an exception it treats as "nothing to check".
   No test of the amendment can catch this: it is never run on a wrong output.
4. It accepts all 5 passing outputs. No disagreement, so no review.
5. The brute force regrades the small cases. It is the prototype author's, and it omits the same
   obligation (the first judge's count 1 (i)).
6. "Too easy" is confirmed. With the other slot alike, decision 4 fires.

**Two further gaps in the same check:**
- **Who reviews a disagreement** is not stated. If the design agent does, the one reading the
  check exists to escape decides exactly the cases where the two readings differ.
- **What the review decides** is not stated: whether a regraded failure replaces the pass, and
  what happens when the text supports both readings. An ambiguous text is excluded from a result
  under ADR-0008's Consequences. It should never count toward a stop.

**Is the second checker truly independent otherwise?** Mostly yes. A fresh agent from the text
alone shares neither the prototype nor the design notes. Two gaps remain:
- the amendment does not say it is written **before** it sees any attempt's output; and
- it does not say which model writes it.

Neither refutes on its own.

### Count 2. The gate record the amendment relies on is cited but does not exist

- **What the amendment says.** "Everything about the hidden slot (its draft, its gate results,
  the gate record) is in the harness (harness #25, where the coordinator commits the gate
  record)", and "The hidden slot's result is recorded in the harness".
- **What is there.** Harness #25 has one commit, `36a233d`: the hidden draft's design, text and
  prototypes. It has no gate record. Onuri #262 (`9388206`) has the gate's tools
  (`gaterun.py`, `build_gate.py`) and no record either.
- **What depends on it.** Decision 1 depends on both slots having been rejected because Haiku
  passed. The public slot's figures depend on it too (Opus in 2 grade runs, Haiku on its first).
  The first judge checked those figures on the coordinator's machine, outside both
  repositories, and asked for a durable record cited as `document-id@commit` (cure 5;
  CONSTITUTION 5.4). The revision points to a commit that has not been made.

I could not find the gate directories on this machine, so I did not re-verify the figures. I
rely on the first judge's regrade for their truth. The refutation is that the cited evidence
does not exist, not that the figures are wrong.

## Leak-fix check (ADR-0008 decision 2)

I read the hidden slot's record (harness #25) to know what must not appear. I compared it with
every changed file on `docs/adr-0056-gate-r2` against `origin/main`, with PR #264's body, its
(empty) comments and reviews, and the commit message of `7f8d088`.

- **The amendment, the LOG line, the PR body and the commit message: clean.** No hidden name,
  theme, method, scale or per-task result appears. The rejection of the hidden draft is implied,
  which the first judge's cure allowed.
- **The carried-over `judge.md`: not clean.**
  - Its "gate record" paragraph (lines 21–24 of the file) gives the visible-grade rounds and the
    solve times of all four cold solves. With the public draft's figures stated in the same
    amendment, the hidden draft's rounds and times follow from it. These are per-task results of a
    hidden draft.
  - Its count 1 (iii) (line 80) gives the hidden prototype's fuzz size, attributed to harness #25.
  - It does **not** name the method or the draft.

  These lines are already public on the pushed branch. They must not reach `main`. The
  coordinator removes the figures from `judge.md` with a one-line redaction note before merge.
  This judge may not edit that file. I do not repeat the figures here.
- **Closed #263.** Its branch is deleted, but GitHub keeps the PR's diff public, so the hidden
  draft's method stays public. ADR-0008's retiring rule therefore covers the method as well as
  the draft. The amendment should say "must not reuse the rejected draft **or its method**". The
  first judge's cure said so, and stating it names nothing.

## Grounds tried that did not hold, and the other attacks

### Does the instrument exist, or is it a build task?

**A build task.**
- **The existing mini guard** works like this:
  - `guard.py --mini-guard` (#252) lays out attempts with `sandbox.py new --task T --grader BIN`;
  - the grading view runs the frozen grader binary;
  - `bench::Task` has `expected` and no `check` (`interp/src/bench.rs@06d6919`, line 215);
  - the grader does not save each case's output (ADR-0056 decision 6 rule 3 is part of the
    unbuilt grader-mode PR).
- **What the cheap path needs:** a grader that runs a Python checker after each case, inside the
  grading view, with ADR-0054's Python limits, flags and failure kinds, saving every case's
  output.
- **What is missing from the ADR:** who builds it. The decision agent does not build
  (CONSTITUTION 6.7). That is a gap of assignment, not a scope breach: nothing is treated as
  done.
- **It fails safe.** Without saved outputs, the second-checker regrade cannot run, so no cheap
  "too easy" can count. Without an unreadable checker, the full mini guard is used. Looser limits
  remain a risk only if the builder departs from "ADR-0054's Python limits", which the amendment
  requires.
- **Does it need 6.6 review?** Yes, by the same logic as #252 and decision 6. See the security
  line and the security section below.
- **A cost note, not a ground.** This build is close in kind to the grader-mode PR that full
  authoring needs anyway. The "cheap" path saves the four references and the Rust checker, not
  the grading path. The idea round should weigh that.

### Ground 1 (scope): does not hold

- No human-only step is treated as done.
- No constitution article is touched.
- The author built and approved nothing of its own.

### Ground 2 (principles): does not hold

A false "too easy" is a wrong stop decision, not a shipped wrong result or a security hole. It is
handled under ground 3.

### Ground 4 (veto or RFC): does not hold

No open veto. Benchmark procedure needs no RFC.

### Ground 5 (revert): does not hold

The revert restores decision 2, drops the direction rule, and sets aside any cheap verdict.
Following it restores the earlier state. The rule that the gate's Haiku gets the benchmark prompt
is not listed, but keeping it after a revert is harmless.

### Ground 6 (one recommendation): does not hold

One plan, with fixed conditions.

### The direction rule (cure 3)

- **Checkable:** yes. The test is whether either approach report names a single textbook method
  or reduction as the solution.
- **Unstated:** who applies it. The first judge's cure gave it to the decision agent, without the
  design agent.
- **Rejections:** a too-hard rejection keeps the second redesign.
- **Not a refutation.**

### The scaffold (cure 4)

The reworded text claims only what is known. Adopted.

## Cure (for the idea round)

This is the second refutation. Under the judge's routing, the decision agent runs an idea round
and takes the most revertible option the two refutations leave standing. These are the
conditions under which a cheap mini guard would stand:

1. **Test the second checker before its regrade counts:**
   - it is written before it sees any attempt's output, by a named model;
   - it must accept the Python reference's outputs;
   - it must reject every mistake output and every corrupted output in the prototype's authoring
     suite. Where it accepts one that the prototype rejects, the disagreement is reviewed;
   - it runs differentially against the prototype checker on the same ≥1,000-case fuzz set,
     with every divergence reviewed.
2. **Name the reviewer and the outcome:**
   - the reviewer is an agent that wrote neither checker, and sees the text and the disputed
     output only;
   - if the text decides against the output, the attempt is a failure;
   - if the text supports both readings, the task is ambiguous, and its verdict does not count
     toward the stop rule.
3. **Commit the gate record** for both slots, or a public one for `lower`, and cite it as
   `document-id@commit`.
4. **Name who builds the cheap grading path**, and require that the 6.6 security reviewer sees
   it before its first use.
5. **Name the reader of the approach reports** (the decision agent, without the design agent).
   Say that the hidden redesign must not reuse the rejected draft **or its method**.
6. **The simplest option that both refutations leave standing:** drop item 3 (the cheap mini
   guard) and keep decision 2 as written. A slot whose last draft Haiku passed is then authored
   in full and goes through the full mini guard. It adds nothing to build or to undo, and the
   grader mode it needs is needed anyway.

Items 1 (the redesigns), 2 and 4, and the rule that the gate's Haiku gets the benchmark prompt, are
not refuted. The coordinator may start the redesigns meanwhile.

## Security (in full)

**The concern.** The cheap mini guard runs the agent's Python program and then a Python checker
in the grading view.

**Today's isolation.**
- The grading view mounts a frozen grader binary.
- A native case runs under the `unshare` shim, which hides `/opt/grader`, `/sub` and `/opt/bin`
  from the program (`sandbox.py`, `CASE_SHIM`).

**What a Python checker adds.**
- **Files the case must not read.** The checker's file, and for a hidden slot the hidden
  cases, now live inside the grading view. A case process must not be able to read them. This
  is the same property the shim gives the grader binary today, and a new code path has to
  provide it again.
- **Checker integrity.** The checker must be held to decision 6's rules: bounded output first,
  no unchecked arithmetic, and a fault treated as a harness fault, never a pass.
- **Where the results go.** A hidden slot's outputs must stay in the harness only.

**No reproducer:** the path does not exist yet. The 6.6 security reviewer should see it before
its first use, as for #252 (host-net path) and the grader-mode PR (decision 6).

## Routing

- **Refuted on ground 3** (count 1: the confirmation's second checker is untested, with no
  reviewer or outcome rule; count 2: the cited gate record does not exist).
- **This is the second refutation.** The decision agent runs an idea round and takes the most
  revertible option standing. It does not go to Lumina.

**May #264 merge?** No.
- **The leak.** Before any merge, `judge.md`'s hidden figures must be redacted, whatever the
  idea round decides.
- **The amendment's text.** It must be the idea round's outcome, not this text.

**CI on #264 at review time:**
- `native-x64`, `qemu-thumb`, `a64-native`, `wasm-node`, `selfhost-thumb2` and `gpu-lavapipe`:
  success;
- `test`: in progress.

The PR is docs only.
