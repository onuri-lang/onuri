# GPU differential fuzzing after ADR-0039 (2026-12-06): the two NVIDIA workarounds

The ADR-0025 decision 8 record for ADR-0039 (issue #183): the campaigns of the `irsmith` `gpu` profile after `cg-spirv` gained the array initializer and the constant local id. The first campaign, with its 11 mismatches on the NVIDIA driver, is `../gpu-smith/`.

- **Commits:** `7c2259e` (the workarounds) for the campaigns of the profile as it was, and `2b3ecc2` (issue #173's shapes; the profile makes early returns everywhere) for one more campaign and the test suites. The commit that adds this record changes no code.
- **Raw output:** `raw.txt` holds the pass lines, unedited, filtered with `grep -E 'cg-spirv |^test result|panicked|^error'` (the `cg-spirv vulkan case` lines of the oracle are left out, and the worktree's path prefix is removed).
- **Machine, tools, devices:** as in `bench/results/2026-12-04/gpu/README.md`: Pop!_OS 22.04, `rustc 1.100.1`, `spirv-val` from the distribution's `spirv-tools` package (`.deb` SHA-256 `0772e56f9008e3f19c975a5715f14e85bd3a2724d328d80dba34ed35fdc459b4`, fetched with `apt-get download`, extracted with `dpkg -x`, never installed), lavapipe (llvmpipe, Mesa 25.1.5, LLVM 15.0.7) and the GTX 1050 Ti (NVIDIA 580.178.04).
- **The machine was shared** with other agents' test runs, so the times are not comparable with the first record's.

## Results

| Campaign | Commit | Device | Kernels | Agree | Mismatches | Before ADR-0039 |
|---|---|---|---|---|---|---|
| seeds 1 to 10000 (the first campaign's) | `7c2259e` | lavapipe | 10000 | 10000 | 0 | 10000 agree |
| seeds 1 to 10000 | `7c2259e` | GTX 1050 Ti | 10000 | 10000 | 0 | 9989 agree, 11 mismatches |
| seeds 10001 to 20000 (fresh) | `7c2259e` | lavapipe | 10000 | 9999 | 0 | not run |
| seeds 10001 to 20000 | `7c2259e` | GTX 1050 Ti | 10000 | 10000 | 0 | not run |
| seeds 1 to 10000, wider profile | `2b3ecc2` | lavapipe | 10000 | 10000 | 0 | (new kernels) |
| seeds 1 to 10000, wider profile | `2b3ecc2` | GTX 1050 Ti | 10000 | 10000 | 0 | (new kernels) |

- **Every module is valid:** `spirv-val --target-env vulkan1.2` passed all 10,000 of each campaign.
- **"Before"** is the first record, `../gpu-smith/`, at commit `620f896`.
- **One kernel crashes lavapipe: seed 16991.** The first lavapipe run of the fresh range ended without a result (section 1 of `raw.txt`): the driver ended the process with SIGSEGV. The range was run again in chunks, each crash bisected to its seed and skipped (section 2): 9999 kernels agree and one, seed 16991, crashes the driver. It is not a mismatch and not made by this change: the module is valid, the GTX 1050 Ti runs it and agrees, and it crashes lavapipe the same way as `cg-spirv` lowered it before ADR-0039 (no initializer, the built-in local id, loop control `None`). A reduction (10 minutes of a line reducer; about 190 lines) is `lavapipe-crash-seed-16991.min.oir`. The cause in Mesa is not isolated; see ADR-0039 decision 3.
- **The wider profile** (ADR-0039 decision 7) had 4237 kernels with an early return in its 10,000, against 3292.
- **The test suites at `2b3ecc2`** (section 4): the smoke run agrees 200 of 200 on both devices, the 44 corpus modules are valid, and the oracle passes its 45 kernels on both. The three probes say "defect present" on the GTX 1050 Ti and "all cases correct" on lavapipe.
- **Loop controls that were tried and dropped** (ADR-0039 decision 2), not in `raw.txt`: with `DontUnroll` on every loop, lavapipe crashed on seed 967 of the first range; with `Unroll`, lavapipe and the GTX 1050 Ti agreed on seeds 1 to 10000 (10000 of 10000 each), and lavapipe's compiler did not finish seed 284 of the wider profile in 14 minutes.

## Commands

The campaigns ran the test binary that `cargo test --release -j4 -p cg-spirv --test smith --no-run` built at the commit, started directly (so that the worktree was free meanwhile); this is what `cargo test --release -p cg-spirv --test smith -- --nocapture` runs. The four lines are for `7c2259e`; the first two were run again with the binary of `2b3ecc2`. The last two are the test suites.

```sh
ONURI_GPU_SMITH_SEED=1     ONURI_GPU_SMITH_N=10000 ONURI_SPIRV_VAL=<dir>/usr/bin/spirv-val ONURI_VK_ICD=/usr/share/vulkan/icd.d/lvp_icd.json    <smith test binary> --nocapture
ONURI_GPU_SMITH_SEED=1     ONURI_GPU_SMITH_N=10000 ONURI_SPIRV_VAL=<dir>/usr/bin/spirv-val ONURI_VK_ICD=/usr/share/vulkan/icd.d/nvidia_icd.json <smith test binary> --nocapture
ONURI_GPU_SMITH_SEED=10001 ONURI_GPU_SMITH_N=10000 ONURI_SPIRV_VAL=<dir>/usr/bin/spirv-val ONURI_VK_ICD=/usr/share/vulkan/icd.d/lvp_icd.json    <smith test binary> --nocapture
ONURI_GPU_SMITH_SEED=10001 ONURI_GPU_SMITH_N=10000 ONURI_SPIRV_VAL=<dir>/usr/bin/spirv-val ONURI_VK_ICD=/usr/share/vulkan/icd.d/nvidia_icd.json <smith test binary> --nocapture
ONURI_SPIRV_VAL=<dir>/usr/bin/spirv-val ONURI_VK_ICD=/usr/share/vulkan/icd.d/lvp_icd.json    cargo test --release -j4 -p irsmith -p cg-spirv -- --nocapture --test-threads=1
ONURI_SPIRV_VAL=<dir>/usr/bin/spirv-val ONURI_VK_ICD=/usr/share/vulkan/icd.d/nvidia_icd.json cargo test --release -j4 -p irsmith -p cg-spirv -- --nocapture --test-threads=1
```
