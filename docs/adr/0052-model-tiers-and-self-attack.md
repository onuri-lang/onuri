# ADR-0052: Model tiers for mechanical work, and self-attack before a pull request

- **Status:** Accepted on merge (takes effect when ADR-0044 is on `main`)
- **Date:** 2026-12-07
- **Decided by:**
  - Lumina, on 2026-12-07, on reducing token use without lowering quality: "알아 결정해봐 저거들도" ("you decide those too"), as relayed by the coordinator.
  - The coordinator proposed both decisions. The decision agent (for Lumina) confirms them with the amendments marked **(amended)**, under ADR-0044 decision 2.
- **Harness (CONSTITUTION 7.6):** `onuri-lang/harness` `agents/PRACTICE.md`. This ADR is the ADR that change needs.
- **Amends:** ADR-0010 decision 4 and ADR-0025 decision 6 (which model a worker runs on)

## Context

- Every agent runs on the top model today, including work with no judgment in it.
- On 2026-12-07, #186 and #182 each failed adversarial review twice. Each failed round cost a fix agent and a re-review, several hundred thousand tokens (coordinator's figure; no per-agent record exists yet, which decision 1 changes).
- ADR-0007 principle 5: work inside the Max subscription needs no approval. The limit is the weekly usage (ADR-0010 §6, "Usage"), so tokens spent on redone rounds are progress not made.

## Decision

### 1. Model tiers

**Mechanical work runs on a smaller model** (Sonnet):
- rebases, and merge conflicts with no semantic change;
- reading CI logs and reporting pass lines;
- status pages and README tables written from existing records;
- worktree and disk cleanup;
- filing follow-up issues from a finished review report;
- retargeting pull requests.

**Everything that needs judgment stays on the top model:** design, core implementation, adversarial reviews, fix rounds after a review, the decision agent, the coordinator.

**A mechanical agent that meets a semantic question stops and hands back.** It does not decide. Examples: a conflict that changes behaviour; a failing test it would have to interpret.

**(amended) Three limits**, because the smaller model is also the one judging whether a question is semantic:
1. **Conflicts by file class.** A mechanical agent resolves a conflict itself only in documents, in lists that both sides appended to (`expect.txt`, tables, changelogs) and in lock files. A conflict inside source code of the compiler, the interpreter, a backend, a checker or a test's logic is handed back, whatever it looks like.
2. **Same tests, same results.** After a mechanical rebase the test results must equal those of the branch before it. A difference is handed back, not explained.
3. **Evidence is quoted, not summarised.** A pass line that makes a criterion "met", or a figure that enters a record, is copied verbatim with its run id or commit, so that a reader can check it. A mechanical agent never writes "met" for a criterion that was not met before; it reports the lines, and the status page's author on the top model decides.

Mechanical agents never touch CI configuration, `CODEOWNERS`, security settings or the constitution (CONSTITUTION 7.4).

**Measure.** For one week the loop log records the model and the token count of each agent. The tier is reverted for any class of task in which a smaller-model result had to be redone. **(amended)** A smaller-model result that caused a wrong record or a defect on `main` reverts that class at once, without waiting for the week.

To revert: run everything on the top model again.

### 2. Self-attack before submit

**An author runs the reviewer's cheap attacks before opening a pull request, and reports the results in its body:**
- **(a) Teeth.** Every new rule or check is switched off once, and a test or a fuzzer must fail. A rule that nothing notices is reported as untested.
- **(b) Mutants.** One- and two-edit mutants of the shapes the change accepts or generates, where a mutation tool exists.
- **(c) Sentences.** For every sentence added to an RFC or an ADR, a test that would fail if the sentence were false; otherwise the sentence is marked as unchecked.
- **(d) Parity.** The claim "no existing program is newly rejected" or "no recorded number changes" is backed by the diff of the expect files and by the parity run.

**Reviews after the first round are scoped** to the diff since the reviewed head.

**A small fix may be verified by the coordinator** from the diff and green CI in place of a full re-review: under about 100 changed lines outside tests, and no new rule. The fact is recorded on the tracking issue.

**(amended) Where the small-fix path does not apply.** Safety comes before tokens (ADR-0044 decision 2 rule 3):
1. **A fix that answers a blocking soundness or security finding** is always re-reviewed by an independent reviewer, scoped to the diff. So is any fix that changes what a checker, the verifier, the borrow check or a backend's guard accepts. The holes of #186's rounds were of exactly this kind, and each was a few lines.
2. **The verifier of a small fix did not write it.** The coordinator verifies only fixes it did not author or dictate (CONSTITUTION 7.1).
3. **Scoped reviews do not count toward a criterion that asks for whole reviews.** Criterion 3c's "two independent adversarial reviews in a row" and an RFC's adversarial pass are on the whole text or the whole implementation.
4. **A self-attack report is a claim like any other.** The reviewer reruns at least one item of (a) and one of (d). A report that does not reproduce sends the pull request back and counts as a failed round.

To revert: drop the checklist, and return to a full re-review each round.

### 3. Practice (already applied by the coordinator; recorded, not decided)

- The loop's fallback timers are one hour: agent notifications are the wake signal.
- Agents are told not to stop while they wait for their own background tests.

To revert: the coordinator's own settings; no ADR needed.

## Consequences

- The harness gets `agents/PRACTICE.md` with decisions 1–3.
- Worker counts of ADR-0010 decision 4 and ADR-0025 decision 6 are unchanged; only the model of mechanical tasks changes.
- Measurements owed: the week's loop log (model and tokens per agent); the count of redone smaller-model results by task class; the count of review rounds per pull request before and after decision 2.

Dissent: none recorded. The amendments narrow the coordinator's proposal in two places (conflicts in source code; fixes to soundness findings). The coordinator can ask for either to be lifted with a week's record that shows it safe.

## To revert

Each decision as noted. All of it: mark this ADR superseded and delete `agents/PRACTICE.md` from the harness.
