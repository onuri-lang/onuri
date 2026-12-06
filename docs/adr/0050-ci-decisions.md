# ADR-0050: CI decisions: #155, the `a64-native` 1b step, `gpu-lavapipe`, #156, workflow hardening, and protection of `main`

- **Status:** Accepted on merge (takes effect when ADR-0044 is on `main`; nothing here can be acted on before CONSTITUTION 7.4 is v0.3)
- **Date:** 2026-12-07
- **Decided by:** the decision agent (for Lumina), under CONSTITUTION 6.7 and 7.4 (v0.3)
- **Applies to:** `.github/workflows/ci.yml`; PR #155 (head `9a9917c`); PR #156 (head `8e0ca6a`); `docs/status/2026-12-04.md` "Waiting on a human" items 1–4; ADR-0025 decision 8 and its optional self-hosted runner; the repository's settings

## Context

Under CONSTITUTION 7.4 (v0.3) a change to CI configuration needs a pull request that an independent reviewer approved and the decision agent approved; the decision agent writes none of it. This ADR records the decision agent's approval in principle, with conditions, for the changes below. An approval is for the named text at the named head. If the diff changes, the approval does not carry over. Where this ADR approves a text, the text is copied below, so that the approval names fixed text. Under CONSTITUTION 7.4 (v0.3) each pull request still needs its two approval files at its head (ADR-0044 decision 9); this ADR does not replace them.

**The state the decisions start from** (read on 2026-12-07 with `gh api`, and from `ci.yml@e9e67d4`):
- one workflow, `ci.yml`, triggered by `push` to `main` and by `pull_request`. No `pull_request_target`, no `workflow_run`;
- no `permissions:` block; the repository's default token permission is `read`, and workflows cannot approve pull requests;
- no repository secrets (`gh secret list` is empty) and no self-hosted runner;
- actions are named by tag (`actions/checkout@v4`, `actions/setup-node@v4`), and any action is allowed;
- no job has `timeout-minutes`;
- the repository is public, and **`main` is not protected** (`branches/main/protection`: "Branch not protected").

## Decision

### 1. #155 (Node.js in the `test` job): approved at `9a9917c`

The diff adds one step, `actions/setup-node@v4` with `node-version: lts/*`, to the `test` job. The same step already runs in `wasm-node`. It reads no secret, changes no trigger and no permission, and costs seconds.

The reviewer checks: the head is still `9a9917c` and the diff is still that one hunk; CI is green on it.

To revert: revert the commit; `tests/adversarial` then depends on the runner image shipping Node.js.

### 2. The 1b step for `a64-native`: approved as written in `docs/status/2026-12-04.md@e9e67d4`

The approved text ("Waiting on a human", item 1 of `docs/status/2026-12-04.md@e9e67d4`), a step added to the existing `a64-native` job:

```yaml
      - run: |
          set -o pipefail
          cargo test -p cg-a64 --test android_native native_host -- --nocapture 2>&1 | tee android.log
          grep -E '^cg-a64 android native host: L1 PASS \(2 scripts\) on native arm64$' android.log
          grep -E '^cg-a64 android native host: L2 PASS \(3 scripts, 7 background threads\) on native arm64$' android.log
          grep -E '^cg-a64 android native host: attacks PASS \([0-9]+ cases\) on native arm64$' android.log
```

The step runs `cargo test -p cg-a64 --test android_native native_host` and greps three anchored pass lines (L1, L2, attacks). A builder who is neither the reviewer nor the decision agent opens the pull request with that text, unchanged.

- It may fail on real arm64: it has passed only under `qemu-aarch64`. **A failure is a finding about the code, not about the step.** The greps are not loosened to make it pass; such a change needs a new approval.
- Criterion 1b is met when the three lines appear in a run on `main` (ADR-0026 Consequences).

The reviewer checks: the step's text equals the text above; it is added to the existing `a64-native` job and changes nothing else.

To revert: remove the step; 1b is then not shown by CI.

### 3. `gpu-lavapipe`: approved as written in #184's body, with two changes

