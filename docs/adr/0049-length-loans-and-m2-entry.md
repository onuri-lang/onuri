# ADR-0049: RFC-0013 §5.9 length loans: no static rule in v0; the entry conditions of stage 4 (M2)

- **Status:** Accepted on merge (takes effect when ADR-0044 is on `main`). The amendment of RFC-0013 it calls for needs its own adversarial pass (below).
- **Date:** 2026-12-07
- **Decided by:** the decision agent (for Lumina), under CONSTITUTION 6.7 and ADR-0044 decision 2, rules 3–5. It confirms, with four amendments, "option C", which the coordinator chose after an idea round.
- **Applies to:** issue #174; PR #186 and its ADR-0036; issues #200 and #201; RFC-0013 §5.9, §6.2, §6.3, §7.2, §12; ADR-0032 Consequences; ADR-0035
- **Sources:** `rfcs/0013-borrow-check.md@e9e67d4` §5.9, §7.2, §12; PR #186's body (read 2026-12-07); issues #174, #200, #201 (read 2026-12-07). **Not available to this ADR:** the text of #186's second review, and the record of the coordinator's idea round. Neither is in the repository, on the pull request or on the issues. What this ADR says about them comes from the coordinator's brief and from #200 and #201, which quote the second review's findings.

## Context

