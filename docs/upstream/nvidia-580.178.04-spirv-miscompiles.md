# Report text: three wrong results for valid SPIR-V compute shaders, NVIDIA Linux driver 580.178.04

**Not sent.** Decided by ADR-0051. Send only after the package of ADR-0051 decision 2 exists under `docs/upstream/nvidia-580.178.04-spirv-miscompiles/` and every `TO FILL FROM THE PACKAGE` below is replaced. To: `linux-bugs@nvidia.com`, or the Linux section of the NVIDIA developer forum.

---

**Subject:** Vulkan compute: three miscompiles of valid SPIR-V on 580.178.04 (GTX 1050 Ti), with minimal modules

**System**
- GPU: GeForce GTX 1050 Ti
- Driver: 580.178.04, Linux x86-64 (Pop!_OS 22.04)
- API: Vulkan compute, SPIR-V modules that pass `spirv-val --target-env vulkan1.2` (version: TO FILL FROM THE PACKAGE)
- Comparison: the same modules give the expected result on Mesa lavapipe (llvmpipe, Mesa 25.1.5, LLVM 15.0.7)

We generate SPIR-V directly from a compiler of our own and compare every device against a reference interpreter. Three shapes give a wrong value on this driver. Each is attached as a `.spv`, its disassembly, and a single-file C host that uses only the Vulkan API and prints the expected and the returned words.

**1. A store to a one-element local array is lost when it is read back through a non-constant index**

- Shape: an `OpVariable` of storage class `Function`, type array of 1 `int`. A value loaded from a push constant is stored to element 0 through an `OpAccessChain` with a constant index. Element 0 is then loaded through an `OpAccessChain` whose index is computed (`x & 0`), and written to the invocation's own word of a storage buffer.
- Launch: 3 workgroups of local size 7; push constant `0xffffffd3`.
- Expected: `0xffffffd3` in all 21 words (the load must return the stored value). lavapipe returns that.
- Returned by 580.178.04: `0x00000000` in all 21 words.
- What we found by varying the module:
  - also wrong: `uint` elements; the index as `id % 1` or `id & 0`; the store through the same computed pointer; arrays of 2 or 4 elements when only element 0 is written; the variable in storage class `Private`;
  - still wrong when only the stored value is rewritten (`OpCopyObject`, a copy through a scalar variable, `x + 0`, a pair of `OpBitcast`);
  - correct: a literal constant index; a stored value that is a constant, a buffer load, or derived from the local id; arrays whose elements are all written; a `Workgroup` array;
  - correct when the variable has an initializer (`OpConstantNull`). That is our workaround.
- Attached: TO FILL FROM THE PACKAGE (`local-array.spv`, `.spvasm`, `local-array.c`, output on both drivers)

**2. In a loop that runs once, a comparison with the complement of a `LocalInvocationId` component of a size-1 dimension is wrong**

- Shape: `LocalSize 1 1 1`. `v = OpNot(LocalInvocationId.x)`, which is `0xffffffff`. A loop with counter `i` from 0 while `i < 1`; in the body `OpIEqual(i, v)` is converted to an integer and stored to a buffer.
- Expected: 0 (0 is not equal to `0xffffffff`). lavapipe returns 0.
- Returned by 580.178.04: 1.
- What we found:
  - also wrong: `!=`, `>=`, `<`, `<=` in place of `==` (each result is the one for `i == v`); `v` as `id ^ 0xffffffff` or `0xffffffff - id`; the component in y with local size 4×1; the local id computed as `GlobalInvocationId - WorkgroupId * 1`; the condition in the header or after it; `OpPhi` or variables;
  - correct: the same comparison outside a loop; a loop that runs 2, 3 or 4 times; a workgroup of 4 invocations in that dimension; `v` as the constant `0xffffffff`, or as the complement of the workgroup id or of a buffer word;
  - correct with loop control `Unroll` or `DontUnroll` in place of `None`.
- Our workaround: we emit the constant 0 for a `LocalInvocationId` component whose `LocalSize` is 1.
- Attached: TO FILL FROM THE PACKAGE (`single-trip-loop.spv`, `.spvasm`, `single-trip-loop.c`, output on both drivers)

**3. `OpSRem` with a negative operand**

- Shape: `OpSRem` of two 32-bit integers, the divisor a constant.
- Expected: the remainder whose sign matches operand 1 (SPIR-V, `OpSRem`). lavapipe returns that.
- Returned by 580.178.04: TO FILL FROM THE PACKAGE (the operands, expected and returned words printed by the probe; our record says the result differs for negative operands, on both signednesses of the integer type)
- Our workaround: `x - (x / y) * y` with `OpSDiv`.
- Attached: TO FILL FROM THE PACKAGE (`srem.spv`, `.spvasm`, `srem.c`, output on both drivers)

We can test a candidate driver on the same machine. We have not tested a driver newer than 580.178.04.

---

Sources in this repository: `docs/adr/0039-nvidia-local-array-and-single-trip-loop.md` (decisions 1–3), `docs/adr/0027-cg-spirv-scaffold-interim.md` (decision 6), `cg-spirv/tests/common/corpus.rs@e9e67d4`, `driver_cases` (the two minimal kernels as Onuri IR, with launch sizes and inputs: `nv_local_array_seed_501` and `nv_loop_once_eq_not`, the kernel of seed 1188). Note: the record's `nvidia-seed-501.min.oir` (`bench/results/2026-12-06/gpu-smith/`), as first written by the test's reducer, was not a valid module (ADR-0039 Context); the corpus cases are the sources.
