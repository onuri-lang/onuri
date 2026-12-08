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

Section 3 and section 8 already said so (E7); the verifier now enforces it. `volatile.store` writes a value of exactly the pointee type: the interpreter took the access width from the value and a backend from the pointer. `heap.free` and `copy.bytes` take pointers that are not volatile. `elem.addr` and `field.addr` step through a volatile pointer (a register block), and their result is volatile too: before review round 1 `check::result_ty` dropped the flag, so a plain `load`/`store` through `elem.addr` of a `ptr<volatile u32>` was accepted (a runtime error on the interpreter, a crash on Thumb) and a `volatile.store` through an element of a `ptr<volatile [u32; 4]>` was rejected. The interpreter steps a volatile device pointer the same way (an integer or an array of integers since review round 2: decision 10). `heap.try_alloc_n`'s destination is a plain pointer to a plain `ptr<T>`.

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

Known limits. `ir::prune` keeps `struct_defs`, so the frontend's classes are defined in the pruned module too. A definition that exists only as a spelling (a module built by hand without a `struct_defs` entry) can be lost when `ir::prune` removes the one function that wrote it: a backend (or its own `verify` of the pruned module) then refuses the `field.addr` that needs it, where the interpreter, which keeps the whole module's table, runs it. That is an error, not a different result. Since review round 2, the `cap(gpu)` rule (G1), the foreign-signature rule (no `cap(no_heap)` function pointer from foreign code), a global's "no function pointer" rule and `Module::fnptr_use` look through a name-only spelling into its definition (`Structs::has_fnptr`, `Structs::any_inside`): before, an `export cap(no_heap)` function taking `ptr<H>` whose definition holds a `cap(no_heap)` function pointer, and a `cap(gpu)` kernel taking `ptr<F>` whose definition holds a function pointer, were accepted. Since #207, `pointer_steps` does too: with `Fn {fnptr<() -> unit, cap(no_heap)>}` written by name only inside `O {[ptr<Fn>; 1], ptr<Fh>}`, a `cap(no_heap)` function stepped `elem.addr` to index 1 of the array and called the heap-capable function of the next field through a `cap(no_heap)` type; `verify` and `check` accepted it, and the interpreter and cg-a64 trapped `fnptr_class` at run time (`interp/tests/verify_types.rs`, `pointer_steps_look_through_a_name_only_struct`). `fnptr_flow` and `foreign_route` still use `Ty::has_fnptr`; #190 records it.

To revert: none intended for 1 and 3. To lift 2, give struct types and `struct_defs` a text form, resolve sizes through the table in every backend, and then allow the name-only spelling by value.

### 9. Names and roots (review round 1)

A module defines a name once per table: a second `global`/`rodata`, function or `extern fn` of one name is rejected. The interpreter's maps kept the last definition while `verify` typed `global.addr` by the first, so `global @g: bool = true` followed by `global @g: u32 = 2` was a typed-as-`bool` load of a `u32` (interpreter, x64, a64 [4294967293]; Thumb [3]; Wasm [0]); two functions of one name ran the first on the interpreter and were refused by the backends. Across tables: a function and an extern may share a name, as section 4 of the spec already says and #168 relies on (`call` and `call_extern` name different tables, and the backends keep them apart); a global may share its name with neither. Nothing relied on a global named like a function or an extern, the instructions that name a global (`global.addr`) could not confuse them, but `ir::prune`'s root lists and the consumers' `IR_ROOTS` name symbols without their kind, so one name for two of them would be kept or required as one.

The `entry` function and every interrupt handler take no parameters, a handler returns `unit`, and a module has at most one `entry` and one handler per interrupt number: nothing passes them arguments (`entry fn @main(%x: u32) -> u32` was a runtime error on the interpreter, [0] on Wasm, a refusal natively; with two `entry` functions each consumer started the first; cg-thumb already refused a handler with a signature or a second handler for one interrupt). The `entry` function keeps any result type: the frontend emits `#[entry] fn main() -> u32`, the interpreter returns the value to its caller (`Outcome::Returned`) and a backend's start code drops it, so no two implementations print different things for it. Kernels and exports take host-made arguments, which is item 7 of #190.

To revert: none intended.

### 10. A volatile pointer points at an integer or an array of integers, never at a struct (review round 2)

A volatile pointer type whose pointee is a struct, or an array whose elements are structs at any depth, written with its fields or by name only, is a `verify` error wherever the module writes the type: a signature, a block parameter, a global, an extern, a `struct_defs` entry, a function pointer's signature, and an instruction's type operand (`inttoptr`, `stack.alloc`, …), at any depth (`check::volatile_rules`). So no value of such a type exists, `field.addr` never steps through a volatile pointer, and a register block is an integer or a (nested) array of integers.

