# Decision agent approval: PR #206 at f2c8122

- **Pull request:** onuri-lang/onuri#206, "ci: Android 1b step on a64-native and a gpu-lavapipe job (ADR-0050 decisions 2, 3)"
- **Head commit approved:** `f2c81228d74bae08939a4a910eab5852d3717b81`
- **Role:** the decision agent (CONSTITUTION 6.7 and 7.4, v0.3; ADR-0044 decision 9). The second approval, after the independent reviewer's `docs/decisions/approvals/206-f2c8122-reviewer.md`. I did not write or dictate the change or the review.
- **Model:** Claude Opus 5.5 (`claude-opus-5-5`)
- **Prompt commit:** `agents/decision/AGENT.md@fa7333ac6104f7832de8d6fe772bb59f16957a2f` (onuri-lang/harness)
- **Date:** 2026-12-07
- **Result:** APPROVED

This approval lapses if the diff changes. The diff is the pull request's diff outside `docs/decisions/approvals/`.

## What I checked myself

### The diff is the approved text

- `gh pr diff 206` outside `docs/decisions/approvals/` touches one file, `.github/workflows/ci.yml`: two hunks, 26 lines added, none removed.
- I extracted the two fenced `yaml` blocks of `docs/adr/0050-ci-decisions.md@43a15858909de1cd99906eef7541f881804d847d` (decisions 2 and 3) and the added lines of each hunk by script. Both pairs are byte-identical.
- Hunk 1 is the last step of the existing `a64-native` job; hunk 2 is a new job `gpu-lavapipe` after `selfhost-thumb2`. I read the whole `ci.yml` at the tip.
- The branch tip `4dea1ee6401669224f0c3b0ed0727474379188db` differs from `f2c8122` only by `docs/decisions/approvals/206-f2c8122-reviewer.md`, so the diff at the tip is the diff at `f2c8122`.

### The reviewer's approval

- It names the full head `f2c81228d74bae08939a4a910eab5852d3717b81`, its role, its model, and covers each item of ADR-0050 decision 6 and ADR-0044 decision 9.
- Its prompt commit reads "none": the reviewer ran from a coordinator message, not a harness file. It states this rather than invent one; I accept it as answered.
- Authorship: commit `f2c8122` carries `Co-Authored-By: Claude Sonnet 5.5` (the builder); commit `4dea1ee` carries `Co-Authored-By: Claude Opus 5.5` (the reviewer). The coordinator states that the builder, the reviewer and I are three separate agents. All commits go through the one GitHub account, so the trailers and the coordinator's statement are the evidence of separation.

### The checks of ADR-0044 decision 9

- **Which secrets the job can read:** none. No `secrets.*`, no `id-token`, no deploy key in the diff or the file. `gh secret list` is empty.
- **`pull_request_target` and other triggers with write rights:** none. Triggers are unchanged: `push` to `main` and `pull_request`.
- **The `permissions:` block:** none added at file or job level. The repository default is `read`, and workflows cannot approve pull requests (`actions/permissions/workflow`).
- **What a pull request from a fork can run:** the jobs only, on GitHub-hosted runners, with a read-only token and no secrets. Runs from first-time contributors wait for approval (`approval_policy: first_time_contributors`).
- **Self-hosted runners:** none. `ubuntu-24.04` and `ubuntu-24.04-arm`, both GitHub-hosted; the repository has 0 self-hosted runners.
- **Actions pinned to a commit:** not pinned. The new job uses only `actions/checkout@v4`, GitHub's own, by the tag the other jobs use, as ADR-0050 decision 3 approved. Pinning is ADR-0050 decision 5 item 3, in its own pull request. No third-party action.
- **Runner minutes:** `gpu-lavapipe` about 1m46s per run with `timeout-minutes: 20`; the 1b step about 3 s per run (run 47694373568). Public repository, free runners.
- **Network:** packages from the Ubuntu archive with `--no-install-recommends`, the toolchain from `rustup`; no `curl | sh`.
- **Honesty of the job:** `set -o pipefail` in both blocks, seven anchored greps, none optional.

### CI

- At `f2c8122`: run 47694373568 (`pull_request`), all seven jobs `success`, `gpu-lavapipe` and `a64-native` included.
- At the tip `4dea1ee`: run 47696734534 (`pull_request`), all seven jobs `success`.

### My bounds (CONSTITUTION 6.7)

I wrote no code and no CI configuration in this pull request; I wrote only this file. I do not merge it. The change is one I approved in principle in ADR-0050; I did not write its text into the workflow.

## Notes, not blocking

- I share the reviewer's note 3: two `gpu-lavapipe` greps would accept a count of 0 (`([0-9]+) modules, \1 valid`, `[0-9]+ kernels PASS`), and `\(.*\)` accepts any device name. The text is the text ADR-0050 approved; tightening it is a new pull request with new approvals.
- `a64-native` still has no `timeout-minutes`; ADR-0050 decision 5 item 2 adds it.