The job text of #184 ("For a human"; the job ADR-0025 decision 8 names and #158 first described): `ubuntu-24.04`; `apt-get install --no-install-recommends mesa-vulkan-drivers libvulkan1 spirv-tools`; `cargo test --release -p cg-spirv` with `VK_DRIVER_FILES`, `ONURI_VULKAN=1`, `ONURI_SPIRV_VAL=spirv-val`; four anchored greps. The approved text, with the two changes below applied, under `jobs:` in `.github/workflows/ci.yml`:

```yaml
  gpu-lavapipe:
    # ADR-0025 decision 8 (5b on lavapipe): spirv-val, the oracle corpus and
    # the irsmith gpu smoke run (ADR-0033) on Mesa's software Vulkan.
    runs-on: ubuntu-24.04
    timeout-minutes: 20
    steps:
      - uses: actions/checkout@v4
      - run: sudo apt-get update && sudo apt-get install -y --no-install-recommends mesa-vulkan-drivers libvulkan1 spirv-tools
      - run: dpkg-query -W mesa-vulkan-drivers libvulkan1 spirv-tools
      - run: rustup toolchain install stable --profile minimal
      # Fail if validation, the oracle or the smoke run was skipped.
      - run: |
          set -o pipefail
          spirv-val --version
          VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.json ONURI_VULKAN=1 ONURI_SPIRV_VAL=spirv-val \
            cargo test --release -p cg-spirv -- --nocapture --test-threads=1 2>&1 | tee gpu.log
          grep -E '^cg-spirv spirv-val: ([0-9]+) modules, \1 valid$' gpu.log
          grep -E '^cg-spirv vulkan oracle \(.*\): [0-9]+ kernels PASS$' gpu.log
          grep -E '^cg-spirv gpu smith spirv-val: 200 modules, 200 valid$' gpu.log
          grep -E '^cg-spirv gpu smith \(.*\): 200 kernels, 200 agree, 0 mismatches$' gpu.log
```

