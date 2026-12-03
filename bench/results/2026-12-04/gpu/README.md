# GPU run (2026-12-04): first cg-spirv modules on lavapipe and the GTX 1050 Ti

The ADR-0025 decision 8 record for the first `cg-spirv` PR (ADR-0027).

- **Commit:** `b838ddfbcafdd29dc62e85ac0143a911048b3db9`. The commit that adds this record changes no code.
- **Raw output:** `raw.txt` holds the pass lines, unedited, filtered with `grep -E 'cg-spirv |^test result|panicked'`.
- **Machine:** the agents' x86-64 machine (Pop!_OS 22.04).
  - `rustc 1.100.1`;
  - Vulkan loader `libvulkan.so.1` 1.3.280.

## Tools

**`spirv-val`.** SPIRV-Tools v2024.4 ("unknown hash, 2025-07-30T13:50:09+00:00").
- **Package:** the distribution's `spirv-tools` package, `2024.4~rc2-1pop1~1753883409~22.04~82ea4be` (amd64).
- **Hash:** `.deb` SHA-256 `0772e56f9008e3f19c975a5715f14e85bd3a2724d328d80dba34ed35fdc459b4`.
- **Install:** fetched without root, with `apt-get download spirv-tools` and then `dpkg -x` into a scratch directory. It is never installed and never linked (CONSTITUTION 2.5).

**The Vulkan host.** The test-only host in `cg-spirv/tests/common/vk.rs` opens the loader with `dlopen` and makes the Vulkan calls through hand-written FFI, with no crates. The device is selected with `ONURI_VK_ICD`, which the host passes to the loader as `VK_DRIVER_FILES`.

## Commands

```sh
ONURI_SPIRV_VAL=<dir>/usr/bin/spirv-val cargo test --release -j3 -p cg-spirv -- --nocapture --test-threads=1
ONURI_SPIRV_VAL=<dir>/usr/bin/spirv-val ONURI_VK_ICD=/usr/share/vulkan/icd.d/lvp_icd.json    cargo test --release -j3 -p cg-spirv --test vulkan -- --nocapture
ONURI_SPIRV_VAL=<dir>/usr/bin/spirv-val ONURI_VK_ICD=/usr/share/vulkan/icd.d/nvidia_icd.json cargo test --release -j3 -p cg-spirv --test vulkan -- --nocapture
```

`<dir>` is the directory `dpkg -x` extracted to. No other environment variable was set.

## Devices (as reported through the loader)

| | lavapipe | GTX 1050 Ti |
|---|---|---|
| Device name | llvmpipe (LLVM 15.0.7, 256 bits) | NVIDIA GeForce GTX 1050 Ti |
| Driver | llvmpipe, Mesa 25.1.5-1pop0~1756399231~22.04~b84bab8 (LLVM 15.0.7); raw `0x6401005` | NVIDIA 580.178.04; raw `0x912c8100` |
| Vulkan API | 1.4.311 | 1.4.312 |
| `shaderSignedZeroInfNanPreserveFloat32` | 1 | 1 |
| `shaderRoundingModeRTEFloat32` | 1 | 1 |
| `shaderDenormPreserveFloat32` | 0 | 0 |
| `shaderBufferFloat32AtomicAdd` | 1 | 1 |

The bits match ADR-0025 decision 5's measurement.

## Results

- **`spirv-val`:** `cg-spirv spirv-val: 19 modules, 19 valid`. Every module that the other tests lower also passed, because `ONURI_SPIRV_VAL` was set for them too.
- **lavapipe:** `cg-spirv vulkan oracle (llvmpipe (LLVM 15.0.7, 256 bits)): 20 kernels PASS`.
- **GTX 1050 Ti:** `cg-spirv vulkan oracle (NVIDIA GeForce GTX 1050 Ti): 20 kernels PASS`.
- **What the 20 kernels are:**
  - the 19 corpus kernels, each equal to the interpreter's buffers (integers exactly, `f32` bit for bit);
  - L1's `i32` variant at 1024³ against a test-side reference that adds in the kernel's order. That reference is checked equal to the interpreter at 64³.
- **L1 `i32` (5c's integer variant):** exact at (33, 17, 9), (64, 64, 64), (257, 129, 65) and 1024³ on both devices.
- **Time, not a gate:** the 1024³ dispatch, including pipeline setup, took 0.58 s on the GTX 1050 Ti and 1.18 s on lavapipe. The kernel is the naive 4×4-tile form, so no GFLOPS figure is claimed.

## Driver defect found (ADR-0027 decision 6)

The first NVIDIA run failed at `int_ops_i32`, word 17: `rem.wrap %x, -3` gave `0x2e` where the interpreter gave `0x1`.

**What the specification says.** `OpSRem` is "the remainder whose sign matches the sign of Operand 1".

**The probe.** `srem_probe` (`cg-spirv/tests/vulkan.rs`) passes `spirv-val`. It computes `a OpSRem b`, `a OpSRem 3` and `a OpSRem -3`, on `OpTypeInt 32 1` and on `OpTypeInt 32 0`, for these (a, b) pairs: (46, 3), (−46, 3), (46, −3), (−46, −3), (−7, 2), (−1, 7), (MIN, 7), (MAX, −5).

**Results.**
- lavapipe gets every case right (`cg-spirv probe OpSRem: all cases correct`).
- NVIDIA 580.178.04 returns the unsigned remainder (`OpUMod`'s result) whenever an operand is negative. That holds on both signednesses and for both dynamic and constant divisors. The same lines appear in `raw.txt`:

```
cg-spirv probe OpSRem (OpTypeInt 32 1, dynamic divisor): DIFFERS: pairs [(46, 3), (-46, 3), (46, -3), (-46, -3), (-7, 2), (-1, 7), (-2147483648, 7), (2147483647, -5)], want [1, -1, 1, -1, -1, -1, -2, 2], got [1, 0, 46, -46, 1, 3, 2, 2147483647]
cg-spirv probe OpSRem (OpTypeInt 32 1, constant 3): DIFFERS: ..., want [1, -1, 1, -1, -1, -1, -2, 1], got [1, 0, 1, 0, 0, 0, 2, 1]
cg-spirv probe OpSRem (OpTypeInt 32 1, constant -3): DIFFERS: ..., want [1, -1, 1, -1, -1, -1, -2, 1], got [46, -46, 46, -46, -7, 2, -2147483648, 2147483647]
```

The `OpTypeInt 32 0` lines are the same.

**Other opcodes.**
- `OpSDiv`, `OpUDiv` and `OpUMod` are correct on both devices.
- The review of #158 found that `OpSMod` disagreed with floored semantics on both drivers. `cg-spirv` never emits it.

**The workaround.** `cg-spirv` lowers a signed remainder as `x − (x / y) · y`, and every corpus program passes on both devices.
- **Revert condition:** the probe prints "all cases correct" on every device the lane uses.
- **Upstream:** any report to NVIDIA is Lumina's (ADR-0017).
