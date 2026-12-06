# GPU differential fuzzing (2026-12-06): the first `irsmith` `gpu` campaign

The ADR-0025 decision 8 record for criterion 5b's fuzzing part (ADR-0033).

- **Commit:** `620f896` for every run below. The commit that adds this record also adds a step budget and a reducer to the test (`cg-spirv/tests/smith.rs`); it does not change the generator, and the generated kernels are the same.
- **Raw output:** `raw.txt` holds the pass lines, unedited, filtered with `grep -E 'cg-spirv |^test result|panicked'` (the 20 `vulkan case` lines of the oracle are left out, and the worktree's path prefix is removed).
- **Machine, tools, devices:** as in `bench/results/2026-12-04/gpu/README.md`: Pop!_OS 22.04, `rustc 1.100.1`, `spirv-val` from the distribution's `spirv-tools` package (`.deb` SHA-256 `0772e56f9008e3f19c975a5715f14e85bd3a2724d328d80dba34ed35fdc459b4`, fetched with `apt-get download`, extracted with `dpkg -x`, never installed), lavapipe (llvmpipe, Mesa 25.1.5, LLVM 15.0.7) and the GTX 1050 Ti (NVIDIA 580.178.04).

> **Correction (ADR-0039).** `nvidia-seed-501.min.oir` as first recorded here (65 lines, made by the test's reducer) was **not a valid module**: the reducer had put `const u32 0` into `bool` block parameters, the verifier accepted it, and `spirv-val` rejects its SPIR-V. Its difference on the NVIDIA driver therefore showed nothing. The file now holds the valid 16-instruction kernel that the review of #184 reduced by hand, and `nvidia-seed-1188.min.oir` is added: seed 1188 is a second, different defect. Both causes are isolated and worked around in ADR-0039; the campaigns after the workarounds are in `../gpu-smith-adr-0039/`. The section on the 11 mismatches below is kept as it was written, except for its "A reduced kernel" line.

## Commands

```sh
ONURI_GPU_SMITH_N=10000 ONURI_SPIRV_VAL=<dir>/usr/bin/spirv-val ONURI_VK_ICD=/usr/share/vulkan/icd.d/lvp_icd.json    cargo test --release -j4 -p cg-spirv --test smith -- --nocapture
ONURI_GPU_SMITH_N=10000 ONURI_SPIRV_VAL=<dir>/usr/bin/spirv-val ONURI_VK_ICD=/usr/share/vulkan/icd.d/nvidia_icd.json cargo test --release -j4 -p cg-spirv --test smith -- --nocapture
ONURI_SPIRV_VAL=<dir>/usr/bin/spirv-val ONURI_VK_ICD=/usr/share/vulkan/icd.d/lvp_icd.json    cargo test --release -j4 -p cg-spirv -- --nocapture --test-threads=1
ONURI_SPIRV_VAL=<dir>/usr/bin/spirv-val ONURI_VK_ICD=/usr/share/vulkan/icd.d/nvidia_icd.json cargo test --release -j4 -p cg-spirv --test vulkan --test smith -- --nocapture
```

## Results

Seeds 1 to 10000: 12,251,373 SPIR-V words; 4573 kernels with barriers, 7893 with loops, 1028 with a loop that has barriers, 8487 with selections, 3292 with early returns, 7529 with atomics, 6969 with stack slots, 3021 on a 2-D grid.

| | lavapipe | GTX 1050 Ti |
|---|---|---|
| `spirv-val` | 10000 of 10000 valid | 10000 of 10000 valid |
| Agree with the interpreter | **10000 of 10000** | 9989 of 10000 |
| Mismatches | 0 | **11** |
| Time | 139 s | 260 s |

- **lavapipe:** `cg-spirv gpu smith (llvmpipe (LLVM 15.0.7, 256 bits)): 10000 kernels, 10000 agree, 0 mismatches`. This is the campaign criterion 5b asks for.
- **The 200-kernel smoke run** (seeds 1 to 200, what `cargo test -p cg-spirv` runs): 200 of 200 on lavapipe. On the GTX 1050 Ti it fails at seed 6.
- **The oracle corpus** is unchanged: 20 kernels pass on lavapipe; `cg-spirv spirv-val: 19 modules, 19 valid`.

## The 11 mismatches on the GTX 1050 Ti (issue #183)

Seeds 6, 302, 501, 1188, 2183, 2311, 2608, 2666, 4353, 6495 and 8099 give other buffer words on the NVIDIA driver than on the interpreter and on lavapipe. Every module is valid.

- **The cause is not isolated.** This is the driver-disagreement case of ADR-0025 decision 7, but it is not yet shown to be a driver defect.
- **What the 11 share:** a small `i32` stack array (`stack.alloc [i32; 1]` in ten, `[i32; 2]` in one). Most kernels with such an array agree, so the array alone is not the trigger.
- **Reduced kernels (corrected, see above):** `nvidia-seed-501.min.oir` (16 instructions: the interpreter and lavapipe give `0xffffffd3` in every word of `out`, NVIDIA gave 0) and `nvidia-seed-1188.min.oir` (12 instructions: the interpreter and lavapipe give 0 in `out[0]`, NVIDIA gave 1). Both are valid modules, and both are corpus programs now (`nv_local_array_seed_501`, `nv_loop_once_eq_not`).
- **Not masked:** the test fails on that device. Nothing is listed as known.

## What the generator found in `cg-spirv` before the campaign

Two structured control-flow shapes that `cfg.rs` refuses (a compile error, not a wrong module): issue #173, pinned in `cg-spirv/tests/errors.rs`.

## Sensitivity (not a gate)

Wrong lowerings put into `lower.rs` one at a time, with the 200-kernel smoke run on lavapipe: a logical shift for a signed `shr` (7 kernels differ), an unsigned comparison for a signed `le` (10), swapped operands of the `OpSelect` on a two-edge branch (36), a dropped offset in a two-step `elem.addr` (173). A barrier without `WorkgroupMemory` in its semantics changed no result on an earlier version of the profile: lavapipe does not show it.
