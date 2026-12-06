# ADR-0036: RFC-0013 §5.9 length loans: what a length loan forbids, and the function's own store

- **Status:** Accepted (an agent decision, for Lumina to confirm or revert)
- **Date:** 2026-12-06
- **Decided by:** the core-lane author of issue #174 under ADR-0007 principles 2 and 4 (agent); reported after the fact (ADR-0017)
- **Applies to:** RFC-0013 §5.9 (amended: §5.9.1), §6.2, §6.3, §7.2 rule 2, §14.7; ADR-0032 decision 7 (which this closes); ADR-0023 decision 4
- **Required by:** issue #174, an entry condition of RFC-0013 stage 4 (M2): §6.2's argument and the Fixed-type row of §6.3 lean on length loans, and §5.9 could not be implemented as written.

## Context

§5.9 says: an integer loaded from memory and used as a bound carries a shared loan on the path it was loaded from, live until the last access it justifies, and "a write or invalidation of that path while the length loan is live is an error".

Read literally this rejects the generators' own code, which is safe:

- `pop`, `truncate` and `clear` load the length, **store the lowered length**, and then take the address of the element at the old length with no `bounds.check` to move it out. That order is #71's fix (§7.2 rule 2: lower the length before the destructor runs).
- `push` loads the length, calls `grow(self, …)` with the collection as a written argument, and then stores the element at the loaded length. `grow` writes the buffer and the capacity, never the length.
- `Map.insert` loads the entries' length, calls `reserve_total(self, …)`, and stores the entry at the loaded length.
- `remove` keeps its loop counter in a stack slot: an integer loaded from memory, used as an unchecked index, and stored again each round.
- Outside the generators, `let d = holder.data;` copies a view out of a holder field: its length is an integer loaded from memory and later a bound, and moving the holder afterwards is safe (the copy is a value, and its pointer carries the loans).

§5.9 also leaves open which loads count, and what "the last access it justifies" is when the index is checked again later.

## Decision

### 1. What a length loan protects