Why. IR v0 never defined the layout of device registers written as a struct, and the implementations disagreed silently. Review round 2 built the modules in Rust (the frontend cannot: `Volatile<T>` holds an integer in v0): for `R {u32, u8, u16, [u32; 2]}` behind `inttoptr` to `ptr<volatile R>`, a `volatile.store` through `field.addr %p, 2` went to 0x40020005 on the interpreter (packed: the sum of the sizes before) and 0x40020006 on cg-thumb (aligned: `field_offsets`); `elem.addr (field.addr %p, 3), 1` to 0x4002000b and 0x4002000c; the stride of `ptr<volatile [R; 2]>` differed too. A name-only `ptr<volatile Q>` retyped by a block parameter to `Q {u32, u32}` wrote base+4 on the interpreter (its value kept the name-only pointee, whose size is 0) and base+0xc on Thumb. No producer needs a struct of registers: the frontend, the embedded litmus programs, the pilots, the selfhost code, irsmith and the corpus write none. By the owner's principles (safety first; the smallest design that meets the current criteria, the rest left open) the form is rejected instead of given a layout now. For integers and arrays of integers the interpreter and Thumb give the same device-access trace (`tests/adversarial/run.rs`, `volatile_register_programs_agree_on_mmio_traces`).

Independently, the interpreter's `elem.addr` resolves a struct element written by name only through `Module::structs` (`Machine::resolve_struct`) and refuses an element without a size, so it never steps by the size of the name-only spelling on any pointer (`interp/tests/verify_types.rs`, `elem_addr_steps_by_the_definition_of_a_name_only_struct`). The backends type `elem.addr` by the operand's static type, whose element the verifier never lets be the name-only spelling (decision 8.2), so none has that pattern.

