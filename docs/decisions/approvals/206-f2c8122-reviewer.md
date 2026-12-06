# Reviewer approval: PR #206 at f2c8122

- **Pull request:** onuri-lang/onuri#206, "ci: Android 1b step on a64-native and a gpu-lavapipe job (ADR-0050 decisions 2, 3)"
- **Head commit approved:** `f2c81228d74bae08939a4a910eab5852d3717b81`
- **Role:** independent reviewer (CONSTITUTION 7.4, v0.3; ADR-0044 decision 9). Not the author and not the decision agent. I did not write or dictate the change.
- **Model:** Claude Opus 5.5 (`claude-opus-5-5`)
- **Prompt commit:** none. My prompt was a message from the coordinator in a session, not a commit in the harness repository.
- **Date:** 2026-12-07
- **Result:** APPROVED

This approval lapses if the diff changes. The diff is the PR's diff outside `docs/decisions/approvals/`.

## What I checked

### The diff equals the approved text

- One commit and one file (`.github/workflows/ci.yml`): 26 lines added, 0 removed, in two hunks.
- I extracted the two fenced `yaml` blocks of ADR-0050 decisions 2 and 3 from `origin/main` by script, and the added lines of the two hunks the same way. `cmp` finds them byte-identical:
  - decision 2: 6 lines, sha256 `e837f7032220817083c6b53649271f3ffd17d5395e6361270b5510dfe5999638`
  - decision 3: 20 lines, sha256 `a3b4b5f7dd23502e5ca8eb46f2df65e97825057b24793344e4b635cf8c1a3fa2`
- The decision 2 block also matches item 1 of `docs/status/2026-12-04.md@e9e67d4`.
- Hunk 1 is the last step of the existing `a64-native` job. Hunk 2 is a new job after `selfhost-thumb2`. I read the whole resulting `ci.yml`; nothing else changed.

### ADR-0050 decision 6 and ADR-0044 decision 9

- **Which secrets the job can read:** none. The diff has no `secrets.*`, no `id-token` and no deploy key. `gh secret list` is empty.
- **`pull_request_target` and other triggers with write rights:** none. The triggers are still `push` to `main` and `pull_request`. There is no `pull_request_target`, `workflow_run` or `issue_comment`, and no new trigger.
- **The `permissions:` block:** none is added, at file or job level. The repository's default token permission is `read`, and workflows cannot approve pull requests (checked with `gh api`).
- **What a pull request from a fork can run:** only these jobs, on GitHub-hosted runners, with a read-only token and no secrets. The repository's policy holds back runs from first-time contributors (`first_time_contributors`).
- **Self-hosted runners:** none. The jobs use `ubuntu-24.04` (new job) and `ubuntu-24.04-arm` (existing job), both GitHub-hosted. The repository has 0 self-hosted runners.
- **Actions pinned to a commit:** not pinned. The only action is `actions/checkout@v4`, which is GitHub's own, referenced by the same tag as the other jobs, as ADR-0050 decision 3 says. There is no third-party action. Pinning by hash is ADR-0050 decision 5 item 3, in its own pull request.
- **Runner minutes:** about 1m46s per run for `gpu-lavapipe`, which has `timeout-minutes: 20`. About 3s per run for the 1b step on `a64-native`. These are the figures of run 47694373568, and the PR body states them in its "Cost" section. The repository is public, so both runners are free.
- **Network:**
  - The apt install is `mesa-vulkan-drivers libvulkan1 spirv-tools` with `--no-install-recommends`.
  - The log shows both new packages coming from the Ubuntu archive, `noble-updates`: `mesa-vulkan-drivers 25.2.8-0ubuntu0.24.04.5` and `spirv-tools 2025.1~rc1-1~ubuntu0.24.04.2`. `libvulkan1 1.3.275.0-1build1` was already installed.
  - The toolchain comes from `rustup`. There is no `curl | sh`.
- **Honesty of the job:**
  - Both new blocks set `set -o pipefail`. Steps without `shell:` run as `bash -e`, so a failing `cargo test` or a grep with no match fails the step.
  - All 7 greps are anchored with `^…$`, and none is optional.
  - A skipped test prints a `skipped` line, which no grep matches.
  - With `ONURI_VULKAN=1` and no device, `vk::Vk::new()` panics ("no Vulkan physical device"), and the step fails. I read this in `cg-spirv/tests/vulkan.rs`, `smith.rs` and `common/vk.rs`.
  - `native_host` is compiled only on aarch64 Linux. The 1b greps require "on native arm64"; a run under qemu prints "qemu-aarch64" instead.
- **Authorship:** the author is the builder who opened the PR. I am a different agent and not the decision agent.

### The run at this head

Run 47694373568: `pull_request` event, `headSha` f2c8122, all 7 checks green.

**`a64-native`** (job 146223877484, `Image: ubuntu-24.04-arm`). The new step printed these lines, with `test native_host ... ok`:

```
cg-a64 android native host: L1 PASS (2 scripts) on native arm64
cg-a64 android native host: L2 PASS (3 scripts, 7 background threads) on native arm64
cg-a64 android native host: attacks PASS (20 cases) on native arm64
```

**`gpu-lavapipe`** (job 146223877448, `Image: ubuntu-24.04`). The device was `llvmpipe (LLVM 20.1.2, 256 bits)`, Mesa 25.2.8, Vulkan 1.4.318. The greps matched:

```
cg-spirv spirv-val: 44 modules, 44 valid
cg-spirv vulkan oracle (llvmpipe (LLVM 20.1.2, 256 bits)): 45 kernels PASS
cg-spirv gpu smith spirv-val: 200 modules, 200 valid
cg-spirv gpu smith (llvmpipe (LLVM 20.1.2, 256 bits)): 200 kernels, 200 agree, 0 mismatches
```

## Findings

There are no blocking findings. My first pass found the PR body did not state the added runner minutes (ADR-0050 decision 6, "Cost"). The coordinator added them to the body, and the diff and head did not change.

Non-blocking notes:

1. `a64-native` has no `timeout-minutes`. This was already so before the PR; ADR-0050 decision 5 item 2 adds it.
2. `actions/checkout@v4` is referenced by tag, and the file has no explicit `permissions: contents: read`. ADR-0050 decision 5 items 1 and 3 cover both. The repository allows any action (`allowed_actions: all`).
3. Two `gpu-lavapipe` greps are weaker than they could be. Tightening them needs a new approval.
   - `\(.*\)` accepts any device name, not only llvmpipe. Only the lavapipe ICD is installed, so this is low risk.
   - `([0-9]+) modules, \1 valid` and `[0-9]+ kernels PASS` would accept a count of 0.
4. The runner image already lists `packages.microsoft.com` as an apt source. Nothing this job installs came from it.
5. CI's Mesa is 25.2.8. That is newer than the "older Mesa" ADR-0050 decision 3 expected on Ubuntu 24.04.