A length loan protects one thing: **between the load of a length and the last access that load justifies, nobody else changes that length.** It does not prove the index arithmetic (the check never did: an `elem.addr` with no `bounds.check` is the generator's to get right, and the physical checks and the tracker of §11.4 test it). So the question for every write of the path is "does the function still know the length?":

- **A write the function cannot see into ends the loan**: a call that writes the path through an argument or by name, a `copy.bytes` over it, a `move`, a `storage.dead`, a free. This is §5.9 as written.
- **The function's own `store` of a value derived from that very load does not** (derived: computed from it by integer arithmetic, also through block arguments). The function knows the new length exactly as well as it knew the old one; the loan goes on. This is `pop` (`store len - 1`, then the slot at `len - 1`) and `truncate`.
- **The function's own `store` of any other value ends it.** `store len, 0` between a `bounds.check i, len` and the access is rejected. (No generator does this; if one needs to, it reads the length again.)

Why this is sound for views: a view of elements is a pointer, and a pointer has its own loan (§5.2). Every shrink is a call of a method that takes the collection `&mut`, a deep write that conflicts with the view's loan whether or not a length is involved. Inside the shrinking method no view of the caller's exists as a value, and the caller's rule keeps any live view from reaching the call. So "no view outlives the elements it covers" is the pointer rule's job, and the length rule adds exactly the integer case: a bound checked against a length that changed before the access.

- **Alternative rejected: any own store keeps the loan.** It accepts the stale shape above in IR that is not a generator's, and nothing would then pin "by the function's own store" (issue #174).
- **Alternative rejected: change the generators to re-read the length.** It costs a load in every `pop` and `push` on every back end to satisfy a rule about code that is safe (ADR-0007 principle 4: make the checker more precise).
- **To revert:** delete the `len_exempt` test in `Fa::len_conflict` (`front/loans.rs`); `pop`, `truncate` and `remove` then need a second load of the length.

### 2. Which loads, and until when

- **An integer `load` from a field of a std collection's header** (`Vec`, `FixedVec`, `Map`, `FixedMap`, `FixedString`, `Ring`) is a candidate; whether it is a length is decided by its use, as §5.9 says. That is the memory whose integers count elements and whose generated methods keep them true. Not a candidate: a view's length copied out of a holder field or a local (part of a view value; the copied pointer's loans protect the elements), and a generated function's own loop counter in a stack slot. This narrows §5.9's "an integer loaded from memory through a pointer"; the first run with every integer load rejected the safe copy-out above (`a02_copy_out_then_consume`).
- A loan is **live while a value carrying it is still going to justify an access**: the value is the index of a later `elem.addr`, or the bound of a `bounds.check` whose index is such a value (so the bound of a bound counts: `bounds.check hi, len` then `bounds.check i, hi` then the access keeps `len` live to the access; this is how a view's range is formed).
- **A value that passes a `bounds.check` is justified by that check's bound**, not by the lengths it was computed from. The check is looked for earlier in the access's own block, which is where lowering puts it; a check in another block is not seen, and the index then counts with the lengths it was computed from (stricter, never looser). `let n = v.len(); v.push(x); v[n - 1]` is checked against the length read after the `push`, so the first length is only a number. Without this every length-derived index would be a loan across the statements between.
- A length used only as a number (`return v.len()`, a loop condition) is no loan. O6's elided bounds are covered as far as they end in an unchecked `elem.addr`, which is the only form they have in the IR.
- **A slice's length** (§5.9's fourth point) is an SSA value, not memory: no write can change it, and the elements are protected by the slice pointer's own loan, which every access through the slice uses. Nothing to implement.

- **To revert:** `collection_type` and the `checks` walk in `Fa::len_analysis` (`front/loans.rs`).

### 3. Across calls: per field, where there is no source signature

A call written in source acts by its signature (§5.4): a `&mut` argument is a write of everything under it, lengths included. A call with no source signature (one generated function calling another) acts by the callee's summary, which now also says **which fields** of the pointee the callee may write, two levels deep (`Summary::writes_fields`, internal; a write not under one field is "all"). So `push` keeps its length loan across `grow`, which writes fields 0 and 2 of the header, `Map.insert` keeps the entries' length (field 0.1) across `reserve_total`, and neither would across a callee that writes the length.

- **To revert:** drop `writes_fields`; `push` then reads the length again after `grow`.

### 4. A destructor inside a generated collection method (§7.2 rule 2)

The receiver of a generated collection method may be a whole global whose element destructor changes that global by name; the caller's rule B exempts that receiver (ADR-0023 decision 4) because "the generators hold nothing across the destructor call". For lengths that is now checked instead of trusted: inside a generated collection method, a call that may change any global by name (a destructor, drop glue, an extern that may re-enter) ends every length loan on the receiver (`length_loan_conflict`). The generated `truncate` passes because it reads the length again each round. In any other function a parameter cannot be a global the callee changes: the caller's rule B rejects that call.

Pointers into the receiver held across the destructor are not covered by this decision (the same exemption applies to them and is still trusted to the generators and to §11.4's tracker, which does check it at run time, ADR-0035 decision 4). Left as it is.

### 5. Shadow, and one rule id

The rule runs in `front::loans` for every function (source and generated), in shadow mode like the rest of the IR check (M1): no verdict changes. Its rule id is `length_loan_conflict`.

## Consequences

- RFC-0013 §5.9.1 states the reading; §14.7 the results.
- No generator changes. No program the old checker accepts is rejected by the IR check on the corpora or in the fuzz campaigns (§14.7).
- The boundary is pinned by IR tests (`loans::tests::a_length_loan_*`) and by `tests/adversarial/length_loans/`.
- Stage 4 can use §6.2's argument for the Fixed-type row of §6.3.

Dissent: none recorded.