- **§5.9 as accepted** gives an integer loaded from memory and used as a bound a "length loan", and makes a write of that path while the loan is live an error.
- **#174:** read literally, that rejects the generator's own `pop` and `truncate`, which lower the length and then move out the slot at the old length (#71's fix; §7.2 rule 2). So §5.9 needed a reading before it could be built, and M2 leans on it (§6.2, the Fixed-type row of §6.3, O6's elided checks).
- **#186 (ADR-0036)** built a reading as a static rule. Its first review found two holes accepted by both checkers that fault at run time (H1, H2) and four smaller findings; the fix added dominance walks, slot tracking and per-field summaries. Its own summary: "It changes the memory-model rule of an accepted RFC … made by an agent ADR, not by the RFC process." Its second review failed it again (coordinator's brief), and produced #200 and #201.
- **§7.2 rule 2 already says where the property lives:** that generated `clear` and `truncate` hold nothing across a destructor "stays a property of the generator, as in stage 1, pinned by #121's must-run tests … and by the physical poisoning of 11.4".
- **Option C** (coordinator's brief): generators stay trusted as §7.2 rule 2 says; the evidence is an exhaustive small-scope validation of the generated collection methods against a reference model, plus the mutation tool of #186; the static rule of #186 is withdrawn.

**The observation that decides it.** A length that justifies an unchecked access exists only in code the compiler writes: the generated collection methods, and the lowering of views and index expressions. A safe source program cannot hold one: `let n = v.len(); v.pop(); v[n - 1]` is checked against the length read again at the access, and traps (#186's own control programs). So §5.9 never guarded user code against itself. It guarded user code against a wrong generator or a wrong lowering. That is a finite set of compiler-written functions, and the way to show a finite set of functions correct is to test them exhaustively against a model, not to add a general rule to every program's check. #186's six unsafe source programs are all rejected by the old checker as well, and by the view pointer's own loan (§5.2), whatever integers exist.

That observation is this ADR's load-bearing claim. Entry condition 2 below is the test that fails if it is false.

## Decision

### 1. No static length-loan rule in v0; #186 is withdrawn

- RFC-0013 §5.9's static rule is not implemented in v0. PR #186 is closed without merging, and ADR-0036 is withdrawn (ADR-0048).
- Kept from #186, each landing as its own pull request: the mutation mode `oir-fuzz-borrow mutate`; the rule `generated_writes_shared` (#200); the twelve programs of `tests/adversarial/length_loans` with their verdicts; the pre-#71 `truncate` and the edited `swap` as must-reject IR tests of the validation below.
- The coordinator closes #186 only after the kept parts are in their own pull requests; until then #186 stays open as their source.

Why, in ADR-0044's order:
- **Safety first.** The static rule failed two adversarial reviews, each time by accepting programs that fault. A rule that complex, wrong in ways two reviews keep finding, is worse than no rule plus a direct test of the finite thing it protects. Nothing unsafe is accepted today without it: in M1 the old checker decides.
- **The smallest design that meets the criterion.** Criterion 3c needs views into `Vec` and `Map` to compile again with no accepted use after free. It does not need lengths tracked as loans.
- **Agents write it correctly.** A rule that fires only on compiler-written code gives a source author nothing to act on.

Cost: O6 loses its justification (decision 3), and the generators carry a proof obligation that only tests discharge (decision 2).

To revert: reopen #186 from its branch; the static rule then needs an RFC amendment and a clean adversarial pass before M2 may rest on it.

### 2. The generators and the lowering are validated, exhaustively at small scope

Before M2, on `main`:

- **A reference model** of each std collection (`Vec`, `FixedVec`, `Map`, `FixedMap`, `FixedString`, `Ring`): plain Rust in the test crate, written from the RFC-0007 text by an agent who has not read the generators.
- **Every sequence** of up to 4 method calls on collections of up to 3 elements, for each generated method, with three element kinds: plain data; a resource whose destructor touches no global; a resource whose destructor reads, pops, pushes, clears or truncates the very collection that is dropping it (§7.2), for a local owner and for a whole-global owner.
- **Compared with the model:** results, the final contents, and the exact multiset of drops. Each resource value is dropped exactly once (this is #201 item 1, done in the test instead of in the tracker). Each run is also clean under the debug checks and the loan tracker.
- **Teeth.** The mutation mode runs over every generated method with all its mutation kinds. A mutant that changes behaviour and is not killed by the validation is a failure of the validation. The pre-#71 `truncate` and #186's `swap` mutants are in the must-kill set by name.
- **Required: 0 mismatches, 0 unkilled behaviour-changing mutants.** The scope (4 calls, 3 elements) may be raised freely. Lowering it needs a `decision-needed` request with the run time that forces it.

To revert: a new ADR with another scope or another form of evidence.

### 3. No elided bounds check rests on a length that may have changed

Until a static rule exists, lowering elides a bounds check (O6) only where the length was loaded in the same block after the last call, store or other write that could change it; in every other place the check stays. The cost is measured: the code size and the run time of the oracle corpora and the Thumb-2 encoder with and without the restriction, recorded in the pull request. An issue is opened to win it back.

To revert: lift the restriction by the same RFC amendment that brings a static rule back.

### 4. RFC-0013 is amended by its process

§5.9, §6.2's sentence on lengths, the Fixed-type row of §6.3 and O6 are rewritten to say what decisions 1–3 say, and §7.2 rule 2 names decision 2's validation as its evidence. This is a core change (CONSTITUTION 6.2): the amended text gets an adversarial pass with no blocking finding before M2. The pass attacks the claim in Context: it tries to write a safe source program that M2 would accept and that reads or writes through a stale length.

### 5. The entry conditions of stage 4 (M2), restated

All required before the pull request that lifts RFC-0007 §11 merges:

1. **Decision 2's validation** on `main` and in CI, with its numbers.
2. **The claim test.** With no length rule, the IR check alone (the old checker off, as §11's test mode does) rejects the six unsafe programs of `tests/adversarial/length_loans` and the two `Fixed`-type forms of §6.3, by the rules it has. If it accepts one, the claim in Context is false and this ADR comes back to the decision agent.
3. **`generated_writes_shared`** (#200) on `main` as its own change, with its converse: a generated `&mut self` body that frees or reallocates more than its summary says.
4. **#201 items 2 and 3** fixed in the tracker (an own-store shrink poisons the slots above it; `copy.bytes` from a dead slot is a read). Item 1 is covered by condition 1; fixing it in the tracker too is welcome.
5. **Decision 3** in the lowering, with its measurement.
6. **Decision 4's** amended text accepted.
7. From ADR-0032 Consequences, unchanged: the 30 programs of the #71 suite that did not lower have their IR verdicts; `ctl` and `w[g(&mut w)]` are rejected under O2; no error in a generated function.
8. The dynamic tracker (#175) on `main`: met by #182.

Not entry conditions of M2, and required before M3: `#[no_reentry]` on externs and the four-part diagnostics with golden files (#176); the RFC amendment for ADR-0029's rule (ADR-0048 decision 3); R3's two clean adversarial reviews in a row (criterion 3c).

To revert: a new ADR with another list.

## Consequences

- #174 is closed by this ADR's implementation, not by #186. #200 stays open until condition 3; #201 until condition 4.
- The work is test work and three small changes. It replaces a third fix round and a third full review of #186.
- Measurements owed: condition 1's counts (sequences run, mutants killed); decision 3's size and time.

Dissent: the author of #186 chose the opposite route and recorded why it rejected changing the generators (ADR-0036 decision 1, as the reader agent reports it). This ADR does not change the generators either; it tests them. Whether the second review of #186 would have passed after one more fix is not known; this ADR judges that the direct test is safer than finding out.

## To revert

Mark this ADR superseded; #174 is open again as written, M2 waits on a reading of §5.9, and #186's branch is the starting point.
