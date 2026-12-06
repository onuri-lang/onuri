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
- **The function's own `store` of the loaded length moved by constants does not**: the stored value is the load itself, or `x + c` / `x - c` where `c` is a `const` and `x` is such a value again. The function knows the new length exactly (the old one, moved by a number it can see), and every slot below the length it loaded is still allocated, because nothing else ran; the loan goes on. This is all the generators do: `pop`, `truncate`, `remove` and `swap_remove` store `len - 1` and then use the slot at `len - 1`. (The first version said "derived from that very load", by any integer arithmetic and through block arguments. That accepted `store len, len - len`, which is "derived" and is zero. Review round 1.)
- **The function's own `store` of any other value ends it.** `store len, 0` between a `bounds.check i, len` and the access is rejected, and so are `len - len`, `len * len`, a value that came through a block argument or a slot. (No generator does this; if one needs to, it reads the length again.)

Why this is sound for views: a view of elements is a pointer, and a pointer has its own loan (§5.2). Every shrink is a call of a method that takes the collection `&mut`, a deep write that conflicts with the view's loan whether or not a length is involved. Inside the shrinking method no view of the caller's exists as a value, and the caller's rule keeps any live view from reaching the call. So "no view outlives the elements it covers" is the pointer rule's job, and the length rule adds exactly the integer case: a bound checked against a length that changed before the access.

- **Alternative rejected: any own store keeps the loan.** It accepts the stale shape above in IR that is not a generator's, and nothing would then pin "by the function's own store" (issue #174).
- **Alternative rejected: change the generators to re-read the length.** It costs a load in every `pop` and `push` on every back end to satisfy a rule about code that is safe (ADR-0007 principle 4: make the checker more precise).
- **To revert:** delete the `len_exempt` test in `Fa::len_conflict` (`front/loans.rs`); `pop`, `truncate` and `remove` then need a second load of the length.

### 2. Which loads, and until when

