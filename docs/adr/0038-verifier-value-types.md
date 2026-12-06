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

Section 3 and section 8 already said so (E7); the verifier now enforces it. `volatile.store` writes a value of exactly the pointee type: the interpreter took the access width from the value and a backend from the pointer. `heap.free` and `copy.bytes` take pointers that are not volatile. `elem.addr` and `field.addr` still step through a volatile pointer (a register block).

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

### 8. Struct types are nominal; one written without fields names a struct laid out elsewhere

The frontend types a class value (`#![memory(rc)]`, candidate C) as a pointer to `struct class:Name` with no fields, and the object it allocates as `struct class:Name` with its fields: a class may hold itself, so its pointer type cannot spell the layout. Two struct types are the same type when they have the same name and either the same fields or one of them has none. Before this ADR `store` was unchecked, and the frontend's `heap.alloc` result (the full type) reached a slot of the name-only type through one; that flow is well-typed under this rule, and so is returning or passing it.

A `field.addr` through a name-only struct has no static type (the fields are not known where it is written): the verifier accepts it as before, and its result and what is computed from it are not type-checked. The interpreter resolves the field from the object at run time, and cg-x64, cg-a64 and cg-thumb refuse such a `field.addr`. This is item 2 of issue #190.

To revert: give IR a module-level table of struct definitions (and a text form for struct types), type `field.addr` through it, and make equality by name alone.

### 9. What is not decided here

Tracked in issue #190: memory is still untyped behind pointers (an in-bounds `copy.bytes` or `elem.addr` can reach a slot of another type inside one object, and `inttoptr` makes any pointer type); aggregate types as function or block parameters and results; the width of `inttoptr`'s source; pointer leaves of a `global` outside a struct; whether an extern's signature is the one the host implements (each backend checks its own list).

## Consequences

- A module that fails these rules is a bug in whoever produced it (section 8). The producers found emitting such IR when the rules were turned on are listed in the PR, each fixed at the producer.
- cg-spirv needs no change: it runs `check::check` before lowering, so a kernel with an ill-typed block argument is refused before `edge_stores` could emit an `OpStore` of the wrong type.
- A `call_extern` result is typed by the declaration, which the verifier cannot compare with the host. The interpreter now checks each host result against the declared type (`Machine::extern_result`, a runtime error); before, `extern fn @input(u32) -> bool` gave the host's integer as a `bool`.
- The interpreter keeps its dynamic checks. They are now unreachable for verified IR except through memory and through class fields (decisions 8 and 9).