`actions/checkout@v4` is the tag the other jobs use (#184 asked to match them); decision 5 later pins it by hash, in its own pull request.

Changes:
1. `timeout-minutes: 20` on the job. ADR-0025 decision 7's "CI time" line is 15 minutes; the timeout sits above it so that the stop line is seen before the job is killed.
2. A step that prints the installed versions (`dpkg-query -W mesa-vulkan-drivers libvulkan1 spirv-tools`), because the first run on Ubuntu 24.04's Mesa is itself a result (#184).

Known risk: the driver crash of seed 16991 (#196) ends a campaign with no result. The smoke run's 200 fixed seeds have passed on Mesa 25.1.5; Ubuntu 24.04 ships an older Mesa. A crash in CI is recorded as a finding; the fix is #196 item 2 (run the device in a child process), not a skipped seed.

The reviewer checks: no secret is read; packages come only from the distribution's archive; the greps are anchored and none is optional.

To revert: remove the job; group 5 is then shown only by local runs.

### 4. #156: split. `stage2-heavy` approved with a timeout; the `qemu-aarch64` job rejected

- **`stage2-heavy`**: approved in principle, in a new pull request that carries only that job, with `timeout-minutes: 30`; the decision agent approves the pull request itself, at its head, after the independent reviewer. It passed in run 47166310514. It uses `actions/setup-node@v4` and `actions/setup-python@v5`, both GitHub's own.
- **`qemu-aarch64`**: rejected as written. It was cancelled after about 65 minutes inside a test step, the log is gone, and the cause is not known (`docs/status/2026-12-04.md`). An unbounded job of unknown behaviour does not go on `main`.
  - What it was for: the `irsmith` cross-backend smoke with an AArch64 leg (#132) and the JNI static host. Since #153, `a64-native` runs on real arm64 hardware. The preferred replacement is to run the smoke's AArch64 leg natively in `a64-native`. If the test can only run under the emulator today, giving it a native mode is ordinary test work.
  - If an emulator job is still wanted after that, it comes back as a new pull request with `timeout-minutes: 20` and a local run that shows how long each step takes. It then needs a new approval.
- #156 is closed in favour of those pull requests.

To revert: reopen #156 as it is; the approval of the `qemu-aarch64` job still needs its cause known.

### 5. Hardening of the workflow file: approved in principle; the decision agent approves the pull request itself, at its head, after the independent reviewer

1. Top-level `permissions: contents: read`. The repository default is already `read`; the file should say so itself, so that a change of the default cannot widen it.
2. `timeout-minutes` on every job: 30 unless this ADR names another number.
3. Every action pinned to a full commit hash, with the tag in a comment. A tag can be moved by whoever controls the action's repository; a hash cannot. The reviewer verifies each hash against the tag in the action's own repository.
4. `concurrency` per pull request with `cancel-in-progress: true` for `pull_request` runs only, to save runner minutes when a branch is pushed again.

To revert: revert the commit. Item 3 costs an update by hand when an action is upgraded.

### 6. What the reviewer of any CI change checks

The independent reviewer of CONSTITUTION 7.4 approves only after checking each of these on the diff:
- **Triggers.** No `pull_request_target`, `workflow_run`, `issue_comment` or other trigger that runs with the base repository's rights on code from a pull request.
- **Permissions.** No `permissions:` wider than `contents: read`, on the file or on a job.
- **Secrets.** No `secrets.*`, no `id-token`, no deploy key. Today there is none to read; a change that needs one needs its own ADR.
- **Fork pull requests.** What the change lets a pull request from a fork run, and with what token. With the triggers above: only the jobs, on GitHub's runners, with a read-only token.
- **Runners.** GitHub-hosted only. No `self-hosted` label.
- **Actions.** GitHub's own or pinned by hash; no new third-party action without an ADR.
- **Network.** Installs come from the distribution's archive, `rustup` or a pinned action. No `curl | sh`.
- **Honesty of the job.** Every pass line is grepped, anchored, and none is made optional; a skipped test cannot pass.
- **Cost.** A timeout on every job; the added minutes per run are stated in the pull request.
- **Authorship.** The author, the reviewer and the decision agent are three different agents.

### 7. No self-hosted GPU runner

ADR-0025 left a self-hosted runner with the GTX 1050 Ti for Lumina to decide. Decided: no. On a public repository a self-hosted runner runs code from pull requests on her machine unless every workflow from a fork is held back, and the machine is the one the agents work on. Real-GPU runs stay local and recorded (ADR-0025 decision 8).

To revert: a new ADR, with the repository private or the runner isolated in a virtual machine with no access to the home directory.

### 8. `main` is protected (a security setting that is not a file; CONSTITUTION 7.4)

**Not applied until Lumina has seen it: it binds her own pushes and rests on a reading of answer 7** (ADR-0044 Readings; `docs/decisions/LOG.md`, "Readings for Lumina to confirm or revert"). Until then nothing below is applied.

"No agent pushes to main" is a rule that nothing enforces today. The exact change, once she has seen it, to be applied by an agent other than the decision agent through the authenticated `gh` (`PUT repos/onuri-lang/onuri/branches/main/protection`), or by Lumina:

- require a pull request before merging; required approving reviews: 0 (every agent acts through one GitHub account, which cannot approve its own pull requests; the reviews of this project are recorded in the pull request text);
- required status checks, not strict: `test`, `native-x64`, `qemu-thumb`, `a64-native`, `wasm-node`, `selfhost-thumb2`; `gpu-lavapipe` and `stage2-heavy` are added when they exist and have passed on `main` once;
- no force pushes, no deletion;
- applies to administrators too.

The same for `onuri-lang/harness`'s `main`, with the checks that repository has, if any.

Cost: a broken CI job blocks every merge until it is fixed or this setting is changed. That is the intended effect.

To revert: `DELETE repos/onuri-lang/onuri/branches/main/protection` (one call), recorded in the decisions log.

## Consequences

- The coordinator can have the four pull requests written (the 1b step; `gpu-lavapipe`; `stage2-heavy`; hardening) and merge #155, each after its independent review and with its two approval files (CONSTITUTION 7.4). `main` is not protected until Lumina has seen decision 8. #156 is closed.
- "Missing CI" stop lines (ADR-0010 §6, ADR-0025 decision 7) are no longer "needs-human".
- Measurements owed: the wall time of each new job on its first three runs on `main`, in the next status page.

Dissent: none recorded.

## To revert

Each decision as noted. All of it: mark this ADR superseded; with CONSTITUTION 7.4 at v0.3 the changes already merged stay until each is reverted by a pull request with two approvals.