- **An integer `load` from a field of a std collection's header** (`Vec`, `FixedVec`, `Map`, `FixedMap`, `FixedString`, `Ring`) is a candidate; whether it is a length is decided by its use, as §5.9 says. That is the memory whose integers count elements and whose generated methods keep them true. Not a candidate: a view's length copied out of a holder field or a local (part of a view value; the copied pointer's loans protect the elements), and a generated function's own loop counter in a stack slot. This narrows §5.9's "an integer loaded from memory through a pointer"; the first run with every integer load rejected the safe copy-out above (`a02_copy_out_then_consume`).
- **A value carries** the loans of the loads it is computed from by integer arithmetic, passed from as a block argument, or kept in one of the function's own integer slots (a `stack.alloc` of an integer whose address is only loaded from and stored to: a generated loop's counter, a source local). The slot is no candidate; what is stored in it travels through it.
- A loan is **live while a value carrying it is still going to justify a use of the collection**. The uses are an `elem.addr`, and a `store` of an integer into a header field (the function writes a length it computed from the one it read: storing `len - 1` relies on `len`). What justifies an `elem.addr` is found by walking back from it over **everything that dominates it** (its own block, then its dominators' blocks), starting with its index:
  - a value that a justifying value was computed from justifies too;
  - **the bound of a `bounds.check` that a justifying value passed justifies too.** The check may be in any dominating block: `swap` checks both indices in its entry block and takes the addresses in the `if i != j` block; `&f.as_str()[a..b]` checks, calls `@text.range_ok`, and takes the address in the block after the test. The bound of a bound counts (`bounds.check hi, len`, then `bounds.check i, hi`, then the access keeps `len` live to the access; this is how a view's range is formed). Because the walk goes backwards over dominators, the first check of a value it meets is the nearest one that dominates the access.
  - **The check replaces the checked value** (the lengths that value was computed from no longer matter) **only when its bound is the accessed collection's length**: the access is directly into a collection's storage (the base is a `Vec`'s buffer loaded from its header, or a field of the header) and the bound carries a loan loaded from that same header; or the access is not directly into a collection's storage (a view, an array), where the bound is part of the view's value and the view's pointer has its own loan. `let n = v.len(); v.push(x); v[n - 1]` is checked against the length read after the `push`, so the first length is only a number. A check against any other bound (`bounds.check i, 1048576`) adds its bound and drops nothing.
  - **what the index, or a value the index was computed from, is compared with justifies too** (a `cmp`). A loop that takes its counter from a slot and compares it with a length before the access is bounded by that length as surely as by a `bounds.check`, and a guard is how every generated loop is bounded. Only the index side counts: a bound compared with something else (`old == nt` in `Map.rebuild`, before the table of size `nt` is filled) says nothing about the access.
- A length used only as a number (`return v.len()`, a comparison that guards no access into the collection) is no loan. O6's elided bounds are covered as far as they end in an unchecked `elem.addr`, which is the only form they have in the IR.
- **A slice's length** (§5.9's fourth point) is an SSA value, not memory: no write can change it, and the elements are protected by the slice pointer's own loan, which every access through the slice uses. Nothing to implement.

- **To revert:** `collection_type` and `justify` in `Fa::len_analysis` (`front/loans.rs`).

### 3. Across calls: per field, where there is no source signature

A call written in source acts by its signature (§5.4): a `&mut` argument is a write of everything under it, lengths included. A call with no source signature (one generated function calling another) acts by the callee's summary, which now also says **which fields** of the pointee the callee may write, two levels deep (`Summary::writes_fields`, internal; a write not under one field is "all"). So `push` keeps its length loan across `grow`, which writes fields 0 and 2 of the header, `Map.insert` keeps the entries' length (field 0.1) across `reserve_total`, and neither would across a callee that writes the length.

- **To revert:** drop `writes_fields`; `push` then reads the length again after `grow`.

### 4. A destructor inside a generated collection method (§7.2 rule 2)

The receiver of a generated collection method may be a whole global whose element destructor changes that global by name; the caller's rule B exempts that receiver (ADR-0023 decision 4) because "the generators hold nothing across the destructor call". For lengths that is now checked instead of trusted. Inside a generated collection method, at a call that may change any global by name (a destructor, drop glue, an extern that may re-enter):

1. **Every length loan on the receiver that is live across the call is an error** (`Fa::len_receiver`). With decision 2 that includes a length that is only compared with a slot counter in a loop around the call, and a length whose `- 1` is stored after the call.
2. **An access into the receiver's storage that can come after such a call must be justified by a length of the receiver** (`Fa::len_after_reentry`). With point 1 that length was read after the call. An access there that no length justifies (an index kept from before the call in a way the analysis does not follow) is rejected, so "no loan found" is never an acceptance after a re-entry.
3. **The receiver's storage is not handed to drop glue or a destructor.** Drop glue reads the length once and keeps it across the destructors it calls (`@drop.Vec<T>`: `for j in 0..len { drop(elem j) }`). That is sound only because its parameter is its own: nothing reaches it by name. For a source caller that is rule B and the move of the value; for drop glue calling drop glue it holds by induction; and a generated collection method, the one caller whose receiver may be a global, must not pass a pointer under its receiver to a callee that is not itself a collection method and may change a global. The generators do not: `truncate` moves the element to a slot of its own first and drops it there. This is how drop glue is covered (the first version left `@drop.*` out without a reason).

The generated `truncate` passes: it lowers the length, moves the element out, and reads the length again each round. The shape it had before #71 (the length read once, a slot counter compared with it, each element dropped where it lies, the length stored at the end) is rejected by each of the three points; RFC-0013 §5.9's sentence about it is true again. In any other function a parameter cannot be a global the callee changes: the caller's rule B rejects that call.

Pointers into the receiver held across the destructor are not covered beyond point 3 (the same exemption applies to them and is still trusted to the generators and to §11.4's tracker, which does check it at run time, ADR-0035 decision 4). Left as it is.

### 5. Shadow, and one rule id

The rule runs in `front::loans` for every function (source and generated), in shadow mode like the rest of the IR check (M1): no verdict changes. Its rule id is `length_loan_conflict`. (Review round 1 adds a second id that is not about lengths, `generated_writes_shared`: decision 6.)

### 6. The rule is fuzzed on mutants of the generators

The source-level fuzzer never produces a wrong generator, so on generated programs `length_loan_conflict` is never the only rule that fires (the review measured it on 8,000 programs), and a hole in this rule is invisible to it. `oir-fuzz-borrow mutate` (`fuzz-borrow/src/mutate.rs`) makes the wrong generators: it takes a program both checkers accept that runs clean, and changes the IR of one generated function (a collection method, drop glue, a text function) between a length load and an access: a store of zero to the header field; a call of the collection's own `truncate(self, 0)`; the length load hoisted to the entry block (read once); a second load of a field dropped in favour of the first; a header store moved behind a later call (the length lowered after the destructor ran). Each well-formed mutant is checked by the IR check and run under the debug checks and the tracker.

**The claim a campaign checks: every mutant that faults at run time is rejected by the IR check.** A mutant that is accepted and faults is a hole and fails the campaign. The counts (mutants, rejected, rejected and fault, accepted and clean, accepted and fault) are in RFC-0013 §14.7.

**What the first campaign found.** One mutant was accepted and faulted, and it was not about lengths: a store put into `@Map<u32, u32>.find`, which `contains_key(&self)` calls (base `tests/adversarial/global_state/att109b_x03.onu`). The tracker faulted with a write through the caller's shared loan. The IR check took the method's kind from the call side table (`&self`: a read) and never compared the generated body with it: a generated function has no source signature to be checked against. It does now: a call with a side-table entry whose callee is a generated function that may write through an argument lent as shared is an error at the call (`generated_writes_shared`; `a_generated_reader_that_writes_is_a_write_at_its_call`). No generator does this, so no program's verdict changes; a wrong generator that did would have been a silent write under a shared loan. This is a hole of §5.6 ("generated code is checked"), found because the rule's fuzzer finally changes generated code.

- **To revert:** delete the `mutate` command; the rule is then tested by the IR tests alone.

### 7. Review round 1 (PR #186)

The soundness review found the rule accepting what §5.9 says is rejected. Both blocking findings were holes: accepted by both checkers, a fault at run time.

- **H1: the `truncate` of before #71 was accepted.** Its index came from a stack slot ("not a candidate") and its length was only compared ("a loop condition is no loan"), so there was no loan for the destructor call to end. Fixed by decision 2 (a slot carries; a comparison with the index is a bound; a header store is a use) and decision 4 (points 2 and 3). `a_length_compared_with_a_slot_counter_is_a_loan_across_a_destructor`, `a_method_does_not_hand_the_receivers_storage_to_drop_glue`, `a_length_stored_after_a_destructor_is_a_loan_across_it`.
- **H2: "a check in an earlier block is not seen: stricter, never looser" was false.** Not seeing the check lost the only loan there was, so a shrink between the check and the access was accepted (`swap`; a text range). Fixed by decision 2 (checks by dominance). `a_bounds_check_in_a_dominating_block_holds_its_length`, `a_text_range_check_holds_the_length_across_its_block_split`.
- **"Derived from the same load" was unconditional** (`len - len`). Decision 1 pins it. `the_own_store_exemption_is_the_loaded_length_moved_by_a_constant`.
- **A check against any bound dropped the index's loans.** Decision 2: only the accessed collection's length does. `a_check_against_another_bound_does_not_end_a_length_loan`.
- **`@drop.*` was left out.** Decision 4, point 3.
- **The rule could not be fuzzed.** Decision 6.

Each test has its accepted twin: the function as generated, the same edit with a destructor that changes no global, the store before the length is read, the check against the length read again. No generator changed. The stricter rule rejects no program the old checker accepts (§14.7).

## Consequences

- RFC-0013 §5.9.1 states the reading; §14.7 the results.
- No generator changes. No program the old checker accepts is rejected by the IR check on the corpora or in the fuzz campaigns (§14.7).
- The boundary is pinned by IR tests (`loans::tests::a_length_loan_*` and the tests of review round 1 below), by `tests/adversarial/length_loans/`, and by the mutation mode of `oir-fuzz-borrow` (decision 6).
- Stage 4 can use §6.2's argument for the Fixed-type row of §6.3.

Dissent: none recorded.
