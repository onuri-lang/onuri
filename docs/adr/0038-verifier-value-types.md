# ADR-0038: The verifier checks value types

- **Status:** Accepted (interim: decided by the implementing agent under ADR-0007 principle 2; the coordinator may revise it)
- **Date:** 2026-12-06
- **Decided by:** the core lane (IR verifier), after a review found block arguments of the wrong type accepted on main
- **Decides:** which type rules `check::verify` enforces, and the choices spec/ir-v0.md did not settle
- **Required by:** ADR-0007 (a silent wrong answer is blocked), spec/ir-v0.md section 2 ("Typed. Every value has a type; the interpreter and the verifier reject mismatches") and section 8

## Context

spec/ir-v0.md section 2 says IR is typed and the verifier rejects mismatches. Until this ADR the verifier checked types in a few places only (call arguments, conversion widths, `bounds.check`, `switch`, function-pointer flows); a comment called the rest "v0's lax rule". The interpreter's values carry their types (`Val::Int { bits, signed }`, `Val::Bool`), the backends' values are bits in a register. So an ill-typed module that the verifier accepted ran differently on each:

```
    %two = const u32 2
    br ^j(%two)
^j(%b: bool):
    %n = not %b          ; interpreter: not of the u32 2 = 0xfffffffd
    %nz = zext.u32 %n    ; x64, a64, thumb: 3. wasm: 0. cg-spirv: an invalid module
```

Nobody reported an error. The review's table (PR of this ADR) has 35 such programs. For most of them the interpreter stops with a runtime error and a lax backend (cg-thumb, cg-wasm) prints a number; for the flows (`br` arguments, `ret`, `store`) every implementation prints a number and they differ.

## Decision

### 1. Every value has a type, and every use is of that type

`check::verify` rejects a module unless every instruction's operands have the types the instruction takes, every result has a type, and every flow (`ret`, block argument, `store`, call argument) carries the type of the place it flows to. The rules are listed in spec/ir-v0.md section 8 and implemented by `check::value_rules`. They apply to every block, reachable or not.

To revert: none intended. Removing a rule reopens the divergence it closed; the corpus programs `tests/adversarial/ir/ty_*.oir` and `interp/tests/verify_types.rs` then fail.

### 2. "The same type" is equality up to pointer address spaces

A value flows to a place of the same type, where two pointer types that differ only in their address space (at any depth) count as the same. This is the rule call arguments already had: CPU memory is flat and the frontend passes `global` pointers to `private` parameters; `cap(gpu)` checks spaces itself. Width, signedness, `bool` versus integer, pointer versus integer, `volatile` and the pointee type are all part of the type. A function pointer keeps RFC-0011 section 4.2's rule (by value it may drop `cap(no_heap)` and gain `cap(ui_thread)`).

To revert: when address spaces are enforced on CPU targets (G2), replace `same_but_space` by equality in `check::value_flow` and `check::coerces`, and fix the frontend's `global`-to-`private` flows first.

### 3. `load` and `store` move one scalar

`load`, `store`, `atomic.load` and `atomic.store` need a pointer to one scalar (an integer, `bool`, a float, a pointer, a function pointer). A pointer to an array or a struct is rejected: the interpreter read or wrote the first slot only, a backend the first bytes, and no instruction takes an aggregate value. Aggregates are copied with `copy.bytes` or field by field, which is what the frontend emits.

To revert: if IR gets aggregate values (a `load` of a struct as one value), define them in the spec for the interpreter and every backend first, then accept them here.

### 4. A volatile pointer is used only by `volatile.load` and `volatile.store`, on an integer