The non-volatile pointer to a `#[layout(c)]` struct at a foreign address (spec section 4, cg-a64's `lower_so`, `host.jni`) is not affected: its fields are at packed offsets because the frontend writes the padding.

To revert: define one layout of a struct of device registers (packed, as the interpreter has it, or aligned with explicit padding) in the spec, implement it on every back end that lowers `volatile.*` (the interpreter's `elem.addr`/`field.addr` on `Loc::Mmio`, cg-thumb's `size`/`field_offsets`, cg-a64's `lower_so`, cg-x64), add a trace-comparison test for it next to `volatile_register_programs_agree_on_mmio_traces`, then remove `check::volatile_rules` and the frontend's "`Volatile<T>` registers hold integers in v0".

### 11. What is not decided here

Tracked in issue #190: memory is still untyped behind pointers (an in-bounds `copy.bytes` or `elem.addr` can reach a slot of another type inside one object, and `inttoptr` makes any pointer type); aggregate types as function or block parameters and results; the width of `inttoptr`'s source; pointer leaves of a `global` outside a struct; whether an extern's signature is the one the host implements (each backend checks its own list).

### 12. Memory inside a struct that holds a function pointer: no literal constant index or count out of bounds (#221)

The bounds rules of `pointer_steps` (RFC-0011 section 4.2) covered memory whose own type holds a function pointer. The other direction was open with fielded structs only: `Q {[u64; 1], fnptr<() -> unit>}` and `O {[u64; 1], fnptr<() -> unit, cap(no_heap)>}`. A `cap(no_heap)` function read Q's plain function pointer as a `u64` at index 1 of Q's array, wrote it at index 1 of O's array, which is O's `cap(no_heap)` field, and called through it. `verify` and `check` accepted it. The interpreter and cg-a64 trapped `fnptr_class` (ADR-0022), so no back end called a heap-using function from `cap(no_heap)` code. cg-x64, cg-thumb and cg-wasm refuse function pointers.

Decision: a pointer that a function derives from a pointer to a struct holding a function pointer in any field is "near" a function pointer. The derivation is `field.addr` from the struct, then any chain of `field.addr`, `elem.addr` and block arguments. The struct may be written by name only; its definition counts. For a near pointer, `verify` rejects two literal forms:

- a literal constant `elem.addr` index (a `const` result) outside `0..len` of an array, a negative signed constant included, unless a `bounds.check` of that index against a constant no larger than the length dominates it (the frontend writes `s.arr[7]` as `bounds.check 7, 4`, then `elem.addr %field, 7`; the check traps first, review round 2 of #225, B2);
- a literal constant `copy.bytes` count above the pointee's slots.

It does not evaluate arithmetic. An index computed from constants (`add.wrap` of two `const`s) and a constant step from an element pointer are left to the run-time class check, like every dynamic index.

Any field counts, before or after the array. The issue's module, ADR-0022's P2 (a constant index past a `[u64; 1]` field) and P4 (`copy.bytes` of 2 slots over a `u64` field) are early errors.

A dynamic index and a step from an element pointer stay allowed. They catch nothing a constant does not, and they are how the frontend iterates and slices an array field. A view of an array is "element pointer to index 0, then step"; its bound comes from the loop condition or a dynamic `bounds.check`. The first version of this rule (PR #225, round 1) also required a constant or bounds-checked index and forbade steps. The round-1 review showed that this rejected ordinary source programs that run on main, through every back end's `verify`:

- `for x in &s.arr` next to a `fn` field;
- `sum(&s.arr[k..3])`;
- `for x in &t.r0` in a `#[layout(c)]` table with an `Option<unsafe fn>` field;
- `for x in &q.items` over a `FixedVec` field next to a callback;
- a method iterating `&self.buf[0..self.n]`.

Those programs are now in the adversarial corpus (`tests/adversarial/fnptr_views/`), accepted and running. Fixing the frontend instead, by indexing an array place under a constant `bounds.check`, would not cover subslices: `a[n..n]` is valid and empty, so `n` is not checked against the length.

So these rules are early errors, not the soundness argument (ADR-0022 decision 4). A dynamic index or a step past an array field, a pointer laundered through a load, a call, or a callee's parameter (P3, and P4 inside a callee) still reaches the field. They still trap `fnptr_class` at the call, on the interpreter and on cg-a64. Tests:

- `interp/tests/verify_types.rs`, `arrays_inside_a_struct_with_a_function_pointer_stay_in_bounds`: the constant routes are refused, the dynamic routes are accepted and trap.
- `cg-a64/tests/fnptr.rs`, `relabelled_memory_traps_fnptr_class`: P2 and P4 are refused; P3, P4 in a callee, an element step and a dynamic index trap on a64-sim too.

A constant index 0 into a zero-length array field of such a struct is refused: index 0 there is the next field.

The set of struct names whose definition holds a function pointer is computed once per module (`Module::structs`), without recursion over names. `Structs::has_fnptr` looks names up in that set, and `Structs::any_inside` is a worklist with a hash set. Before, a chain of 4000 names under 4000 `elem.addr` took 462 s to verify in a debug build, and a chain of 20000 names overflowed a 2 MiB stack (#220).

To revert: drop the `near` set in `check::pointer_steps` and its two uses (the constant array index and the constant `copy.bytes` count). The refused variants of `arrays_inside_a_struct_with_a_function_pointer_stay_in_bounds`, and P2 and P4 in cg-a64's `relabelled_memory_traps_fnptr_class`, are then accepted again and trap `fnptr_class` at run time; the class check still holds them. To make the rule stricter, change the frontend's array views first and keep `tests/adversarial/fnptr_views/` accepted. Keep the precomputed name set; it changes no answer.

### 13. A step from an element of a known array of function pointers (#228)

Decision 12 kept the rule for memory whose own type holds a function pointer: inside a struct, no step from an element pointer. So `for g in &s.cbs`, with `cbs: [fn(u32) -> u32; 2]` a struct field, was refused by every back end's `verify`: the frontend gives `%q = elem.addr %cbs, 0` and then `elem.addr %q, %i`, bounded only by the loop condition.

Decision: the frontend puts `bounds.check %i, %len` before that step when the element type holds a function pointer (for an array field `%len` is the constant length). The verifier accepts a step `elem.addr %q, %x` from `%q = elem.addr %a, c`, with `c` a constant and `%a` a pointer to `[E; n]`, when `c + x < n` is shown as for a direct index: `x` a constant, or a dominating `bounds.check %x` against a constant no larger than `n - c`. That address is element `c + x` of `%a`, which `elem.addr %a, c + x` reaches under the existing rule, so the step reaches nothing the direct index does not. Everything else stays refused: a step without the check, a check against more than `n - c`, a non-constant `c`, a check after the step or of another value, a base that is not an array (`interp/tests/fnptr.rs`, `a_step_over_a_function_pointer_array_field_needs_its_bound`), and a slice parameter or a subslice, whose length is not a constant (`function_pointer_views_that_stay_refused`). The extra `bounds.check` runs only in loops over function-pointer views, which were refused before or iterate a local array.

To revert: drop `step_in_array` in `check::pointer_steps` and the frontend's `et.has_fnptr()` condition in `lower_for`; `tests/adversarial/fnptr_views/fn_array_field_for.onu` and the two `fn_array_field_*` programs of `cg-a64/tests/fnptr_src_corpus` are then refused again.

## Consequences

- A module that fails these rules is a bug in whoever produced it (section 8). The producers found emitting such IR when the rules were turned on are listed in the PR, each fixed at the producer.
- cg-spirv needs no change: it runs `check::check` before lowering, so a kernel with an ill-typed block argument is refused before `edge_stores` could emit an `OpStore` of the wrong type.
- A `call_extern` result is typed by the declaration, which the verifier cannot compare with the host. The interpreter now checks each host result against the declared type (`Machine::extern_result`, a runtime error); before, `extern fn @input(u32) -> bool` gave the host's integer as a `bool`.
- The interpreter keeps its dynamic checks. They are now unreachable for verified IR except through memory (decision 10, #190 item 1).
