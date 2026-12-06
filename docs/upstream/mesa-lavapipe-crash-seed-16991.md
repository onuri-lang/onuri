# Report text: lavapipe (llvmpipe) SIGSEGV on a valid SPIR-V compute module, Mesa 25.1.5

**Not sent.** Decided by ADR-0051. Send only after the package of ADR-0051 decision 2 exists under `docs/upstream/mesa-lavapipe-crash-seed-16991/` and every `TO FILL FROM THE PACKAGE` below is replaced. To: a new issue at `gitlab.freedesktop.org/mesa/mesa`, component lavapipe / llvmpipe.

---

**Title:** lavapipe: SIGSEGV running a valid compute shader (Mesa 25.1.5, LLVM 15.0.7)

**System**
- Mesa 25.1.5, lavapipe (llvmpipe), LLVM 15.0.7, x86-64, Pop!_OS 22.04
- Loader: `libvulkan.so.1` 1.3.280, `VK_DRIVER_FILES=/usr/share/vulkan/icd.d/lvp_icd.json`

**What happens**

A compute module that passes `spirv-val --target-env vulkan1.2` ends the process with SIGSEGV when it is dispatched. The kernel log shows a fault at address 0x8 in an anonymous mapping, so we suspect JIT-compiled code; we have not isolated the cause. A thread stack of 256 MiB does not change it. The same module runs on an NVIDIA GPU and gives the result our reference interpreter gives.

- Module: TO FILL FROM THE PACKAGE (`crash.spv`, `.spvasm`; the reduced kernel is about 190 lines of our IR)
- Host: TO FILL FROM THE PACKAGE (`crash.c`, one file, Vulkan API only: local size, group counts, buffers)
- Backtrace or kernel log line: TO FILL FROM THE PACKAGE
- Whether it crashes at pipeline creation or at dispatch: TO FILL FROM THE PACKAGE

**Possibly related**

With loop control `DontUnroll` on every `OpLoopMerge` in place of `None`, other valid modules from the same generator crash the same driver much more often (the first at our seed 967). With `Unroll`, one module did not finish compiling in 14 minutes where `None` takes under a second. We can attach those modules if they help.

**Frequency**

1 of 10,000 generated kernels in one range of seeds (the other 9,999 agree with the interpreter); 0 of 20,000 in two other campaigns.

We have not tested Mesa `main`.

---

Sources in this repository: `docs/adr/0039-nvidia-local-array-and-single-trip-loop.md` (decisions 2 and 3), issue #196 item 1, `bench/results/2026-12-06/gpu-smith-adr-0039/` (`lavapipe-crash-seed-16991.min.oir`, `README.md`).
