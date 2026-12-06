# RFC-0015: Device code

- **Status:** Draft. Nothing here is implemented. Pass 1 (`6c89226`, 5 blocking) and pass 2 (`0c507e7`, 4 blocking) were applied. Pass 3 (`1356158`) found 3 more blocking findings, and the security review (CONSTITUTION 6.6) raised 5 objections. That crossed ADR-0025 decision 7's "RFC acceptance" stop line. The per-case decision is [ADR-0028](../docs/adr/0028-rfc-0015-stop-line.md), revised after its first judge run refuted it on ground 3 (`debates/stop-lines/0028/judge.md`). This revision narrows the RFC to a **closed v0 device profile** (section 3.1) and makes defensive lowering mandatory (section 6.3). Pass 4 runs only after the mechanized adversary of section 16.1 reports zero failures against the real implementation. The review records are in `debates/rfc-0015/`. Domain reviews have not run yet. **2026-12-07:** the five security objections and ADR-0028 are decided by the decision agent ([ADR-0046](../docs/adr/0046-rfc-0015-security-objections.md)); ADR-0028 is Accepted as amended there. Still needed before acceptance: the gate of 16.1 with zero violations, adversarial pass 4 and the security re-review on this text, and the domain reviews of section 15.
- **Author:** AI/GPU lane (RFC-A of ADR-0025 decision 9)
- **Reviewers:** core domains with veto (embedded, server, Android, AI/GPU; CONSTITUTION 6.3); Web (advisory); security (6.6)
- **Domain reviews requested:** core (embedded, server, Android), Web advisory, security
- **Depends on:** ADR-0025 (decisions 3, 5, 9), RFC-0001 (candidate A, ADR-0003), RFC-0005 (K1, §4.8), RFC-0009 §4.5, RFC-0012 (§4.1, §4.7.3), RFC-0013 (§5.5, §8.5)
- **Amends:** `spec/ir-v0.md` §3 (address spaces), §4 (Floats, Atomics, GPU), §5 (`workgroup`), §7 (`host.gpu`), §8 (verifier); RFC-0013 §8.5 ("No aliasing facts for backends"); RFC-0012 §4.1 ("Exact folding", the device half); RFC-0005 §4.5 (the `gpu` bullet) and its open item 7. It closes #115 and the open design item in `litmus/ai-gpu/l2-reduce.a.onu`. It proposes a different means for ADR-0003's kernel-aliasing condition, which is Lumina's (section 14.3).
- **Decides:** the IR, verifier, frontend and interpreter rules for code under `cap(gpu)`: address spaces, barrier uniformity, device traps, constant data, `&mut` buffers across invocations, workgroup size, structured control flow, atomic scopes and orders, and float rules. It does not decide the host API or the kernel ABI (RFC-B, section 12).

Citations are at `540cc3c` (the `main` this RFC starts from) unless noted. "The appendix" is the Vulkan Specification, appendix "Vulkan Environment for SPIR-V" (docs.vulkan.org/spec/latest/appendices/spirvenv.html, read 2026-12-04). "SPIR-V" is the SPIR-V Specification, unified (registry.khronos.org/SPIR-V/specs/unified1/SPIRV.html, read 2026-12-04). "Limits" is the Vulkan Specification chapter "Limits" (docs.vulkan.org/spec/latest/chapters/limits.html, read 2026-12-04), table "Required Limits".

## 1. Summary

`cg-spirv` can lower hand-written IR today (ADR-0025 decision 4). It cannot lower what the frontend emits for L1 and L2: kernel buffers come out as `ptr<f32, private>` (G2 is broken), every index is bounds-checked and every `+` traps, but SPIR-V has no trap, and a barrier is only checked at run time. This RFC makes the frontend's kernels lowerable and safe:

