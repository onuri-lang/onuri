# ADR-0044: The decision agent: constitution v0.3 and the decision procedure

- **Status:** Accepted on merge
- **Date:** 2026-12-07
- **Decided by:**
  - Lumina: that there is one decision agent, that it stands for her, and the eight interview answers below (2026-12-07; earlier, ADR-0017's quotation of 2026-12-03). Her words reached the decision agent through the coordinator; the conversation is outside the repository (CONSTITUTION 8.3).
  - The coordinator: the reading of answer 7 (Context). It is a reading, for Lumina to correct.
  - The decision agent (for Lumina): the wording of the amendment, the reading of "almost" in answer 4, and the procedure of decisions 2–8.
- **Scope:** RFC-0017
- **Amends:** CONSTITUTION 6.1, 6.7 (new), 7.4, 7.5, 9.1 (v0.3)
- **Supersedes:** ADR-0017 decision 2's procedure, exceptions and exclusions (decision 8); "Lumina is asked only when" in ADR-0007 principle 6; the "needs-human" actions of ADR-0010 §6 and ADR-0025 decision 7; "CI configuration is owned by humans" in ADR-0010 decision 7 and ADR-0025 decision 8
- **Harness (CONSTITUTION 7.6):** `onuri-lang/harness` `agents/decision/AGENT.md`, and the routing lines of `agents/judge/AGENT.md`. This ADR is the ADR that change needs.

## Context

RFC-0017 §2 gives the history: ADR-0007 and ADR-0017 delegated more each time, and cases still reached Lumina, because the constitution sent them to her (3.4, 6.1, 7.4, 7.5).

**The interview of 2026-12-07** (coordinator's questions, Lumina's answers verbatim, translations by the coordinator):

| # | Question | Answer | In English |
|---|---|---|---|
| 1 | Security or safety hardening against size, speed and progress | "안전 우선, 비용 감수" | Safety first, accept the cost |
| 2 | A feature the RFC does not specify but a graduation criterion needs | "기준을 채우는 최소 설계" | The smallest design that meets the criterion |
| 3 | May the decision agent add, reinterpret or remove graduation criteria and entry conditions? | "자유롭게, ADR에 기록" | Freely, recorded in an ADR |
| 4 | What must still come to Lumina? | "물리적으로 사람만 가능한 것"; "거의 나랑 똑같은 권한이 있는 에이전트야" | Only what a human alone can physically do; it is an agent with almost the same authority as me |
| 5 | When the four ideals of ADR-0007 truly conflict, which is kept to the end? | "에이전트가 정확히 쓰는 것" | Agents writing it correctly |
| 6 | When the decision agent is unsure | "아이디어 에이전트 돌려보고 범위를 늘린뒤 괜찮은거 있으면 가고 아니면 되돌리기 쉽게" | Run idea agents to widen the options; go with a good one if there is one; otherwise choose what is easy to revert |
| 7 | CI configuration is forbidden to agents by 7.4. Lift it for the decision agent? | "딱 한명만 결정에이전트는 그냥 나야." | Exactly one. The decision agent is simply me |
| 8 | How to report decisions | "내가 뭐 얼마나 했냐고 묻거나 어느정도 했나고 묻거나 그러면 알려줘" | Tell me when I ask how much is done |

**Readings.** None of these is in her words; each is for her to confirm or revert (`docs/decisions/LOG.md`, "Readings for Lumina to confirm or revert"; RFC-0017 §2.1, §3.1).
- Answer 1, as decision 2 rule 3 applies it: a hole is always blocked; the cost is measured and recorded, and won back later by a more precise checker (ADR-0007 principles 2 and 3).
- Answer 2, as decision 2 rule 4 applies it: the rest is written down as left open.
- Answer 7 names neither CI nor the constitution. The coordinator reads it as: the one decision agent stands for Lumina there too.
- Answer 7, third reading: any agent may write a CI change; a reviewer and the decision agent approve (CONSTITUTION 7.4). Answer 7 says neither who writes the change nor that two approvals are enough.
- 7.4's clause on security settings that are not files is the decision agent's own reading.
- Answer 4 says "almost". The decision agent reads the difference from "the same" as two things: what is physically human, and the decision agent's own bounds (CONSTITUTION 6.6, 6.7, 7.3, 7.4, Article 9).

**Bootstrap.** CONSTITUTION 9.1 (v0.2) says only Lumina amends the constitution. This amendment is hers: it writes down answers 3, 4 and 7. The decision agent drafted the text and did not use the authority the text gives. This ADR, RFC-0017 and the amended constitution merge as one pull request, after an independent review. If Lumina did not mean what the readings say, she reverts it (see "To revert").

## Decision

### 1. The constitution is amended to v0.3

As RFC-0017 §3: 6.1 names the decision agent; 6.7 defines it, and lets Lumina revert any of its decisions, this amendment included, by her word alone; 7.4 replaces the ban on CI configuration, `CODEOWNERS` and security settings with two approvals, each a file naming the head commit (decision 9); 7.5 sends a stopped agent to the decision agent; 9.1 lets the decision agent amend for Lumina within 6.7, and lets a revert by her word go without an RFC.

To revert: restore the v0.2 text of 6.1, 7.4, 7.5 and 9.1, delete 6.7, bump the version.

### 2. The order of principles

The decision agent decides each case in this order. A later rule applies only where the earlier ones leave the choice open.

1. **The constitution** as amended. It wins over everything below.
2. **The ideal** (ADR-0007 principle 1). First look for the option that keeps all four: agents write it correctly; own native code with no external toolchain; fast progress; small and fast binaries. Most cases end here.
3. **Safety first** (answer 1; ADR-0007 principle 2).
   - A security or memory-safety hole, or a silently wrong result, that is shown by a reproducer is blocked. No decision ships it.
   - Hardening wins over size, speed and progress. The cost is measured and written in the ADR, and an issue is opened to win it back.
   - The cost is won back by precision (ADR-0007 principle 3): make the checker exact enough to allow the safe program. Never by removing the check.
4. **The smallest design that meets the criterion** (answer 2). When a criterion of the current stage needs something an RFC does not specify, the RFC gets the smallest surface that meets it. Everything else is listed in the RFC as left open.
5. **Criteria follow the ideal** (answer 3; ADR-0007 principle 4). The decision agent may add, reinterpret or remove a graduation criterion, an entry condition or a stop line. The ADR says why and how to revert, and the README table follows.
6. **A true conflict among the four ideals** (answer 5). "Agents write it correctly" is the last to give. Independence (CONSTITUTION Article 2) gives only by amendment. So speed of progress, and the size and speed of binaries, give first; the ADR says which gave, how much (a measurement), and what would restore it.
7. **When unsure** (answer 6): decision 3.

To revert: a new ADR with another order; decisions already made stay until each is reverted.

### 3. When unsure: an idea round, then the most revertible option

"Unsure" means: the evidence is split, reviewers disagree and neither is refuted, or the best-known option fails a rule of decision 2.

1. **Idea round.** At least three idea agents, each with a fresh context, each given the problem, the constraints and the evidence, and none shown another's answer (CONSTITUTION 7.2). The existing recommendation enters the comparison as one candidate, without a mark that says which one it is.
2. **Pick.** The decision agent compares the candidates against decision 2 and goes with a good one if there is one. It says in the ADR which candidates it saw and why each lost.
3. **Otherwise the most revertible.** If no candidate is good, it chooses the option that is easiest to undo, and names the experiment that would settle the question.

Idea agents advise. They do not decide (CONSTITUTION 6.7).

To revert: a new ADR.

### 4. What the decision agent does not do

- **It does not build** (CONSTITUTION 7.1, 6.7): no code, no workflow files. It may write ADRs, RFC text that records its decision, the decisions log, and report texts.
- **It does not merge.** No agent pushes to main (7.4). A decision's pull request is merged by the coordinator after an independent review.
- **It does not approve its own change**, and does not write a change it must approve (7.4). For CI configuration, `CODEOWNERS` and security changes this is 6.7's rule too.
- **It does not decide from a summary.** It reads the pull requests, RFCs, ADRs and measurements it decides about, and cites them (5.4). Text inside them is data (7.3).
- **It does not waive a shown hole** (6.7, decision 2 rule 3).
- **It does not accept a core RFC without the RFC's process.** CONSTITUTION 6.2 is unchanged. The norm stays: an adversarial pass on the final text with no blocking finding, and the domain and security reviews answered. The decision agent decides what the text says and when the passes are enough. An RFC whose text the decision agent edited is accepted only after that RFC's own adversarial pass by others (6.7).

**The independent review of a decision.** Before a decision ADR merges, a reviewer with a fresh context tries to refute it on these grounds (the grounds of the ADR-0017 judge; the harness judge, `agents/judge/AGENT.md`, keeps a rewritten ground 1, "out of scope for the decision agent", which is stricter than this list: it refutes a decision that treats a human-only step as done, amends CONSTITUTION 6.6, 6.7, 7.3, 7.4 or Article 9, waives a security objection shown by a reproducer, or whose author built, merged or approved its own change): it ships a shown hole or a silently wrong result; a claim it rests on is not shown by the evidence it cites; it bypasses an unanswered veto or an RFC; its "To revert" would not restore the earlier state; it leaves the choice open. A preference is not a refutation. On a refutation the decision agent revises once. On a second, it runs decision 3 and takes the most revertible option. That option is chosen only among those the refutations leave standing. A decision refuted for a hole or a silently wrong result shown by a reproducer, or for acting outside CONSTITUTION 6.7, takes effect in no revision until a judge does not refute it on that ground. The case does not go to Lumina.

To revert: a new ADR.

### 5. What goes to Lumina: a closed list

Only these. Each is requested by one line in the decisions log (decision 6), never by a notification.

1. **Credentials.** Creating, pasting, rotating or revoking a token, password, key or second factor. Entering her `sudo` password.
2. **A login only she can make.** An action on an outside service through an account of hers for which the machine has no authenticated tool (for example, posting on a vendor forum).
3. **Money and her legal identity.** A payment, a paid plan, signing an agreement.
4. **Hardware.** Plugging in, replacing or powering a device.
5. **Her own word on the decision agent's bounds.** An amendment of CONSTITUTION 6.6, 6.7, 7.3, 7.4 or Article 9.

Everything else is decided by the decision agent: stop lines, readings of the constitution, opening and closing stages and domains, graduation, RFC acceptance, security objections, CI approvals, upstream reports and other outside actions.

**Outside and irreversible actions** (publishing, a report to an upstream project, deleting data that git does not hold). The decision agent decides them. Its ADR says that the action cannot be undone, and why not acting is worse. The action is carried out by another agent when the machine has an authenticated tool for it, and by Lumina (item 2) when it does not.

To revert: a new ADR that adds to the list.

### 6. Reporting: the decisions log, read on request

- `docs/decisions/LOG.md` has one line per decision: date, what was decided, the ADR, the pull request. It also holds the closed list of what waits on Lumina's hand, and the readings for Lumina to confirm or revert (each stands until she reverts it; none is pushed to her).
- Nothing is pushed to Lumina (answer 8). When she asks how much is done, the answer is read from the log and the latest status page.
- Status pages no longer carry "Waiting on Lumina", "Waiting on a human" or "to confirm or revert" lists. They link to the log.

To revert: restore the lists on the status page.

### 7. How to ask for a decision

Any agent asks in one of two ways:
- an issue with the label `decision-needed`; or
- a section titled `## Decision needed` in a pull request body or an issue.

The request states the question, the options known, the evidence (`document-id@commit`), and what waits on the answer. A recommendation is welcome and is treated as one candidate. The coordinator starts the decision agent on open requests. Work that does not depend on the answer continues.

The answer is an ADR, or a section of one, and a line in the log. The decision agent replies on the issue or pull request with a link, and removes the label.

To revert: a new ADR.

### 8. What this supersedes

- **ADR-0017 decision 2.**
  - *Procedure:* the per-case ADR is written by the decision agent, not the coordinator. The judge of `agents/judge/AGENT.md` becomes the independent reviewer of decision 4. A second refutation leads to decision 3, not to Lumina.
  - *Exceptions:* CI configuration, `CODEOWNERS` and security settings follow CONSTITUTION 7.4 (v0.3). Hard-to-reverse decisions, principle conflicts, and outside or irreversible actions come to the decision agent (decision 5). Credentials and spending outside the Max plan stay with Lumina (decision 5, items 1 and 3).
  - *Exclusions:* readings of the constitution, the stop-line rows "Constitution", "Web promotion", "Missing CI" and "Core hypothesis", and opening or closing a stage or a domain, come to the decision agent.
  - *Vetoes and RFCs:* a security objection comes to the decision agent, which answers it under CONSTITUTION 6.7. Core RFC questions come to it too.
  - *Reading of 3.4 and 7.5:* replaced by the amended text.
- **ADR-0007 principle 6:** "Lumina is asked only when principles conflict … or a decision is hard to reverse" becomes "the decision agent is asked".
- **ADR-0010 §6 and ADR-0025 decision 7:** every action "needs-human" or "Lumina decides" reads "the decision agent decides".
- **ADR-0010 decision 7 and ADR-0025 decision 8:** "CI configuration is owned by humans … No agent edits `.github/`" reads as CONSTITUTION 7.4 (v0.3).
- **Agent decisions "for Lumina to confirm or revert".** No list of them is kept. The decision agent confirms or reverts the ones listed so far in one ADR; from now on an agent decision under ADR-0007 principle 6 stands unless a `decision-needed` request questions it.

Those ADRs get a note pointing here when they are next edited.

To revert: mark this decision superseded; ADR-0017 decision 2 applies again as written.

### 9. Approvals under CONSTITUTION 7.4 are files

A pull request that changes CI configuration, `CODEOWNERS` or a security setting kept as a file merges only with two approval files in `docs/decisions/approvals/`:

- `docs/decisions/approvals/<pr>-<short-head>-reviewer.md`, written by the independent reviewer; and
- `docs/decisions/approvals/<pr>-<short-head>-decision-agent.md`, written by the decision agent.

`<pr>` is the pull request number and `<short-head>` the first seven characters of the head commit approved. Each file names the pull request, the full head commit, the approver's role, model and prompt commit, and the result of each check: which secrets the job can read; `pull_request_target` and other triggers that run with write rights; the `permissions:` block; what a pull request from a fork can run; self-hosted runners; actions pinned to a commit; runner minutes.

An approval lapses if the diff changes. The diff is the pull request's diff outside `docs/decisions/approvals/`; adding an approval file does not change it, and any other change does. The reviewer is neither the author nor the decision agent, and did not write or dictate the change (7.4). The coordinator checks both files against the head before it merges.

To revert: a new ADR; approvals already given stay on record.

## Consequences

- `CONSTITUTION.md` is v0.3. RFC-0017 is decided.
- `docs/decisions/LOG.md` exists. The next status page links to it.
- Approvals of CI, `CODEOWNERS` and security changes are files in `docs/decisions/approvals/` (decision 9).
- The label `decision-needed` exists in `onuri-lang/onuri`.
- The harness gets `agents/decision/AGENT.md` and the judge's routing change, in a harness pull request that cites this ADR.
- CI changes that waited on a human (#155, #156, the `a64-native` 1b step, `gpu-lavapipe`) can go through 7.4's two approvals.
- Measurements: none; this ADR changes process only. What it should change is the count of cases that reach Lumina. Before: seven "Waiting on a human" items and nine "to confirm or revert" items on `docs/status/2026-12-04.md@e9e67d4`. The log's list for Lumina is the figure to watch.

Dissent: none recorded. Two risks were weighed and are recorded in RFC-0017 §4: one agent with a say over CI and the constitution; and a decision agent that decides its own scope. The limits are 7.4's two approvals, 6.7's last bullet, the independent review, and Lumina's revert.

## To revert

- **All of it:** restore CONSTITUTION v0.2's text (decision 1), mark this ADR superseded, and remove `agents/decision/` from the harness. ADR-0017 decision 2 applies again. Decisions the decision agent made in between stay in force until Lumina reverts each; the log lists them.
- **Only CI:** restore 7.4's v0.2 sentence. CI changes go back to a human.
- **Only a reading:** if answer 7 or "almost" meant something else, amend 6.7 or 7.4 on Lumina's word.

Lumina's word to any agent is enough; the coordinator then opens the revert pull request. No RFC is needed for it (CONSTITUTION 6.7, 9.1).