Section 3 and section 8 already said so (E7); the verifier now enforces it. `volatile.store` writes a value of exactly the pointee type: the interpreter took the access width from the value and a backend from the pointer. `heap.free` and `copy.bytes` take pointers that are not volatile. `elem.addr` and `field.addr` step through a volatile pointer (a register block), and their result is volatile too: before review round 1 `check::result_ty` dropped the flag, so a plain `load`/`store` through `elem.addr` of a `ptr<volatile u32>` was accepted (a runtime error on the interpreter, a crash on Thumb) and a `volatile.store` through an element of a `ptr<volatile [u32; 4]>` was rejected. The interpreter steps a volatile device pointer the same way. `heap.try_alloc_n`'s destination is a plain pointer to a plain `ptr<T>`.

To revert: to allow volatile floats or `bool`s, define the access for the hosts' MMIO model (`Host::mmio_read`/`mmio_store` take a bit width) and widen `value_rules`' two `volatile.*` arms.

### 5. Pointers are not compared and not converted

`eq`/`ne` and the ordered comparisons take integers or floats (`eq`/`ne` also `bool`s); a pointer operand is rejected, as are `zext`/`trunc` of a pointer and arithmetic on one. The interpreter never implemented them (a runtime error), IR v0 has no `ptrtoint`, and a backend that compared addresses would expose layout the interpreter does not have.

To revert: add a pointer comparison to the spec with the interpreter's meaning for pointers into different objects, then accept it in `value_rules`' `Cmp` arm.

### 6. An instruction that gives no value names no result

`%u = store %p, %v` is rejected ("`%u` has no type"). A call of a function that returns `unit` may still name its result, of type `unit`; such a value can only be returned from a `unit` function or passed to a `unit` block parameter.

To revert: give those instructions the result type `unit` in `check::result_ty`.

### 7. Literals

`const T lit` needs a literal of `T`: an integer in range for an integer type, `true`/`false` for `bool`, a float or an integer (converted once, as the interpreter and the backends already did) for a float type. A `global`'s literal must be a literal of every scalar leaf of its type, with section 2's exception that `0` makes a `bool` field of a struct false; pointer leaves are not checked (they start unset).

To revert: none intended.

### 8. Struct types are nominal: one field list per name, and the name-only spelling names it

*Revised in review round 1 of the PR.* The frontend types a class value (`#![memory(rc)]`, candidate C) as a pointer to `struct class:Name` with no fields, and the object it allocates as `struct class:Name` with its fields: a class may hold itself, so its pointer type cannot spell the layout.

The first form of this decision made two struct types the same when they had the same name and either the same fields or one side had none. That relation is not transitive: `A {u32}` = `A` = `A {u64}`, so any slot of the name-only type (a block parameter, a `store`, a `ret`, a call argument) was a cast between layouts. A module built in Rust stored a `u64` through the `A {u64}` view of a 4-byte `A {u32}` on the stack: Thumb overwrote the neighbouring object ([4, 3]), the others printed [4, 7].

The rule now:

