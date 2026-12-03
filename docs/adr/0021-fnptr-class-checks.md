# ADR-0021: Function pointer calls are checked by capability class

- **Status:** Accepted
- **Date:** 2026-12-03
- **Decided by:** the coordinator under ADR-0007 principle 2, after three adversarial reviews of PR #128 and an advisor's analysis
- **Decides:** how IR keeps RFC-0011 §4.2's capability rules for `call_indirect` sound
- **Required by:** RFC-0011 §4.2 (E1–E3, A7 through pointers), RFC-0011 §10.7 (I3, I4, I7)

## Context

RFC-0011 makes capabilities part of a function pointer's type. `no_heap` code calls only through `cap(no_heap)` types, and only `ui_thread` code calls through `cap(ui_thread)` types. The E3 stack bound, `nonblocking` and the thread rule read the set of functions a `call_indirect` may reach from the pointer's static type.

PR #128 first enforced this statically:
- type checks on every flow of a pointer (`ret`, block arguments, `store`, `copy.bytes`);
- address-arithmetic rules (`elem.addr` steps only from element pointers).

Each review round still found a way to relabel memory. The round-3 programs are:
- **P2:** a constant index past a `[u64; 1]` field into the adjacent `cap(no_heap)` field.
- **P3:** a step inside a callee through a `ptr<u64>` parameter.
- **P4:** a `copy.bytes` over a `u64` field.
- **u64 escape:** a pointer's bits read as `u64`, which hides the pointer from the thread rule.

IR v0 allows memory punning: packed layout, `elem.addr` without bounds, and `copy.bytes` by slot count. So no local address rule can prove that the bits a `call_indirect` loads were written as a pointer of that class.

## Decision

1. **A check at the call.** A `call_indirect` through a type with `cap(no_heap)` or `cap(ui_thread)` traps `fnptr_class` unless its target is an address-taken function whose own pointer type converts to the pointer's type. That means the same signature, dropping `no_heap` only, and gaining `ui_thread` only.
   - **`cg-a64`:** every address-taken function has a `B fn` entry in a table at the end of `.text`. Entries are ordered by parameter and result types, then by group: plain, `no_heap`, `no_heap + ui_thread`, `ui_thread`. With that order, every type's class is one contiguous range.
     - `func.addr` gives the entry's address.
     - A checked call costs four instructions before `BLR`: `ADR` of the range, `SUB`, `CMP`, and `B.HS` to `udf #11`. Null and every address outside the range fail the check.
   - **Interpreter:** it matches the address against the token of an address-taken function and applies the same conversion test. A failure is a `trap` with the message `fnptr_class`.
2. **Plain pointer types are not checked.** A plain type, with neither capability bit, may hold a foreign function: a C callback, or an `Option<unsafe fn>` field (RFC-0011 C1, #131). Such a function is in no table. The rules that read the target set already treat a call through such a pointer like a call of foreign code (RFC-0011 §10.7 I5). A foreign function behind a `cap(ui_thread)` type traps `fnptr_class`; this is a stated limit.
3. **Thread roots through memory.** In an executable, an address-taken function that is not `ui_thread` is an any-thread root in either of two cases:
   - a `fnptr` type its pointer converts to appears in an extern or export signature or an `inttoptr` target;
   - such a type is stored to memory (`store`, `copy.bytes`). Memory is the only way a pointer's bits become an integer, because IR v0 has no `ptrtoint` and `bitcast` of a `fnptr` stays forbidden.

   In a C library, every address-taken function that is not `ui_thread` is a root.
4. **The static rules stay as early errors.** These are no longer what soundness rests on:
   - the flow checks;
   - "only element pointers step";
   - the bounds and count rules for memory holding a function pointer.

## Consequences

- The target set of a capability-typed `call_indirect` is complete for every call made from IR, whatever memory holds. E3, `nonblocking` and A7 hold through pointers.
- **Cost:** one 4-byte table entry per address-taken function and one extra branch per indirect call. Four instructions per checked call. The L1 `.so` takes no address and is unchanged (≤ 16 KiB).
- `cg-x64`, `cg-thumb` and `cg-wasm` reject function pointers (`unsupported_target`, `unsupported_wasm`). When one implements them, it implements this check.

## To revert

Forbid capability-typed function pointers in addressable memory instead:
- no `stack.alloc`, `heap.alloc*`, `global` or struct field whose type holds a `fnptr` with `cap(no_heap)` or `cap(ui_thread)`;
- such pointers live only in SSA values and parameters.

Then delete the tables, the check and the `fnptr_class` trap. The static flow rules then suffice, because no memory can relabel them.
