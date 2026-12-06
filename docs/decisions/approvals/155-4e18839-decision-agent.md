# Decision agent approval: PR #155 at 4e18839

- **Pull request:** onuri-lang/onuri#155, "ci: install Node.js in the test job (tests/adversarial needs it under CI)"
- **Head commit approved:** `4e18839a8bd6e9ee12ab978b62d7f29868f53d4e` (commit `9a9917c4b397fa4196f8a77645f4e544c1c83568` plus a merge of `main` at `f84cd70de89c99acfe0610d211e5bf2547b4b946`)
- **Role:** the decision agent (CONSTITUTION 6.7 and 7.4, v0.3; ADR-0044 decision 9). The second approval, after the independent reviewer's `docs/decisions/approvals/155-4e18839-reviewer.md`. I did not write or dictate the change or the review.
- **Model:** Claude Opus 5.5 (`claude-opus-5-5`)
- **Prompt commit:** `agents/decision/AGENT.md@fa7333ac6104f7832de8d6fe772bb59f16957a2f` (onuri-lang/harness)
- **Date:** 2026-12-07
- **Result:** APPROVED

This approval lapses if the diff changes. The diff is the pull request's diff outside `docs/decisions/approvals/`.

## What I checked myself

### The diff is the hunk ADR-0050 decision 1 approved

- ADR-0050 decision 1 (`docs/adr/0050-ci-decisions.md@f84cd70`) approved the change at `9a9917c`. The head is now `4e18839`, a merge of `main` into the branch. Under ADR-0044 decision 9 an approval depends on the diff, not on the commit id, so the question is whether the diff is still that one hunk.
- By script, I compared the changed lines (`+`/`-`, without file headers) and the context lines of four diffs: `git diff origin/main...origin/ci/setup-node -- . ':!docs/decisions/approvals'`, the same with two dots, `git diff origin/main 4e18839`, and `git show 9a9917c`. All four are byte-identical: one file, `.github/workflows/ci.yml`, one hunk, 5 lines added, none removed. Only the blob ids in the `index` line differ.
- The merge base of the branch and `origin/main` is `f84cd70`, the current `main`, and the merge commit's second parent. The merge adds nothing of its own; it was made by GitHub's "update branch" (committer `GitHub`).
- The branch tip `c9d8dc881b9723cb03f22ef8a0e9d470caec901f` differs from `4e18839` only by `docs/decisions/approvals/155-4e18839-reviewer.md`, so the diff at the tip is the diff at `4e18839`.
- I read the whole `ci.yml` at the tip. The hunk adds a two-line comment and `actions/setup-node@v4` with `node-version: lts/*` after `actions/checkout@v4` in the `test` job, the same step `wasm-node` already runs.

### The reviewer's approval

- It names the full head `4e18839a8bd6e9ee12ab978b62d7f29868f53d4e`, its role and model, and covers each item of ADR-0050 decision 6 (triggers, permissions, secrets, fork pull requests, runners, actions, network, honesty, cost, authorship) and the checks of ADR-0044 decision 9.
- Its prompt commit reads "none": the reviewer ran from a coordinator message, not a harness file. It says so rather than invent one; I accept it as answered, as for #206.
- Authorship: `9a9917c` was written by the builder (the coordinator states it was a builder agent, days ago); `4e18839` is GitHub's merge; `c9d8dc8` carries `Co-Authored-By: Claude Opus 5.5` and adds only the reviewer's file. I wrote none of these commits. All commits go through the one GitHub account, so the trailers and the coordinator's statement are the evidence that the builder, the reviewer and I are three different agents.

### The checks of ADR-0044 decision 9

- **Which secrets the job can read:** none. No `secrets.*`, no `id-token`, no deploy key in the diff or the file; `gh secret list` is empty. `actions/setup-node` takes `github.token` by default, which is read-only here.
- **`pull_request_target` and other triggers with write rights:** none. Triggers are unchanged: `push` to `main` and `pull_request`.
- **The `permissions:` block:** none added, at file or job level. The repository default is `read` and workflows cannot approve pull requests (`gh api repos/onuri-lang/onuri/actions/permissions/workflow`: `default_workflow_permissions: read`, `can_approve_pull_request_reviews: false`).
- **What a pull request from a fork can run:** unchanged. The existing jobs only, on GitHub-hosted runners, with a read-only token and no secrets; runs from first-time contributors wait for approval (`approval_policy: first_time_contributors`).
- **Self-hosted runners:** none. The `test` job stays on `ubuntu-latest`; the repository has 0 self-hosted runners.
- **Actions pinned to a commit:** not pinned. `actions/setup-node@v4` is GitHub's own, by the tag and with the input `wasm-node` already uses, as ADR-0050 decision 1 approved. No third-party action. Pinning by hash is ADR-0050 decision 5 item 3, in its own pull request.
- **Runner minutes:** about 4 s per run (3.9 s in run 47700596843, Node.js found in the runner's tool cache). The PR body states this under "Cost". No new job; public repository, free runners.
- **Network:** no download in that run; no `curl | sh`.
- **Honesty of the job:** the change removes a way to skip: under `CI`, `tests/adversarial` requires Node.js, so the wasm column cannot drop out silently.

### CI

- At `4e18839`: run 47700596843 (`pull_request`), all seven jobs `success` (the reviewer's record).
- At the tip `c9d8dc8`: run 47703526567 (`pull_request`), all seven jobs `success`: `test`, `native-x64`, `qemu-thumb`, `a64-native`, `wasm-node`, `selfhost-thumb2`, `gpu-lavapipe`.

### My bounds (CONSTITUTION 6.7)

I wrote no code and no CI configuration in this pull request; I wrote only this file. I do not merge it. The change is one I approved in principle in ADR-0050 decision 1; I did not write its text into the workflow.

## Notes, not blocking

- I share the reviewer's note 1: `lts/*` follows whatever Node.js LTS line is newest at run time (v26.13.1 here). It is the text ADR-0050 approved and matches `wasm-node`; pinning a major version is a new change with new approvals.
- The `test` job still has no `timeout-minutes` and the file no explicit `permissions: contents: read`; ADR-0050 decision 5 items 1 and 2 add them.