1. **A struct name has one field list in a module.** Every spelling of a name with fields has the same fields (equal up to pointer address spaces, decision 2); `check::verify` rejects a module that writes one name with two lists (`struct_rules`). Type equality of structs is then equality of names, and `same_but_space` is an equivalence.
2. **The spelling without fields names that definition.** The definition of a name is its entry in `ir::Module::struct_defs`, a new module-level list of (name, field list) with at most one entry per name, or, when the module has none for the name, the first type that writes the name with fields; `ir::Module::structs` is the one lookup. The list is needed because a module may use a class it never allocates (a function that takes a class value and reads its fields, in a program that never constructs one: three of the frontend's `c_*` tests), so no type in it writes the layout; the frontend now adds an entry for every class. Like struct types, the list has no text form. The name-only spelling is written only directly as the pointee of a pointer type. It has no size of its own, so `stack.alloc`/`heap.alloc` of it, an array of it, a field of it, and `elem.addr` or `copy.bytes` through a pointer to it are rejected; a producer writes the fields wherever the size matters. A name the module never gives fields is an empty struct, which may be written anywhere.
3. **`field.addr` through the name-only spelling is typed by the definition** (closes item 2 of #190): its index is checked against the definition's field count, its result is a pointer to that field's type, and everything computed from it is checked like any other value. The interpreter (`Machine::named_struct`), cg-x64, cg-a64, cg-thumb and cg-wasm resolve the spelling through the same `Module::structs` table and compute the same offset; each refuses a `field.addr` whose resolved field list does not have the field, so none computes an offset over an empty list (cg-wasm did: every field of a class was offset 0). cg-spirv has no struct types and refuses every `field.addr`.

Known limits. `ir::prune` keeps `struct_defs`, so the frontend's classes are defined in the pruned module too. A definition that exists only as a spelling (a module built by hand without a `struct_defs` entry) can be lost when `ir::prune` removes the one function that wrote it: a backend (or its own `verify` of the pruned module) then refuses the `field.addr` that needs it, where the interpreter, which keeps the whole module's table, runs it. That is an error, not a different result. The checks that look inside a type for a function pointer (`Ty::has_fnptr`: `cap(gpu)`, the foreign-signature rule, `pointer_steps`) do not look through a name-only spelling; the frontend's class fields are not function pointers at a boundary today, and #190 records it.

To revert: none intended for 1 and 3. To lift 2, give struct types and `struct_defs` a text form, resolve sizes through the table in every backend, and then allow the name-only spelling by value.

### 9. Names and roots (review round 1)

A module defines a name once per table: a second `global`/`rodata`, function or `extern fn` of one name is rejected. The interpreter's maps kept the last definition while `verify` typed `global.addr` by the first, so `global @g: bool = true` followed by `global @g: u32 = 2` was a typed-as-`bool` load of a `u32` (interpreter, x64, a64 [4294967293]; Thumb [3]; Wasm [0]); two functions of one name ran the first on the interpreter and were refused by the backends. Across tables: a function and an extern may share a name, as section 4 of the spec already says and #168 relies on (`call` and `call_extern` name different tables, and the backends keep them apart); a global may share its name with neither. Nothing relied on a global named like a function or an extern, the instructions that name a global (`global.addr`) could not confuse them, but `ir::prune`'s root lists and the consumers' `IR_ROOTS` name symbols without their kind, so one name for two of them would be kept or required as one.

The `entry` function and every interrupt handler take no parameters, a handler returns `unit`, and a module has at most one `entry` and one handler per interrupt number: nothing passes them arguments (`entry fn @main(%x: u32) -> u32` was a runtime error on the interpreter, [0] on Wasm, a refusal natively; with two `entry` functions each consumer started the first; cg-thumb already refused a handler with a signature or a second handler for one interrupt). The `entry` function keeps any result type: the frontend emits `#[entry] fn main() -> u32`, the interpreter returns the value to its caller (`Outcome::Returned`) and a backend's start code drops it, so no two implementations print different things for it. Kernels and exports take host-made arguments, which is item 7 of #190.

To revert: none intended.

### 10. What is not decided here

Tracked in issue #190: memory is still untyped behind pointers (an in-bounds `copy.bytes` or `elem.addr` can reach a slot of another type inside one object, and `inttoptr` makes any pointer type); aggregate types as function or block parameters and results; the width of `inttoptr`'s source; pointer leaves of a `global` outside a struct; whether an extern's signature is the one the host implements (each backend checks its own list).

## Consequences

- A module that fails these rules is a bug in whoever produced it (section 8). The producers found emitting such IR when the rules were turned on are listed in the PR, each fixed at the producer.
- cg-spirv needs no change: it runs `check::check` before lowering, so a kernel with an ill-typed block argument is refused before `edge_stores` could emit an `OpStore` of the wrong type.
- A `call_extern` result is typed by the declaration, which the verifier cannot compare with the host. The interpreter now checks each host result against the declared type (`Machine::extern_result`, a runtime error); before, `extern fn @input(u32) -> bool` gave the host's integer as a `bool`.
- The interpreter keeps its dynamic checks. They are now unreachable for verified IR except through memory (decision 10, #190 item 1).