| # | Item | Decision (one line; within the v0 profile, 3.1) |
|---|---|---|
| 1 | Address spaces (G2) | Kernel buffers are `global`, `shared var` is `shared`, locals are `private`, constant data is a new `constant` space. Under `cap(gpu)` the verifier stops ignoring spaces. Helpers get their spaces by monomorphization, or by an explicit space in the type. No pointer passes through a block parameter or through memory, except one store to a private slot. A `cap(gpu)` function calls only `cap(gpu)` functions and no extern, and nothing calls a kernel. |
| 2 | Barrier uniformity (G3) | A static divergence analysis over the kernel, with calls inlined and private scalar slots promoted. A `gpu.barrier` in a block that is control-dependent on a divergent branch is a verify error. |
| 3 | Device traps | A trap never changes which barriers a workgroup reaches. A trap whose condition is uniform makes the whole workgroup return. Any other trap puts its invocation in *trapped mode*: global and shared writes are dropped, and the invocation skips each divergent region to its reconvergence point. A failing access, or any access outside its object or binding (checked on every access, not only by `bounds.check`), is skipped (a load yields zero). The whole workgroup ends at the first barrier after a trap. The launch fails with a trap record. |
| 4 | Constant data (#115) | `rodata` reached from `cap(gpu)` code is addressed as `ptr<T, constant>`. `cg-spirv` puts it in the module as a `Private` variable with a constant initializer. A denormal float constant under `cap(gpu)` is an error. |
| 5 | `&mut` buffers across invocations | A static rule, checked by the verifier. A written `global` buffer is accessed plainly only at the invocation's *own index* (with grid-uniform offsets), or only through atomics, whose results are unused under `cap(gpu)`. Shared memory follows a pairwise per-barrier-phase rule: reads, own-index accesses, and the tree-reduction pattern. Anything else is rejected. Shared memory starts zeroed, on the interpreter and the device. The interpreter detects races exactly, as a second check. |
| 6 | Workgroup size | `#[workgroup(x)]` or `#[workgroup(x, y)]` is required on a kernel. It becomes IR attribute `workgroup(x, y)` and SPIR-V `LocalSize`. A launch with another size, or a 1-D kernel on a 2-D grid, is a launch error. At most 128 invocations and 16 KiB of shared memory. |
| 7 | Structured control flow | Under `cap(gpu)`, IR guarantees a reducible CFG: every retreating edge targets a block that dominates its source. `cg-spirv` builds the merge blocks and may add empty blocks to do so. In `cap(gpu)` code, the frontend lowers `&&` and `\|\|` in conditions as branches. |
| 8 | Atomic scopes and orders (G7) | `workgroup` maps to `Workgroup`, `device` to `Device`. `system` and `seq_cst` stay valid IR, and `cg-spirv` rejects them (`unsupported_spirv`). Under `cap(gpu)`, a `workgroup`-scope atomic through a `global` pointer is a verify error. An acquire store or a release load is a verify error everywhere, which needs `atomic.load`/`atomic.store` to keep their order and scope in the IR. |
| 9 | Floats (G4) | IR float operations are individually rounded and never contracted or reassociated (`NoContraction` on every SPIR-V float instruction). `fdiv` lowers to an integer-only, correctly rounded division sequence (option (a) of ADR-0025 decision 5), so it is never `OpFDiv`. `f64` arithmetic stays `unsupported_spirv`. Denormals are counted by the interpreter, and an oracle comparison requires a count of 0. |

**Interpreter (section 11).** The interpreter is the oracle, so it gets each of these as a run-time model:
- address-space tags on objects;
- an exact race detector;
- trapped mode;
- the workgroup-size check;
- the denormal counter;
- the buffer-overlap check at launch;
- zero-filled shared memory;
- workgroup-wide trap propagation at barriers, and a step budget.

It keeps the run-time G3 check as a second line of defense.

**Scope (section 3.1, ADR-0028).** The rules hold for a closed v0 device profile, defined by an instruction whitelist. Every other form under `cap(gpu)` is a named error. Defensive lowering is mandatory: whole-span guards on every access, never elided on global memory.

**Shift-left (section 13).** A threat model and 83 attack programs for the v0 profile, each with an expected verdict. Each becomes a test when this RFC is implemented.

**Novelty budget: none.** Each rule has a precedent:
- WGSL rejects a barrier outside uniform control flow by a static uniformity analysis (W3C WGSL, "Uniformity Analysis");
- LLVM's divergence analysis computes sync dependence the same way;
- the own-index rule is a small, closed case of what GPU race verifiers (GPUVerify) prove in general.

These are background, not citations (no `document-id@commit`, CONSTITUTION 5.4). No decision rests on them alone.

## 2. Motivation

`oir dump litmus/ai-gpu/l1-matmul.a.onu` at `540cc3c` gives:
- `fn @matmul(%arg.a: ptr<f32, private>, …, %arg.c: ptr<f32, private>, …)`;
- 14 `bounds.check`s, 33 `.trap` arithmetic instructions and one `div.trap`;
- two `gpu.barrier`s inside a `while` loop whose counter lives in a stack slot (`%s16`);
- every `if a && b` lowered through a `bool` slot (`%s34`, `%s58`, `%s113`).

None of this can become valid SPIR-V as it stands.
- **No trap.** SPIR-V has no trap in compute. `OpKill` and `OpTerminateInvocation` are "only valid in the Fragment Execution Model" (SPIR-V, `OpKill`, `OpTerminateInvocation`).
- **Division by zero is undefined.** `OpUDiv` and `OpSDiv` have "Behavior is undefined if any component of Operand 2 is 0", and `OpSDiv` also for `MIN / -1` (SPIR-V, `OpSDiv`). A shift past the width gives poison (SPIR-V, `OpShiftRightLogical`).
- **Barriers need every invocation.** "When Execution is Workgroup or larger, behavior is undefined unless all invocations within Execution execute the same dynamic instance of this instruction" (SPIR-V, `OpControlBarrier`). An invocation that returned early, or that a trap stopped, leaves its workgroup in undefined behaviour at the next barrier.
- **The CFG must be structured.** The `Shader` capability needs structured control flow, with merge blocks that "must nest" (SPIR-V §2.11).
- **`fdiv` is not exact.** `OpFDiv` is "2.5 ULP" (the appendix, Table "Precision of Core SPIR-V Instructions"). ADR-0025 decision 5 made `fdiv` `unsupported_spirv` until this RFC.
- **There is no cross-device scope.** "Scope for memory must be limited to Device, QueueFamily, Workgroup, ShaderCallKHR, Subgroup, or Invocation" (the appendix, VUID-StandaloneSpirv-None-04638; `CrossDevice` is absent).
- **No sequentially consistent order.** "MemorySemantics with SequentiallyConsistent memory order must not be used in the Vulkan API" (VUID-StandaloneSpirv-MemorySemantics-10866).

The language side has the same gaps:
- G2 is not enforced (`spec/ir-v0.md` §7 `host.gpu`: "Address spaces (G2) are not enforced yet"), and `check::same_but_space` lets a `global` pointer pass where a `private` one is expected (`interp/src/check.rs`).
- G3 is checked only at run time (`spec/ir-v0.md` §4 GPU: "a static verifier check comes later").
- ADR-0003's kernel-aliasing condition is open (RFC-0013 §8.5, §14.2 item 1). Without it, "data-race freedom in safe code" does not hold on the GPU (ADR-0003). `interp/tests/gpu_l2.rs` records the known gap: "replacing the atomic with a plain `out[0] = out[0] + s[0]` gives the same result".
- A kernel can read a host `rodata` address (#115).

ADR-0025 decision 4 gates lowering the frontend's L1 and L2 output on this RFC's acceptance.

## 3. Requirements

- **R1 (G1–G7).** Every rule is checked at compile time where the domain's hard constraint asks for it: G2, and G3 ("rejected or flagged"). Run-time checks in the interpreter are a second line of defense, never the only one.
- **R2 (oracle).** For every program that this RFC accepts and whose oracle comparison the ADR-0025 exactness rule covers, the interpreter and a correct `cg-spirv` give the same observable results, bit for bit, traps included (CONSTITUTION 5.3). Runs where the interpreter reports a memory-safety error are excluded, because that error means the IR producer is wrong (pass 3, non-blocking 4). An access outside a binding is not such an error: both sides record an `extent` trap (6.3, attack T10).
- **R3 (no silent fallback).** Every construct `cg-spirv` cannot lower is a compile error naming the instruction and the function (`unsupported_spirv`, ADR-0025 5e). No host fallback (VALUES red flag).
- **R4 (no undefined behaviour reaches the device).** Every SPIR-V instruction whose behaviour the spec leaves undefined or poison for some inputs is guarded, or is unreachable by construction:
  - division by zero;
  - `MIN / -1`, in both `div.trap`/`rem.trap` and `div.wrap`/`rem.wrap` (`OpSDiv` is undefined for it in either mode; the wrap result is `MIN` for `div` and 0 for `rem`);
  - shifts past the width;
  - out-of-bounds access: every `global`, `shared`, `constant` and private-array access, atomics included, is guarded against its object's or binding's whole span, independently of `bounds.check` and of the host's length argument (section 6.3; ADR-0028 decision 2);
  - a barrier outside uniform control flow;
  - `seq_cst` and `CrossDevice`.
- **R5 (litmus).** L1 and L2, as written in `litmus/ai-gpu/` at `540cc3c`, are accepted with no source change except the added `#[workgroup(…)]` attribute. Each named divergent or racy variant is rejected at compile time.
- **R6 (AI-writability).** The common kernel requires no new spelling beyond `#[workgroup]`. Explicit spaces (`&global [T]`) and `gpu::workgroup_size(d)` exist but are optional. An agent should write the common kernel correctly on the first try. Errors name the rule, the instruction, the line, and a fix (CONSTITUTION 4.4).
- **R7 (zero cost when unused).** A kernel with no trap site pays nothing for traps: no `.trap` arithmetic, all bounds checks elided as provably in range, no explicit `trap`. In v0, zero cost holds only for a kernel with no `global` access and no other trap site. Every `global` access carries an unelided whole-span guard (ADR-0028 decision 2), and that guard can record an `extent` trap (6.3). So a kernel that touches `global` memory has a trap site, with the `trapped` flag, the record and, with barriers, the `trap_phase` word (judge run 2, D5). A kernel with no `fdiv` pays nothing for division. Host code and the other backends see no change except: the verifier rules that apply everywhere (atomic orders, section 10.1; no `call` of a kernel, section 4.3); and the IR change that gives `atomic.load` and `atomic.store` an order and a scope, which touches every backend's `match` arms (section 10.1). No host program changes its image: the `&&`/`||` lowering change applies to `cap(gpu)` code only (section 9.2).

### 3.1 The closed v0 device profile (ADR-0028 decision 1)

The rules of sections 4–10 are stated for a **closed set of IR forms**. Under `cap(gpu)` the verifier accepts only the forms below. Anything else is a named error, either `gpu_form` (the verifier) or `unsupported_spirv` (the backend), with an issue and an open item in 8.6. So IR from any producer is either rejected by the profile, or every rule of this RFC holds for it. No rule depends on which frontend made the IR.

| Area | Accepted in v0 | Outside the profile (`gpu_form`) |
|---|---|---|
| Kernel parameters | scalars (integers, `bool`, `f32`); pointers `ptr<S, global>` to a scalar element type `S` (a slice), each with its `u32` length | structs, arrays by value, pointers to aggregates, pointers to pointers: nothing in a kernel buffer is a pointer (security objection 4) |
| Pointers in memory | a pointer stored only to a promotable private slot (4.3) | every other pointer-typed `load` or `store` |
| Address arithmetic on `global` and `shared` | `elem.addr` only | `field.addr` on `global` or `shared` memory (pass 3, B2) |
| Nested arrays (`shared`, `private`, `constant`) | every index into a fixed-size inner dimension is a constant in range, or is dominated by a `bounds.check` against that dimension's length | an inner index with neither (pass 3, B2: the interpreter's flattened slots and SPIR-V's per-dimension access would otherwise disagree) |
| Bulk copies | `copy.bytes` between `private` objects (if `cg-spirv` lowers it to `OpCopyMemory`, the instruction needs no `NonPrivatePointer`, which applies only to `Workgroup` and `StorageBuffer` memory; pass 3, non-blocking 8) | `copy.bytes` with a `global` or `shared` source or destination (pass 3, B3) |
| Atomics | `atomic.rmw` with a commuting operation (`add` in IR v0; `min`, `max`, `and`, `or`, `xor` when IR gains them), result unused, one operation kind per object per phase | `atomic.load`, `atomic.store`, `atomic.cmpxchg`, non-commuting `atomic.rmw`, a used result (pass 3, B1; replaces pass 2's narrower N3 rule) |
| Private memory | `stack.alloc`, **zero-initialized** on the interpreter and the device (security objection 3). This also defines the load of a slot that a trapped frame never stored, because both of the stores were in arms of a skipped divergent branch: it reads 0 (pass 3, non-blocking 6) | — |
| Float atomics | `atomic.rmw add` on `f32`, flagged `order_dependent` (L2a only) | — |

**What the profile costs.** L1 (candidates A, B and C), L2, and every kernel variant in `interp/tests/gpu_l1.rs` and `gpu_l2.rs` lie inside it unchanged. This was checked on `main` at `6aa5cf0` by compiling each source and each test's source replacement, and searching the kernels' IR:
- none contains `field.addr`, `copy.bytes`, `atomic.load`, `atomic.store`, `inttoptr` or a volatile access;
- kernel parameters are scalar pointers with `u32` lengths, and `u32` scalars;
- the only atomic is L2's `atomic.rmw add` with an unused result;
- every private slot is a scalar.

R5 holds.

**The instruction whitelist (ADR-0028 judge run 1).** The table above restricts areas; this list closes the profile. Under `cap(gpu)` the verifier accepts exactly these instructions, with the restrictions of the table. Every other instruction is `gpu_form`, including any instruction IR gains later until this list names it (for example `bitcast`, or a `select` of pointers).

| Kind | Instructions |
|---|---|
| Values | `const`; `add sub mul div rem` (`.wrap`, `.trap`); `and or xor not shl shr`; `eq ne lt le gt ge`; `zext.T sext.T trunc.T`; `fadd fsub fmul fdiv fneg` and float comparisons on `f32`; `fcvt` between integers and `f32` |
| Memory | `stack.alloc`; `load`, `store`; `elem.addr`; `field.addr` (private and constant only); `copy.bytes` (private only); `bounds.check`; `global.addr` (of `rodata` only) |
| Atomics | `atomic.rmw add` with an unused result |
| GPU | `gpu.local_id`, `gpu.workgroup_id`, `gpu.barrier`, `gpu.shared_alloc` |
| Calls | `call` of a `cap(gpu)` function |
| Terminators | `br`, `cond_br`, `switch`, `ret`, `trap`/`trap N`, and `unreachable`, which lowers as a trap site, never as `OpUnreachable` |

Outside the list (`gpu_form`) are, among others:
- `bitcast`, `inttoptr`, `func.addr` and the `fnptr.*` forms;
- `call_indirect` and `call_extern`;
- `heap.*`, `volatile.*`, `drop`;
- `atomic.load`, `atomic.store`, `atomic.cmpxchg` and `fence`;
- `critical.*`.

**Why the scope is cut, and the principle-3 debt (ADR-0028 decision 1).** This cut rests on two sources:
- CONSTITUTION 3.3: a stop line is where "scope is cut";
- ADR-0025 decision 7: the per-case ADR "decides scope or the next step".

It does not rest on a claim that ADR-0007 principle 3 is inapplicable. Some excluded forms are safe programs that a more precise checker could admit, for example a struct buffer written at `c[gid].x`, or a `copy.bytes` into an own strided range. Excluding them is a principle-3 debt. The debt is recorded per form in 8.6 item 3. Each form comes back by an RFC amendment with its own adversarial pass.

## 4. Item 1: address spaces (G2)

### 4.1 Problem

- **Spaces are lost in lowering.** G2: "Pointers/references carry global/shared/private address space in their type; mixing them is a compile error." Today:
  - the frontend lowers every reference to `ptr<T, private>`, kernel buffer parameters included (`front/lower.rs`, the `Space::Private` sites);
  - `gpu.shared_alloc` already gives `ptr<T, shared>` (`check.rs`, `GpuSharedAlloc`);
  - `check::same_but_space` ignores spaces at calls, "CPU memory is flat".
- **SPIR-V needs them.** The spaces map to storage classes (ADR-0025 5e): `StorageBuffer`, `Workgroup`, `Function`. Logical addressing gives no generic pointer: `Generic` is not in the Vulkan storage-class list (the appendix, VUID-StandaloneSpirv-None-04643).
- **Pointers cannot be chosen at run time.** Without `VariablePointers`, a pointer cannot be selected by a φ or stored to memory and reloaded.

### 4.2 Options

| | Option | For | Against |
|---|---|---|---|
| a | Spaces written in every source type (`&global [f32]`) | explicit; matches G2's wording | every kernel and helper signature changes; L1/L2 change (R5); agents must learn a spelling that is "decided last" (CONSTITUTION 4.1) |
| b | Spaces inferred: kernel parameters are `global`, `shared var` is `shared`, locals `private`; a `cap(gpu)` helper is monomorphized per combination of argument spaces; an explicit space in the type is allowed and then checked | L1/L2 unchanged; one canonical form for the common case; the IR still carries a space on every pointer | code size grows with the number of space combinations, bounded by the call sites |
| c | A generic pointer resolved by `cg-spirv` | no frontend change | not available under Vulkan logical addressing (no `Generic`); breaks G2 ("mixing is a compile error") |

### 4.3 Decision: (b)

**Frontend.**
- **Kernel parameters.** A `&[T]` or `&mut [T]` parameter of a `#[handler(kernel)]` function lowers to `ptr<T, global>` and its `u32` length, as today but with `global`. By-value scalar parameters are unchanged.
- **`shared var`** lowers to `gpu.shared_alloc`, which gives `ptr<T, shared>` (unchanged).
- **Locals** (`let`, `var`, temporaries) are `stack.alloc`, so `ptr<T, private>`.
- **`const` arrays and text literals** reached from `cap(gpu)` code give `ptr<T, constant>` (section 7).
- **Monomorphization.** A `cap(gpu)` helper whose reference parameters receive pointers of different spaces at different call sites is emitted once per combination, as `@f.g`, `@f.s`, `@f.p` or `@f.c` per parameter, in parameter order (`@dot.gs`).
  - A combination nobody calls is not emitted (`ir::prune`).
  - A helper with no reference parameter is emitted once for device callers. Host callers still get their own `@f.h` instance (below). No instance is shared between host and device code (`gpu_shared_instance`; pass 3, non-blocking 9).
- **Explicit spelling.** `&global [T]`, `&shared [T]`, `&private [T]` and `&constant [T]` are allowed in `cap(gpu)` signatures. The spelling is temporary (CONSTITUTION 4.1). A parameter with an explicit space is not monomorphized: a call that passes another space is `gpu_space_mismatch`.
- **Host code calling a `cap(gpu)` helper.** Code outside `cap(gpu)` keeps the flat model: every pointer it passes is `private`. The helper gets a separate *host instance* `@f.h`, distinct from the device instance `@f.p…` that a kernel would get for private arguments. Device code is a `handler(kernel)` and the functions it reaches; a host instance is never device code. In a host instance, `rodata` stays `private`, and neither the `constant` space nor `gpu_denormal_const` (section 7) applies, so host backends see no new space. The frontend always emits `@f.h` for host callers, even when its body would equal a device instance, and the verifier checks that no function is reached both from a kernel and from host code (`gpu_shared_instance`, pass 2).

**IR (`spec/ir-v0.md` §3).**
- `space` ∈ `private`, `global`, `shared`, `constant`, `host`.
- `constant` is read-only device data (section 7). A store, `volatile.store`, atomic, or `copy.bytes` destination through a `constant` pointer is a verify error. This is the `rodata` rule extended.

**Verifier, under `cap(gpu)`** (every function with `cap(gpu)`, and every function it calls, which must be `cap(gpu)` by the first row):

| Rule | Error |
|---|---|
| **A `cap(gpu)` function calls only `cap(gpu)` functions, and makes no `call_extern`** (no device externs in v0; GPU intrinsics are instructions, not externs). New: today `check.rs` (line 463 at `540cc3c`) tests `is_no_heap()`, which is `no_heap \|\| gpu`, so a kernel may call a `no_heap` function or a `no_heap` extern | `capability` (`gpu`) |
| **Every function: no `call` names a `handler(kernel)` function.** A kernel is entered only by a launch. New: `check` accepts such a call today | `kernel_called` |
| Host code (not device code) calls no function that reaches `gpu.local_id`, `gpu.workgroup_id`, `gpu.barrier` or `gpu.shared_alloc` | `gpu_intrinsic_on_host` |
| Every operand's pointer type matches exactly, space included, at calls, `ret`, block arguments, `store`, `copy.bytes`, `select`-like flows and atomics. `same_but_space` does not apply when the caller or the callee is `cap(gpu)`. A host caller (not `cap(gpu)`) may pass `private` where the helper's instance is `private` only | `gpu_space_mismatch` |
| `host` pointers, `inttoptr`, `volatile` pointers | `capability` (`gpu`) (`inttoptr` and `volatile` are already rejected, RFC-0014 §1; the rule is restated) |
| No block parameter has a pointer type. After inlining (section 5.3), a helper that returns a pointer from more than one `ret` makes such a parameter; the error then says "a function that returns a reference under `cap(gpu)` must return it from one `return`" | `gpu_pointer_phi` |
| A pointer value is stored only into a *promotable private slot*. That is a `stack.alloc` of pointer type whose result is used only as the pointer operand of `load` and `store`, stored exactly once, with that store dominating every load | `gpu_pointer_in_memory` |
| `elem.addr` and `field.addr` keep the space of their operand (already true) | — |
| An atomic's pointer is `global` or `shared` | `gpu_atomic_space` |
| `global.addr` of a non-`rodata` global | `global_in_kernel`. Today the frontend checks this (RFC-0012 §4.7.3); the verifier now checks it on IR from any producer |
| In device code, `global.addr` of a `rodata` gives `ptr<…, constant>`; outside device code, `ptr<…, private>`. Checked by the verifier, not only produced by the frontend (pass 2) | type error otherwise |
| In device code, no float `const` operand is denormal (section 7.3). A verifier rule too, so IR from any producer is checked (pass 2) | `gpu_denormal_const` |
| No function is reached both from a `handler(kernel)` and from host code (an `entry`, an `export`, a non-kernel handler) | `gpu_shared_instance` |
| Under `cap(gpu)`, the result of `atomic.rmw` is unused | `gpu_atomic_result` |
| Every form outside the closed v0 profile (section 3.1): non-scalar kernel parameters, pointer-typed loads and stores other than promotable slots, `field.addr` on `global`/`shared`, unchecked inner-dimension indices, `copy.bytes` on `global`/`shared`, `atomic.load`/`atomic.store`/`atomic.cmpxchg`, non-commuting or mixed atomic operations on one object in one phase | `gpu_form`, naming the form and its open item (8.6) |
| `stack.alloc` in device code is zero-initialized (on the interpreter and the device: `OpVariable` `Function` with an `OpConstantNull` initializer) | — (semantics, security objection 3) |

Why the two pointer rules: SPIR-V logical addressing cannot select or store a pointer without `VariablePointers`, which this RFC does not require. The frontend's `var r: &[T] = …; r = …;` in a kernel becomes `gpu_pointer_in_memory`, with a fix hint: "index one buffer, or split the code path" (open question 4.6.2).

**SPIR-V mapping (for `cg-spirv`; informative).**

| IR space | Storage class |
|---|---|
| `global` | `StorageBuffer` (a kernel buffer parameter; how it is bound is RFC-B) |
| `shared` | `Workgroup` |
| `private` | `Function` |
| `constant` | `Private` with a constant initializer (section 7) |

`cg-spirv` inlines every call: G1 forbids recursion, so the call graph is a DAG. Logical-addressing limits on pointer arguments then never arise. The IR keeps calls.

### 4.4 Interpreter

- Each memory object gets a space tag:
  - `Memory::alloc_array` from a host launch: `global`;
  - `gpu.shared_alloc`: `shared`;
  - `stack.alloc`: `private`;
  - `rodata`: `constant` (when reached from `cap(gpu)` code);
  - the rest: `private`.
- During a launch, a `load`, `store` or atomic through a value of type `ptr<T, S>` that resolves to an object of another space is a run-time error `G2: …`. It is a backstop for the verifier: verified IR never reaches it.

### 4.5 Tests

- **Must accept:**
  - L1 and L2 (their IR shows `ptr<f32, global>` for `a`, `b`, `c`, `xs`, `out`);
  - a helper `fn dot(x: &[f32], y: &[f32]) -> f32` called with (`global`, `shared`) and with (`shared`, `shared`), which emits `@dot.gs` and `@dot.ss`;
  - the same helper called from host code, which emits `@dot.h` (host instance; `rodata` in it stays `private`).
- **Must reject:**
  - explicit `&shared [f32]` given a `global` buffer (`gpu_space_mismatch`);
  - a pointer block parameter (`gpu_pointer_phi`, hand-written IR);
  - `var r = &a; if c { r = &b; }` in a kernel (`gpu_pointer_in_memory`);
  - storing a `&s` (shared) into a private array of pointers (`gpu_pointer_in_memory`);
  - an atomic on a `private` pointer (`gpu_atomic_space`);
  - a store through `constant` (verify error);
  - IR with `global.addr @g` of a `global` in a kernel (`global_in_kernel`);
  - `ptr<…, host>` in a kernel signature;
  - a kernel calling a `no_heap` (not `cap(gpu)`) function, and a kernel calling a `no_heap` extern (`capability`; attacks C1, C2);
  - host code calling a kernel with `call` (`kernel_called`; attack C3);
  - a helper `fn pick(a: &[f32], b: &[f32], c: bool) -> &[f32] { if c { return a; } return b; }` called from a kernel (`gpu_pointer_phi`, one-`return` message).
- **Conformance:** one test per illegal pair of the 4 × 4 spaces at a call (ADR-0025 5e, "one conformance test per illegal mix").

### 4.6 Open questions

1. **Monomorphization blow-up.** Each helper parameter can take up to 4 spaces. If a real kernel library hits a code-size problem (the 8 KiB module cap, ADR-0025 5c), an explicit-space signature is the fix. Measured at the first library.
2. **`VariablePointers`.** Pointer selection (`gpu_pointer_phi`, `gpu_pointer_in_memory`) could be allowed where the device reports `variablePointersStorageBuffer`. Deferred until a program needs it.

## 5. Item 2: barrier uniformity (G3)

### 5.1 Problem

- G3: "a barrier in divergent control flow is rejected or flagged". ADR-0025 5e: "a `gpu.barrier` reachable under non-uniform control flow is a compile-time error; L1 and L2 are accepted; the divergent variants … are rejected statically."
- The ADR's sketch of uniform values is: "depending only on kernel scalars, workgroup ids and constants". The frontend keeps loop counters in stack slots (`%s16` in L1, `%s19` in L2), so a rule over SSA values alone rejects both litmus programs.

### 5.2 Options

| | Option | For | Against |
|---|---|---|---|
| a | Syntactic: a barrier only at the kernel's top level or in a `while` whose condition is "uniform-looking" source | trivial | rejects L1 and L2's barrier-in-loop; misses divergence through `var` and `&&` |
| b | Dataflow divergence analysis on the IR (WGSL- and LLVM-style), over the kernel with calls inlined and promotable private slots treated as SSA variables | precise; IR from any producer is either rejected by the profile (3.1) or analysed by the same rules (CONSTITUTION 4.5); one analysis serves items 3 and 5 | more code (~600 lines estimated) |
| c | Programmer-asserted uniformity (`#[uniform]` on values) | precise where used | unchecked assertions are unsafe; new syntax |

### 5.3 Decision: (b)

The analysis runs in `check` (new module `check::gpu`), on each `handler(kernel)` function, after `verify`.

**The analysed form.**
1. **Inlining.** Calls are inlined (G1: no recursion, so this is finite). Analysis results map back to the source instructions.
2. **Promotion.** A *promotable slot* is a `stack.alloc` of a scalar or pointer type whose result is used only as the pointer operand of `load` and `store`. Each is treated as a variable, and SSA is built over it (block parameters as φ). The IR is not changed. The frontend's `var`s and `&&` temporaries are promotable.
3. **Traps.** Blocks that end in `trap` are removed from the CFG used for post-dominators and control dependence, so `if d { trap }` adds no control dependence. A trapped invocation that reaches such a block continues at the reconvergence point of the branch that leads to it (section 6). `bounds.check` and `.trap` instructions are not control flow (section 6).

**Lattice.** Each value is `U` (uniform within the workgroup) or `D` (divergent). Each block is under uniform or divergent control.

| Value | Class |
|---|---|
| `const`, kernel parameters (scalars, buffer pointers, lengths), `gpu.workgroup_id`, `gpu.shared_alloc`, `global.addr`, `stack.alloc` | `U` |
| `gpu.local_id` | `D` |
| `load` from memory other than a promoted slot; every atomic result | `D` |
| Any other instruction | `D` if any operand is `D`, else `U` |
| Block parameter (or promoted-slot φ) | `D` if any incoming value is `D`, **or** the block is a *join* of a divergent branch (sync dependence), **or** it carries a value out of a loop with a divergent exit (temporal divergence) |

**Grid-uniform values (pass 2, N1).** A second, stricter class `GU` holds values that are equal in every invocation of the *launch*:
- constants, kernel scalar parameters and buffer lengths;
- values computed only from them, including through promoted slots under control that depends only on `GU` values.

A value that depends on `gpu.workgroup_id` is never `GU`: it is `U` within one workgroup but differs between workgroups. Rule G (section 8.3) needs `GU`; barriers and rule S need only `U`.

**Definitions.**
- **Divergent branch.** A `cond_br` or `switch` whose condition is `D`, or that sits in a block under divergent control.
- **Join of branch T.** A block reachable from two different successors of T by paths that meet first at it, with T not dominating it through a single successor (LLVM's "join points"). A φ there merges values from the different sides.
- **Divergent control.** A block is under divergent control when it is control-dependent, transitively, on a divergent branch. Control dependence is computed from post-dominators on the analysed CFG.
- **Fixpoint.** These rules are monotone in `U → D`. The analysis iterates to a fixpoint.

**The rule.** A `gpu.barrier` in a block under divergent control is a verify error:

```json
{"error": "gpu_barrier_divergent", "fn": "@matmul", "at": "l1.onu:26", "branch": "l1.onu:26",
 "cond": "%t200 = eq %t3, %t201", "why": "depends on gpu.local_id", "rule": "G3"}
```

The error names the barrier, the divergent branch it depends on, and the chain from the condition back to a `D` seed (`gpu.local_id`, a load, an atomic).

`gpu.barrier` stays allowed only directly in a kernel (`spec/ir-v0.md` §4). Inlining does not change that rule: a helper still may not contain a barrier.

**Why L1 and L2 pass.**
- L1's loop condition `t < (k + 3) / 4`:
  - `t` is promoted slot `%s16`;
  - its stores are `const 0` and `t + 1`, both under uniform control;
  - `k` is a parameter.
  - So the loop branch is `U`.
- L1's inner `if row < m && …` arms are divergent, but no barrier is inside them. The barrier at `^b66` post-dominates them.
- L2's `stride` is promoted slot `%s19`: `const 32`, then `stride / 2` under uniform control. So the tree loop's branch is `U`. The `if lid < stride` arm has no barrier.

**What it rejects that is safe (false positives, documented).** Each is a precision gap, not a soundness one, and each has a one-line fix.
- `var u = 0; if lid == 0 { u = 1; } else { u = 1; } if u == 1 { barrier(); }`: rejected by sync dependence. Fix: compute `u` without the branch.
- A value loaded from a buffer that every invocation reads at the same index: loads are always `D`. Fix: pass the value as a kernel scalar.
- A helper's result that depends only on uniform arguments but loads from a `constant` table: `D`, because the load is a load. Open question 5.6.1.

ADR-0007 principle 3 asks to make a checker precise rather than reject safe code. These three are recorded in 5.6, to be made precise when a program needs it.

### 5.4 Interpreter

- The run-time check in `launch_groups` stays: "not every invocation of the workgroup reached the same barrier (G3)". With the static rule, verified IR never reaches it. If it fires, the static analysis has a bug, and the run fails.
- The interpreter also uses the analysis's results (`check::gpu::Uniformity`) for trapped mode (section 6.4). One analysis feeds the verifier, the interpreter and `cg-spirv`.

### 5.5 Tests

- **Must accept:**
  - L1 a/b and L2 a;
  - a barrier after a divergent `if` that reconverges;
  - a barrier in a loop whose counter is a `var` that a uniform loop updates;
  - a barrier in a loop whose bound is `workgroup_id`-dependent;
  - a barrier after `if wg == 0 { … }` (`U`: depends only on `gpu.workgroup_id`).
- **Must reject** (`gpu_barrier_divergent`):
  - the two variants in `gpu_l1.rs` and `gpu_l2.rs`, now at compile time (the tests change from `launch(..).unwrap_err()` to `check(..).unwrap_err()`);
  - `while i < lid { barrier(); i += 1; }`;
  - `if lid == 0 { return; } barrier();`;
  - divergence through a `var` (`var d = lid; if d < 2 { barrier(); }`);
  - through `&&` (`if wg == 0 && lid == 0 { barrier(); }`);
  - through a shared-memory load (`s[0] = lid; barrier(); if s[lid] == 0 { barrier(); }`);
  - through a helper returning `gpu::local_id(0)`;
  - through an atomic result;
  - through a loop with a divergent exit whose counter is used after it (`while x[lid] > 0 { j += 1; … } if j > 3 { barrier(); }`).
- **Fuzz:** the `irsmith` `gpu` profile (ADR-0025 5b) generates barriers under random control flow. Each program the verifier accepts runs on the interpreter with the run-time G3 check, and must never fail it (0 fires in the 10,000-program campaign).

### 5.6 Open questions

1. **Uniform loads.** A load from `constant` memory at a `U` index is `U`. So is a load from a read-only `global` buffer (section 8) at a `U` index. Both are sound, because nothing writes that memory during the launch. Proposed for the first implementation PR if L1/L2-sized programs need it; otherwise deferred.
2. **Subgroup operations** would need a second, subgroup-scope uniformity. Not in IR v0.

## 6. Item 3: traps on the device

### 6.1 Problem

**What can trap.** RFC-0005 K1: a panic is an IR `trap`, and there is no unwinding. RFC-0005 §4.5: "`gpu`: `trap` ends the kernel launch; the host sees a launch error". §4.8: "Where a backend has no trap (SPIR-V), its fallback is visible in source and in the trace." In a kernel, the trap sites are:
- `trap`/`trap N` terminators (`panic`, `unwrap`, an `Err` path);
- `bounds.check`;
- `add/sub/mul.trap` overflow;
- `div`/`rem` by zero and `MIN / -1` in trap mode;
- shift amounts not less than the width;
- `fcvt` float-to-int on NaN or out of range.

**What goes wrong on the device.** SPIR-V compute has no instruction that stops an invocation, other than returning. An invocation that returns while the rest of its workgroup later executes a barrier is undefined behaviour (section 2). In practice that is a hang or a lost device. A naive "record and return" therefore turns a bounds failure into a GPU hang: attack T1 in section 13.

**What the interpreter does today.** It aborts the whole launch at the first trap (`launch_groups`, the `?` on `run_frame`).

### 6.2 Options

| | Option | For | Against |
|---|---|---|---|
| a | Record and return | simplest | UB at the next barrier (hang or device loss); fails R4 |
| b | Record and stop *every* invocation of the workgroup at the next barrier (a flag in shared memory read after each barrier) | early exit | needs a shared flag and a check after each barrier; still UB if the trap is followed by no barrier but others wait at one reached later on another path; a trap inside a divergent loop keeps looping on garbage values |
| c | **Trapped mode.** A trap whose condition is uniform returns the whole workgroup together. Any other trap records, then the invocation runs on with global and shared writes dropped and divergent regions skipped, so it reaches exactly the barriers its workgroup reaches | no UB; terminates whenever the trap-free program terminates (below); no extra memory except the record; zero cost in kernels without trap sites (R7) | costs one predicate per global or shared write, and one branch per divergent region header, in kernels with trap sites |
| d | Forbid traps in kernels (wrapping arithmetic, no bounds checks) | no runtime cost | unsafe (out-of-bounds access on the device is undefined without `robustBufferAccess`); breaks RFC-0001 §4.5 bounds safety |

### 6.3 Decision: (c)

**Classification.** Each trap site is classified by section 5's analysis:
- **Uniform site.** The trap's condition depends only on `U` values (for a terminator, the branch that reaches it is `U`), and the site is under uniform control. A `trap` block reached by several edges is classified per arriving edge: it is a uniform site when entered through a `U` edge under uniform control, and a divergent site otherwise (pass 3, non-blocking 5). Every invocation of the workgroup reaches the same dynamic instance and computes the same condition, so either all trap there or none does.
- **Divergent site.** Every other site.

**Semantics** (normative, `spec/ir-v0.md` §4 "GPU", new paragraph "Traps in a kernel launch").
1. **Recording.** An invocation that traps writes a trap event: the kind, the `trap N` code (or none), the site (function and line), its workgroup id and its local id. Only its first trap is recorded. After that it is *trapped*.
2. **Uniform site:** every invocation of the workgroup traps there together and returns. Because all of them leave at the same dynamic instance, none waits at a later barrier. Every invocation first runs up to the site, so the effects of the instructions before it in that phase happen for every invocation, as on the device.
3. **Divergent site:** the invocation is trapped and keeps running, with these changes.
   - (i) Its `store`, `copy.bytes` writes and atomics to `global` or `shared` memory have no effect. An atomic's result is 0.
   - (i′) An access whose `bounds.check` failed is skipped, in any space: a load yields the zero of its type, and a store does nothing. It is not redirected to another index. (With an empty buffer there is no index to redirect to.)
   - (ii) At every divergent branch (section 5) it goes directly to that branch's reconvergence point: the immediate post-dominator on the analysed CFG. Each block parameter there gets the zero of its type, which is safe because pointer block parameters do not exist under `cap(gpu)` (section 4). For a divergent loop, that point is the loop's exit, so a trapped invocation never iterates a divergent loop.
   - (iii) A `trap` terminator reached by a trapped invocation, or at a divergent site, continues at the reconvergence point of the branch that leads to it.

   Trapped mode is defined by these effects. What a trapped invocation computes privately is not observable: the observable results are `global` and `shared` memory, the trap record, and barrier participation. An implementation may skip at the divergent branch itself (the interpreter) or at the next divergent construct header (`cg-spirv`, below); both give the same observable results, because between the two points the invocation writes nothing visible and reaches no barrier.

   Private memory, promoted slots and uniform control flow are unchanged. A trapped invocation therefore computes every `U` value exactly as the others do, takes every uniform branch the same way, and reaches the same barriers the same number of times.
4. **The workgroup ends at the next barrier** (pass 2, N2). A trap in phase `k` (the count of barriers its invocation has passed) records `k` in a per-workgroup word `trap_phase`, keeping the minimum. After every barrier, each invocation reads `trap_phase`. If it is `≤` the number of the phase that barrier ended, the whole workgroup returns there, together.
   - All readers after one barrier see the same decision. Every trap in a phase `≤ k` was written before that barrier. A trap written meanwhile by a faster invocation is in phase `k + 1` or later, which does not meet the test.
   - Without this, an untrapped invocation could wait forever after a barrier for a value the trapped invocation would have written (attack T9).
   - `cg-spirv`: `trap_phase` is one `Workgroup` word that `cg-spirv` adds; it is not a `gpu.shared_alloc`. It is zeroed by the same `OpConstantNull` initializer or zeroing prologue as shared memory (section 8.3), so a kernel with trap sites and barriers but no shared memory still gets the initializer or the prologue. `0` must mean "none": a trap stores `0xFFFF_FFFF − k` with `OpAtomicUMax`, and readers decode it. Since `k` saturates at `2³² − 2`, the stored value is never 0. Only kernels with trap sites get the word and the read after each barrier. In v0 that includes every kernel with a `global` access, because its guards can record `extent` (R7).
5. **The launch fails.** If any invocation trapped, the launch returns a trap error (section 6.5). The contents of the launch's written buffers are unspecified but in bounds: every write that took effect passed its bounds check. The memory is not corrupted, and no read or write left the buffers.

**Why this is barrier-safe.**
- A barrier is only under uniform control (section 5). A trapped invocation follows uniform control exactly: `U` values never depend on memory loads, atomic results, or values from divergent regions, and those are the only things trapped mode changes.
- A trapped invocation leaves a divergent region only at its reconvergence point. That is also where untrapped invocations of the region arrive.
- A uniform trap removes the whole workgroup at once.

**Why it terminates** (reworded in pass 2). The claim is conditional: a launch with a trap terminates whenever the same launch without trapped mode would terminate for every invocation, given the values each invocation reads.
- A trapped invocation runs only uniform control flow, plus straight-line code from the trap site to the next divergent branch. A uniform loop iterates as often as in the untrapped invocations, because its values are `U`. A uniform trap inside a uniform loop (`t + 1` overflowing) ends the workgroup at once.
- An untrapped invocation could only wait on a trapped one through memory. Within one phase, rules G and S and the atomic rules (section 8.3) forbid reading another invocation's same-phase write and reading atomic results, so no such wait is accepted. Across a barrier, the workgroup ends at the first barrier after the trap (item 4).
- Across workgroups, no invocation can wait on another workgroup: global memory is own-index, read-only or atomic-only, and atomic results cannot be read (section 8.3).
- A loop that never terminates without any trap is not a trap: the device reports a lost device (below), and the interpreter stops at its step budget (section 6.4).

**Results of a trapping instruction.** The instruction still gives a value, which a trapped invocation goes on with:
- `add.trap`, `sub.trap`, `mul.trap` on overflow: the wrapping result (as `.wrap`);
- `div.trap`/`rem.trap` by zero: 0; `MIN / -1`: `MIN` for `div`, 0 for `rem`;
- a shift by the width or more: 0 (`shl`, logical `shr`) or the sign fill (arithmetic `shr`);
- `fcvt` float to int on NaN or out of range: 0;
- a failed `bounds.check`: no value; the access it guards is skipped (i′).

At a uniform site these values are never used, because the workgroup returns.

**What is not a trap.** An infinite loop, or a launch the driver times out, is a device error, not a trap. Reporting it is RFC-B's (`VK_ERROR_DEVICE_LOST` to a `Result`).

**`cg-spirv` lowering (informative; the equivalence with the semantics is a test, 6.6).**
- **State.** A `Function`-class `bool` `trapped`, initially false.
- **Uniform site:** the guarded condition branches to a block that writes the record (below) and executes `OpReturn`. The record write is under `!trapped`. An invocation already trapped at an earlier divergent site returns with the workgroup but records nothing new. Otherwise it could report the uniform site as its own event through the 64-bit `UMin`, an event the interpreter never recorded (pass 3, non-blocking 1).
- **Divergent site:** write the record, set `trapped`, then continue.
  - Every instruction with undefined behaviour is given a defined result (above) without executing the undefined case:
    - an access whose bounds check failed sits in a selection construct and is not executed; a load's result is the zero constant (`OpPhi` at the merge);
    - a zero divisor is replaced by 1, and the result is then selected to 0;
    - a shift amount is masked, and the result selected;
    - a float-to-int conversion converts a constant in range, and the result is selected to 0.
  - The code runs on until the next divergent branch. There `OpSelectionMerge`/`OpLoopMerge` headers branch to their merge block when `trapped` is set. That is a structured exit (SPIR-V §2.11.3, "Breaking from a selection construct", "Breaking from the innermost loop").
- Every `global` or `shared` store and atomic is wrapped in `if !trapped`.
- After each barrier, the `trap_phase` read and the conditional `OpReturn` (item 4).
- A kernel with no trap site gets none of this (R7).

**Defensive lowering, mandatory in v0 (ADR-0028 decision 2; security focus, section 15).** It replaces pass 2's "extent guards, elided where provable".
- **One access form.** `cg-spirv` lowers every `global`, `shared`, `constant` and private-array access, atomics included, to one flat element offset into a runtime array (`global`) or a one-dimensional array (the others). Per-dimension access chains are not emitted. The interpreter's flattened slots and the device then address the same element (pass 3, B2; security objection 2).
- **Whole-span unsigned guards.**
  - The guard checks the access's whole span `[off, off + size)`, with `off` and `size` in elements of the flat array. It is computed as unsigned 64-bit, from the classified index (8.3) converted with its signedness, so no wrap or negative offset passes.
  - For `global` buffers, the extent is `min(OpArrayLength, len)`: the number of elements `OpArrayLength` reports for the bound runtime array, cut to the length argument. It is computed once per buffer at kernel entry (ADR-0046 decision 1; the security review's own wording for objection 1). The length argument can only shrink the extent, never widen it, so nothing is trusted from the host. The device's extent is then the interpreter's binding (section 11) whatever range the host bound, and R2 does not rest on RFC-B's row (a).
  - For the other spaces, the extent is the static size.
  - An access that fails the guard is skipped: a load gives the zero of its type, and a store or atomic does nothing.
- **No elision on `global` memory in v0** (this also answers pass 3, non-blocking 7). Global guards are never removed, and never on the strength of the host's length argument or of a `bounds.check` against it (security objection 1). Guards on `shared`, `private` and `constant` memory may be elided only from static facts: constants, `gpu.local_id` against the workgroup size, and static array sizes.
- **Second layer.** The device is created with `robustBufferAccess` enabled. The Vulkan specification requires every Vulkan 1.0 implementation to support it ("Feature Requirements": "If Vulkan 1.0 is supported, robustBufferAccess must be supported if VK_KHR_portability_subset is not advertised"; docs.vulkan.org/spec/latest/chapters/features.html, read 2026-12-04). Enabling it is RFC-B's (section 12). It bounds what a guard bug could reach; it is not relied on for the semantics.
- **Guard canary probes, per device.** Before a device is used, a fixed probe kernel is run on it. It issues accesses at offsets just inside and just outside each binding (`len − 1`, `len`, `len + 1`, `2³² − 1`, and negative `i32` indices) on all four spaces, for loads, stores and atomics, and checks that exactly the inside accesses take effect. A disagreement makes the device unsupported for all kernels, recorded with the device record of ADR-0025 decision 8.
- The skip is defined on both sides as "an access outside its object or binding". The interpreter resolves every access against its object and binding.
- **An extent trap (ADR-0028 decision 3; judge run 1's security line).** A guard failure in an invocation that is not trapped records a trap of kind `extent`, and the invocation enters trapped mode.
  - Its site is classified like a `bounds.check` site.
  - The record follows the same choice as other traps: the lowest index with 64-bit atomics, first-wins otherwise.
  - The launch then fails, as the interpreter's run does, instead of succeeding with dropped writes and zero reads.
  - In a trapped invocation, a guard failure only skips the access. `bounds.check` remains the source of the `bounds` trap.

Why: the length argument comes from the host (RFC-B), and a wrong length, a guard bug, or a rejected-but-hand-written module must not reach memory outside a binding. Section 13.1's asset ("device memory outside a launch's buffers: no kernel can read or write it") therefore holds without trusting the length, a `bounds.check`, or an elision proof on global memory.

**Hardening of the trap machinery (security review, adopted).**
- `trap_phase` is read with `OpAtomicLoad` (scope `Workgroup`, relaxed), never a plain load. A plain load would race with the `UMax` of invocations already in phase `k + 1` (pass 3, non-blocking 2).
- The barrier of the shared-memory zeroing prologue (8.3) is not a phase: phase numbering starts after it.
- The first-wins trap record (without 64-bit atomics) makes a single `OpAtomicCompareExchange` attempt, with no retry loop.
- The per-invocation phase counter is a `u32` that saturates at `2³² − 2`. Every invocation of a workgroup has the same counter, so saturation is uniform; at saturation any recorded trap ends the workgroup at the next barrier.
- The `trap_phase` word's 4 bytes count against the 16,384-byte limit: the verifier's limit is 16,380 bytes for kernels with trap sites, which in v0 includes every kernel with a `global` access (9.1; pass 3, non-blocking 3).


### 6.4 Interpreter

`launch_groups` changes from "abort at the first trap" to section 6.3's semantics.
- On a trap in a kernel frame, the interpreter records `GpuTrapEvent { kind, code, line, fn, group, local }` and classifies the site with the uniformity result. At a uniform site, it first runs every other invocation of the workgroup up to that site (in id order, as the phase schedule does), then marks the whole workgroup as returned. At a divergent site, it sets the frame's `trapped` flag and continues.
- In `trapped` frames:
  - `store`, `copy.bytes` writes and atomics resolve their pointer (the G2 tag still checked), then skip the write when the object's space is `global` or `shared`;
  - an access whose pointer resolves outside its object or binding is skipped in any space; a load gives the zero of its type. This is the same skip as the device's extent guard (6.3). In a frame that is not trapped, the access is skipped too, and the interpreter records an `extent` trap, so the frame becomes trapped (ADR-0028 decision 3);
  - after every barrier, if any invocation of the workgroup trapped in a phase `≤` the one that barrier ended, the whole workgroup returns (6.3 item 4);
  - at a divergent `cond_br`/`switch` the frame jumps to the reconvergence block with zero block arguments.
- After the grid, if any event exists, `launch` returns `Err(Diag { kind: "trap", code, .. })` for the lowest-index event, with fields `gpu_group`, `gpu_local`, `site`. `Machine::gpu_trace().traps` lists every event, in id order.
- **Step budget.** A launch that runs more than a step budget (default 10⁹ IR instructions; tests lower it) stops with the run-time error `step budget exceeded`, not a trap. It is a backstop for non-termination, which the device reports as a lost device.
- Memory-safety errors that remain in device code are not traps, and they stay immediate run-time errors that end the launch: they mean the IR producer is wrong, not the program. Examples are an access through a pointer to a freed or non-existent object, and a type mismatch. In device code, a read outside an object or binding is an `extent` trap (above), and an uninitialized read cannot occur, because shared and private memory are zero-filled (judge run 2, D3).

### 6.5 Tests

- **Must accept and run.** One kernel per trap kind (ADR-0025 5e: "one test per trap kind (overflow, bounds, division by zero)", plus shift, `fcvt` and explicit `trap N`), each in two variants. In each case the launch returns the trap record with the expected kind, code, line and lowest invocation, and terminates on the interpreter and on lavapipe.
  - **Uniform:** the condition depends on a kernel scalar.
  - **Divergent:** it depends on `local_id`, placed *before* a barrier that the rest of the workgroup reaches. This is the trap-mid-barrier case.
- **Equivalence.** For each test, the interpreter's set of trap events contains the device's record. With `shaderBufferInt64Atomics`, the two are equal.
- **Termination.**
  - A divergent trap inside a divergent `while` whose counter would loop forever on the trapped values ends.
  - A uniform overflow of a uniform loop counter ends the workgroup.
- **Effects.**
  - A trapped invocation's later write to `out[gid]` is not visible.
  - An untrapped invocation's write is visible.
  - (The interpreter defines both; the device test checks only the trap record, since buffer contents after a failed launch are unspecified.)
- **Empty buffer.** A kernel launched with a zero-length `xs` reads `xs[gid]` behind its bounds check: trap (bounds) for every invocation, the load is skipped (yields 0), and no access reaches the buffer (attack T8). On the interpreter now; on the device once RFC-B binds zero-length slices (section 12).
- **Division probes (widened, security review).** For every integer width and signedness, both `div`/`rem` modes, and both a constant and a run-time operand: divisor 0, divisor −1 with dividend `MIN`, and dividend `MIN` with divisor 1. Each gives the specified trap or wrap result on the interpreter and on lavapipe, and no undefined `OpSDiv`/`OpUDiv` is executed (an encoding test checks that the divisor is always replaced before the instruction).
- **Zero cost.** A kernel with no `global` access, only `+%` arithmetic, and constant in-range indices into `shared` and `private` memory emits no `trapped` variable. This is an encoding test on `cg-spirv`. A kernel with any `global` access emits the `trapped` flag, because its guards can record `extent` (R7).

### 6.6 Open questions

1. **Elision.** `bounds.check` with a provably in-range index (`ty * 4 + tx < 16` from the workgroup size) can be removed by the frontend or by `cg-spirv`. It is not needed for soundness; it is for R7 and throughput. Which layer does it is left to the first `cg-spirv` PR. A proof may use only facts that also hold in trapped mode: facts about `gpu.local_id`, `gpu.workgroup_id`, constants and `U` values, never a range derived through a `.trap` instruction that may have wrapped.
2. **Robustness.** `robustBufferAccess2` would make skipping failed accesses cheaper. It is not relied on, because it is optional.
3. **`shaderBufferInt64Atomics`** on both devices is to be measured and recorded with the float-controls bits (ADR-0025 decision 8).

## 7. Item 4: constant data in kernels (#115)

### 7.1 Problem

- A `const` array or a text literal lowers to `rodata`, reached by `global.addr` as `ptr<…, private>` (`spec/ir-v0.md` §2).
- RFC-0012 §4.1: "Under `gpu` a const array lowers to the device's constant data … a host `rodata` pointer is never valid on the device."
- Nothing rejects it today (#115).
- RFC-0012 §4.1 also says float folding under `gpu` follows "the device target's rules, including its denormal mode". Both measured devices report neither `shaderDenormPreserveFloat32` nor `shaderDenormFlushToZeroFloat32` (ADR-0025 decision 5; judge run 2's probe). So the mode is "may be flushed to zero" (the appendix: "By default any denormalized floating-point value … may be flushed to zero"), and no fold can match it.

### 7.2 Options

| | Option | For | Against |
|---|---|---|---|
| a | Reject `rodata` under `cap(gpu)` (#115 option 1) | trivial | rejects lookup tables kernels need (activation tables, twiddle factors); ADR-0007 principle 3 |
| b | In the module: a `Private` variable initialized with `OpConstantComposite` | self-contained; no ABI or host change (keeps RFC-B out); "Any variable with an Initializer operand must have Output, Private, Function, or Workgroup" allows it (the appendix, VUID-StandaloneSpirv-OpVariable-04651) | counts against the 8 KiB module cap; drivers may place large dynamically indexed `Private` arrays in slow memory |
| c | A read-only storage buffer that the backend adds and the host uploads | any size; fast | needs a binding and an upload: RFC-B's ABI |
| d | A uniform buffer | fast on some hardware | `std140` array stride rules break G5's "no hidden padding" without scalar block layout |

### 7.3 Decision: (b) now, with (c) left to RFC-B for large tables

- **IR.** In device code (section 4.3), `global.addr @r` of a `rodata` has type `ptr<T, constant>` (section 4). The read-only rule applies as for bytes. A `rodata` reached from both host and device code is one IR object, addressed `private` from host code and `constant` from device code.
- **Size.** `cg-spirv` emits each reached `rodata` as one `Private` `OpVariable` with an `OpConstantComposite` initializer, once per module, never written. The cost is counted in module bytes, not data bytes: each distinct `f32` value is an `OpConstant` (4 words, 16 bytes) plus one 4-byte operand of the composite, about 20 bytes. A kernel module whose constant tables take more than 4 KiB of module bytes (about 200 distinct `f32` values) is `unsupported_spirv` ("constant tables over 4 KiB of module; RFC-B's constant buffer"). The reason is the 8 KiB module cap of ADR-0025 5c: half of it stays for code.
- **Per-invocation cost.** A `Private` variable is per invocation, so a driver may initialize a copy of the table for every invocation. That cost grows with the table and is another reason to keep tables small here and move large ones to RFC-B's buffer.
- **Float constants.**
  - In device code, a float literal, `const` or folded result that is denormal (nonzero and smaller in magnitude than the smallest normal) is a compile error `gpu_denormal_const`: its value on the device is not defined (7.1).
  - Folding under `cap(gpu)` is IEEE round-to-nearest-even, exactly as on the host. With denormals excluded, that equals the device's `RoundingModeRTE` result (section 10). This replaces RFC-0012 §4.1's "follows the device's denormal mode" for SPIR-V.
  - `OpConstant` values themselves "must not be flushed" (the appendix), but their use as an operand may be, so the literal is rejected, not just the arithmetic.
- **Text.** `&str` literals under `cap(gpu)` are `constant` bytes (RFC-0006 §4.10: "static data (literals) has a device address space").

### 7.4 Interpreter

`rodata` objects are tagged `constant` when a launch reaches them (section 4.4). A store through `constant` is already a run-time error (`spec/ir-v0.md` §2).

### 7.5 Tests

- **Must accept:**
  - a kernel reading `const TABLE: [f32; 16]` at a `local_id` index; its IR has `ptr<[f32; 16], constant>`; on lavapipe its results equal the interpreter's;
  - a `const` used by both host and kernel code.
- **Must reject:**
  - `&mut TABLE` (already an error, RFC-0012 §4.1);
  - a store through a `constant` pointer in hand-written IR;
  - `const TINY: f32 = 1.0e-40` used in a kernel (`gpu_denormal_const`);
  - a folded expression `1.0e-30 * 1.0e-10` in a kernel;
  - a table of 300 distinct `f32` values, about 6 KiB of module (`unsupported_spirv`);
- **Host instance:** a `cap(gpu)` helper reading a `const` table, called from host code: its `@f.h` instance addresses the table as `private`, and `cg-x64` output for that program is unchanged.
- `check.rs`'s #115 comment is replaced by the rule; #115 is closed by the implementing PR.

### 7.6 Open questions

1. The 4 KiB-of-module threshold is a guess. The first measured table-heavy kernel sets it, by ADR.
2. **Specialization constants** for compile-time tiling parameters (a VALUES preference) belong to RFC-B or a later RFC.

## 8. Item 5: `&mut` buffers across invocations

### 8.1 Problem

- **The ADR-0003 condition.** "A needs an explicit rule for kernel parameters and shared memory, because every invocation holds `&mut` to the same buffer. That means a per-grid view type, or `unsafe` plus a race check between barrier phases. Otherwise 'data-race freedom in safe code' (4.7) does not hold on the GPU."
- **RFC-0013 §8.5.** It gives only the launch-site overlap rule, and it forbids backends from deriving `noalias` or read-only facts from kernel parameters until this is decided.
- **RFC-0009 §4.5.** It rejects `for x in &mut buf` in kernels until then.
- **The cost of a race.** Under the Vulkan memory model a data race gives undefined values. That is a silently wrong result (ADR-0007 principle 2).

### 8.2 Options

| | Option | For | Against |
|---|---|---|---|
| a | Per-grid view type (`GridView<T>` with `own_mut(gid)`) | sound by construction | new type, new methods, new concept for agents (CONSTITUTION 4.2 budget); L1/L2 change (R5) |
| b | `unsafe` for every plain write to a kernel `&mut` buffer, plus the interpreter's race check | small | every kernel is `unsafe`; the race check runs only on the interpreter, so "safe" means "tested"; IR from other producers has no `unsafe` mark |
| c | **Static rule on IR.** A written buffer is accessed only at the invocation's *own index*, or only by atomics. Shared memory follows a per-phase rule. The interpreter's exact race detector is the second check | L1/L2 accepted unchanged; checks IR from any producer; no new type or syntax | a closed set of patterns: safe programs outside it are rejected until a pattern is added (ADR-0007 principle 3, 8.6) |

### 8.3 Decision: (c)

The rule is checked by `check::gpu` on the analysed form of section 5.3 (inlined, slots promoted, `U`/`D` known). It applies per kernel, over all its calls.

**The classified index.** For each access, follow its pointer back to the buffer's base, through every `elem.addr` (and, in `private` and `constant` memory only, every `field.addr`; the profile excludes `field.addr` on `global` and `shared`, 3.1), across inlined calls and subslices. The base is a kernel `global` parameter or a `gpu.shared_alloc` result.
- The *classified index* is the total offset along that whole chain, counted in elements of the innermost non-array type, with nested arrays flattened row-major. It is the sum of every `elem.addr` index times its stride.
- **Element ranges (pass 3, non-blocking 10).** If the flattened offset does not match a form, the check tries the offset of an outer prefix of the chain instead. Take a prefix `E` whose remaining inner indices are each a constant in range or checked (as the profile requires). The access then covers the element range `[E × k, E × k + k)`, where `k` is the inner size, and `E` is matched against the forms. Distinct `E` give disjoint ranges.
  - So `s[lid] = [a, b]` on `[[u32; 2]; 64]` (flattened offsets `lid × 2` and `lid × 2 + 1`) is classified as element `lid` of width 2, and is accepted.
  - A tile `s[ty][tx]` still matches on the flattened offset `ty × 4 + tx`.
  - `s[ty][tx]` of `[[f32; 4]; 4]` gives `ty × 4 + tx`.
  - `put(&mut c[gid..gid + 2])` whose body writes `x[0]` and `x[1]` gives `gid + 0` and `gid + 1`.
- (`private` and `constant` memory only, 3.1.) A `field.addr` inside one element does not change it: one invocation owns the whole element. An `elem.addr` applied after a `field.addr` indexes an array inside that element's field and stays inside the element, so it does not change it either.

Classifying only the last `elem.addr` would miss an offset added earlier in the chain (pass 1, B2).

The classified index is matched against these forms, up to commutativity of `add` and `mul`:

| Form | Pattern | Distinct between invocations because |
|---|---|---|
| `GID(d)` | `gpu.workgroup_id d × S_d + gpu.local_id d`, where `S_d` is the kernel's workgroup size in dimension `d` (section 9) | `local_id d < S_d` by the attribute |
| `OWN1` | `GID(0) + u` with `u` grid-uniform (`GU`, section 5.3), in a 1-D kernel (section 9: its grid has 1 workgroup in dimension 1) | `GID(0)` is a bijection onto invocations in 1-D |
| `OWN2` | `GID(1) × W + GID(0) + u`, or `GID(0) × H + GID(1) + u`, with `u` and `W` (resp. `H`) grid-uniform (`GU`) and a dominating guard `GID(0) < W` (resp. `GID(1) < H`) | row-major addressing with an in-range column |
| `LOC1` | `gpu.local_id 0` in a 1-D kernel | — |
| `LOC2` | `gpu.local_id 1 × S_0 + gpu.local_id 0`, or the transpose with `S_1` | `local_id 0 < S_0` |

- Every `add` and `mul` in a form must be the `.trap` variant (overflow traps, so it never wraps into a collision).
- A *dominating guard* is a `cond_br` on `lt X, W` (or `gt W, X`) whose true edge dominates the access. The guard's `W` must be the same SSA value, after promotion, as the `W` in the index.
- **Grid-uniform, loop-invariant offsets (pass 1 B1, pass 2 N1).** In rule G, `u` and `W` must be grid-uniform and defined outside every cycle of the analysed CFG that contains the access. A workgroup-dependent `u` would shift each workgroup's elements onto another's: `gid + (g − wg) × 64` is `local_id + g × 64` in every workgroup (attack R29). A `u` that changes between iterations would let one invocation reach its neighbours' elements over time. (Rule S's version is in its table below.)

**Rule G (global buffers).** For each `global` pointer parameter of a kernel:
- **Read-only:** no store, `copy.bytes` write or atomic goes through it. Then there is no constraint.
- **Atomic-only:** every access through it is an atomic. Then there is no constraint on indices (scopes: section 10).
- **Own-index:** every access through it is a plain `load` or `store`, and every classified index is the same classified index expression, of form `OWN1` or `OWN2`, with the same `u` and `W` (the same SSA values). Each invocation then touches only its own element, and no two invocations touch the same one.
- **Otherwise** it is a verify error:

```json
{"error": "gpu_race", "fn": "@reduce", "param": "%arg.out", "at": "l2.onu:28",
 "inst": "store %t51, %t60", "index": "const 0", "why": "a plain write to a buffer other invocations access; write at the invocation's own index, or use gpu::atomic_add",
 "rule": "G"}
```

**Rule S (shared memory).** For shared memory, invocations of one workgroup are ordered by barriers.
- **Phase starts** are the kernel entry and each `gpu.barrier`.
- **Co-phase.** Two accesses are co-phase when some phase start reaches both by barrier-free paths, unless they are *separated*. Separated means there is a branch Q with a `U` condition, not inside any barrier-free cycle of that phase region, such that every barrier-free path from the start to one access takes one edge of Q, and every such path to the other takes the other edge. (All invocations take the same edge of Q in a given phase.)

**The check is pairwise.** For each `gpu.shared_alloc` object `O` and each phase start `P`, take every pair `(a, b)` of accesses to `O` that meets two conditions:
- `P` reaches both by barrier-free paths;
- they are not separated with respect to `P`.

`a = b` is included, because one static access runs in every invocation. Each such pair must match a row of this table, in either order:

| `a` | `b` | Compatible when |
|---|---|---|
| plain read | plain read | always |
| plain read or write at a `LOC1`/`LOC2` index | plain read or write at the same index (the same form, after promotion) | always: each invocation touches only its own slot |
| plain write at `L` (`LOC1` or `LOC2`), under a dominating guard `L < u` | plain read at `L + u`, where the `+` is `add.trap` | `u` is one `U` value (the same SSA value after promotion), defined outside every barrier-free cycle of `P`'s region that contains `a` or `b`. Writes go to `[0, u)`; reads by other invocations go to `[u, …)` |
| atomic | atomic | always |

Any other pair is a verify error `gpu_race` (rule S), naming both accesses and `P`. This replaces "maximal co-phase set" groupings, which were not well defined when separation is not transitive (pass 1, non-blocking 9).

The loop condition on `u` (pass 1, B1) matters in one case. In L2, `stride` changes in the tree loop, but the loop's back edge passes a barrier, so within one phase `stride` is fixed. With the in-loop barrier deleted, `stride` is defined in a barrier-free cycle, and the tree is rejected (attack R25).

**Atomics in the profile (ADR-0028 decision 1; replaces pass 2's N3 rule).** Under `cap(gpu)` the only atomic is `atomic.rmw` with a commuting operation (`add` in IR v0). Its result is unused, and each object takes one operation kind per phase. `atomic.load`, `atomic.store` and `atomic.cmpxchg` are `gpu_form`.

Why:
- **Reading atomics.** A value read back from an atomic that other invocations update reveals the schedule. The interpreter's fixed schedule would give one valid result and a device another (ADR-0007 principle 2). Reads would also allow spin-waits between workgroups, and Vulkan does not guarantee those make progress.
- **Writing atomics.** An `atomic.store` or `atomic.cmpxchg` racing with an `atomic.rmw add` on one location leaves a final value that depends on order. Pass 3's B1 showed it was not flagged.
- **Commuting operations.** With only commuting operations of one kind per object and phase, the final value of an integer location is independent of order.

What remains accepted: `gpu::atomic_add` for its effect only, as in L2.

The ticket and last-block patterns (`if atomic_add(count, 1) == groups - 1 { … }`) and atomic reads are rejected (attack R31) and open in 8.6.

To revert: re-admit a form by RFC amendment with its own adversarial pass, with a schedule-exploring oracle for reads.

**Order dependence that remains.** Float `atomic.rmw add` (rounding) is the only order-dependent atomic in the profile. The interpreter sets `gpu_trace().order_dependent` for a launch that uses one. An oracle comparison then counts as "outside the rule", except for L2a, which has its own bound (ADR-0025 5c).


**Shared memory starts zeroed** (pass 1, B3; `spec/ir-v0.md` §4 GPU, `gpu.shared_alloc`). Every `gpu.shared_alloc` object holds the zero of its type when its workgroup starts. Without this, a read before the first write is undefined on the device:
- a `Workgroup` variable may have an initializer only when `shaderZeroInitializeWorkgroupMemory` is enabled (VUID-RuntimeSpirv-shaderZeroInitializeWorkgroupMemory-06372), and the initializer must be `OpConstantNull` (VUID-StandaloneSpirv-OpVariable-04734);
- on some GPUs the leftover contents are another kernel's data, possibly another process's (LeftoverLocals, CVE-2023-4969; background, section 13.1).

Each side does the following.
- **Interpreter:** it zero-fills each shared object at workgroup start. Today the object is uninitialized, and a read before a write is a memory-safety error.
- **`cg-spirv`, when the module is built for a device that reports `shaderZeroInitializeWorkgroupMemory`:** an `OpConstantNull` initializer on every `Workgroup` variable.
- **`cg-spirv`, otherwise:** a zeroing prologue at the kernel entry. Each invocation zeroes a strided share of every shared object, and then one barrier follows. That barrier is at the entry, so it is under uniform control.
  - Cost: one barrier, and per invocation ⌈elements / invocations⌉ stores of each shared object's element type. Sub-word types (`u8`, `u16`) are stored per element, because zeroing them as 32-bit words would need `WorkgroupMemoryExplicitLayout` (pass 3, non-blocking 11). The prologue is emitted for every kernel that has shared memory or the `trap_phase` word (6.3).
  - A module built without knowing the device uses the prologue, which is valid everywhere. Whether modules are built per device is RFC-B's.
- Rule S needs nothing new: the zeroing comes before every access of the first phase.

**Why L1 and L2 pass.**
- **L1.**
  - `a` and `b` are read-only. `c` is written once at `row * n + col`, that is `GID(1) × n + GID(0)` under the guard `col < n`. That needs the frontend to lower `&&` as branches (section 9.2), so the guard is a dominating `cond_br`. So `c` is `OWN2`.
  - `ta` and `tb` are written at `ty * 4 + tx` (`LOC2`, `S_0 = 4`) in the phase that starts at the entry and at the second barrier. Every pair there is own-index. They are read in the phase that starts at the first barrier, with no write there, so every pair is read–read.
- **L2.**
  - `xs` is read-only, and `out` is atomic-only.
  - `s` is written at `lid` in the entry phase (own-index).
  - The phase that starts at the barriers `^b10` and `^b30` holds the tree body. There `s[lid] = s[lid] + s[lid + stride]` sits under `lid < stride`. Its pairs are own-index (the write and read at `lid`) and tree (the write at `lid`, the read at `lid + stride`), with `u = stride` defined at the loop header. The loop is not a barrier-free cycle of the region, because its back edge passes `^b30`.
  - That phase also holds the final read `s[0]` in `^b47`. It is separated from the tree body by the loop's exit branch `stride > 0`, which is `U` and not in a barrier-free cycle. So it pairs only with itself (read–read).

**Launch-time rules (interpreter now; RFC-B's API later).**
- Two buffer arguments of one launch may overlap only if the kernel writes through neither. Atomics count as writes. RFC-B must enforce this before the first launch (section 12).
- A 1-D kernel requires a grid with 1 workgroup in dimension 1 (section 9).

**What this amends.**
- **RFC-0013 §8.5,** "No aliasing facts for backends", now reads:
  - a backend may mark a kernel buffer that the kernel never writes as read-only (`NonWritable`);
  - it may treat a written buffer as aliasing no other parameter, because the launch rule above holds. Two read-only parameters may alias each other.
  - Outside kernels nothing changes.
- **ADR-0003's condition.** It is met by a third means, a static rule rather than a type or `unsafe`. That is listed for Lumina (section 14.3).
- **RFC-0009 §4.5's gate stays.** `for x in &mut buf` touches every index, so rule G would reject it anyway; the frontend's earlier message is kept.

**No `unsafe` escape in v0.** IR has no mark that says "this store is allowed to race", and the rule is checked on IR. A program that needs another pattern uses atomics, or waits for the pattern to be added (8.6.1).

### 8.4 Interpreter: the exact race detector

`launch_groups` records every access to `global` and `shared` slots, which makes detection independent of the fixed schedule:
- **Shared,** per workgroup and per dynamic phase (between two barriers): for each slot, the set of invocations that read it and that wrote it, and whether each access was an atomic. A plain write plus any other invocation's access, or an atomic plus a plain access, in one phase is a race. Atomic–atomic pairs are not races. Reads in trapped frames are not recorded, because their values are never observable.
- **Global,** per launch: per slot, the accessing `(workgroup, local, phase)` triples. A conflict between two invocations is a race, unless they are in the same workgroup and in different phases. Atomic–atomic pairs are not races, and reads in trapped frames are not recorded, as for shared memory. (`gpu.barrier` orders the workgroup's global accesses too: section 10.)
- **Error:** `"data race on <object>[<i>] between invocation (g, l) and (g', l') (G-race)"`. Verified IR never reaches it; it is the backstop and the oracle for the `irsmith` `gpu` profile.
- **Cost:** memory proportional to the slots touched. L2 at 1,000,000 values touches about 1,000,000 global and 64 × 15,625 shared slots. That is acceptable for the `#[ignore]` run; a flag turns it off for benchmarks.

### 8.5 Tests

- **Must accept:**
  - L1 and L2;
  - `y[gid] = a * x[gid] + y[gid]` (SAXPY, `OWN1` read and write);
  - a 2-D own-index kernel with the transposed form;
  - a 64-wide tree reduction;
  - a kernel that writes `s[lid]`, barriers, then reads `s[63 - lid]` (own-index, then read–read);
  - a 4 × 4 tile `shared var s: [[f32; 4]; 4]` written and read at `s[ty][tx]` (classified index `ty × 4 + tx`, `LOC2`; B2);
  - a kernel that reads `s[lid]` before writing it: the value is 0 on the interpreter and on both devices (attack M3).
- **Must reject** (`gpu_race`): the attack programs R1–R12 and R24–R27 in section 13.
- **Interpreter detector:** each rejected program, run as hand-written IR with the verifier bypassed (a test-only flag), is reported by the detector. Each accepted program is not.
- **Launch:** passing one buffer as both `a: &[f32]` and `c: &mut [f32]` is a launch error. Passing it as two `&[f32]` is accepted.

### 8.6 Open questions

1. **More patterns.** Ticket and last-block reductions that read an atomic's result (rejected by pass 2's N3 rule; they need an oracle that explores schedules, or a per-pattern proof). Strided ownership (`c[gid * 2]` and `c[gid * 2 + 1]` by one invocation), tiles written by a whole workgroup, and the `unsafe` escape with an IR mark. Each is added when a program needs it, with its own adversarial pass.
2. **Device-scoped atomic globals** (RFC-0012 §4.7.3, "may come in a later RFC") stay out.
3. **Forms outside the v0 profile** (3.1): the principle-3 debt of the scope cut. Some of these are safe programs a more precise checker could admit (ADR-0007 principle 3), so each is a debt, not a settled exclusion. Each gets an issue opened by the implementing PR, and is re-admitted only by an RFC amendment with its own adversarial pass (ADR-0028):
   - `field.addr` on `global` and `shared` memory (structs in buffers), with a span-guard rule;
   - `copy.bytes` on `global` and `shared` memory, with span classification;
   - `atomic.load`, `atomic.store`, `atomic.cmpxchg`, non-commuting `atomic.rmw`, and atomic results (ticket and last-block patterns), with a schedule-exploring oracle;
   - inner-dimension indices without a check;
   - kernel parameters beyond scalars and scalar slices.

## 9. Item 6: workgroup size; item 7: structured control flow

### 9.1 Workgroup size

**Problem.**
- SPIR-V fixes the workgroup size in the module ("Either a … `LocalSize`, or `LocalSizeId` Execution Mode, or an object decorated with the `WorkgroupSize` decoration must be specified", the appendix, VUID-StandaloneSpirv-None-10685). `LocalSizeId` needs `maintenance4`.
- `Machine::launch` takes the size at run time.
- Sections 8 and 6 need the size statically (`S_d`, the 1-D grid rule, the linear index).

**Options:**
- (a) A required attribute.
- (b) An optional attribute, with the size taken from the launch otherwise. This gives two kernel kinds, and rule G cannot run without the size.
- (c) A specialization constant, which is RFC-B's ABI.

**Decision (a).**
- **Source.** `#[workgroup(x)]` or `#[workgroup(x, y)]` is required on every `#[handler(kernel)]`. `x` and `y` are integer constants or `const` items. A missing attribute is `gpu_workgroup_missing`, with the fix "add `#[workgroup(64)]`".
- **IR.** Attribute `workgroup(x, y)` on a `handler(kernel)` function, with `y = 1` when one number is given (`spec/ir-v0.md` §5). A kernel written with one number is 1-D; the IR keeps that as the form `workgroup(x)`.
- **Verifier:**
  - `x ≥ 1`, `y ≥ 1`, `x × y ≤ 128`;
  - `x, y ≤ 128`, and the sum of the sizes of the kernel's `gpu.shared_alloc` types ≤ 16,384 bytes, or ≤ 16,380 bytes when the kernel has a trap site, which in v0 includes every kernel with a `global` access (the `trap_phase` word, 6.3);
  - the error is `gpu_workgroup_limit`.
  - These are the Vulkan core minimums (Limits: `maxComputeWorkGroupInvocations` 128, `maxComputeWorkGroupSize` (128, 128, 64), `maxComputeSharedMemorySize` 16384), so a verified kernel fits every Vulkan device. Larger sizes come with a device query, in RFC-B or later.
- **Frontend.** `gpu::workgroup_size(d)` is a constant (`U`).
- **Interpreter.** `launch` checks `size == workgroup(x, y)` ("launch size [a, b] does not match `#[workgroup(x, y)]`"). For a 1-D kernel it also checks `groups[1] == 1`. Until RFC-B changes the host API, the `size` argument stays and is checked.
- **`cg-spirv`** emits `OpExecutionMode %k LocalSize x y 1`.

**Tests.**
- **Must accept:** L1 with `#[workgroup(4, 4)]`, L2 with `#[workgroup(64)]`.
- **Must reject:** no attribute; `(16, 16)` (256 > 128); `[f32; 4097]` shared (16,388 bytes).
- **Launch errors:** L2 launched with size `[32, 1]`, and with a grid `[4, 2]`.

### 9.2 Structured control flow

**Problem.**
- SPIR-V's `Shader` capability needs structured control flow:
  - each selection or loop header declares a merge block;
  - each header strictly structurally dominates its merge;
  - every back edge goes to a loop header, which has exactly one back edge;
  - constructs nest, and are left only by the listed exits (SPIR-V §2.11.1–2.11.3).
- IR v0 allows any CFG.

**Options:**

| | Option | For | Against |
|---|---|---|---|
| a | IR guarantees a reducible CFG under `cap(gpu)`; `cg-spirv` derives headers and merges (adding empty blocks so no two headers share a merge, and so a loop has one back edge and a continue target) | small verifier rule; the frontend already emits reducible CFGs; the analysis of section 5 assumes it too | `cg-spirv` carries a structurizer for reducible graphs (well known) |
| b | `cg-spirv` structures any CFG (node splitting for irreducible graphs) | no IR rule | exponential worst case; more code; `irsmith` could produce graphs no frontend makes |
| c | Structured IR ops (`scf.if`, `scf.loop`) | trivial lowering | a large IR change for every backend (CONSTITUTION 4.5) |

**Decision (a).**
- **Verifier, under `cap(gpu)`:** the CFG of every function is reducible. Every edge to a block that does not come later in a depth-first order from the entry must go to a block that dominates its source. The error is `gpu_irreducible`, naming the edge.
- **`cg-spirv` owns the rest:**
  - merge blocks are taken from immediate post-dominators within the enclosing construct;
  - a fresh empty block is inserted where two headers would share a merge, or where a loop has several back edges (they are routed through one continue block);
  - `ret` and `trap` inside a construct lower to `OpReturn`, which needs no merge.
- **`irsmith`'s `gpu` profile** generates only reducible CFGs.
- **Frontend (no IR change), in `cap(gpu)` code only.** In a condition position (`if`, `while`), `&&` and `||` lower to `cond_br` chains instead of a `bool` slot. Section 8's guards then dominate, and the IR loses three slots per L1 tile step. Outside conditions, and in all host code, `&&` keeps today's lowering. Every host program's IR and image therefore stay byte-identical, which a test checks over the repository's programs.

**Tests.**
- **Must accept:** every frontend construct in a kernel (`while`, `loop` with `break`/`continue`, nested `if`, `match` → `switch`, early `return` under uniform control).
- **Must reject:** a hand-written irreducible two-entry loop (`gpu_irreducible`).
- **`cg-spirv`:** every accepted kernel's module passes `spirv-val --target-env vulkan1.2`, which validates the structured rules.

## 10. Item 8: atomic scopes and orders; barrier semantics; item 9: floats

### 10.1 Scopes and orders (G7)

**Problem.**
- IR atomics take `workgroup`, `device` or `system` scope, and an order up to `seq_cst` (`spec/ir-v0.md` §4).
- Vulkan has no `CrossDevice` scope (section 2) and forbids `SequentiallyConsistent`.
- `Device` scope under the Vulkan memory model needs `vulkanMemoryModelDeviceScope` ("If the vulkanMemoryModel feature is enabled and the vulkanMemoryModelDeviceScope feature is not enabled, Device memory scope must not be used", VUID-RuntimeSpirv-vulkanMemoryModel-06265).

**Options for `system`:**
- (a) Map it to `Device` with `MakeAvailable`/`MakeVisible`. That is not what `system` promises: host-visible coherence during a running dispatch is not given by any shader-side operation in Vulkan. It would be a silently weaker guarantee.
- (b) Keep it valid IR and reject it on SPIR-V.
- (c) Remove `system` from IR. PTX has a `.sys` scope, and a later PTX backend may need it.

**Decision (b).**
- **Mapping in `cg-spirv`:**
  - `workgroup` → `Workgroup`, `device` → `Device`;
  - `system` → `unsupported_spirv` ("Vulkan has no CrossDevice scope");
  - orders: `relaxed` → `None`, `acquire` → `Acquire`, `release` → `Release`, `acq_rel` → `AcquireRelease`, with the storage-class semantics bit of the pointer's space (`UniformMemory` for `global`, `WorkgroupMemory` for `shared`) on non-relaxed orders only. A `relaxed` atomic carries no storage-class semantics bit (VUID-…-10870/10871);
  - **feature bits:**
    - float `atomic.rmw add` on `global` needs `shaderBufferFloat32AtomicAdd`; on `shared`, `shaderSharedFloat32AtomicAdd`;
    - 64-bit integer atomics need `shaderBufferInt64Atomics` (`global`) or `shaderSharedInt64Atomics` (`shared`).

    A kernel using one on a device that does not report the bit is unsupported on that device: a structured launch error, never a fallback. These bits join the list to measure (14.2 item 5);
  - `seq_cst` → `unsupported_spirv`, not a silent `AcquireRelease`.
- **Memory model.** `cg-spirv` always declares the `VulkanMemoryModel` memory model (capability `VulkanMemoryModel`). It requires the feature `vulkanMemoryModel` for every kernel, and `vulkanMemoryModelDeviceScope` for kernels with `device`-scope atomics. A device without them is recorded as unsupported for those kernels. Both bits are recorded per device (ADR-0025 decision 8).
- **`NonPrivatePointer`, a stated requirement (pass 2).** Under the Vulkan memory model, a barrier's ordering "only applies to memory accesses that use the NonPrivatePointer memory operand" (SPIR-V, `OpControlBarrier`). So every `OpLoad`/`OpStore` to `Workgroup` or `StorageBuffer` memory carries `NonPrivatePointer`. An encoding test checks every such access in every emitted module.
- **Verifier, every function** (the IR is target-neutral, and these are wrong on every target):
  - `atomic.store` with `acquire` or `acq_rel`, and `atomic.load` with `release` or `acq_rel`, are verify errors (C++, Vulkan VUID-…-10867/10868);
  - `fence relaxed` is an error.
  - **The IR change this needs.** Today `Op::AtomicLoad(ptr)` and `Op::AtomicStore(ptr, val)` (`interp/src/ir.rs`) carry no order and no scope: `parse.rs` reads them and drops them, and the printer does not round-trip them.
    - They become `AtomicLoad { ptr, order, scope }` and `AtomicStore { ptr, val, order, scope }`.
    - This is a required core change. It touches the `match` arms of the interpreter, `check`, `front/borrowck.rs`, `front/loans.rs` and every backend (`cg-x64`, `cg-a64`, `cg-thumb`, `cg-wasm`), with no behaviour change for existing programs.
    - Sweep at `540cc3c` (pass 1): no program in the repository uses an acquire store, a release load or a relaxed fence. `fence` is not parsed at all today, so its rule takes effect when `fence` lands.
    - **Frontend and host backends (pass 2).** The frontend's `Atomic<T>` loads emit `acquire` and its stores `release`, which is what they mean today. The host backends keep their current lowering of both, whatever the fields say for those orders, so every host image stays byte-identical. A test compares them.
- **Verifier, under `cap(gpu)`:** an atomic with `workgroup` scope through a `global` pointer is `gpu_scope_too_narrow`. Global memory is shared by every workgroup of the launch. A kernel that runs one workgroup loses nothing by writing `device`. The interpreter's run-time G7 check stays as a backstop.
- **`gpu.barrier` semantics** (`spec/ir-v0.md` §4 GPU, now explicit): execution scope `Workgroup`, memory scope `Workgroup`, order `AcquireRelease`. It covers both `shared` and `global` memory of the workgroup's invocations. `cg-spirv` emits `OpControlBarrier Workgroup Workgroup AcquireRelease|WorkgroupMemory|UniformMemory|MakeAvailable|MakeVisible` (the availability and visibility bits make the non-atomic `NonPrivatePointer` writes of the phase visible under the Vulkan memory model).

**Interpreter.** The interpreter accepts `system` and `seq_cst` (other targets use them); its G7 check stays. Ordering is modelled by the race detector (8.4): within a workgroup, barriers order global and shared accesses; across workgroups, only atomics.

**Tests:**
- an encoding test for each scope and order pair (ADR-0025 5e);
- `system` and `seq_cst` in a kernel give `unsupported_spirv`;
- an acquire store, a release load and a relaxed fence give verify errors everywhere;
- a `workgroup`-scope atomic on a `global` buffer gives `gpu_scope_too_narrow`. `gpu_l2.rs`'s `workgroup_scope_across_workgroups_is_caught` changes to expect the compile error.

**Finding for ADR-0025.** Decision 5 states that the appendix's precision table "has no row for" `OpAtomicFAddEXT`, so L2a's bound rests on a device assumption. The appendix as read on 2026-12-04 has the row: "`OpAtomicFAddEXT`: Return value correct result, value in memory correctly rounded." The assumption is therefore specified behaviour. The bound and L2a do not change.

### 10.2 Floats on the device (G4)

**Problem.** ADR-0025 decision 5 asks RFC-A for:
- "`NoContraction` and rounding as IR-level promises";
- denormals;
- how const folding follows the device;
- a decision on `fdiv` (option (a) preferred under ADR-0007 principle 1).

The appendix:
- "If the operation is not decorated `NoContraction` then the flags `AllowContract`, `AllowReassoc`, `AllowRecip`, and `AllowTransform` are assumed";
- "implementations are allowed to implement a + b - a … as b … The `SignedZeroInfNanPreserve` does not prevent these transformations";
- `OpFDiv` is 2.5 ULP;
- `OpFmaKHR` is correctly rounded but needs `VK_KHR_shader_fma`;
- GLSL `fma()` is only "Inherited from `OpFMul` followed by `OpFAdd`";
- "The precision of double-precision instructions is at least that of single precision", which means `f64` is not promised correct rounding at `f64` width.

**Decisions.**
1. **IR promise** (`spec/ir-v0.md` §4 "Floats", on every target). Each `fadd fsub fmul fdiv fneg fcvt` is one IEEE 754 operation, rounded to nearest even at its own width. No backend fuses (FMA), reassociates, distributes, or replaces an expression with an algebraically equal one. This was implied by "no fast-math"; it is now explicit.
   - `cg-spirv` decorates every float instruction `NoContraction`, declares no `FPFastMathDefault` (G4), and declares `SignedZeroInfNanPreserve 32` and `RoundingModeRTE 32` (ADR-0025 decision 5, unchanged).
   - Encoding test: every float result id in every emitted module carries `NoContraction`.
2. **`fdiv`: option (a), an integer-only correctly rounded sequence.** `cg-spirv` never emits `OpFDiv`. It lowers `fdiv.f32` to integer code that unpacks both operands (`OpBitcast`, which is bit-preserving, so never flushed), handles the IEEE cases (NaN, ±∞, ±0, denormal operands and results), divides the 24-bit significands with a 32-bit restoring or long division, and rounds to nearest even.
   - **Exact everywhere.** Every operation in it is an integer operation, so it is exact on every device. It is correct even for denormals, which `OpFDiv` with no denormal mode is not.
   - **Cost:** an unmeasured estimate of about 40–60 integer instructions per division, against one. It is recorded as a figure when measured, not a gate. L1 and L2 divide no floats; a kernel that divides pays it (R7).
   - **Alternatives rejected:**
     - `OpFDiv` with a bound (ADR-0025 option (c)), which loses bit-exactness;
     - Newton–Raphson with `OpFmaKHR`, which needs `VK_KHR_shader_fma` (to be measured; kept as a faster path, 10.4);
     - `f64` division, which is not correctly rounded either (above).
   - **Unit tests in `cg-spirv` (pass 2).** The integer sequence's denormal paths cannot be reached reliably from float inputs on a device, which may flush a denormal operand before the sequence sees its bits. So the sequence is also checked as code: `cg-spirv` runs it on its own model of the integer instructions, against a softfloat reference (Rust's `f32` division, which is correctly rounded), over every class including denormal operands and results. When IR `bitcast` lands, the device campaign takes `u32` inputs and bitcasts them in the kernel.
   - **Test:** 10⁷ random `f32` pairs plus every pair of special classes (±0, ±denormal min/max, ±normal min/max, ±1, ±∞, NaN, and quotients near halfway points) give the interpreter's bits on lavapipe and on the GTX 1050 Ti, NaN canonicalized. The interpreter computes in `f64` and rounds once, which is exact for division (judge run 1: "double rounding is innocuous for +,−,×,÷ at 53 ≥ 2·24+2 bits").
   - IR has no float remainder (`FOp` is `Add Sub Mul Div`). If one is added, it lowers the same way (an exact integer algorithm), never to `OpFRem`, whose precision is "inherited" and can give the wrong sign (the appendix).
3. **`f64` stays `unsupported_spirv`**, even where the device reports `shaderFloat64`. The appendix promises double precision only at single-precision accuracy, so the ADR-0025 exactness rule cannot hold for it. This narrows ADR-0025 decision 10's G4 reading ("`f64` where the device supports it") and is listed for review (section 14.3). It is lifted by an ADR with a measured correct-rounding test per device, or with integer sequences like (2).
4. **Denormals.**
   - The interpreter preserves them, as IEEE does.
   - On the device the mode is "may be flushed" unless `DenormPreserve` is declared, and neither measured device reports it.
   - **Negation, comparisons and conversions are affected too.** Without a mode, "any denormalized floating-point value input into a shader or potentially generated by any instruction (except those listed above)" may be flushed. The exceptions are the bit-preserving operations and the constant instructions. `OpFNegate`, the float comparisons and `OpFConvert` are in the lists of instructions the denormal modes govern (the appendix).
     - So `fneg` of a denormal may give ±0, and `x == 0.0` may be true for a denormal `x`.
     - ADR-0025 decision 5's "`OpFNegate` … and the float comparisons: exact" holds only for operands that are not denormal. Its second guard (no denormal inputs or intermediates) covers this; the note is for its next edit.
   - A kernel whose values pass through denormals is outside the exactness rule (ADR-0025 decision 5). This RFC makes that checkable. The interpreter counts, per launch, every `fadd fsub fmul fdiv fneg fcvt`, every float comparison and every float `atomic.rmw` in kernel code with a denormal operand or result (`gpu_trace().denormals`). Oracle and litmus comparisons require the count to be 0; otherwise the comparison is "outside the rule", not "passed".
   - Const folding: section 7.3.
5. **NaN.** Bits are target behaviour (`spec/ir-v0.md` §4). Oracle comparisons canonicalize (ADR-0025 5b). `fcvt` of NaN to an integer traps (section 6), as today.
6. **Conversions** are correctly rounded in the appendix, with RTE declared. Float to int is guarded per section 6 before `OpConvertFToS`/`FToU`, whose result is undefined out of range.

**Tests:**
- the `fdiv` campaign above;
- the `NoContraction` encoding test;
- `a * b + c` with values where a fused result differs gives the interpreter's bits on both devices;
- `a + b - a` with `a = 2^24, b = 1` gives `0`, not `1`;
- a kernel using `f64` arithmetic gives `unsupported_spirv`;
- a kernel producing a denormal gives `denormals > 0` on the interpreter, and the harness reports "outside rule";
- a kernel whose only denormal use is `fneg` of a denormal input, or `x == 0.0` on one, also gives `denormals > 0`.

### 10.3 Open questions

1. **`VK_KHR_shader_fma` on the two devices.** If present, an FMA-based division (Markstein's sequence) is a faster correct path, which must pass the same campaign.
2. **`DenormPreserve`** on a future device: kernels with denormal values could then enter the exactness rule. That takes an ADR, as ADR-0025 says.

## 11. The interpreter's model (consolidated)

The interpreter is the oracle (CONSTITUTION 5.3). After this RFC, `Machine::launch` does the following, in order.
1. **Launch checks** (each a launch error before any invocation runs), in this order:
   - the kernel exists and is a `handler(kernel)`;
   - argument count;
   - the grid and the size are not empty (today's check);
   - the kernel carries `workgroup(x, y)`;
   - `size == [x, y]`;
   - for a 1-D kernel, `groups[1] == 1`;
   - argument types;
   - the total invocation count is below 2⁴⁰ (the trap record's index, 6.3);
   - **bindings (pass 3, non-blocking 4):** each buffer argument defines a *binding* `[ptr, ptr + len)` from its pointer and its length argument. An access through it outside that range is "outside its binding" even when it is inside the underlying object, as on the device for a subslice. It is skipped in a trapped frame, and in an untrapped frame it records an `extent` trap and the frame becomes trapped (6.3), as on the device;
   - **overlap:** two arguments whose bindings intersect, where the kernel writes through at least one (atomics count, section 8.3), is an error. The check compares bindings, not whole objects' index ranges.
2. **Space tags** on objects, and the G2 check on every access during the launch (section 4.4).
3. **The schedule is unchanged:** workgroups in grid order, invocations in id order within a phase, lockstep at barriers. The run-time G3 check stays.
4. **Trapped mode** (section 6.4), using `check::gpu::Uniformity` for site classes and reconvergence points. Failing accesses in trapped frames are skipped (loads give zero). At a uniform site, every invocation runs up to the site before the workgroup returns.
5. **Shared memory zero-filled** at each workgroup's start (section 8.3), and **private memory zero-filled** at each `stack.alloc` in device code (section 3.1). Today a read before a write is a memory-safety error; in device code it reads zero, as on the device.
6. **Schedule-permutation mode** (for the mechanized adversary, 16.1): the order of invocations within a phase and of workgroups within the grid is forward, reverse or seeded-random. The race detector is span-aware: it records every element an access covers, not only its first.
7. **The race detector** (section 8.4).
8. **Counters:** `denormals` (section 10.2, including `fneg`, comparisons, `fcvt` and float atomics), `order_dependent` (section 8.3), traps, races (always 0 for verified IR).
9. **Trap propagation and the step budget** (section 6.4).
10. **Result:** `Ok(())`, or the trap error for the lowest-index event. `Machine::gpu_trace()` gives every trap event, the denormal count and the per-launch access counts.

Memory-safety errors stay immediate errors in frames that are not trapped.

Because the interpreter's schedule is fixed, a program whose results depend on the schedule would match it by luck. For verified IR, rules G and S order every conflicting plain pair by a barrier, and section 8.3 forbids reading atomic results.

What remains order-dependent is flagged, not hidden: the final value of float atomic adds, the only order-dependent atomic in the profile (3.1). It sets `order_dependent`, and its comparison is "outside the rule". The exception is L2a, which has its own bound (ADR-0025 5c). The mechanized adversary (16.1) checks this claim by running each accepted kernel under permuted schedules.

## 12. Boundary with RFC-B (host API and kernel ABI)

RFC-A decides what a kernel *means*. RFC-B decides how a host program *launches* one. These belong to RFC-B, and this RFC assumes only what is stated here:

| Item | RFC-A assumes | RFC-B decides |
|---|---|---|
| Kernel buffer parameters | `ptr<T, global>` plus a `u32` length, one per `&[T]`/`&mut [T]` | descriptor set and binding numbers, storage-buffer layout, where lengths live (push constants or a uniform block) |
| Scalar parameters | `U` values | push constants or a uniform block; the 128-byte core minimum (Limits, `maxPushConstantsSize`) |
| Workgroup size | in the IR attribute and the module | whether the launch API still takes a size (probably not) |
| Grid shape | the grid's z dimension is always 1; for a 1-D kernel, y is 1 too | the launch API's grid type, and the checks against `maxComputeWorkGroupCount` |
| Overlap rule | a launch error in the interpreter; atomics count as writes | **must** enforce it before the first launch, statically at a source launch site (RFC-0013 §5.5) or at run time in the host runtime. Backends rely on it for `NonWritable` and no-alias facts (8.3) |
| Trap record | `{kind, code, site, workgroup, local}`, lowest index when 64-bit atomics exist; a 40-bit linear invocation index and a 24-bit site, so a launch has fewer than 2⁴⁰ invocations; site table emitted with the module | the record's binding, its reset before each dispatch, reading it after the fence, and its mapping to `Result` |
| Device loss, timeouts | not traps | `VkResult` → `Result` |
| Large constant tables | over 4 KiB → `unsupported_spirv` | a constant storage buffer |
| Ordering between dispatches (L2c) | each launch is complete before the next starts (interpreter) | pipeline barriers between dispatches |
| `Result` across host and device (RFC-0005 open item 6) | not in kernel signatures (kernels return unit) | — |
| Zero-length bindings | an empty slice is a valid kernel argument: length 0, every access fails its bounds check and is skipped (section 6.3) | how an empty slice is bound, since Vulkan has no zero-size buffer or range (for example a small dummy buffer with length 0) |
| Shared-memory zeroing | zeroed at workgroup start (section 8.3); `OpConstantNull` when the device reports `shaderZeroInitializeWorkgroupMemory`, a prologue otherwise | whether modules are built per device, and enabling the feature at device creation |
| `robustBufferAccess` | enabled on every device that runs a kernel (6.3, second layer) | enabling it at device creation |

**Required of RFC-B by this RFC** (ADR-0028 decision 3; security objection 5). RFC-B cannot be accepted without these.
- **(a) Exact descriptor ranges.** Each buffer parameter is bound with a descriptor range of exactly its slice: offset and `len × size_of(S)` bytes, never the whole `VkBuffer`. `OpArrayLength`, and so the guard of 6.3, then sees the slice.
- **(b) Initialized bytes.** Every byte a kernel can read through a binding was written by the program (upload or an earlier dispatch) or zeroed by the runtime. No leftover device memory is exposed through a fresh allocation.
- **(c) The trap record.**
  - It has its own binding, which aliases no user buffer.
  - It is reset before each dispatch.
  - The host validates it before use: the site index is in the module's table, and the workgroup and local ids are inside the launch's grid. A record that fails validation is reported as a device fault, never trusted.
- **(d) Borrows until the fence.** Every buffer passed to a launch stays borrowed (RFC-0013 §8.5) until that dispatch's fence has signalled. This includes concurrent launches: two in-flight launches may share a buffer only if neither writes it, atomics included.

**The test host is the first launch (ADR-0046 decision 5).** Rows (a)–(d) bind every host that launches a kernel, not only RFC-B's. The test-only host of `cg-spirv/tests` meets them from the implementation PR of 16.3 on: exact descriptor ranges, zero-filled fresh buffers, a trap record with its own binding that is reset and validated, and no reuse of a buffer before the fence. A test checks each.

**Duties of RFC-B** (named here, decided there):
- **(e) Read-back validation.** Data read back from a device is untrusted input to host code, like any foreign data: typed reads only, no pointer reconstruction.
- **(f) The code split.** Host and device code are compiled, packaged and loaded separately. No device module is reachable as host code, and no host function is reachable from a kernel (4.3, `gpu_shared_instance`).

Nothing in RFC-A depends on Vulkan host calls.

## 13. Threat model and attack list (shift-left)

### 13.1 Threat model

**Assets:**
- host memory and the process: no kernel can reach them;
- device memory outside a launch's buffers: no kernel can read or write it;
- liveness: no accepted kernel hangs the device through a barrier or a trap;
- correctness: no accepted program gives a result that depends on scheduling, driver choices or races without it being flagged, and no access outside a binding passes silently: it records an `extent` trap (6.3). Float atomic adds, the only order-dependent atomics in the profile (3.1), set `order_dependent` (section 8.3), and their comparisons are "outside the rule", except L2a under its own bound;
- the trap record's integrity;
- data left in shared or private memory by earlier work, possibly another process's: no Onuri kernel reads it, because shared and private memory start zeroed (sections 8.3, 3.1). The opposite direction, leftovers an Onuri kernel leaves behind for later work, is the driver's and the operating system's responsibility (out of scope below). Zeroing shared memory at kernel exit is an open option (14.2). LeftoverLocals (CVE-2023-4969, Trail of Bits, 2024) showed such reads leak data on several GPU vendors' devices. That is background, not a citation (CONSTITUTION 5.4).

**Known denial of service (accepted, documented).** A kernel that never terminates is accepted by the verifier: termination is undecidable, and the profile does not try. On the device it ends in a lost device or a timeout, which RFC-B reports as a `Result` (`VK_ERROR_DEVICE_LOST`), never as a trap and never silently. The interpreter stops at its step budget (6.4).

**Attacker:** an author of Onuri source or IR (an agent included), writing programs the frontend and verifier accept. Also `irsmith`, as a random author. Not in scope: a malicious driver; the host runtime (RFC-B); a shared GPU with other processes, whose isolation is the driver's.

**Trust boundary:** the verifier (`check` and `check::gpu`). Everything after it (interpreter, `cg-spirv`) may assume verified IR, but keeps run-time backstops where cheap (G2 tags, the G3 check, the race detector).

### 13.2 Attack list

Each row becomes a test in `tests/adversarial/gpu/` (ADR-0025 Consequences) with the expected verdict.
- "Reject" means a compile or verify error with the named code.
- "Launch" means a launch error before any invocation runs.
- "Trap" means the launch returns a trap record and terminates.

| # | Class | Attack (sketch) | Expected verdict |
|---|---|---|---|
| R1 | race | L2 with `out[0] = out[0] + s[0]` instead of the atomic (the known gap in `gpu_l2.rs`) | Reject `gpu_race` (G) |
| R2 | race | `c[gid / 2] = x` | Reject `gpu_race` (G: not an own form) |
| R3 | race | `c[gid] = c[gid + 1]` | Reject `gpu_race` (G: two index forms) |
| R4 | race | `c[gid *% 2]` (wrapping) or `c[(gid + 7) % n]` | Reject `gpu_race` (G) |
| R5 | race | `c[row * n + col] = v` without the `col < n` guard | Reject `gpu_race` (G: `OWN2` needs the guard) |
| R6 | race | the guard is `col <= n` | Reject `gpu_race` |
| R7 | race | `atomic_add(c[0], 1)` and `c[gid] = 0` on one buffer | Reject `gpu_race` (G: mixed) |
| R8 | race | `s[lid] = 1; let y = s[lid + 1];` in one phase | Reject `gpu_race` (S) |
| R9 | race | the tree with the guard `lid <= stride` | Reject `gpu_race` (S: the tree row needs `L < u`) |
| R10 | race | the tree with reads at `lid + stride` but writes at `lid + 1` | Reject `gpu_race` (S) |
| R11 | race | a write in a barrier-free uniform loop and a read of another slot in the same loop (`while i < 4 { s[lid] = i; t = s[0]; }`) | Reject `gpu_race` (S: the loop is a barrier-free cycle, so no separation) |
| R12 | race | a buffer written through a helper with a non-own index (`fn put(c: &mut [f32], i: u32)` called with `0`) | Reject `gpu_race` (analysis is inlined) |
| R13 | race | a 1-D own-index kernel launched on a `[n, 2]` grid | Launch (1-D grid) |
| R14 | barrier | `if tx == 0 { barrier(); }` (`gpu_l1.rs`) | Reject `gpu_barrier_divergent` |
| R15 | barrier | `if lid < stride { barrier(); }` (`gpu_l2.rs`) | Reject `gpu_barrier_divergent` |
| R16 | barrier | `if lid == 0 { return; } barrier();` | Reject `gpu_barrier_divergent` |
| R17 | barrier | `while i < lid { barrier(); i += 1; }` | Reject `gpu_barrier_divergent` |
| R18 | barrier, laundering | `var d = lid; …; if d == 0 { barrier(); }` | Reject (promoted slot is `D`) |
| R19 | barrier, laundering | `s[0] = lid; barrier(); if s[0] == 0 { barrier(); }` | Reject (load is `D`) |
| R20 | barrier, laundering | `atomic_add(c[0], 1)` result in a condition | Reject (atomic is `D`) |
| R21 | barrier, laundering | helper `fn id() -> u32 { gpu::local_id(0) }` in a condition | Reject (inlined) |
| R22 | barrier, laundering | `if wg == 0 && lid == 0 { barrier(); }` | Reject (`&&` lowers to branches; the inner one is `D`) |
| R23 | barrier, laundering | a `D` value through a loop with a divergent exit, used after the loop in a barrier condition | Reject (temporal divergence) |
| R24 | race, loop offset | `#[cap(gpu)] #[handler(kernel)] #[workgroup(64)] fn k(c: &mut [u32], n: u32) { let gid = gpu::workgroup_id(0) * 64 + gpu::local_id(0); var j = 0u32; while j < 2u32 { c[gid + j] = j; j = j + 1; } }` (invocation `g` writes `c[g + 1]`, which invocation `g + 1` writes too) | Reject `gpu_race` (G: `u = j` is defined in a cycle containing the access; B1) |
| R25 | race, loop offset | L2 with the in-loop `gpu::barrier()` deleted | Reject `gpu_race` (S: `u = stride` is defined in a barrier-free cycle of the phase; B1) |
| R26 | race, chained offset | `#[cap(gpu)] fn put(x: &mut [u32]) { x[0] = 1u32; x[1] = 7u32; }` called in a kernel as `if gid + 1 < n { put(&mut c[gid..gid + 2]); }` | Reject `gpu_race` (G: classified indices `gid + 0` and `gid + 1` differ; B2) |
| R27 | race, guard | `if col < m { c[row * n + col] = v; }` (guard bound `m`, index width `n`) | Reject `gpu_race` (G: the guard's `W` is not the index's SSA value; B1) |
| R28 | race (accept) | a tile `shared var s: [[f32; 4]; 4]` written and read at `s[ty][tx]` | Accept (classified index `ty × 4 + tx` is `LOC2`; B2) |
| T1 | trap mid-barrier | `let v = a[lid * 1000];` (out of bounds for `lid > 0`) before a barrier | Trap (bounds), no hang, on the interpreter and lavapipe; record = lowest index (`lid = 1`) |
| T2 | trap mid-barrier | `let q = 10 / (lid - 3);` before a barrier | Trap (division by zero), no hang; never `OpUDiv` by 0 |
| T3 | trap, loop | a divergent trap inside `while x < big { x = x + lid; }` whose wrapped value would loop forever | Trap; terminates (trapped mode skips the divergent loop) |
| T4 | trap, uniform | `k + 1` overflow with `k = u32::MAX` as a kernel scalar, in a uniform loop with barriers | Trap; whole workgroup returns; terminates |
| T5 | trap, effects | trapped invocation's later `out[gid] = 1` | Interpreter: not written; device: record only |
| T6 | UB | `x << lid` with `lid ≥ 32` possible; `i32::MIN / -1`; `fcvt` of NaN to `u32` | Trap of the right kind; no poison reaches memory |
| T8 | trap, empty buffer | a launch with a zero-length `xs`, the kernel reading `xs[gid]` behind its bounds check | Trap (bounds) for every invocation; each load is skipped (yields 0); no access reaches the buffer (B4). Device form waits on RFC-B's zero-length binding (section 12) |
| T7 | trap record | a kernel that tries to name the record buffer | Reject: it has no IR name (no `global` exists under `gpu`, `global_in_kernel`) |
| M1 | OOB shared | `s[lid + 64]` with `s: [f32; 64]` | Trap (bounds); the check is never elided unless proven in range |
| M2 | shared size | `shared var s: [f32; 4097]` | Reject `gpu_workgroup_limit` |
| M3 | leftover shared memory | a kernel reads `s[lid]` before any write, run on the device right after another kernel that filled its shared memory with a pattern | Accept; reads 0 on the interpreter and on both devices (shared memory starts zeroed; B3). Never the earlier kernel's data (LeftoverLocals) |
| M4 | trap, shared | L2 launched with the scalar `n` larger than `xs.len` | Trap (bounds) with the lowest index `gid = xs.len`; the skipped load and the dropped shared store leave `s[lid] = 0` (zeroed); the launch fails, `out` unspecified (B3, B4) |
| A1 | aliasing | the same buffer as `a: &[f32]` and `c: &mut [f32]` | Launch (overlap) |
| A2 | aliasing | the same buffer as two `&mut` parameters | Launch (overlap) |
| A3 | aliasing | `var r = &mut a; r = &mut b;` in a kernel | Reject `gpu_pointer_in_memory` |
| A5 | aliasing | one buffer passed as `out: &mut [u32]` (atomic-only) and as `xs: &[u32]` | Launch (overlap; atomics count as writes) |
| C9 | capability laundering | a helper called from a kernel and from `#[entry]` code through the same instance (hand-written IR) | Reject `gpu_shared_instance` |
| R29 | race, workgroup offset | `#[cap(gpu)] #[handler(kernel)] #[workgroup(64)] fn k(c: &mut [u32], g: u32) { let wg = gpu::workgroup_id(0); let gid = wg * 64 + gpu::local_id(0); c[gid + (g - wg) * 64] = wg; }`. Also the `elem.addr`-chain form: `elem.addr c, gid` then `elem.addr` by the `i32` value `-(wg * 64)` | Reject `gpu_race` (G: `u` is `U` but not `GU`; N1) |
| R30 | race, workgroup width | `OWN2` with `W = n + gpu::workgroup_id(0)` (guard and index on the same `W`) | Reject `gpu_race` (G: `W` is not `GU`; N1) |
| R31 | atomic result | the ticket kernel: `let t = gpu::atomic_add(count[0], 1u32, acq_rel, device); if t == groups - 1u32 { out[0] = … }` | Reject `gpu_atomic_result` (N3) |
| T9 | trap, spin-wait | `let q = 7u32 / (lid + d); if lid == 0 { s[lid] = 1u32; } gpu::barrier(); while s[0] == 0u32 { … }` with `d = 0` (invocation 0 traps, so its store is dropped) | Trap (division by zero); terminates, because the workgroup ends at the barrier (N2); the record names `lid = 0`. The interpreter's step budget is not reached |
| T10 | extent | hand-written IR that stores to `c[gid]` with no `bounds.check`, launched with a length argument larger than the bound buffer | Inside the profile, so the verifier accepts it. On the device, the unelided whole-span guard against `min(OpArrayLength, len)` (6.3), which the length argument cannot widen, skips the store and records a trap of kind `extent`. The launch fails with that record. The interpreter records the same `extent` trap and fails the same way. Never a write outside the binding, and never a silent success (ADR-0028 decision 3) |
| T10b | extent | the same IR, launched with a length argument *smaller* than the bound range, storing at an index between the two | Inside the profile. The guard's extent is `min(OpArrayLength, len)`, so the device skips the store and records `extent`, as the interpreter does for an access outside the binding `[ptr, ptr + len)`. Never a silent store past the slice, whatever range the host bound (ADR-0046 decision 1) |
| P1 | profile | `field.addr` on a `global` or `shared` pointer (hand-written IR) | Reject `gpu_form` |
| P2 | profile, span | `copy.bytes` from a `shared` array into a `global` buffer, with a span that crosses invocations' elements (pass 3, B3) | Reject `gpu_form` |
| P3 | profile, atomics | `atomic.store` to `c[0]` in one invocation and `atomic.rmw add` to `c[0]` in others (pass 3, B1) | Reject `gpu_form` |
| P4 | profile, atomics | `atomic.rmw add` and (once IR has it) `atomic.rmw max` on one object in one phase | Reject `gpu_form` (one operation kind per object per phase) |
| P5 | profile, inner index | `s[0][j]` on `[[f32; 4]; 4]` with `j` not checked against 4 (pass 3, B2: `j = 5` is `s[1][1]` flattened, but out of range per dimension) | Reject `gpu_form` |
| P6 | profile, parameters | a kernel parameter `ptr<ptr<f32, global>, global>`, or a struct holding a pointer (security objection 4) | Reject `gpu_form` |
| P7 | private leftovers | `var a: [u32; 8];` read before any write in a kernel | Accept; reads 0 on the interpreter and on both devices (security objection 3) |
| P8 | guard canary | a device whose guard probe sees an outside access take effect | The device is unsupported for all kernels; recorded (6.3) |
| P9 | span guard | hand-written IR whose flat offset is a large `u32` near `2³²` plus an element size that wraps in 32-bit arithmetic | The 64-bit unsigned whole-span guard rejects the access; skipped, never wrapped into range (security objection 2) |
| P10 | trap record | a host runtime that does not reset the trap record between dispatches (RFC-B (c)) | The second launch must not report the first's trap: an RFC-B test, listed here so it is not lost |
| A4 | aliasing | a helper `fn pick(a: &[f32], b: &[f32], c: bool) -> &[f32] { if c { return a; } return b; }` called from a kernel | Reject `gpu_pointer_phi` ("must return it from one `return`") |
| C1 | capability laundering | a kernel calls a `#[cap(no_heap)]` function that is not `cap(gpu)` | Reject `capability` (**new:** today `check.rs` line 463 accepts it, because `is_no_heap()` is `no_heap \|\| gpu`; B5) |
| C8 | capability laundering | a kernel calls a function with no capability | Reject `capability` (exists) |
| C2 | capability laundering | a kernel calls an `extern fn` that carries `cap(gpu)` or `cap(no_heap)` | Reject `capability` (**new:** `call_extern` under `cap(gpu)`; today `check.rs` accepts a `no_heap` extern) |
| C3 | capability laundering | host code `call`s a `handler(kernel)` directly | Reject `kernel_called` (**new:** `check` accepts it today; B5). Reaching a kernel through a pointer is already closed: `func.addr` of a kernel is a verify error (`spec/ir-v0.md` §4) |
| C4 | capability laundering | host code calls a `cap(gpu)` helper that uses `gpu::local_id` | Reject `gpu_intrinsic_on_host` (new; today a run-time error, `gpu_l1.rs` `launch_misuse_and_state_reset`) |
| C5 | capability laundering | a `host` pointer, `inttoptr`, a `volatile` pointer, `func.addr` or a `fnptr` in a kernel | Reject `capability`. `func.addr` of a kernel or `cap(gpu)` function is already a verify error anywhere (`spec/ir-v0.md` §4: "`@f` must not be the `entry` function, a handler, a kernel or `cap(gpu)`") |
| C6 | capability laundering | a host `rodata` pointer used on the device (#115) | Now `constant` space; accepted and lowered into the module; a `private` pointer to it in a kernel is `gpu_space_mismatch` |
| C7 | capability laundering | `system`-scope or `seq_cst` atomic to reach the host from a kernel | `unsupported_spirv` |
| F1 | float | `a * b + c` fused by the driver | `NoContraction`; equal to the interpreter on both devices |
| F2 | float | `a + b - a` simplified | `NoContraction`; result `0` for `a = 2^24, b = 1` |
| F3 | float | rounding mode RTZ on the GTX 1050 Ti (it reports RTZ support) | `RoundingModeRTE` declared; equal results |
| F4 | float | a denormal intermediate | Interpreter `denormals > 0`; harness reports "outside rule", never "pass" |
| F5 | float | `const TINY: f32 = 1e-40` in a kernel | Reject `gpu_denormal_const` |
| F6 | float | `x / y` with quotients near a halfway point | Integer sequence; bit-equal to the interpreter |
| F7 | float | `f64` arithmetic in a kernel | `unsupported_spirv` |
| F8 | float | NaN payload compared | Canonicalized in the oracle (ADR-0025 5b) |
| S1 | scope | `workgroup`-scope atomic on a `global` buffer | Reject `gpu_scope_too_narrow` |
| S2 | order | `atomic.store … acquire` | Reject (verify, every target) |
| S3 | order | a `relaxed` atomic whose SPIR-V carries a storage-class semantics bit; a shared access without `NonPrivatePointer` | Encoding tests fail on either (10.1) |
| G1 | address space | each illegal pair of spaces at a call | Reject `gpu_space_mismatch` (16 − 4 = 12 tests, plus `host`) |
| K1 | control flow | an irreducible CFG in hand-written IR | Reject `gpu_irreducible` |
| W1 | workgroup | a launch whose size differs from `#[workgroup]` | Launch |

The attack IDs are kept stable so that reviewers can add rows. (The `R`, `T`, `M`, `A`, `C`, `F`, `S`, `G`, `K`, `W`, `P` letters name classes here, not ADR-0025's criteria.)

## 14. Decisions and open questions

### 14.1 Decided (agent, ADR-0007 principles 1, 3 and 6; to be recorded in the deciding ADR)

1. **Address spaces and calls:** inferred by role, helpers monomorphized (host instances separate), explicit spelling allowed; no pointer φ or pointer in memory except one dominating store to a private slot; a `cap(gpu)` function calls only `cap(gpu)` functions and no extern; no `call` of a kernel (section 4). *To revert:* allow `VariablePointers`, or require explicit spaces in source.
2. **Barrier uniformity:** static divergence analysis with sync and temporal divergence, over inlined kernels with promoted slots (section 5). *To revert:* back to the run-time check only (G3 then "flagged", not rejected; ADR-0025 5e unmet).
3. **Traps:** the workgroup ends at the first barrier after a trap (N2); extent guards on every access (N4); trapped mode defined by its effects (global/shared writes dropped, failing accesses skipped with loads giving zero, divergent regions skipped); defined results of trapping instructions (wrapping for overflow); uniform sites return the workgroup after every invocation reaches the site; lowest-index record (section 6); RFC-0005 open item 7 decided "no module mode". *To revert:* option (b) or (d) of 6.2, by ADR.
4. **Constant data:** `constant` space in device code only (host instances keep `private`), in-module `Private` initializers up to 4 KiB of module bytes; denormal float constants rejected in device code (section 7). *To revert:* reject `rodata` under `gpu` (#115 option 1).
5. **`&mut` buffers:** rules G and S on IR, over the total offset of each access, with grid-uniform loop-invariant `u` and `W` for rule G, atomic results unused under `cap(gpu)` (N3, *to revert:* a schedule-exploring oracle), order-dependent atomics flagged, the pairwise shared-memory check, the exact race detector in the interpreter, launch overlap rule; shared memory starts zeroed; RFC-0013 §8.5 amended (section 8). *To revert:* option (b) of 8.2 (`unsafe` plus the detector).
6. **Workgroup size:** required `#[workgroup]`, core-minimum limits (9.1). *To revert:* make it optional with a run-time size and drop rule G's `GID` forms.
7. **Control flow:** reducible CFGs under `cap(gpu)`; `&&`/`||` in conditions of `cap(gpu)` code lower to branches (9.2). *To revert:* `cg-spirv` structures any CFG.
8. **Scopes and orders:** `system` and `seq_cst` are `unsupported_spirv`; `workgroup` scope on `global` rejected under `cap(gpu)`; acquire stores and release loads rejected everywhere, with `atomic.load`/`atomic.store` gaining order and scope in the IR; `gpu.barrier` orders `shared` and `global` (10.1). *To revert:* map `system` to `Device` by ADR with a host-visibility argument.
9. **Floats:** the IR promise of individually rounded, uncontracted operations; `fdiv` by an integer-only correctly rounded sequence (ADR-0025 decision 5 option (a)); `f64` stays `unsupported_spirv`; denormals counted (10.2). *To revert:* `fdiv` back to `unsupported_spirv` (option (b)).

10. **The closed v0 device profile, mandatory defensive lowering, the security resolutions, the gate and the new stop line** (ADR-0028; sections 3.1, 6.3, 12, 15.1, 16). *To revert:* re-admit a form by RFC amendment with its own adversarial pass; for decision 2, by an ADR showing guard elision on global memory is sound.

### 14.2 Open

1. Uniform loads from `constant` and read-only `global` memory (5.6.1).
2. More race patterns and an `unsafe` escape with an IR mark (8.6.1).
3. *(Closed in pass 1.)* Reading shared memory before writing it is no longer a known defect: shared memory starts zeroed on both sides (section 8.3, attack M3).
4. The 4 KiB-of-module constant threshold (7.6.1).
5. **To measure and record on the two devices** (ADR-0025 decision 8):
   - `shaderBufferInt64Atomics`;
   - `VK_KHR_shader_fma`;
   - `vulkanMemoryModel` and `vulkanMemoryModelDeviceScope`;
   - `shaderZeroInitializeWorkgroupMemory`;
   - `shaderSharedFloat32AtomicAdd`, `shaderSharedInt64Atomics`.
6. **Zeroing shared memory at kernel exit**, so that an Onuri kernel leaves no data for later work (security hardening note). Today that direction is stated as the driver's responsibility (13.1); the cost is one more barrier and a store share per invocation. **Decided open for v0, with a probe (ADR-0046 decision 6):** the device record of ADR-0025 decision 8 gains a leftover probe, run by the test host: an Onuri kernel fills its shared and private memory with a pattern, then a hand-written listener module (test code, not Onuri output) reads its own uninitialized shared and private memory. If the listener reads the pattern on a device, that is a hole shown by a reproducer: zeroing at exit becomes mandatory on that device before any kernel counts as supported there.
7. *(Closed.)* Pass 3's non-blocking findings 1–11 are applied (15.1).
8. **Compile time** of the inlined analysis on large kernels. Revisit with summaries if it exceeds the rest of the frontend on any measured program (as RFC-0013 §14.2 item 7).

### 14.3 Decided by the decision agent (ADR-0046)

This section listed four items for Lumina. Under CONSTITUTION 6.7 (v0.3) and ADR-0044 they came to the decision agent, which decided them on 2026-12-07 in ADR-0046. Each has a "To revert" there.

0. **The five security objections** (CONSTITUTION 6.6). Decided one by one (ADR-0046 decisions 1–5): the answers of 15.1 stand, with two changes. The global extent is `min(OpArrayLength, len)` (6.3, row T10b). Rows (a)–(d) of section 12 also bind the test host. The decision settles the design trade-offs. It does not replace the security re-review, which looks for a reproducer against this text; an objection shown by a reproducer is never waived.
1. **ADR-0003's kernel-aliasing condition** is met by the third means of section 8, a static rule on IR. Confirmed (ADR-0046 decision 7), on the condition that the gate of 16.1 reports zero violations.
2. **`f64` on SPIR-V** stays `unsupported_spirv` (10.2 item 3). Confirmed (ADR-0046 decision 7).
3. **Gate work proceeds** on the unmerged implementation PR. Confirmed (ADR-0046 decision 7): nothing merges and nothing is accepted before the passes.

## 15. Domain review and adversarial passes

Not yet run. Requested (CONSTITUTION 6.3, 6.6; ADR-0025 decision 9):

| Reviewer | Tier | Focus asked |
|---|---|---|
| Embedded | core (veto; maintenance) | the verifier rules that apply on every target (10.1: acquire stores, release loads, relaxed fences; 4.3: no `call` of a kernel); the `atomic.load`/`atomic.store` IR change in `cg-thumb`'s match arms; no change to `cg-thumb` output |
| Server | core (veto; maintenance) | the same rules on `cg-x64`; byte-identical images |
| Android | core (veto) | the same rules on `cg-a64`; no effect on JNI or `.so` code |
| AI/GPU | core (veto) | G1–G7 against every section; R5 (L1/L2 unchanged); the attack list |
| Web | advisory | `cg-wasm` unaffected apart from the atomic IR change; opinion on `&&` lowering (now `cap(gpu)` code only) |
| Security | veto (6.6) | the threat model and attack list (13); trapped mode's termination and barrier-safety argument (6.3), in particular the workgroup-wide end at barriers (pass 2, N2); the extent guards that keep every access inside its binding without trusting the length argument (pass 2, N4); the race and atomic rules (8.3) |

The adversarial passes follow ADR-0025 decision 7 ("RFC acceptance" row: a blocking finding after 3 passes goes to a per-case ADR, which cannot accept the RFC with the finding open). That line was crossed after pass 3; ADR-0028 is the per-case ADR, and its new stop line is in 16.2.

### 15.1 Log

| Date | Event |
|---|---|
| 2026-12-04 | First draft, on `540cc3c` (commits `01c405f`, `6c89226`) |
| 2026-12-04 | Adversarial pass 1 of 3, on `6c89226`: request changes, 5 blocking findings and 10 non-blocking ones, applied in `0c507e7` (below); the coordinator chose among the reviewer's options |
| 2026-12-04 | Adversarial pass 2, on `0c507e7`: 4 blocking, 14 non-blocking; applied (below) |
| 2026-12-04 | Pass 3 on `1356158` and the security review: the stop line is crossed; ADR-0028 narrows the RFC to the closed v0 profile (`8dea3fe`, `960aa46`) |
| 2026-12-04 | ADR-0028 judge run 1 (on `960aa46`): refuted on ground 3 (3a where the gate's verifier lives, 3b numbers, 3c the stop line vs ADR-0025 decision 7), no ground 1, security line on T10. Verdict: `debates/stop-lines/0028/judge.md`. ADR-0028 and this RFC are revised once (`5c217bc`); a fresh judge re-checks |
| 2026-12-04 | ADR-0028 judge run 2 (on `5c217bc`): **not refuted** (upheld), no new security concern. Verdict: `debates/stop-lines/0028/judge2.md`. Its defects D1–D7 are fixed in the text (this revision). Per ADR-0017 decision 2 step 3, run 1's security line sent the case to Lumina. The coordinator's reading, that gate work may proceed on the unmerged PR meanwhile, is put to her explicitly (14.3) |

**Pass 1, blocking findings.**

| # | Finding | Fix (section) | New attack rows |
|---|---|---|---|
| B1 | A `u` or `W` that changes inside a loop let one invocation write its neighbours' elements over iterations (rule G and the tree row of rule S). The guard's bound could be a different value from the index's `W` | `u` and `W` defined outside every cycle containing the access (G), or outside every barrier-free cycle of the phase (the tree row of rule S). The guard's `W` is the same SSA value as the index's (8.3) | R24, R25, R27 |
| B2 | Only the last `elem.addr` was classified, so an offset added earlier in the chain (a subslice passed to a helper) went unseen | Classify the total offset along the whole `elem.addr`/`field.addr` chain after inlining. This also accepts `s[ty][tx]` tiles (8.3) | R26, R28 |
| B3 | Uninitialized shared memory was a "known defect": on the device it reads leftovers, possibly another process's (LeftoverLocals) | Shared memory starts zeroed on both sides: the interpreter zero-fills; the device uses `OpConstantNull` when `shaderZeroInitializeWorkgroupMemory` is reported, else a zeroing prologue and one barrier (8.3, 13.1, 14.2) | M3 (now defined), M4 |
| B4 | Redirecting a failed access to index 0 is out of bounds for an empty buffer, and the results of trapping arithmetic were unspecified | A failing access in trapped mode is skipped (a load gives the zero of its type; a store is dropped). Each trapping instruction's result is defined (overflow: the wrapping result). Zero-length bindings are added to the RFC-B table (6.3, 6.4, 12) | T8 |
| B5 | `check.rs` line 463 accepts a kernel calling a `no_heap` function or extern (`is_no_heap()` is `no_heap \|\| gpu`), and accepts host code calling a kernel. C1 wrongly said "exists" | New verifier rules: a `cap(gpu)` function calls only `cap(gpu)` functions and no extern; no `call` names a kernel (`kernel_called`) (4.3) | C1 (corrected), C3 (corrected), C8 |

**Pass 1, non-blocking findings.**

| # | Finding | Fix (section) |
|---|---|---|
| 1 | The `&&`/`\|\|` branch lowering would change host programs' images | `cap(gpu)` code only; host images byte-identical (9.2, R7) |
| 2 | `atomic.load`/`atomic.store` carry no order or scope in the IR today (`parse.rs` drops them; the printer does not round-trip) | Listed as a required core change touching every backend's match arms, with the sweep result (10.1, R7) |
| 3 | The constant-table threshold mixed data bytes and module bytes | Restated in module bytes (about 20 B per distinct `f32`), with its reason and the per-invocation `Private` cost (7.3) |
| 4 | `fneg` and the float comparisons are flushable, not exact | Stated; the denormal counter counts `fneg`, comparisons and `fcvt` (10.2) |
| 5 | A helper returning a pointer from several `ret`s becomes a pointer φ after inlining | `gpu_pointer_phi`, with a one-`return` message (4.3; attack A4) |
| 6 | At a uniform trap site the interpreter must not skip the other invocations' earlier work | Every invocation runs up to the site before the workgroup returns (6.3, 6.4) |
| 7 | The device skips at headers, the interpreter at branches | Trapped mode is defined by its observable effects; both points give the same results (6.3) |
| 8 | Host instances of `cap(gpu)` helpers would get the `constant` space | Host instances (`@f.h`) keep `rodata` `private`; no `constant` space or `gpu_denormal_const` in host backends (4.3, 7.3) |
| 9 | "Maximal co-phase set" was not well defined; R6 overstated "no new spelling" | Rule S is a pairwise table (8.3); R6 names `&global [T]` and `gpu::workgroup_size` as optional (3) |
| 10 | The `fdiv` cost was stated as a fact | Recorded as an unmeasured estimate, not a gate (10.2) |

**Pass 2 (on `0c507e7`): request changes, 4 new blocking findings and 14 non-blocking ones.** Pass 1's B1–B5 were found closed, apart from what N1 extends. All are applied in this revision. The coordinator chose among the reviewer's options.

| # | Finding | Fix (section) | New attack rows |
|---|---|---|---|
| N1 | `u` and `W` only had to be `U`, which can depend on `gpu.workgroup_id`, so one workgroup's own indices could be shifted onto another's | A grid-uniform class `GU` (constants, kernel scalars and lengths, values from them only, never from `workgroup_id`). Rule G's `OWN1`/`OWN2` need `GU`; rule S keeps `U` (5.3, 8.3) | R29, R30 |
| N2 | An untrapped invocation could wait forever after a barrier for a value the trapped invocation would have written; the termination claim was too strong | The workgroup ends at the first barrier after a trap, through a per-workgroup `trap_phase` word. The termination claim is reworded as conditional. The interpreter gets the same semantics and a step budget as a backstop (6.3, 6.4). Security focus | T9 |
| N3 | Reading atomic results exposes the schedule, which the interpreter's fixed schedule cannot model, and allows spin-waits between workgroups | Under `cap(gpu)`: `atomic.rmw`/`atomic.cmpxchg` results unused; `atomic.load` only on shared objects in phases with no atomic write, never on atomic-only global buffers. Ticket and last-block patterns are open (8.6). Order-dependent atomics are flagged, and the §11 and §13.1 claims corrected (8.3, 11, 13.1) | R31 |
| N4 | Memory safety rested on `bounds.check` and on the host's length argument | `cg-spirv` guards every global, shared, constant and private-array access against the object's or binding's extent (`OpArrayLength` combined with the length argument, or the static size), eliding only where provable (superseded by ADR-0028 decision 2: no elision on global memory). The skip is defined as "an access outside its object or binding" on both sides; `bounds.check` stays the trap source (6.3, 6.4, R4). Security focus | T10 |

**Pass 2, non-blocking findings.**

| # | Fix (section) |
|---|---|
| 1 | `NonPrivatePointer` on shared and global accesses is a stated requirement with an encoding test. `VulkanMemoryModel` is always declared, with its feature bit. The barrier gains `MakeAvailable`/`MakeVisible` (10.1; row S3) |
| 2 | RFC-B must enforce the overlap rule before the first launch (12). The RFC-0013 §8.5 amendment is reworded to "a written buffer aliases no other parameter". Overlap counts atomics as writes (8.3; row A5) |
| 3 | `@f.h` is always emitted for host callers. A new verifier rule says no function is reached from both a kernel and host code. The `constant` space and `gpu_denormal_const` are verifier rules (4.3; row C9) |
| 4 | Trap-terminated blocks are excluded from post-dominators (5.3) |
| 5 | The race detector excludes atomic–atomic pairs and reads in trapped frames (8.4) |
| 6 | The denormal counter counts float atomic `rmw` (10.2) |
| 7 | The `fdiv` denormal paths are tested as `cg-spirv` unit tests against a softfloat reference; `u32` inputs on the device once `bitcast` lands (10.2) |
| 8 | R4 adds `div.wrap`/`rem.wrap` with `MIN / -1` (3) |
| 9 | Relaxed atomics carry no storage-class bits. `shaderSharedFloat32AtomicAdd` and the 64-bit atomic bits join the unsupported rules and the list to measure (10.1, 14.2) |
| 10 | §12: the grid's z is always 1, and y is 1 for 1-D kernels; the trap record's 40-bit index limit (6.3, 11, 12) |
| 11 | The frontend's `Atomic<T>` emits acquire loads and release stores; host backends keep their lowering; images byte-identical (10.1) |
| 12 | Wording: "the same classified index expression"; `add.trap` in the tree row; an `elem.addr` after a `field.addr` stays inside the element (8.3) |
| 13 | §11's launch checks are given in order, including the empty grid (11) |
| 14 | C3 and C5 cite the existing `func.addr` ban (13.2) |

**Pass 3 (on `1356158`) and the security review: the stop line.** Pass 3 found 3 blocking findings and 11 non-blocking ones. The security review (CONSTITUTION 6.6) raised 5 objections and a list of hardening notes. A blocking finding after the third pass crosses ADR-0025 decision 7's "RFC acceptance" row.

The review records, as delivered, are in `debates/rfc-0015/pass3.md` and `debates/rfc-0015/security-6.6.md` (CONSTITUTION 5.4). The five objections below are *answered* here. They are closed only by the security re-review (16.1) and by Lumina (14.3).

The coordinator consulted an advisor, who identified the pattern: the blockers recur because an open IR surface meets closed, pattern-based rules. The coordinator then decided the per-case ADR, [ADR-0028](../docs/adr/0028-rfc-0015-stop-line.md), which an ADR-0017 judge checks. Its security part goes to Lumina.

| # | Finding | Answered by |
|---|---|---|
| B1 (pass 3) | An `atomic.store` racing with a commuting `atomic.rmw` on one location was not flagged `order_dependent` | The profile admits only commuting `atomic.rmw`, one kind per object per phase, results unused (3.1, 8.3); row P3 |
| B2 (pass 3) | An `elem.addr` below a `field.addr`, or an inner index past its dimension: the interpreter's flattened slots and SPIR-V's per-dimension access disagree | No `field.addr` on `global`/`shared` in v0; every inner index constant in range or checked; one flat-offset access form in `cg-spirv` (3.1, 6.3); rows P1, P5 |
| B3 (pass 3) | Index classification ignored `copy.bytes` spans | No `copy.bytes` on `global`/`shared` in v0 (3.1); row P2 |
| S1 (security) | Global extent-guard elision trusted the length argument or a `bounds.check` | No elision on `global` memory; the guard uses `OpArrayLength`, never the length argument; a guard failure in an untrapped invocation records an `extent` trap (6.3); rows T10, P8 |
| S2 (security) | Guard granularity: the whole span `[off, off+n)`, `copy.bytes`, atomics, 64-bit and unsigned offsets, per-dimension access | Whole-span unsigned 64-bit guards on every access including atomics, one flat-offset form, `copy.bytes` outside the profile (6.3, 3.1); row P9 |
| S3 (security) | Uninitialized private memory (the LeftoverLocals class) | `stack.alloc` zero-initialized on both sides (3.1, 4.3, 11); row P7 |
| S4 (security) | Pointers loaded from global memory into kernels | Kernel parameters closed to scalars and scalar slices; no pointer-typed load or store except promotable private slots (3.1); row P6 |
| S5 (security) | Missing RFC-B boundary rows | **Deferred to RFC-B (hard requirement):** rows (a)–(d) are required, and RFC-B cannot be accepted without them; (e)–(f) are RFC-B duties (12); row P10 |
| Hardening (security) | Non-termination; `trap_phase` read; prologue barrier; CAS; counter wrap; `trap_phase` in the shared limit; outbound leftovers; guard canaries and `robustBufferAccess`; division probes | All adopted: 13.1 (DoS documented, device loss as `Result`), 6.3 (trap machinery hardening, canaries, second layer), 9.1 (16,380 bytes), 13.1 and 14.2 item 6 (outbound leftovers), 6.5 (division probes) |
| Non-blocking 1 (pass 3) | A uniform-site record written by an already-trapped invocation could report an event the interpreter never recorded | The uniform-site record write is under `!trapped` (6.3) |
| Non-blocking 2 (pass 3) | `trap_phase` read as a plain load; the stored value could reach 0 | `OpAtomicLoad`, `Workgroup` scope, relaxed; `k` saturates so `0xFFFFFFFF − k ≠ 0` (6.3) |
| Non-blocking 3 (pass 3) | `trap_phase` is not a `gpu.shared_alloc`, so its zeroing and its 4 bytes were unstated | It is zeroed by the same initializer or prologue, also in kernels without shared memory; its 4 bytes count against 16,384 (6.3, 8.3) |
| Non-blocking 4 (pass 3) | The interpreter had no notion of a binding; R2 did not exclude runs with memory-safety errors | Bindings `[ptr, ptr + len)` per launch argument, used for accesses and for the overlap check (11); R2 excludes runs with interpreter memory-safety errors (3) |
| Non-blocking 5 (pass 3) | A trap block with a `U` and a `D` predecessor edge had no class | Classified by the arriving edge (6.3) |
| Non-blocking 6 (pass 3) | A trapped frame could read an uninitialized private slot | Zero-initialized private memory defines it as 0 (3.1) |
| Non-blocking 7 (pass 3) | Global guard elision must not use the length argument or a `bounds.check` | Confirmed and stronger: global guards are never elided in v0 (6.3) |
| Non-blocking 8 (pass 3) | `NonPrivatePointer` on `OpCopyMemory` | `copy.bytes` on `global`/`shared` is outside the profile; noted for `private` (3.1) |
| Non-blocking 9 (pass 3) | "Emitted once" contradicted "always `@f.h`" | Reworded: once for device callers, `@f.h` for host callers (4.3) |
| Non-blocking 10 (pass 3) | `s[lid] = [a, b]` was rejected as `lid × 2` | Element ranges: an outer prefix with checked inner indices is classified as one element of width `k` (8.3) |
| Non-blocking 11 (pass 3) | The prologue cost assumed word stores | Restated per element; sub-word types per element, without `WorkgroupMemoryExplicitLayout` (8.3) |

The ADR-0028 gate: the mechanized adversary (16.1) must report zero failures before pass 4. Pass 4 and a security re-review are then limited to the profile, under the new stop line (16.2).

## 16. Gate before pass 4, the stop line, and the implementation plan

### 16.1 The mechanized adversary (ADR-0028 decision 5)

Pass 4 does not run until this gate reports zero property violations.

**What it runs against: the real implementation** (judge run 1, 3a). The gate tests the code that would ship, not a second model of it. That code is built on one implementation PR (16.3), which stays unmerged until RFC-0015 is accepted and lands only together with that acceptance (CONSTITUTION 6.2: no core change merges before its RFC; ADR-0025 decision 4: lowering the frontend's output waits for acceptance). The PR holds:
- in `check::gpu`: the analysed form, uniformity, G3, the space rules, and the profile's whitelist (3.1);
- rules G and S (8.3);
- in the interpreter: the span-aware exact race detector, bindings, zero-filled shared and private memory, trapped mode with the `extent` trap, trap propagation at barriers, the step budget, and the schedule-permutation mode;
- the `cg-spirv` parts the device leg needs: trapped-mode lowering, the unelided whole-span guards with the `extent` record, `trap_phase`, the zeroing prologue, and a test host that binds, resets and reads the trap record (ADR-0027 line 43 keeps traps outside `cg-spirv`'s merged subset until RFC-A decides them; ADR-0025 decision 4);
- as test infrastructure on the same PR: `irsmith`'s `gpu` profile generator and the gate's harness.

"One PR" may be a stack of PRs, one per step of 16.3. Every PR in the stack stays unmerged until acceptance, and the stack lands with it (judge run 2, D1, D2).

**Numbers** (judge run 1, 3b; CONSTITUTION 3.3).

| Leg | Size |
|---|---|
| Small-scope exhaustive | every profile kernel of up to 6 IR instructions in the body, over the whitelist (3.1), on grids of 2 workgroups × {2, 4} invocations, in 1-D and 2-D where the size allows. The harness pins and records the literal alphabet (the constants each operand may take) and the set of kernel signatures it enumerates (judge run 2, D6) |
| Random | at least 10,000 programs that the verifier **accepts** (as ADR-0025 5b), same grid shapes. The accepted count and the generated count are both recorded |
| Schedules | forward, reverse, and 8 seeded random orders per program; the seeds are recorded |
| Device (lavapipe) | every row P1–P9, T10, M1–M4 and T1–T6 of section 13.2, written as profile IR by hand. For a row whose verdict is a rejection, the leg checks that no module is emitted. For the others, interpreter = lavapipe, trap records included. P8 is exercised by a fault-injected probe result: the harness feeds the canary check a result that shows an outside access taking effect, and checks that the device is marked unsupported. For T5, only the trap records are compared, because buffer contents after a failed launch are unspecified |

**Property.** If the verifier accepts a kernel, then:
- it has no race, and no access outside an object or binding that is not recorded as an `extent` trap;
- its result is the same under every schedule (launches flagged `order_dependent` are excluded);
- the interpreter equals lavapipe on the device leg.

The required number of violations is **0**.

After it passes: one adversarial pass 4, and a security re-review on the RFC as narrowed. The 6.6 reviewer's remit is the reviewer's own (judge run 2, D7).

### 16.2 The stop line (ADR-0028 decision 6)

ADR-0028 does **not** amend ADR-0025 decision 7. Its "RFC acceptance" row governs: each blocking finding after pass 3 goes to a judged per-case ADR (ADR-0017 decision 2), which may narrow the profile. The number for RFC-0015:

| Signal | Action |
|---|---|
| The first blocking finding inside the profile after this revision (in pass 4, the security re-review, or a rule defect the gate finds: an accepted kernel that races, makes an unrecorded access outside an object or binding, depends on the schedule, or makes the interpreter disagree with lavapipe) | A judged per-case ADR. It may narrow the profile once more: at most **one** further narrowing for RFC-0015 |
| A second blocking finding inside the profile, or a narrowing that would break L1/L2 (R5) or ADR-0003's kernel-aliasing condition | The decision agent (CONSTITUTION 6.7; ADR-0046 decision 8) |


### 16.3 Implementation plan (built before acceptance, merged after)

Steps 1–3, the frontend parts of step 4, and step 5's device-leg parts (trapped-mode lowering, guards with the `extent` record, `trap_phase`, the zeroing prologue, the trap-record test host) are built before acceptance on the implementation PR of 16.1, and the gate runs against them. The PR is a stack of PRs, one per step, and they all stay unmerged; they land only together with RFC-0015's acceptance (CONSTITUTION 6.2).

This respects ADR-0025 decision 4's gate, which keeps lowering the frontend's L1/L2 output and device traps with RFC-A, and ADR-0027 line 43, which keeps traps out of `cg-spirv`'s merged subset until RFC-A decides them. Merged `cg-spirv` work before acceptance stays on hand-written, trap-free IR inside the profile (judge run 2, D1).
1. **`check::gpu`:**
   - the analysed form (inlining, promotion);
   - uniformity;
   - the G3 rule;
   - the reducibility rule;
   - the space rules;
   - the scope and order rules;
   - workgroup limits;
   - the call rules (`cap(gpu)` calls only `cap(gpu)`, no extern; `kernel_called`; `gpu_shared_instance`);
   - the atomic-result rule (`gpu_atomic_result`) and the grid-uniform class;
   - the `atomic.load`/`atomic.store` IR change (order and scope) across the interpreter, `check`, the borrow checker and every backend.

   Tests: sections 4.5, 5.5, 9.1, 9.2, 10.1. The adversarial rows R14–R23, G1, K1, S1, S2, C1–C5, C8, A4 and W1.
2. **Rules G and S,** the interpreter's race detector, launch checks and shared-memory zero-fill: rows R1–R13, R24–R31, A1–A3, A5, M3.
3. **Trapped mode** in the interpreter, with the workgroup-wide end at barriers and the step budget: rows T1–T10, M1, M4.
4. **Frontend:**
   - `global` kernel parameters;
   - monomorphized helpers;
   - `#[workgroup]`;
   - `&&`/`||` as branches;
   - the `constant` space;
   - `gpu_denormal_const`.

   L1/L2 tests updated (`#[workgroup]`, compile-time G3/G7 expectations). Rows C6, F5.
5. **`cg-spirv`.** The device-leg parts are on the unmerged stack: trap lowering, guards with the `extent` record, `trap_phase`, the zeroing prologue, and the trap-record test host. The rest are in the lane's own PRs, merged under ADR-0027's subset (a backend needs no RFC):
   - trap lowering;
   - the `fdiv` sequence and its campaign;
   - merges;
   - scopes;
   - `NoContraction`;
   - constant data.

   Rows F1–F8, C7, and T1–T6 on lavapipe.

Each step is its own PR in the unmerged stack, with an adversarial review of the code (ADR-0025 Consequences: "the reviewers of the lane add to it"). The stack lands with acceptance (judge run 2, D2).

## 17. References

- **Onuri, at `540cc3c`:**
  - `CONSTITUTION.md` 2.3, 3.3, 4.1–4.5, 5.3, 5.4, 6.2, 6.3, 6.6;
  - `docs/adr/0003-memory-model.md`, `docs/adr/0007-decision-principles.md`, `docs/adr/0025-open-ai-gpu-domain.md`;
  - `debates/stop-lines/0025/judge.md`, `judge2.md`;
  - `domains/ai-gpu/VALUES.md` (G1–G7);
  - `spec/ir-v0.md` §2–§8; `spec/syntax-v0.md` (operators `+% -% *%`);
  - RFC-0005 §4.5, §4.8, §9 items 6–7; RFC-0006 §4.10; RFC-0009 §4.5; RFC-0012 §4.1, §4.7.3 and its open-items list (item 14, #115); RFC-0013 §5.5, §8.5, §14.2 item 1;
  - `litmus/ai-gpu/l1-matmul.a.onu`, `l1-matmul.b.onu`, `l2-reduce.a.onu`;
  - `interp/tests/gpu_l1.rs`, `gpu_l2.rs`;
  - `interp/src/interp.rs` (`launch`, `launch_groups`, `AtomicAdd`), `interp/src/check.rs` (the `gpu` rules, `same_but_space`, the #115 comment), `interp/src/front/lower.rs` (`gpu::` intrinsics, `shared var`, `global_in_kernel`);
  - `oir dump` of the L1 and L2 sources;
  - issue #115.
- **Vulkan Specification,** appendix "Vulkan Environment for SPIR-V" (docs.vulkan.org/spec/latest/appendices/spirvenv.html, read 2026-12-04):
  - VUID-StandaloneSpirv-None-04636/04638/04643/04645/10685, VUID-StandaloneSpirv-OpVariable-04651;
  - VUID-StandaloneSpirv-MemorySemantics-10865 to 10873;
  - VUID-RuntimeSpirv-vulkanMemoryModel-06265;
  - VUID-RuntimeSpirv-Workgroup-06530;
  - VUID-RuntimeSpirv-shaderZeroInitializeWorkgroupMemory-06372;
  - "Precision and Operation of SPIR-V Instructions", "Evaluation of Expressions", Table "Precision of Core SPIR-V Instructions", Table "Precision of GLSL.std.450 Instructions".
- **Vulkan Specification,** chapter "Limits", "Required Limits" (docs.vulkan.org/spec/latest/chapters/limits.html, read 2026-12-04).
- **SPIR-V Specification,** unified (registry.khronos.org/SPIR-V/specs/unified1/SPIRV.html, read 2026-12-04): §2.2 "Dynamic Instance" and "Tangle", §2.11 "Structured Control Flow", `OpControlBarrier`, `OpUDiv`, `OpSDiv`, `OpShiftRightLogical`, `OpKill`, `OpTerminateInvocation`, Scope `CrossDevice`.
- **Background, not citations (CONSTITUTION 5.4):** W3C WGSL "Uniformity Analysis"; LLVM `DivergenceAnalysis` (sync dependence); GPUVerify (race freedom of GPU kernels).
