# ADR-0022: Function pointer calls are checked by capability class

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
     - A checked call costs six instructions before `BLR`: `ADR` of the range, `SUB`, `CMP`, and `B.HS` to `udf #11`, then `TST #3` and `B.NE` to `udf #11`. Null, every address outside the range and every address inside it that is not at an entry fail the check.
     - The alignment test came with #225 (review N1). Without it, an entry's address plus 1–3 bytes passed the range test, and `BLR` raised a PC-alignment fault (SIGBUS) instead of trapping `fnptr_class`. Nothing executed.
     - An address of another entry of the same class passes, and calls that function. The interpreter, which matches exact tokens, traps there. Both keep the rule, since the target set is the class, but the outcomes differ (`fnptr_class` against a call of a same-class function).
   - **Interpreter:** it matches the address against the token of an address-taken function and applies the same conversion test. A failure is a `trap` with the message `fnptr_class`.
2. **Plain pointer types are checked only inside the table.** A plain type, with neither capability bit, may hold a foreign function: a C callback, or an `Option<unsafe fn>` field (RFC-0011 C1, #131). Such a function is in no table.
   - An address outside the whole table is called unchecked. The rules that read the target set already treat such a call like a call of foreign code (RFC-0011 §10.7 I5).
   - An address inside the table must lie in the plain type's own class range: same parameter and result types, plain or `no_heap`. Otherwise the call traps `fnptr_class`. So a capability-typed function, or one of another signature, relabelled through memory into a plain slot traps instead of running. This was the review of e7e94d4: an A7 bypass in a C library, a `nonblocking` bypass, and a `(u32) -> u32` called as `() -> u32` that printed a garbage value natively.
   - `cg-a64` adds four instructions to such a call when the program has a table: `ADR`, `SUB`, `CMP`, `B.HS` over the whole table. An address inside the table then runs the six-instruction class check of decision 1 as well. The interpreter applies the same rule to tokens of address-taken functions.
   - A foreign function behind a `cap(ui_thread)` type traps `fnptr_class`; this is a stated limit.
3. **Thread roots through memory.** In an executable, an address-taken function that is not `ui_thread` is an any-thread root in either of two cases:
   - a `fnptr` type its pointer converts to appears in an extern or export signature or an `inttoptr` target;
   - such a type is stored to memory (`store`, `copy.bytes`). Memory is the only way a pointer's bits become an integer, because IR v0 has no `ptrtoint` and `bitcast` of a `fnptr` stays forbidden.

   In a C library, every address-taken function that is not `ui_thread` is a root.
4. **The static rules stay as early errors.** These are no longer what soundness rests on:
   - the flow checks;
   - "only element pointers step";
   - the bounds and count rules for memory holding a function pointer.

## Consequences

- E3, `nonblocking` and A7 hold through pointers for every call through a capability type, and for every plain call whose target lies in the class table, whatever memory holds. A plain call to an address outside the table is foreign code, and these rules rely on RFC-0011 §10.7 I5 there.
- **Limit:** `cg-a64` reaches the table and the function entries with a PC-relative `ADR` (±1 MiB), so a `.text` larger than 1 MiB that takes function addresses fails to build with an offset error. It never miscompiles. The follow-up is `ADRP` + `ADD` (issue #144).
- **One field type cannot serve both directions.** A `#[cap(ui_thread)]` callback field can hold Onuri `ui_thread` functions, but Onuri cannot safely call a C-installed function read back from it: that traps `fnptr_class`. Criterion 1c should therefore either mark its local helpers `#[cap(ui_thread)]` or not take their addresses, because storing any plain `fnptr` makes the address-taken functions that are not `ui_thread` any-thread roots.
- **Conservative thread rule:** a callback table kept in local memory, such as a `stack.alloc` array of pointers that never leaves the program, makes its functions any-thread roots. Such a function that touches a plain global, or uses the heap, is then rejected even though no other thread can reach it. A sharper escape analysis can lift this later.
- **Cost:** one 4-byte table entry per address-taken function and two extra branches per checked call (the range test and, since #225, the alignment test). Six instructions per checked call (four before #225); a plain call adds four, plus the six when its address lies inside the table. The L1 `.so` takes no address and is unchanged (≤ 16 KiB).
- `cg-x64`, `cg-thumb` and `cg-wasm` reject function pointers (`unsupported_target`, `unsupported_wasm`). When one implements them, it implements this check.

## To revert

Forbid capability-typed function pointers in addressable memory instead:
- no `stack.alloc`, `heap.alloc*`, `global` or struct field whose type holds a `fnptr` with `cap(no_heap)` or `cap(ui_thread)`;
- such pointers live only in SSA values and parameters.

Then delete the tables, the check and the `fnptr_class` trap. The static flow rules then suffice, because no memory can relabel them.
