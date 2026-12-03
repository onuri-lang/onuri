# RFC-0015 adversarial pass 3 of 3 (head 1356158)

**Verdict: request changes. There are 3 blocking findings.** Each one is a program the verifier accepts that either races or makes the interpreter disagree with a conforming device, inside the exactness rule. All three need hand-written IR (or `irsmith`): the frontend's own output never produces them. The RFC claims safety for IR from any producer (§5.2 b, R4, T10, and the trust boundary in §13.1), so they count.

## Blocking

### B1. A non-commuting atomic write from one invocation is not flagged `order_dependent`

This is left over from pass 2's N3. §8.3 and §11 flag only two cases: a float `rmw add`, and `atomic.store`/`cmpxchg` to one location "from several invocations". When one invocation does an `atomic.store` and others race it with integer `atomic.rmw add`, the result depends on the order, but nothing flags it. Integers fall under ADR-0025's "exact" rule, so the oracle and the device can disagree.

Repro, hand IR: workgroup(64), host sets `c[0] = 100`, grid [2,1].

```
if wg == 1 && lid == 0 { atomic.store c[0], 0, relaxed, device }
// then every invocation:
atomic.rmw add c[0], 1, relaxed, device   // result unused
```

- The interpreter gives 64.
- A device that runs wg1 first gives 128.
- The same happens in a single workgroup on shared memory.

Fix: set `order_dependent` when one location gets atomic writes from two or more invocations that no barrier orders, unless every one of them is the same commuting integer op. Add row R32.

### B2. "An `elem.addr` after a `field.addr` stays inside the element" is false without a bounds proof

The interpreter flattens: `ElemAddr` computes `idx.wrapping_add(i*slots)`, and `resolve` checks only the end of the object.

Repro, hand IR: `c: ptr<S, global>` with `S = struct { a: [u32; 2] }`, and `k = 2`.

```
%e = elem.addr c, gid
%f = field.addr %e, 0
%p = elem.addr %f, k
store %p, 1
```

- Rule G classifies the access as `gid` (OWN1), but the store lands in element `gid+1`. That is a race between workgroups.
- On the device, `OpAccessChain` with index 2 into `[u32; 2]` is out of range.

Fix: accept an inner index only if it is a constant in range or is dominated by a `bounds.check` against its own dimension. Then either guard each access-chain index on its own dimension, or flatten and guard the flat index.

### B3. The classified index ignores the span of a `copy.bytes`

Repro, hand IR, workgroup(64):

```
%s = gpu.shared_alloc [u32; 65]
%d = elem.addr %s, lid
copy.bytes %d, %src, 2
gpu.barrier
```

Invocation `l` writes `s[l+1]`, and so does invocation `l+1`. That is a race in shared memory.

Fix: a `copy.bytes` covers `[i, i+n)`, and it matches a row only when `n` is a constant equal to the element's slot count. The guard must cover the whole span. Add rows for both cases.

## Pass-2 fixes

| Fix | Result |
|---|---|
| N1 | Closed. |
| N2 | Sound, with two lowering details missing (non-blocking 2 and 3). |
| N3 | Closed for reading results. B1 is what remains. |
| N4 | Closed at the granularity of whole objects. |
| `NonPrivatePointer`, `VulkanMemoryModel`, `MakeAvailable`/`MakeVisible` | Correct. |
| `gpu_shared_instance`, `@f.h` | Correct. |

## Non-blocking (1–11)

The coordinator forwarded all eleven to the author verbatim. They cover:

1. the uniform-site record under `!trapped`;
2. `trap_phase` read with `OpAtomicLoad`, and saturation;
3. zeroing `trap_phase` and its size;
4. bindings in the interpreter;
5. a trap block reached by both uniform and divergent edges;
6. a trapped frame reading an uninitialized private slot;
7. no global guard elision based on the length;
8. `NonPrivatePointer` on `OpCopyMemory`;
9. the "emitted once" contradiction in §4.3;
10. the `s[lid] = [a, b]` false positive;
11. per-element prologue cost for sub-word types.
