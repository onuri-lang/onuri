# RFC-0015 security review under CONSTITUTION 6.6 (head 1356158)

**Verdict: 5 security objections, each fixable with a small text change.** Under ADR-0017 decision 2, a security objection goes to Lumina, not to a judge.

The overall design is sound. I found no way for an accepted kernel to hang the device through traps, barriers, spin-waits, atomics or the zeroing prologue. The one exception is a kernel that never terminates on its own (hardening note 1).

## Objections

1. **A `global` guard can be elided on the strength of the length argument.** §6.6.1 allows elision based on "facts that also hold in trapped mode", and a `bounds.check` that passed is such a fact. If `len` is wrong, the access reads or writes past the binding.
   - Change: never elide a `global` guard on any fact about the length or about a `bounds.check` against it. Guards may only be merged, as `ext = min(OpArrayLength, len)`.
   - Amend R7 to match.
2. **The guard's granularity and arithmetic are not specified.** Four cases are open:
   - (a) A per-dimension index out of range while the flat offset stays inside the object, for example `elem.addr(elem.addr(s, 0), 7)` on `[[f32; 4]; 4]`.
   - (b) A negative `i32` offset compared as signed.
   - (c) `copy.bytes`, or an aggregate load or store, checked only at its start.
   - (d) Atomics are not listed.
   - Change: guard the whole range `[off, off+n)`; compute the offset exactly in 64 bits and compare unsigned; either flatten every array or guard each level. Add rows for (a)–(d).
3. **Uninitialized private memory (the LeftoverLocals class).** A `stack.alloc [u32; 64]` that is read before any write passes the verifier. On a device where it spills to scratch memory, it can leak data from earlier work. The same gap lets a trapped invocation read a skipped initialization.
   - Change: under `cap(gpu)`, `stack.alloc` starts zeroed on both sides (`OpConstantNull` on `Function` variables, VUID-StandaloneSpirv-OpVariable-04651, and zero-fill in the interpreter). A definite-initialization verifier rule would also work.
4. **A pointer can reach a kernel through memory on the load side.** A parameter such as `fn k(p: &[&u32])`, or `ptr<ptr<…>, global>` in IR, lets the kernel load a pointer to host memory. That breaks asset 1 and leaks the host's address layout.
   - Change: kernel parameters are limited to `ptr<T, global>` plus `u32` lengths, and scalars. `T` contains no pointer, `fnptr` or `host` type. Under `cap(gpu)`, no pointer-typed load is allowed except from a promotable private slot.
5. **The §12 boundary table is missing rows that RFC-B must enforce before the first launch.**
   - (a) The descriptor range is exact. Copy the data to its own buffer if alignment requires it.
   - (b) Every bound byte is initialized.
   - (c) The trap record has its own allocation, is reset per dispatch, is read only after the fence, and is validated on the host (site index, ids).
   - (d) Borrows last until the fence, and the overlap rule also covers concurrent launches.
   - (e) Read-back stays inside the slice, and element types are validated.
   - (f) Kernels and device instances are never placed in the host image.
   - Rows (a)–(d) are required. Rows (e) and (f) are RFC-B duties.

## Hardening notes (not blocking)

1. **Non-termination.** A kernel that never ends is a known denial of service: the TDR fires and the device is lost. RFC-B should report device loss as a `Result`, never reuse buffers from a lost device, and consider a watchdog.
2. **`trap_phase` details.**
   - Read it with `OpAtomicLoad`.
   - The prologue's barrier does not count as a phase.
   - Use a single CAS attempt.
   - The counter wraps after 2³² barriers.
3. **Reserve the `trap_phase` word** within the 16 KiB of shared memory, leaving 16,380 bytes.
4. **Outbound leftovers.** Either state that clearing them is the driver's job, or offer zeroing at exit.
5. **Trust in the driver.** The NVIDIA OpSRem defect shows the optimizer can miscompile constant arithmetic, and constant arithmetic is what guards are made of.
   - (a) Run guard canary probes per device. A guard that disagrees makes that device unsupported for every kernel.
   - (b) Enable `robustBufferAccess` as a second layer, after checking that it is a required feature.
   - (c) Sweep constant divisors for `OpSDiv`, `OpUDiv`, `OpSRem` and `OpUMod`.
6. **T10 needs a canary** to show that nothing is ever written outside the binding.
