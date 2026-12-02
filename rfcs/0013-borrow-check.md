# RFC-0013: Borrow check over the lowered IR

- **Status:** Draft — blocked. Adversarial pass 4 found 3 blocking findings after soundness fix attempt 3 of 3 (section 17, pass 4). The ADR-0010 stop line is crossed; ADR-0013 is "Proposed — blocked" and the case is with Lumina.
- **Author:** core lane (drafted for Lumina)
- **Reviewers:** core domains with veto (Android, embedded, server, AI/GPU; CONSTITUTION 6.3); Web (advisory); security (6.6)
- **Depends on:** RFC-0001 (candidate A, ADR-0003), RFC-0003 (a2), RFC-0007 (§11), RFC-0010, ADR-0010 (criterion 3c); RFC-0011 (draft, PR #87) and RFC-0012 (draft) for the parts that mention them
- **Amends:** RFC-0007 §11 (lifted in stage 4 of section 12); spec/syntax-v0.md §6 (liveness becomes per instruction); spec/ir-v0.md §1 (the frontend now checks ownership on its lowered IR, with markers erased before the IR leaves it)
- **Decides:** where and how candidate A's borrow rules are checked once views into `Vec` and `Map` buffers return; the evaluation order that the check relies on; how the new check replaces the syntactic one

Citations are at `96c5848` (the `main` this RFC starts from) unless noted. "#71" is PR #71 (RFC-0007 collections), whose review history is quoted from its PR comments.

## 1. Summary

The borrow check moves from a syntactic pass before lowering to a dataflow pass over the IR that the frontend lowers. The pass sees the same instructions, in the same order, that the interpreter and every backend run.

- **Where:** on each function's lowered IR, after task lowering and before `check::verify`. Lowering adds six marker instructions (section 4.3) that tell the check where source references, moves, scope ends and suspensions are. The markers are erased before the IR leaves the frontend. IR v0 does not change for backends.
- **Model:** places are access paths. Every pointer value is a loan on a set of paths. A loan is live while some value or local that carries it is live (Polonius style: origins are sets of loans, and liveness is per instruction). An action that conflicts with a live loan is an error.
- **What the action is** comes from a closed table over IR instructions (section 5.4). The table is an exhaustive Rust `match`, so a new instruction cannot compile without a decision. Source constructs are not modelled one by one.
- **Evaluation order** is fixed in the spec (section 6): left to right, the base of a place before its index, the right side of an assignment before its place, and two-phase loans for method receivers. The order decides which programs are accepted. It never decides soundness: the check runs on the order that executes.
- **Views come back:** `as_slice`, `as_mut_slice`, `&v[i]`, `&mut v[i]`, `&v[a..b]`, `for x in &v`, `for x in &mut v`, `for e in &m`, `get_ref`, `get_mut`.
- **Migration:** both checkers run. A program is accepted only if both accept it, except for the RFC-0007 §11 errors, which the new check decides alone. The old checker is deleted only after criterion 3c is met.

The RFC spends no novelty budget. The rules are Rust's (NLL, two-phase borrows), checked on a lower form.

## 2. Motivation

Candidate A promises that safe code has no use after free (RFC-0001 §3, S1). In v0 that promise is kept by `check_borrows` (`interp/src/front/lower.rs`), a pass over the syntax of one block before it is lowered. #71 showed the limit of that design:

| Round | Fix | New holes found by the next review |
|---|---|---|
| 1 | right side of `=` first; argument overlap (27524a7) | a view stored in a struct literal borrowed nothing |
| 2 | one `borrows()` function for every view form (eb9a638) | names bound earlier in the same block had no type, so `borrows` fell through to "nothing" |
| 3 | typed same-block scope, conservative fallback, 1,224 enumerated programs (1abb3eb) | 13 programs inside one expression: a view is formed, then an index or argument in the same expression grows the `Vec` |

Each round closed what was reported, and each review found a construct the pass did not model. The ADR-0004 stop line stopped the work. Lumina removed views into growable storage for stage 1 (RFC-0007 §11).

The round-4 holes share one shape. The syntax says nothing about when a view is formed relative to an index or an argument. Lowering decides that, and the syntactic pass guessed. A check over the lowered code does not guess.

ADR-0010 criterion 3c asks for this check. Benchmark tasks may use views into growable collections only after 3c (ADR-0010 decision 5). The Thumb-2 encoder and the IR parser in Onuri (criterion 3b, stage-2 goal) need slices of `Vec<u8>` and `for x in &v`. RFC-0012 item 10 defers sub-range views to this RFC.

## 3. Requirements

| # | Requirement | Source |
|---|---|---|
| R1 | Views into `Vec` and `Map` buffers compile (`as_slice`, `&v[a..b]`, `for x in &v`, `&v[i]`) | ADR-0010 3c |
| R2 | Every use-after-free program found in #71's reviews is rejected and kept as a regression test | ADR-0010 3c |
| R3 | Two adversarial reviews in a row find no accepted program that reads or writes a freed buffer | ADR-0010 3c |
| R4 | No program accepted in stage 1 is rejected, unless it is shown unsafe | ADR-0010 3c, ADR-0007 principle 3 |
| R5 | No run-time cost: no inserted instruction, no flag, no counter | E5, A2, A6, S6, G1 |
| R6 | Interrupt handlers count as another thread; borrows of handler-shared globals stay inside `critical` | E8, RFC-0001 4.7 |
| R7 | No borrow of task state is live across `await` (a2) | RFC-0003, ADR-0005 |
| R8 | Scoped boundary handles cannot escape their entry | RFC-0011 §4.4 (draft) |
| R9 | Errors are structured and name the loan, the conflicting action, the later use and a fix | CONSTITUTION 4.4 |
| R10 | No new feature unique to Onuri | CONSTITUTION 3.2, 4.2 |

## 4. Where the check runs

### 4.1 Options

| Option | For | Against |
|---|---|---|
| **(a) Typed HIR.** A tree with types and resolved names, before lowering | Source spans are exact. Close to Rust's HIR, so familiar | Evaluation order is still implicit in the tree. Each construct (literal fields, `match` scrutinees, method receivers, `for` heads) needs its own rule for when a loan starts. That is the #71 failure mode, one layer down |
| **(b) A new MIR** between HIR and IR | Rust's choice. Explicit order and control flow | A third representation to build, keep in sync with lowering, and test. Two lowerings (HIR→MIR→IR) must agree on order, or the check proves the wrong program |
| **(c) The lowered IR plus markers** (chosen) | The check sees exactly what runs, in the order it runs. Every path and every temporary is explicit. IR v0 is small (about 40 instructions), so the action table is closed. `keep_across_await` already analyses lowered code this way (`front/lower.rs`, RFC-0003 a2) | IR v0 has no reference types and no source spans. Both are restored by markers and a side table (4.3) |

### 4.2 Why (c)

1. **The order is the executed order.** #71's holes came from the gap between source order and lowering order. Option (c) has no such gap. Option (b) has it between MIR and IR.
2. **The set of actions is closed.** A source language grows (RFC-0012 adds tuples, `if` expressions, temporaries, `const`). Each new form lowers to the same IR instructions, so the check covers it with no new rule. Under (a) each form is a new chance to miss a case.
3. **Default deny.** An instruction the table does not know is a compile error in the checker itself (an exhaustive `match`). A pointer that no marker explains is still a loan, with its kind taken from how it is used (section 5.2). Missing information makes the check stricter, never weaker.
4. **One representation.** No new IR to specify (CONSTITUTION 4.5). The markers live only inside the frontend.

What (c) costs: diagnostics need the side table to map IR points back to source text (section 9). The check must run after every frontend transformation that moves memory accesses. Task lowering is the only one today. It runs before the check.

### 4.3 Markers

Lowering emits six marker instructions. Each is an identity or a no-op at run time. They exist only between lowering and the check. The check erases them, so `check::verify`, the interpreter and every backend see IR v0 unchanged.

| Marker | Emitted for | Meaning to the check |
|---|---|---|
| `%r = borrow.shared %p` | `&p`, a view, an autoref for a `&self` method | a new shared loan on `p`'s paths; `%r` carries it |
| `%r = borrow.unique %p` | `&mut p`, `as_mut_slice`, `for x in &mut v` | a new unique loan |
| `%r = borrow.two_phase %p` | the receiver of a `&mut self` method call; a `&mut p` written as a call argument | a unique loan that acts as shared until its use as that call's argument (section 6.4) |
| `move %p` | a resource moved out of a place (by-value argument, `let`, return, `pop`/`remove` result) | a write to every path under `p` |
| `storage.dead %slot` | the end of a local's scope | a write to every path under the slot; later uses of loans on it are errors |
| `suspend` | each `await` (the edge where the poll function returns `Pending`) | no loan on task state or on the poll frame may be live across it |

Each marker carries a side-table entry: the source line, the source text of the expression (for example `v.as_slice()`), and for `borrow.*` whether the loan is a `let` binding, an argument, a holder field or a temporary. Calls carry the callee's source name and, per argument, the parameter's reference kind.

## 5. The model

### 5.1 Places and paths

A **path** is a root and a list of projections.

- **Roots:** a local (`stack.alloc`), a global (`global.addr`), a text literal (`rodata`), a pointer parameter (the caller's place, `param^`), a field of the task state.
- **Parameter loans.** Each pointer parameter also carries one opaque loan, its **parameter loan**, standing for whatever the caller lent. So a pointer derived from a parameter, or a borrowed (view or reference) field loaded through one, never has an empty origin, and 5.7 sees it.
- **Parameters start with a stored origin.** At function entry, every path under a pointer parameter's root, including a struct or enum passed by value (lowering passes it as a pointer to the caller's slot), has the stored origin {that parameter's loan}. A load, a `copy.bytes` or a move from such a path carries it. So `fn put2(o: &mut Scan, s: Scan) { let t = s; o.data = t.data; }` is `borrow_escapes`, and a by-value `Option<&T>` parameter is tracked like a reference parameter.
- **Ownership moves carry no loan for owning pointers.** An owning pointer (a collection's buffer, as the side table marks it) is not a borrow. When a value is moved (a `move` marker on its source, or a by-value resource parameter), the copy drops only the loans on its owning-pointer fields. The stored origins of its borrowed fields, including a parameter's entry origin, move with it. So the generated `push` of a `Vec<Vec<u32>>`, `fn mk(v: Vec<u32>) -> S { return S { items: v }; }` and `t::start` with a `Vec` argument are not escapes.
- **Projections:** `.f` (field `f`), `[*]` (any element), `^` (through a pointer loaded from memory).

So `v.buf^[*]` is "any element of the buffer that `v`'s header points to", and `s.data` is the view field of a holder.

- Indices are not distinguished: `[*]` overlaps every index. `&mut a[0..2]` and `&a[2..4]` conflict, as in Rust without `split_at_mut` and as in v0.
- Fields are distinguished: `&mut s.a` and `&s.b` do not conflict. (v0 treated a resource as one place. This only accepts more.)
- Two paths **overlap** if one is a prefix of the other, where `[*]` matches any index.

### 5.2 Loans

Every pointer-typed SSA value is a **loan**, except roots. This covers source references and the internal pointers lowering makes, such as the buffer pointer loaded to read `v[i]`.

A loan has:
- **paths:** the set of paths the pointer may point to. They come from the IR: `field.addr p, k` adds `.k`; `elem.addr p, i` adds `[*]`; a block parameter joins its incoming values; a call result follows the callee's signature (5.6). A `load` of a pointer from path `P` depends on the field: for an **owning** pointer field (a collection's buffer, as the side table marks it) it gives `P^`; for a **borrowed** field (a view or reference field of a holder) it gives the paths of the loans stored at `P` (5.3), not `P^`, so `let d = sc.data; consume(sc); output(d[0]);` is accepted as in Rust. A field the side table does not mark gives both.
- **kind:** shared or unique. A `borrow.*` marker gives it. Without a marker, it is unique if any store, unique call argument or `heap.free` goes through it or a pointer derived from it, and shared otherwise. Atomic accesses (load, store, read-modify-write, compare-exchange, at any scope) never make a loan unique: an atomic access through a shared loan is allowed, as `&AtomicU32` is in Rust. The inferred kind is exact for internal pointers.
- **parents:** the loans of the pointer it was derived from. Using a loan uses its parents.

A `borrow.shared` loan with a non-atomic write through it is a checker error (`internal_write_through_shared`). It means lowering or the type checker has a bug. So the markers are checked, not trusted.

### 5.3 Origins and liveness

The **origin** of a value is the set of loans it carries: its own loan and its parents. Origins flow:
- through SSA (a derived pointer, a block argument);
- through stack slots: a store of a value with origin `O` to a local path adds `O` to that path's origin; a later load from it carries the origin. A store replaces the origin (a strong update) only when the store's pointer has exactly one path, rooted at a local, with no `[*]` and no `^`. Every other store adds to the origins of all its paths (a weak update).
- into a call's result (5.6).

A value that is not a pointer (a `u32`, a `bool`) has an empty origin, even when it was computed from a loan. `v.len()` and `v[i]` of plain data carry nothing.

**A loan is live** at a point if a value or a stack path whose origin contains it is live there. Liveness is the usual backward dataflow over the control-flow graph. A `drop` of a holder whose type has a destructor is a use of the holder (its destructor reads its views).

**A deep access uses what is stored under it.** When an action reaches a path deeply (a call argument, a move, a destructor), every loan stored under that path is used at that action. So `f(&mut v, &sc)`, where `sc.data` holds a view of `v`, uses the view's loan at the call, and the argument-overlap rule (5.5) rejects it.

**The graph of a task.** For an `async fn`, the check runs on the lowered poll function with one extra edge from each `suspend` to the block that resumes it, for both liveness and origin flow. This is the "straight-through" graph that `keep_across_await` already builds. So a loan stored in task state before `await` and used after it is live across the `suspend`, and origins stored in task state survive the resume.

This is the Polonius formulation, location-sensitive: a loan is live only where something that carries it may still be used. It accepts Rust's "NLL problem case 3" (a reference returned on one branch, the map changed on the other), because on the other branch nothing carrying the loan is live. Rust's NLL rejects it.

### 5.4 Actions

Each instruction is one or more **actions** on paths, through an access pointer. The table is closed: `borrowck::effects` is one exhaustive `match` over `ir::Op` and `ir::Term`.

| Instruction | Action |
|---|---|
| `load p`, `volatile.load p` | read `paths(p)` through `p` |
| `store p, v`, `volatile.store p, v` | write `paths(p)` through `p`; `v`'s origin flows into the path (5.3); if `v` carries loans and `p` is not a local slot, see 5.7 (escape) |
| `copy.bytes d, s, n` | read `paths(s)` through `s`; write `paths(d)` through `d`; origins flow |
| `atomic.load/store/rmw/cmpxchg p` | atomic access to `paths(p)`: conflicts only with unique loans. The order and scope operands are kept and do not change the action |
| `elem.addr`, `field.addr` | none; defines a derived loan |
| `gpu.local_id`, `gpu.workgroup_id` | none |
| `stack.alloc`, `global.addr` | none; defines a root |
| `heap.alloc`, `heap.alloc_n` | none; the result is a root owned by whoever stores it |
| `heap.try_alloc_n T, n, dst` | write `paths(dst)` through `dst` (it stores the new pointer); the escape rule applies |
| `heap.free p` | write every path under `paths(p)` through `p` |
| `drop %v` (spec only) | the v0 frontend emits no `drop`: a destructor runs as `call @glue(%slot)`, a call with a unique argument (next row). An IR producer that emits `drop` gets the same action |
| `call @f(args)` | per argument, a deep read (shared parameter) or deep write (unique parameter, by-value resource, or no marker) of every path under the argument's paths, through that argument; then `@f`'s summary. A resource passed by value is passed as a pointer to the caller's slot, so it is a deep write |
| `call_indirect` (spec only; not in the v0 interpreter) | as `call`, with the union of the summaries of every function whose address is taken |
| `call_extern` | as `call`; the extern's summary is empty for Onuri memory, except for nested entries (8.3) |
| `critical.enter` / `critical.exit` | none; `critical.exit` ends loans on handler-shared globals (8.3) |
| `gpu.barrier` | none |
| `gpu.shared_alloc` | none; defines a root |
| arithmetic, compare, cast, `const`, `bounds.check`, `inttoptr` | none (`inttoptr` gives a raw pointer, 5.8) |
| `ret v` | a use of `v`; `v`'s origin must satisfy 5.7 |
| `br`, `cond_br`, `switch` | uses of their arguments |
| `trap`, `unreachable` | none |
| markers (4.3) | as in section 4.3 |

A **deep** access to `P` reaches every path that starts with `P`, including paths through `^`. A call that takes `&mut v` may touch `v`'s buffer. A call that takes `&v` may read it.

### 5.5 The conflict rule

At each action `A` on paths `P` through access pointer `a` (or directly on a root), for each loan `L` that is live after the instruction and has a path that overlaps `P`:

| `A` is | `L` is shared | `L` is unique |
|---|---|---|
| read | allowed | error, unless `L` is in `a`'s origin |
| atomic | allowed | error, unless `L` is in `a`'s origin |
| write | error, unless `L` is in `a`'s origin | error, unless `L` is in `a`'s origin |

"`L` is in `a`'s origin" means the access goes through `L` or through a pointer derived from it. That is how `r.f = 1` is allowed while `r = &mut s` is live, and `s.f = 1` is not.

**Within one call.** The arguments of one call act at the same time. Each argument's deep paths include the paths of every loan stored under it. Two arguments whose paths overlap conflict when either is unique. Derivation never excuses that: `f(r, r.as_slice())` and `f(r, r)` with `r = &mut v` are errors, as in Rust, because inside `f` the two parameters are separate roots. Two shared arguments never conflict. **Element references as arguments.** Where stage 1 passes `&v[i]` of a copyable plain-data element to a `&P` parameter as a copy in a temporary (RFC-0007 §11 table), it stays a copy, borrowed for the call, **but only when the call's result is not tied to that parameter** (5.6). When it is tied (`let r = id(&ps[0]);` with `fn id(p: &P) -> &u32`), `&ps[0]` is a view of `ps`, as stage 1 also treats it, and a later `ps.clear()` while `r` is live is rejected. So `h(&ps[0], &mut ps)` and `k(&mut ps, &ps[0])`, accepted in stage 1, stay accepted (R4); the second through the two-phase `&mut` argument (6.4). Everywhere else (`let r = &v[i];`, a holder field, a `&mut`, a non-copyable element) `&v[i]` is a view. This is the v0 argument-overlap rule, now on paths (`f(&mut s.v, &mut s)` and `f(&mut vv[0], &mut vv)` are errors; `f(&mut s.a, &s.b)` is allowed).

### 5.6 Calls

**Summaries.** Each function gets a summary, computed to a fixpoint over the call graph (whole program, as code generation already is, RFC-0008 U3):
- the globals it may read and may write, through any callee, any destructor its `drop`s run, and any generated collection method;
- for each pointer parameter, whether it may write through it (this must match the parameter's type: a write through a `&T` parameter is an error) and whether it holds a loan derived from that parameter across an action on a global (8.3).

**Results.** A call result that may hold a reference carries the origin of each argument its signature ties it to, together with every loan stored under that argument's paths. So `pick(&sc)`, returning `&sc.data[0..1]`, carries the loan on `v`'s buffer that `sc.data` holds. Without lifetime annotations (syntax-v0 §6), the elision rule applies: with one reference parameter, the result is tied to it. Generated collection methods state their ties exactly (`get_ref(&self, i)` ties the result to `self` only). A result tied to nothing may not hold a reference, and the callee is checked for that (5.7).

**Out-slot returns.** Lowering returns a struct or enum through a hidden out pointer (`%ret.out`, `front/lower.rs`). A store through it is a return for 5.7, checked against the signature's ties. In the caller, the call updates the origin of the destination slot with the tie origin (a strong update when the destination is one exact local path, 5.3). So `let r = v.get_ref(0); v.push(9); match r { Some(x) => … }` is rejected. Lowering may also let a callee write the result straight into `%ret.out` (`return v.get_ref(0);` passes the caller's out slot to `get_ref`). A call whose result destination is not a local path (`%ret.out`, a parameter, a global) is therefore itself an out-slot store of the result's tie origin, and 5.7 checks it at that call. So `fn first(x: &u32) -> Option<&u32> { let v = …; return v.get_ref(0); }` is `borrow_escapes`: the tie names `v`, a local.

**Generated code is checked.** The methods that lowering generates for `Vec`, `Map` and the Fixed types are IR like any other and pass the same check. This is what makes re-entrant destructors safe by construction (7.2).

### 5.7 Escapes

The rule applies to every instruction that writes memory: `store`, `copy.bytes`, `heap.try_alloc_n`'s write to `*dst`, atomics, and out-slot stores. A value whose origin is not empty may be stored only into a local stack path or the task state's locals (and then 8.1 applies), or returned as the signature allows. Since parameters carry parameter loans (5.1), storing data from one parameter through another (`s.data = d`, `*o = Some(d)`) is an escape unless the signature ties them. Storing it into a global, into the heap, or through a pointer parameter is an error (`borrow_escapes`). Returning a loan that the signature does not allow is the same error. This is v0's rule (references cannot be stored in globals, arrays or other resources, syntax-v0 §6), now checked on what the IR stores, not on syntax.

It keeps origins inside one function's frame. That is why the check is modular: a caller never has to know what a callee stored.

**Tasks and threads.** Starting a task (`t::start(slot, args…)`), sending a value to another thread, or passing it to a thread-creating extern stores the arguments where the current frame cannot see them. So an argument that carries a loan is `borrow_escapes`. Under a2 there is no structured scope that joins a child before the parent's frame ends, so there is no exception. In particular an `async fn` never receives a reference parameter from its starter: its parameters are values moved into the task state. If structured scopes come later (RFC-0003 candidate b), they need their own rule.

### 5.8 What the check does not cover

- **Raw pointers.** `inttoptr`, and `addr_of` inside `unsafe`, give raw pointers. They carry no loan and are not checked. Writing through one may break a safe loan; that is the `unsafe` contract, as in Rust.
- **Candidate C class objects.** A `class` value is shared through counted pointers, so any copy may change it out of the check's sight. Views into storage reached through a class object stay rejected (the RFC-0007 §11 rule, kept for this case only). Candidate C is a recorded experiment (ADR-0003); new work targets A.
- **Moves and initialization.** Whether a place is initialized or moved-from stays with the frontend's existing move check. The borrow check only treats a move as a write (4.3).
- **Data races between GPU invocations.** The check is per invocation. ADR-0003's GPU kernel-aliasing condition stays open and separate (8.5).
- **Volatile and MMIO.** `volatile.load` and `volatile.store` are only a read and a write for the check. The check never reorders, merges or removes them (E7). MMIO through `inttoptr` is raw and unchecked.
- **DMA and other hardware readers.** A view turned into an integer address (to program a DMA engine) loses its loan, while the hardware keeps reading the buffer. Keeping the buffer alive until the transfer ends is the `unsafe` code's duty, as in Rust.

### 5.9 Length loans

An access is safe only if the index was checked against the current length. A length is an integer, so it has no origin of its own. The check therefore tracks lengths separately.

- An integer loaded from memory through a pointer, and used (directly or through arithmetic) as the bound of a `bounds.check`, as the index of an `elem.addr` with no check, or as an elided bound (O6), carries a **length loan**: a shared loan on the path it was loaded from.
- The length loan is live from the load to the last access it justifies.
- A write or invalidation of that path while the length loan is live is an error, by the rule of 5.5, locally and through the stale-index record of 8.3.2.

So a generated `truncate` that reads `self.len` once and then runs destructors that pop the same collection is rejected, whether its later accesses have a `bounds.check` or not. A view formed by `view()` reads its length with its base, so the length loan is live across any call in its bounds.

## 6. Evaluation order

### 6.1 The rules

These rules are part of the language. The spec (syntax-v0 §6, to be moved to the semantics spec) states them, and lowering follows them.

- **O1. Left to right.** The operands of a call, a binary operator, a struct literal, an enum variant and a list literal are evaluated left to right. A method's receiver comes first.
- **O2. Base before index.** For a place `b[i]`, `b[a..c]`, `b.f`: the base `b` is evaluated first, down to its address. For an element of a growable collection, that includes loading the buffer pointer. Then the index or bounds, then the bounds check, then the access.
- **O3. A view is formed when its base is evaluated.** `&v[a..b]`, `v.as_slice()`, `&v[i]`, `for x in &v` form their loan at the base, before the indices and bounds.
- **O4. Assignment: right side first.** For `p = e` and `p op= e`, `e` is evaluated first, then the place `p`, then the store. (This is stage 1's rule and Rust's.)
- **O5. Two-phase `&mut` at calls.** For a method that takes `&mut self` (`v.push(x)`, `vv[i].push(x)`), and for every `&mut p` written as a call argument, the place is evaluated in its position (O1) and its loan is reserved. The other arguments are evaluated next. The loan is activated at the call. (`p op= e` needs no reservation: O4 evaluates `e` before `p`.)
- **O6. Loops over a view.** `for x in &v` and `for x in &mut v` form one marked loan before the loop. Each element pointer is derived from that loan in each iteration, so the loan is live for the whole loop. A bounds check elided by RFC-0009 4.4 is allowed only where the checker confirms that the view's loan is live from the length's read to the access; otherwise the check is kept and a test fails (lowering bug).

### 6.2 Why the #71 hole class is impossible

The holes of round 4 are `v.as_slice()[h(&mut v)]`, `&v[0..h(&mut v) + 1]`, `Scan { data: &v[0..h(&mut v) + 1], .. }` and their kin. Under O2 and O3, each lowers to:

```
%h  = field.addr %v.slot, buf      ; loan on v.buf (shared, inferred)
%b  = load %h                       ; loan on v.buf^ ; the view
...                                 ; evaluate h(&mut v): call @h(%v.slot) = deep write of v
%e  = elem.addr %b, %i              ; uses %b after the write
```

`%b` carries a loan on `v.buf^`. It is live across `call @h`, which writes every path under `v`. Section 5.5 rejects it. This does not depend on which source form produced `%b`. Any form that holds a pointer into the buffer across the call is caught, and any form that does not hold one is safe.

So the claim is not "the check models every construct". It is: **the check runs on the instructions that execute, so any pointer that is live across a conflicting action is found, whatever syntax made it.** The order rules only decide which programs are accepted. They cannot make an accepted program unsafe, provided every value that justifies an access is tracked: a pointer by its loan, and a length or index read from memory by its **length loan** (5.9). If lowering broke an order rule, the check would still be sound for what lowering emitted; a test of the order rules (11.6) catches that drift as a behavior change.

### 6.3 Accepted, rejected

| Program | Verdict | Why |
|---|---|---|
| `v[0] = g(&mut v)`, `v[0] += h(&mut v) + 1` | accepted (as in stage 1) | O4: `g` runs before the place is computed |
| `byv(ps[0], g(&mut ps))` | accepted (as in stage 1) | `ps[0]` is a copy; its pointer is dead before `g` |
| `v.push(v.len())`, `vv[0].push(vv[0].len())` | accepted | O5: the reservation acts as shared during the argument |
| `v.push(g(&mut v))`, `vv[0].push(gv(&mut vv))` | rejected | O5: a unique access to `v` during a reservation |
| `output(v[h(&mut v)])` (#71 `ctl`) | rejected (as in stage 1) | O2: the buffer pointer is live across `h` |
| `&v[0..h(&mut v) + 1]` and h1–h13 | rejected | O3 |
| `f(&v[0..1], g(&mut v))` | rejected | the view is live at the call when `g`'s write happens |
| `f(g(&mut v), &v[0..1])` | accepted | `g` returns before the view is formed |
| `a[h(&mut a)]` on a local array | accepted | an array local's base is a root (`stack.alloc`, `global.addr`), its storage is never freed, and its length is a constant; no loan is live across `h`. This does not cover the inline `data` field of a Fixed type: `&fv[0..h(&mut fv)]` is rejected, because the length read with the base is a length loan (5.9) live across `h`'s write |

The last row is stricter in stage 1, which rejected it syntactically. Accepting it is ADR-0007 principle 3.

### 6.4 Two-phase loans

A `borrow.two_phase` loan is **reserved** from its marker to its activation. While reserved it behaves as shared: reads and shared loans of overlapping paths are allowed; writes, unique loans and moves are errors. Its parents are reserved with it: the internal pointers that computed the receiver's place (for `vv[0].push(..)`, the loaded buffer pointer of `vv`) count as shared until the activation, even though they are inferred unique. So `vv[0].push(vv[1].len())` is accepted, as in stage 1. It is **activated** at its use as the call's receiver argument. From then on it and its parents are unique.

This is Rust's rule for autoref receivers, extended to `&mut` arguments so that stage 1's `k(&mut ps, &ps[0])` stays accepted. A reservation forbids every write and unique loan, so the extension accepts only reads during the remaining arguments: `f(&mut v, g(&mut v))` is still rejected. A `&mut p` bound with `let` is an ordinary unique loan from where it is written.

## 7. Invalidation

### 7.1 Which operations invalidate

None of these is a special case. Each is a call with a unique argument, a `drop`, a `move` or a `storage.dead`, and section 5.5 handles it.

| Operation | IR | Kills loans on |
|---|---|---|
| `push`, `insert`, `reserve`, `try_reserve`, `try_push`, `extend` (anything that may reallocate) | call with `&mut v` | every path under `v`, including `v.buf^[*]` |
| `clear`, `truncate`, `remove`, `swap_remove`, `pop`, `swap`, `retain` | call with `&mut v` | the same (the element set or order changes) |
| `m.insert`, `m.remove`, `m.reserve`, `m.clear` | call with `&mut m` | every path under `m` |
| `v[i] = x`, `v[i] op= x` | store through a loan on `v.buf^[*]` | `v.buf^[*]` (not the header) |
| `drop v` (scope end or explicit) | `drop` | every path under `v`; plus the destructor's summary |
| move of `v` (`consume(v)`, `let w = v`, `return v`) | `move` | every path under `v` |
| `v = Vec::new()` (reassign) | `drop` of the old value, then a store | every path under `v` |
| a call that writes global `G` (directly, through a callee, or through a destructor it runs) | summary | every path under `G` |
| scope end of a local | `storage.dead` | every path under it |
| `await` | `suspend` | (no loan on task state may be live; 8.1) |

Reading `v.len()`, `v.capacity()`, `v[i]` and `m.get(&k)` (a copy) is a read. It does not invalidate a shared view.

### 7.2 Destructor re-entrancy

A destructor is user code that runs inside `drop`, `clear`, `truncate`, a reassignment, and scope end. It may reach a global by name. #71's later probes (`dd/*`, `s1_nested_clear`) show destructors that pop, push, clear or truncate the very global `FixedVec` that is dropping them.

Three rules make this safe:

1. **The destructor's effects belong to the dropping action.** `drop`, and every call whose callee runs a destructor, carry the destructor's summary. A loan on `G` that is live across `G.clear()` (or across any drop that may touch `G`) conflicts.
2. **Generated methods hold no loan across a destructor call.** #71's fix (685feca) made `clear` and `truncate` drop like repeated `pop`: lower the length, move the element out, run the destructor, read the length again. Under this RFC that property is checked, not assumed. The generated method's IR is checked with rule 8.3.2 (a parameter may alias a global its callees write or invalidate). A generated method that held a buffer pointer across the destructor call, kept using a `self` whose place a destructor may drop, or indexed with a length read before the destructor ran, would get a record that rejects its calls on a global, in the frontend's own tests.
3. **Drop order follows declaration order in reverse.** A holder declared after its source is dropped first, so a holder's destructor never sees a freed source. A holder declared before its source would make the source's `drop` conflict with the holder's later `drop` (a use of the holder's loans). The error names both.

## 8. Interactions

### 8.1 Async: suspension points (RFC-0003 a2)

The rule stays a2's: a task never holds a borrow of its own state across `await`. It is now checked on the lowered poll function.

- **Rule.** At each `suspend` marker, no loan may be live whose paths start at the task state or at the poll function's stack slots. The error is the existing `a2_borrow_across_await`, with the loan named.
- **Literal views** carry loans on `rodata` roots. Those may be live across `suspend`. `keep_across_await` keeps recomputing their pointers after the `await` (RFC-0006, ADR-0007's amendment of ADR-0006 decision 5). The two checks must agree: a pointer that `keep_across_await` cannot keep must also be a loan that is live across `suspend`. A test asserts this on every async program in the corpora (11.2).
- **Globals.** A loan on a `global var` may not be live across `suspend`, since another entry may run during the suspension. This is RFC-0012's `global_borrow_escapes`, now checked per instruction.
- **Heap owned by the task.** A view into a `Vec` that the task owns is a loan on a task-state path (`state.v.buf^`), so it may not cross `await` either. Lifting this for task-owned heap buffers (network N2, a `BufView`) is an open question (14.2, item 3).
- **Cancellation.** Cancel drops the task state while the task is suspended. Since no loan on task state is live across a suspension, a cancel can never free memory that a live view points to. Cancel safety of borrows follows from the rule; it needs no extra check.

The `e/*` probes of #71 (cancel before a `Vec` is initialized, a `Vec` moved before `await`, a loop that grows a `Vec` across `await`) are about initialization and drop flags, not loans. They stay run tests (11.1).

### 8.2 RFC-0011 scoped handles (draft)

RFC-0011 makes every handle that foreign code gives Onuri a borrow of the entry context (`&Env`, `&Js`) and relies on "the candidate A borrow checker" for its lifetime rule (RFC-0011 §4.4, PR #87). Under this RFC:

- The entry's context parameter is a root (`param^`). Every scoped handle the entry creates carries a loan on it, through the call results' ties (5.6) and RFC-0011's one extra elision rule (in an export, every reference parameter and the result share the call's lifetime).
- Storing a handle in a global, the heap or task state is an escape (5.7). (RFC-0011's lifecycle "UI slots" are globals for this purpose.) The error keeps RFC-0011's name, `boundary_handle_escapes`, and its fix ("promote it: `env.new_global_ref(s)?`" or "`js.keep(v)`").
- Returning a handle past the export is an escape unless the signature allows it.
- Holding one across `await` is 8.1.
- `g.get(env)` ties its result to both `g` and `env`. Dropping `g` while the result is live is a write to `g`'s paths, so it conflicts (RFC-0011 soundness item 4).
- `with_local_frame`'s rule that `C` holds no borrows is a type rule. It is unchanged. Every local that `f` makes carries a loan on `f`'s own `env` parameter, so 5.7 keeps it inside `f`.

- **Owned is not scoped.** Lifecycle objects that the platform hands over for a period longer than one callback (`ANativeWindow*` from `onNativeWindowCreated` until `onNativeWindowDestroyed`, `ASensorEventQueue*`, the `android_app*` of `native_app_glue`) are owned resources under RFC-0011's handle kinds, not scoped borrows of the callback's parameter. They carry no loan and may be kept in app state; their release is a drop (A4). Only scoped kinds carry a loan on the entry.
- **The JS scoped table.** Because no scoped handle outlives its entry, the generated Wasm resets the scoped region of the externref table when the export returns, with no per-handle release and no shim logic (RFC-0011 §4.6). An owned `JsRef<T>` from `js.keep(v)` releases its slot at its drop. These are the only two paths.

Nothing in RFC-0011 needs a new rule here. Its implementation may land before this RFC: then the syntactic checker enforces its rules until stage 4 (section 12).

### 8.3 Globals, `critical` and E8

**8.3.1 Handler-shared globals (E8).** When a global is shared with an interrupt handler (spec/ir-v0.md §6), a loan on it may be formed only inside `critical` (as today), and must be dead at the matching `critical.exit`. A loan live after the exit is `e8_borrow_outlives_critical`.
- **"Inside `critical`" is per function and follows control flow**, exactly as IR v0 §6 computes it (`critical_depths`): every function starts at depth 0, and a callee never inherits its caller's section. IR v0 §6 already forbids passing a shared global's address to a call, so a destructor or a generated method never receives a pointer to a handler-shared global. They reach it only by name, under their own `critical`.
- **The handler side** is the same rule. A handler forms loans on the global only inside its own `critical`. Sharing between two handlers of different priority (nested preemption) is a question for the E8 rule itself, not for this RFC; it is recorded as open question 14.2, item 6.
- **`Ring`** passes unchanged: every access its generated methods make, to the head, the tail and the slots, is an `atomic.*` (syntax-v0 §3, `front/colls.rs`). Atomics conflict only with unique loans (8.3.4), and no unique loan on a ring is formed outside `critical`. Embedded L2 with its 10,000-interrupt run is an explicit test in 11.2. Inside the section, interrupts are masked, so only main-context code can change the global: that is the conflict rule plus call summaries. #71's `g1` (`let r = &G[0]; ch(); output(r.id);` where `ch` pops `G`) is rejected: `ch`'s summary writes `G` while `r` is live.

**8.3.2 Aliasing through parameters.** A function can reach a global by name and also through a parameter that points to it, or through a view stored in a holder it received. `fn f(x: &mut Vec<u32>) { let s = x.as_slice(); bump(); use(s); }` is safe unless `bump` writes `G` and someone calls `f(&mut G)`. The check handles this whole program, in four parts.

*Global effects in summaries.* Each function's summary (5.6) records, per global `G`, through every callee, destructor and generated method, mapped through parameters:
- the paths under `G` it may **write** (content: a length, an element value);
- the paths under `G` it may **invalidate**: move an element out, drop it, or free a buffer.

A call or a drop-glue call performs its callee's effects. So a pop inside a destructor, reached through three calls, is an invalidation at the outermost call.

*Records per parameter.* For each pointer parameter `p` of `f`, and each global `G`, the summary records:
- **held:** `f` holds a loan derived from `p` (directly, or stored in a holder reached from `p`) across an action that may write or invalidate under `G`;
- **re-used:** `f` uses `p` itself, or a pointer freshly derived from it, after an action that may invalidate a path `Q` under `G`;
- **stale index:** a length loan (5.9) taken through `p` is live across an action that may write or invalidate under `G`.

"After" follows the control-flow graph, loop back edges included.

*Forwarding.* When `f` passes a pointer derived from its parameter `p`, or any value whose stored origin contains `p`'s loan (a holder, an `Option<&T>` filled by `x.get_ref(0)`), to a parameter `q` of a callee, `f` inherits `q`'s records for `p`, with the path projections translated. Records are computed to a fixpoint with the summaries. So a one-line wrapper `fn w(x: &mut FixedVec<Conn, 2>) { x.clear(); }` carries `clear`'s records.

*The call-site test.* At a call, or a drop-glue call, take each argument's **deep paths**: its own paths and the paths of every loan stored under it (the same set 5.5 uses). For each such path `P` rooted at a global `G`:
- a **held** or **stale index** record for `G` is an error;
- a **re-used** record is an error when `Q` is equal to `P` or a prefix of it (the place the argument points to may be gone). It is allowed when `Q` lies strictly under `P` (only content of the argument changed).

The error is `param_alias_global`, naming the call, the parameter, the loan, re-use or index inside `f`, and the action on `G`.

So `G.clear()` on a global `FixedVec<Conn, N>` whose destructor pops `G` is accepted. The pops invalidate `G.data[*]`, strictly under the argument `G`, and `clear` loads the length again after each destructor (7.2). A `clear` that read the length once would have a stale-index record and be rejected. `G[0].clear()`, or `w(&mut G[0])`, on a `FixedVec<FixedVec<Conn, 2>, 2>` whose inner destructor pops `G` is rejected: the pop invalidates `G.data[*]`, which equals the argument's path. `f(&sc)`, where `sc` holds a view of `G` and `f` calls a function that pops `G` while it uses the view, is rejected through the deep path `G.data[*]`.

`call_indirect` merges the records of every possible callee, as it merges their summaries.

This is RFC-0012's rule B (draft, 4.7.3) made precise per instruction. Rule B rejects any call that touches `G` while a borrow of `G` is live. This rule rejects only a call whose callee would hold a pointer into `G` across a change to `G`. The generated collection methods meet it (7.2).

**8.3.3 Nested entries.** An extern call may re-enter the program: a JS listener fired by `focus()` or `dispatchEvent`, a JNI up-call through `CallVoidMethod`.
- **Default: may re-enter.** An extern with no mark is treated as possibly calling any root the host can call: every `#[export]` function and every `handler(event)`. Its summary is the union of the summaries of those roots. This follows the default-deny rule (4.2).
- **Interrupt handlers are not such roots.** Hardware entry is E8's business (8.3.1), and vector-table entries do not count as address-taken functions for `call_indirect`. So a program whose only roots are `entry` and interrupt handlers (embedded firmware calling a C HAL) has externs with empty summaries, with no mark needed.
- **`#[no_reentry]` on an extern.** The extern declares that it never calls back into the program (`ANativeWindow_lock`, `ASensorEventQueue_getEvents`, a DOM getter). Its summary is then empty for Onuri memory. The mark is a trusted claim about the host, like an extern's signature. The Web shim generator and the Android stub libraries set it for the calls they know cannot re-enter. A wrong mark is an `unsafe`-level bug in the declaration, and the dynamic loan tracker (11.4) checks it in tests: a host callback during a `no_reentry` extern is a test failure.
- **RFC-0012's entry guard** is a separate run-time mechanism (a flag and a trap, `reentrant_entry`). This RFC does not depend on it. If RFC-0012 adopts the guard, it is a run-time cost of RFC-0012, outside R5. With the guard in place, a guarded root's effects may be left out of the summaries above; without it, the default stands. The guard set must then be computed from this RFC's loans, including loans held through a parameter (8.3.2 records), with each re-entering extern treated as writing every global its possible roots write. A guard set from named borrows only would miss `f(&mut G)` with an import inside `f`.
- The diagnostic names the path: "`dom_focus` may call back into `on_event`, which writes `BLOCKS`."

**8.3.4 Atomics and `Ring`.** Atomic actions conflict only with unique loans. `Ring` uses only atomics. A shared view of an `Atomic` global is allowed outside `critical`, as Rust allows `&AtomicU32`.

### 8.4 Embedded

The check adds no instruction (R5). Markers are erased. `cg-thumb` sees the same IR as before. The stack bound (E3) does not change. Views into `FixedVec` of plain data stay as they are. Views into `FixedVec` of resources (removed by RFC-0007 §11 to close `g1`) come back, checked by 8.3.1.

### 8.5 GPU

Kernels are checked like any function. The check is compile-time only (G1). `gpu.shared_alloc` is a root, and `gpu.barrier` is not an action. Loans keep the address space of their pointer type; the check never converts it (G2). Paths in different address spaces never overlap.
- **Launch sites.** A kernel launch from host code is a call, so the argument-overlap rule (5.5) applies there: `k(&x, &mut x)` is rejected. This is the one guarantee across invocations that this RFC gives.
- **Asynchronous launches and transfers.** IR v0 has no launch or transfer instruction; the interpreter's host launches synchronously. When an asynchronous launch or host-device copy is added, it must return a handle tied (5.6) to its view arguments, and the matching sync must consume that handle. The views then stay borrowed until the sync, so `v.push(x)` before it is rejected. That rule is a condition on the future launch API, and its generated-corpus case comes with it.
- **No aliasing facts for backends.** Backends may not derive `noalias`, read-only or non-coherent loads from kernel `&` or `&mut` parameters until ADR-0003's kernel-aliasing condition is decided (14.2, item 1).

`Vec` and `Map` stay out of `gpu` code (RFC-0007 R2), so nothing in this RFC reaches a kernel's heap. ADR-0003's kernel-aliasing condition (every invocation holds `&mut` to the same buffer) is a rule between invocations. This RFC does not decide it.

## 9. Diagnostics

Every borrow error is a structured `Diag` with `kind: "borrow"` and a `rule`. It names four things in plain words: the loan, the conflicting action, the later use, and a fix.

```json
{"error": "borrow", "rule": "borrow_conflict",
 "loan":     {"what": "v.as_slice()", "kind": "shared", "of": "the buffer of `v`", "line": 5},
 "conflict": {"what": "h(&mut v)", "why": "passes `v` as `&mut`; it may grow `v` and free its buffer", "line": 5},
 "use":      {"what": "the view, indexed by [ ]", "line": 5},
 "fix": "compute it first: `let k = h(&mut v);` then `v.as_slice()[k]`"}
```

The message line reads: "`v.as_slice()` borrows the buffer of `v` (line 5). `h(&mut v)` may grow `v` and free that buffer (line 5) while the view is still used by the index (line 5). Compute it first: `let k = h(&mut v);`."

| Rule | When | Fix offered |
|---|---|---|
| `borrow_conflict` | a write (or a read, for a unique loan) during a live loan | in one statement: hoist the conflicting part with `let`; across statements: end the view first, or copy the value out (`v[i]`, `m.get(&k)`) |
| `borrow_conflict_args` | two arguments of one call overlap | bind one argument first, or pass disjoint fields |
| `two_phase_conflict` | a unique access during a reserved receiver | `let x = g(&mut v); v.push(x);` |
| `borrow_outlives_drop` | a loan used after its source's drop, move or scope end | move the holder's `let` after the source, or end its use earlier |
| `borrow_escapes` | stored in a global, the heap or a parameter; returned without a tie | return an index or a copy; (handles) promote it |
| `a2_borrow_across_await` | live across `await` | names the `await` line and the task-state path in plain words; keep `(start, len)` indices or a pool slot index, or end the borrow before `await` |
| `e8_borrow_outlives_critical` | live after `critical.exit` | names the handler that shares the global; finish the work inside the section, or keep an index (a copy only for plain data; resource elements cannot be copied) |
| `param_alias_global` | 8.3.2 | pass a copy, or end the loan before the call that writes `G` |
| `boundary_handle_escapes` | RFC-0011 | as RFC-0011, naming the release duty: "`js.keep(v)`; it is released when you drop it"; in a NativeActivity callback, "keep an owned resource in app state" |
| `get_is_a_copy` | `v.get(i)` or `m.get(&k)` used as a reference (`*x`, a `&T` argument, a non-copyable element) | "`get` gives a copy; use `v.get_ref(i)` for a view (or `get_mut`)" |
| `reentry_conflict` | a loan live across an extern that may re-enter (8.3.3) | names the import, the root it may call and what that root writes; mark the extern `#[no_reentry]` if the host guarantees it, or end the loan first |

**Source mapping.** IR instructions carry lines today. The side table adds the source text of each marked expression and of each call. Columns are added to the lexer in stage 1 of section 12. For an internal pointer with no marker, the diagnostic names the place lowering computed it for ("the buffer pointer read for `v[h(&mut v)]`"; for a Fixed type, whose elements are inline, "the element address of `fc[0]`").

**One error per loan.** When a loan conflicts more than once, only the first conflict on each path is reported. Errors are sorted by line.

**Fix check.** For every rejected program in the generated corpus (11.3) whose fix is "hoist with `let`", a test applies the fix mechanically and checks that the result is accepted. A fix that does not work is a diagnostics bug.

## 10. Migration

The syntactic checker (`check_borrows`, `borrows`, the `ref_place`/`no_storage_view` rejections, the `pure` whitelist) stays until the new one is proven.

| Phase | What decides | Exit condition |
|---|---|---|
| **M1. Shadow** | the old checker alone; the new one runs on every program and logs where they differ | the new checker accepts every program of the stage-1 corpus (11.2), or each difference is shown unsafe |
| **M2. Both** | accept only if both accept. The RFC-0007 §11 errors (`storage_ref`, `no_storage_view`, the simple-expression rule for places in collection storage) are switched off; for those programs the new checker decides alone. Views return here | criterion 3c: R2 met; the fuzz and parser exit of 11.7; then two adversarial reviews in a row with no new accepted use after free |
| **M3. New only** | the new checker | none; the old code is deleted |

**Disagreements in M1 and M2:**
- *Old accepts, new rejects.* Either the new checker is too strict (a bug to fix before M3, ADR-0007 principle 3), or the program is unsafe. To count as unsafe, a run must show it: an interpreter memory error, a dynamic loan error (11.4), or a native divergence. Such a program is recorded in the ADR as a stage-1 hole, with its reproducer. This is the only way R4 allows a newly rejected program.
- *Old rejects, new accepts* (outside §11). The program stays rejected until M3. Each such program is listed with a reason. Most are expected to be precision gains: field-disjoint borrows, liveness per instruction (syntax-v0 §6 notes `x = *r + 1` on the last use of `r`), arrays indexed by a call that changes them (6.3).

**Disagreement is a test failure.** In M1, a CI test lists the differences on the corpora and fails on a new one. A difference is fixed, or recorded with a reason in `interp/tests/borrowck/disagree.txt`.

**What goes away in M3:** `check_borrows*`, `chk_let`, `borrows`, `acc_*`, `holder_ty` remnants, `ref_roots`, the `pure` whitelist, and the §11 errors except the candidate C case (5.8). The move check stays.

## 11. Test plan

### 11.1 #71 regression suite

Every program found in #71's review rounds and in the later probes becomes a file under `interp/tests/borrowck/pr71/`, with its expected verdict.

| Source | Count | Expected |
|---|---|---|
| Round 1: `v[0] = g(&mut v)`, `v[0] += …`, `s.v[0] = g(&mut s.v)`, `s.v[0] = gs(&mut s)` | 4 | **run**: accepted (stage 1 accepts them; O4 makes them safe); interpreter and native output agree. These were use-after-free only under the evaluation order before 27524a7 |
| Round 1: `rs(v.as_slice(), g(&mut v))`, `v.push(g(&mut v))` | 2 | reject |
| Round 1: `var c = v[0]` and the other resource duplications | 4 | reject (move check, unchanged) |
| Round 2: view holders in struct literals (grow, field against field, `consume(v)`, `clear(); push(7)`) | 4+ | reject |
| Round 3: the eight named programs and the 1,224-program enumeration, now over `Vec` as well as `FixedVec` and `FixedString` | 1,232+ | reject with the action, run without it |
| Round 4: h1–h13, `g1`, `ctl` | 15 | reject |
| Later probes (`ca`, `cb`, `d`, `dd`, `e`, `f`, `g`, `h`, `i`, `j`, `k`, `r` and the rest; 175 files) | 175 | each classified: reject (a loan conflict), reject (move check), or run (safe; output checked) |
| This RFC's paper adversarial rounds (section 17, `adversarial-r1/` to `adversarial-r3/`) | 24 | holes 1–5 reject; ambiguities as the fixed rules say; precision cases 11 and 12 run |

R2 is read as follows: every program that was a use after free **under the evaluation order that stage 1 ships** is rejected. The four round-1 assignment programs are not, because stage 1's O4 made them safe and stage 1 accepts them; R4 requires that they stay accepted. They stay as run tests. The ADR that decides this RFC records this reading (ADR-0007 principle 4).

### 11.2 Stage-1 corpus (R4)

Every program the stage-1 frontend accepts, at `96c5848`:
- `cg-x64/tests/oracle/*.onu` (62), `litmus/**/*.onu`, the modules test packages;
- every source string the Rust tests compile: a test-only hook (`ONURI_CORPUS_DUMP=dir`) writes each program the frontend accepts during `cargo test --workspace`;
- the accepted attempts under `pilot/results/` and `bench/results/`.

- the domain litmus programs by name: Android L1 and L2, embedded L1 and L2, server L1 and L2, network L1, GPU L1 and L2, the compiler litmus lexer, and Web L1 and L2 (PR #89) once merged. Each also runs under its host (Android: the event-loop host with create, resume, touch, pause and destroy; embedded: the interrupt simulator), so the corpus covers what the hosts run, not just the files.

Expected: the new checker accepts all of them. Any rejection is a bug or a proven hole (section 10).

Two Android variants are added: an L1 callback form that keeps its `ANativeWindow*` across callbacks (accepted), and one that stores a JNI local reference in app state (rejected with `boundary_handle_escapes`).

### 11.3 Generated corpus

The #71 enumeration grows into a generator over six dimensions:
- **owner:** `Vec<u32>`, `Vec<P>`, `Vec<Vec<u32>>`, `Map<u32, u32>`, a `global` `FixedVec<Conn, N>`, `FixedString`, an array, a struct field, a task local;
- **loan form:** `&v[i]`, `&mut v[i]`, `&v[a..b]`, `as_slice`, `as_mut_slice`, `for x in &v`, `for x in &mut v`, `for e in &m`, `get_ref`, `get_mut`, a holder struct, through `id(..)`, `match &v[i]`;
- **binding:** the 7 forms of #71 round 3;
- **action:** grow, clear, truncate, remove, pop, swap, insert, reserve, move, reassign, scope end, `&mut` call, a call that writes a global, a destructor that writes a global, an import whose host callback re-enters and writes a global, `await`, cancel of the task, task start or send with a loan, `critical` exit;
- **position:** a later statement; in the same expression as an index, a range bound, an earlier argument, a later argument, a receiver's argument, an assignment's right side, a literal field, a `match` scrutinee, an `if` condition, a `for` range; the next loop iteration; one branch only;
- **path:** straight line, branch, loop, early `return`, `?`.

Each program has a ground truth from running it with the borrow check off (a test-only flag) under the dynamic loan tracker (11.4). Accepted with a dynamic error is a soundness failure. Rejected with no dynamic error on any generated input is a precision finding; these are counted and reviewed. The stage-1-accepted subset must have none.

### 11.4 Dynamic loan tracker

A test-only mode of the interpreter tracks loans at run time, in the spirit of Miri's borrow tracking:
- each pointer value carries the loan it was made by, and its parents;
- each action of the table in 5.4 invalidates the overlapping loans that 5.5 says it conflicts with;
- dereferencing a pointer whose loan was invalidated is an error, `dynamic_loan_violation`.

It catches what plain memory checks miss: a stale view into a buffer that was truncated but not freed, or into a slot that was moved out and filled again. It is a second implementation of the rules, written apart from the static check, so the two test each other.

The tracker shares the rules of 5.4 and 5.5, so a mistake in those rules would pass both. The ground truth therefore also has a **physical** part that does not depend on the rules:
- in test mode, every growth of a `Vec` or `Map` reallocates, and the old buffer is freed and poisoned, so any stale pointer into it is a memory error;
- `truncate`, `clear`, `pop` and `remove` poison the slots past the new length;
- the interpreter marks slots uninitialized after a move-out and after a destructor runs;
- the interpreter marks a call's stack objects dead when it returns, so a read through a pointer into a returned frame is a memory error. Today it is not (the third adversarial pass read 7 out of a dead frame), which also weakens the evidence that section 10 asks for.

A generated or fuzzed program counts as safe only if both the tracker and the physical checks pass.

### 11.5 Differential: interpreter against native

Every accepted program of 11.1–11.3 runs on the interpreter and on `cg-x64`. `no_heap` ones also run on `cg-thumb`, and all of them on `cg-a64` and `cg-wasm` (Node.js) once they have an oracle. Accepted kernels run on the interpreter's workgroup simulator, in more than one invocation order where the simulator allows it.

**Same bytes.** From stage 1 to M3, a CI test checks that the IR after erasing markers is byte-identical to the IR without markers, on the whole stage-1 corpus. For embedded L1 and L2 the `cg-thumb` flash size, RAM size and stack bound are recorded before and after each stage; any change fails the test. Outputs must match (CONSTITUTION 5.3). A use after free that the interpreter misses shows up natively as a wrong value or a crash.

### 11.6 Evaluation order

An `order_*` oracle family pins O1–O5. Each program prints from every operand with a side effect, for each place form and each call form. The interpreter and native output must match the order the spec states.

### 11.7 Fuzzing

A typed random program generator produces programs with collections, views, holders, calls, globals, `critical` and `await`. It runs locally in batches of 10,000 (CI is human-owned, CONSTITUTION 7.4). Each failure is reduced and added to 11.1's directory as a new regression test.

**Measurable exit for M2.** Besides the adversarial rounds (11.9), M2 ends only when:
- at least 100,000 fuzzed programs and the whole generated corpus show zero tracker violations and zero physical violations among accepted programs;
- server L1's parser, rewritten to parse through views of a `Vec<u8>`, passes its fuzz run with no violation (S1).

### 11.8 Diagnostics

A golden JSON per rule. The fix check of section 9. A test that every borrow error has non-empty `loan`, `conflict`, `use` and `fix` fields.

### 11.9 Adversarial review (R3)

After M2, fresh reviewer agents, each not involved in the design or the code, try to write accepted programs that read or write freed memory. They get the RFC, the code, the corpora and an interpreter and native build. Each accepted use after free found restarts the count. Two reviews in a row with none found meet R3. The ADR-0010 stop line applies: the same class of finding unresolved after 3 fix attempts goes to Lumina.

## 12. Implementation plan

| Stage | Work | Done when | Sessions (estimate) |
|---|---|---|---|
| 1. Markers and table | Lowering emits the six markers and the side table; erase pass; lexer columns; `borrowck::effects`, the exhaustive table; `oir dump --markers` | every existing test passes with markers emitted and erased; IR after erase is byte-identical to before | 3 |
| 2. Core check, shadow (M1) | paths, loans, origins, liveness, the conflict rule, escapes, argument overlap; diagnostics; corpus hook; disagreement report | the stage-1 corpus is accepted; the round-4 reproducers (with §11 switched off in a test mode) are rejected | 5 |
| 3. Calls and context | summaries, ties, generated methods checked, two-phase loans, globals and E8 (8.3), `suspend` and the `keep_across_await` agreement test, RFC-0011 rules if it has landed | the #71 suite (11.1) has its expected verdicts; the dynamic tracker (11.4) runs | 5 |
| 4. Views back (M2) | lift RFC-0007 §11 for `Vec` and `Map` (and Fixed types of resources); `as_slice`, `as_mut_slice`, `&v[i]`, `&mut v[i]`, `&v[a..b]`, `for x in &v`, `for x in &mut v`, `for e in &m`, `get_ref`, `get_mut`; oracle programs; generated corpus | 11.2, 11.3, 11.5 and 11.6 pass; ADR-0010 3c's first three items met | 4 |
| 5. Adversarial rounds | 11.9 | two clean reviews in a row | 2–6 |
| 6. Old checker removed (M3) | delete the syntactic pass; update syntax-v0 §6 and RFC-0007 §11 | all tests pass; criterion 3c recorded in an ADR | 2 |

About 21–25 sessions, inside the core lane's ADR-0010 budget. Each stage is one PR with an independent review. Stages 1–3 change no accepted program. Stage 4 is the first that accepts new programs.

**Stop lines.** ADR-0010 decision 6 applies: 40 core-lane sessions with no graduation item met stops the lane; the same class of review finding unresolved after 3 fix attempts goes to Lumina. If stage 2 cannot accept the stage-1 corpus after 3 attempts, that also goes to Lumina, since it would mean the IR form lost information the check needs.

## 13. Cost

- **Run time:** none. Markers are erased; no instruction, flag or counter is added (R5). Binary sizes do not change.
- **Compile time:** a forward and a backward dataflow per function, with loan sets as bit sets, plus one whole-program fixpoint for summaries. The cost grows with instructions times loans. It is measured in stage 2 on the largest programs (the litmus lexer, PR #88's Thumb-2 encoder) and on every domain L1 and L2, and recorded. It is not a gate.
- **Code size:** `get_ref`, `get_mut` and `split_at_mut` are generated only when used, like every generated method today.
- **Novelty budget:** none (R10). NLL and two-phase borrows are Rust's. The Polonius-style liveness is Rust's next borrow checker. Checking on a lowered form is what Rust does on MIR.
- **Language surface:** no new syntax. `get_ref` and `get_mut` are new std methods (14.1).

## 14. Decisions and open questions

### 14.1 Decided in review (coordinator, 2026-12-02)

1. **`get` stays a copy.** `v.get(i)` and `m.get(&k)` keep returning `Option<T>` copies, as in stage 1, so no stage-1 program is rejected (R4). `get_ref` and `get_mut` return `Option<&T>` and `Option<&mut T>` views. When `get`'s result is used as a reference (`*x`, passed to a `&T` parameter, `x.f` on a resource element that cannot be copied), the diagnostic names `get_ref` (or `get_mut`) as the fix. RFC-0007 §11's promise of `get -> Option<&T>` is met by `get_ref`.
2. **The four round-1 assignment programs are safe.** `v[0] = g(&mut v)`, `v[0] += …`, `s.v[0] = g(&mut s.v)` and `s.v[0] = gs(&mut s)` were use after free only under the evaluation order before 27524a7. Under the order stage 1 ships (O4), they are safe. They stay accepted and are kept as run tests (11.1). The deciding ADR records this reading of criterion 3c.
3. **Cross-RFC notes for RFC-0012.** Once this check is implemented, RFC-0012 rule B's entry-guard set comes from this RFC's loans, including loans held through parameters (8.3.3). Generated collection methods do run user code: drop glue, through `clear`, `truncate`, `pop` results dropped, and reassignment. RFC-0012's statement that they call no user function does not hold for those methods; 7.2 and 8.3.2 cover them here.

4. **`&v[i]` as an argument keeps stage 1's copy** for copyable plain-data elements passed to a `&P` parameter (5.5). This was found by the second adversarial pass: making it a view would reject `h(&ps[0], &mut ps)`, which stage 1 accepts (R4). Decided by the RFC author under ADR-0007 principle 6, recorded in the deciding ADR.

### 14.2 Open

1. **Markers in IR v1?** They are frontend-only here. Keeping them in IR v1 would let a second frontend reuse the check. Letting backends assume no aliasing from them is a separate step: it is not allowed for kernel parameters until ADR-0003's kernel-aliasing condition is decided (8.5). That is an IR decision for later.
2. **Lifetime annotations.** The check uses elision only, as v0 does. Explicit `&'a T` in signatures would refine ties (5.6). It is a separate RFC, and nothing here blocks it.
3. **Task-owned heap across `await`.** A view into a buffer the task owns could survive a suspension, since nothing else can change it. That needs the pointer stored in the task state, which a2 avoids. Network N2 wants it. Deferred.
4. **Constant indices.** `&mut a[0]` and `&a[1]` conflict under `[*]`. Distinguishing constant indices is a small precision gain. Deferred until a program needs it.
5. **`split_at_mut`.** The std way to get two disjoint unique views. Proposed for stage 4 as a generated method with an exact tie.
6. **Handlers of different priority.** On Cortex-M a higher-priority handler can preempt a lower one, and both may share a global. IR v0's E8 rule distinguishes only main and interrupt context. This belongs to the E8 rule, not to this RFC.
7. **Compile time.** If the check takes longer than the rest of the frontend on any measured program (13), the design of liveness is revisited (for example, coarser liveness for functions with no loan on growable storage).

## 15. Alternatives considered

- **Patch the syntactic pass again** (#71's option 2: evaluate every index before forming any view, plus the existing checks). It closes round 4. It does not change the reason each round found new holes.
- **Late view formation:** form a view after its indices and arguments, so `&v[0..h(&mut v) + 1]` is safe. It accepts more, but the view then sees the state after the mutation, which surprises readers and differs from Rust. It also does not meet criterion 3c's literal text for h1–h13. Rejected in favour of O3.
- **A typed HIR check** (4.1 a) and **a new MIR** (4.1 b): see 4.1.
- **Run-time borrow flags** (`RefCell` style) on collections: a run-time cost on every access (R5).
- **Keep §11 forever:** fails R1.

## 16. Domain review (round 1, 2026-12-02)

**How the round ran.** Paper review: nothing is implemented. Each reviewer was a fresh agent that read only its domain's `AGENT.md` (harness `agents/expert-*/AGENT.md` with `EXPERT-BASE.md`; Web: `docs/proposals/expert-web.md` of PR #89), its `VALUES.md` (Web: PR #89's `domains/web/VALUES.md`) and the first draft of this RFC. A sixth fresh agent reviewed the design adversarially, with the IR and syntax specs, RFC-0007 §11, the lowering code and the #71 reproducers. Reviewers ran in parallel and did not see each other's opinions (CONSTITUTION 7.2). The RFC author wrote the revisions and this summary. The revised text was not reviewed again; the implementing PRs get the independent reviews that section 12 requires.

| Domain | Verdict | Blocking conditions | Where the text now answers |
|---|---|---|---|
| Android (veto) | **no veto** | (1) unknown extern calls default to "may re-enter", with an explicit mark for NDK calls that cannot; (2) lifecycle pointers (`ANativeWindow*`, `ASensorEventQueue*`, `android_app*`) are owned, not scoped; an L1 callback variant accepted, one storing a JNI local rejected; (3) Android L1 and L2 in the R4 corpus, run under the event-loop host; (4) define "UI slot" | (1) 8.3.3 default and `#[no_reentry]`; (2) 8.2 "Owned is not scoped", 11.2 variants; (3) 11.2 named litmus list; (4) 8.2: UI slots are globals for 5.7 |
| Embedded (veto) | **no veto** | (1) byte-identical IR and `cg-thumb` flash, RAM and stack bound checked through M3; (2) say how `Ring` passes; L2 with 10,000 interrupts as a test; (3) say whether "inside `critical`" is per function; handler side; (4) vector-table entries are not address-taken; C HAL externs need no mark; (5) the E8 fix text must work for resource elements | (1) 11.5 "Same bytes"; (2) 8.3.1 `Ring` (all slot accesses are atomic in v0), 11.2; (3) 8.3.1 (per function, IR v0 §6), open question 14.2 item 6; (4) 8.3.3; (5) section 9 |
| Server (veto) | **no veto** | (1) task start, send and spawn with a loan are escapes; (2) reference parameters of async functions across `await`, and cancel; (3) strong update only for one exact local path; (4) ground truth independent of the rules (physical poison); (5) a measurable M2 exit (fuzz count, L1 parser with views) | (1) 5.7 "Tasks and threads", 11.3; (2) 5.7: a2 tasks never receive reference parameters; 8.1 cancel; (3) 5.3; (4) 11.4 physical part; (5) 11.7, section 10 |
| AI/GPU (veto) | **no veto** | (1) atomics through a shared loan are not writes; scope never changes the action; (2) list every GPU instruction in 5.4; (3) asynchronous launches and transfers hold their views until the sync; (4) argument overlap at launch sites; (5) no `noalias` for backends from kernel parameters; (6) GPU L1 and L2 in the corpus and on the workgroup simulator | (1) 5.2, 5.4; (2) 5.4; (3) 8.5 (a condition on the future launch API); (4) 8.5; (5) 8.5, 14.2 item 1; (6) 11.2, 11.5 |
| Web (advisory) | supports with conditions; would not record "cannot use this" | (1) name the scoped-table reset and the owned-handle release as the only two paths; (2) DOM imports may re-enter: per-import marks, the RFC-0012 guard is a run-time cost outside R5, a re-entering listener in the corpus; (3) diagnostics name the re-entry path and the release duty | (1) 8.2; (2) 8.3.3, 11.3; (3) section 9 (`reentry_conflict`, `boundary_handle_escapes`) |

Non-blocking preferences that the text took: `(start, len)` in the a2 fix text and the `await` line in async errors (server); compile time recorded on every L1 and L2 and the Thumb-2 encoder, with a revisit threshold (server, embedded, Android, GPU; 13, 14.2 item 7); volatile and DMA notes (embedded; 5.8); paths in different address spaces never overlap (GPU; 8.5); `cg-wasm` in the differential run (Web; 11.5). Preferences recorded, not taken: prioritise `BufView` (server, Web: `fetch` bodies; 14.2 item 3); constant-index precision (embedded, GPU; 14.2 item 4); summaries for shared memory named across functions (GPU; not needed while `gpu.shared_alloc` is allowed only in the kernel body).

**No veto is open.** The five domains' conditions did not conflict, except on one point: Android asked for unknown externs to default to "may re-enter", and embedded asked for C HAL externs to need no mark. 8.3.3 meets both: the default is "may re-enter" only into roots the host can call (exports and event handlers), and a firmware program has none.

**Quotes.**
- Android: *"It costs nothing per frame and handles stay scoped. Just show me L1 keeping its window across callbacks, and make an unknown JNI call count as re-entrant."*
- Embedded: *"A compile-time check that leaves not one byte or cycle on my 16 KB part is welcome. But show me L2's ring buffer passing, and the same bytes in flash, before views come back."*
- Server: *"I've been paged for a use-after-free before, so I'll take a checker that proves what actually runs. But spell out spawn, async parameters and cancellation before you hand it to my servers."*
- AI/GPU: *"It costs my kernels nothing at run time and keeps my address spaces, so no veto. But fix the atomics wording, and don't let a host view outlive an async launch."*
- Web: *"A borrow check that costs zero bytes and zero milliseconds is the best kind. Just don't let every DOM call count as a write to the world, because on the web almost every call can call back in."*

## 17. Adversarial review of the design (round 1, 2026-12-02)

One fresh agent tried to write programs the first draft's rules accept and that read or write freed or stale memory. It found 5 holes, 5 ambiguities and 2 precision problems, all on paper. Each has a rule change in the text. Each program becomes a regression test in 11.1 (directory `adversarial-r1/`).

| # | Kind | Finding | Fix (section) |
|---|---|---|---|
| 1 | hole | a view stored in a holder argument, `f(&mut v, &sc)`, was not live at the call | a deep access uses the loans stored under it; argument paths include them (5.3, 5.5) |
| 2 | hole | a tied result dropped the loans held behind the tied argument (`pick(&sc)`) | a result carries the stored loans under its tied arguments (5.6) |
| 3 | hole | "derived from the other" excused `f(r, r.as_slice())` and `f(r, r)` | derivation never excuses overlap with a unique argument (5.5) |
| 4 | hole | liveness and origins did not cross `suspend` in the lowered poll function | the check runs with an edge from each `suspend` to its resume block (5.3) |
| 5 | hole | 8.3.2 ignored a parameter root re-used after its place was dropped (`G[0].clear()` with a destructor that pops `G`) | the **re-used** record and place invalidation versus content write (8.3.2) |
| 6 | ambiguity | out-slot returns (`%ret.out`) were escapes, or lost the tie | out-slot stores are returns; the caller's slot takes the tie origin (5.6) |
| 7 | ambiguity | parameters had empty origins; `copy.bytes` and `heap.try_alloc_n` skipped the escape check | parameter loans (5.1); the escape rule covers every memory write (5.4, 5.7) |
| 8 | ambiguity | `for x in &v` could reload the buffer pointer, and an elided bounds check relied on a length with no origin | O6 (6.1) |
| 9 | ambiguity | strong update through a pointer with several paths | single exact local path only (5.3) |
| 10 | ambiguity | the RFC-0012 guard set missed loans held through parameters; `call_indirect` and 8.3.2 records | the guard set comes from this RFC's loans; records merge (8.3.2, 8.3.3) |
| 11 | precision | `vv[0].push(vv[1].len())` (accepted in stage 1) was rejected through the receiver's inferred-unique parent; `op=` was both two-phase and right-side-first | parents of a two-phase loan stay reserved; `op=` is not two-phase (4.3, 6.1, 6.4) |
| 12 | precision | `let d = sc.data; consume(sc); output(d[0]);` was rejected | borrowed fields load the stored loans' paths, not `P^` (5.2) |

This round was against the design, not code. It does not count toward R3: R3's two clean adversarial reviews run against the implementation after M2 (11.9). The number of holes found in one paper round is itself a signal. Stage 2 implements against the text above, and the reviewers of each stage PR should repeat this exercise on the code.

### Pass 2 (2026-12-02, on 8c8182d)

A second fresh agent attacked the revised text. It built today's `oir` to see what stage 1 accepts. It found 4 blocking findings (3 holes and 1 soundness ambiguity) and 3 non-blocking ones. This was soundness fix attempt 2 (ADR-0010 decision 6 counts attempts).

| # | Kind | Finding | Fix (section) |
|---|---|---|---|
| 1 | hole | 8.3.2 tested only the argument's own path: a holder `&sc` with a view of `G`, an `Option<&Conn>` from `get_ref`, or a holder's destructor, passed into a function that pops `G` | the call-site test uses deep paths, including stored loans, and applies to drop-glue calls (8.3.2) |
| 2 | hole | records did not pass through a forwarding function (`fn w(x) { x.clear(); }`, `w(&mut G[0])`) | forwarding inherits callee records, to a fixpoint; "after" includes back edges (8.3.2) |
| 3 | hole | `return v.get_ref(0);` lets the callee write `%ret.out` directly; no escape check | a call whose result destination is not local is an out-slot store, checked by 5.7 (5.6) |
| 4 | ambiguity | summaries did not record place-invalidation paths across calls, so 8.3.2 could not see a pop inside a destructor | summaries carry per-global write and invalidate path sets (8.3.2) |
| 5 | ambiguity (non-blocking) | a stale length in generated code (`truncate` reading the length once) passed | the **stale index** record (8.3.2, 7.2) |
| 6 | precision | moving an owning `Vec` out of a parameter counted as an escape (generated `push` of `Vec<Vec<u32>>`, `t::start` with a `Vec`) | ownership moves carry no loan (5.1) |
| 7 | precision | `h(&ps[0], &mut ps)`, accepted in stage 1, would be rejected if `&ps[0]` became a view | element references as arguments keep stage 1's copy (5.5, 14.1 item 4) |

The reviewer also checked and found sound: the two-phase parent reservation, the suspend edge (cancelling a running task traps), enum payload layout, and the frontend's `critical` rule for global borrows, which lives in place lowering and survives M3. Its test programs are in the reviewer's scratch directory, and they go into `adversarial-r2/` in 11.1.

### Pass 3 (2026-12-02, on 8eb1d4d)

A third fresh agent attacked the text after fix attempt 2. It found 3 blocking findings (2 holes and 1 soundness ambiguity) and 2 non-blocking ones. This was soundness fix attempt 3, the last one ADR-0010 decision 6 allows before the case goes to Lumina.

| # | Kind | Finding | Fix (section) |
|---|---|---|---|
| 1 | hole | a view inside a by-value parameter (`fn put2(o: &mut Scan, s: Scan) { let t = s; o.data = t.data; }`, a by-value `Option<&Conn>`) lost its origin on a copy or move | every path under a parameter root starts with the parameter's stored origin; moves drop only owning-pointer loans (5.1) |
| 2 | stale view | the element-copy exception applied when the result was tied to the copy (`let r = id(&ps[0]); ps.clear(); *r`) | the copy applies only when the result is not tied to that parameter (5.5) |
| 3 | ambiguity | a length read once and used as the bound of a present `bounds.check` was not tracked (`truncate` with re-entrant destructors; `&fv[0..h(&mut fv)]` on a Fixed type) | length loans (5.9); the stale-index record uses them (8.3.2); 6.2 and 6.3 qualified |
| 4 | precision | `k(&mut ps, &ps[0])`, accepted in stage 1, was rejected | `&mut` call arguments are two-phase (O5, 6.4) |
| 5 | ambiguity (non-blocking) | is an `Option<&T>` a holder for forwarding? | "any value whose stored origin contains `p`'s loan" (8.3.2) |

**A stage-1 hole found on the way.** Stage 1, on `main`, accepts `fn put2(o: &mut Scan, s: Scan) { o.data = s.data; }`. A caller that passes a view of its own local array can then read it through `keep.data` after its frame is gone; the reviewer's run read 7 out of a dead frame (its scratch directory, `put_s1.onu`, `put_mv.onu`). The interpreter does not flag reads of dead frames (11.4 now asks for it). Under ADR-0007 principle 2 this is a memory-safety defect to track and block. It is reported in the PR for an issue and a stage-1 fix (reject storing a by-value parameter's view field through another parameter). The new check rejects it by 5.1 and 5.7.

### Pass 4 (2026-12-02, on 18197fa) — not fixed: stop line reached

A fourth fresh agent attacked the text after fix attempt 3. It found 3 blocking findings, 2 precision findings and 1 note. ADR-0010 decision 6 allows 3 fix attempts for the same class of finding ("new use-after-free programs"), so these are **recorded, not fixed**. The proposed fixes below are the reviewer's, written down for whoever takes the case next. The reviewer's files are in its scratch directory (`r4t/`).

| # | Kind | Finding | Proposed fix (not applied) |
|---|---|---|---|
| 1 | hole | a view's length goes stale when a callee only writes content: `fn f(s: &[u32]) -> u32 { bump(); return s[3]; }` with `bump` running `G.clear(); G.push(9)`, called as `f(G.as_slice())`. 8.3.2 treats `clear` of `u32` elements as a content write, and a slice parameter's length is an integer parameter, not a length loan. **Stage 1 has this hole today** (FixedVec of `u32`; both programs run and read `s[3] = 4` after `G` was cleared to length 1) | any write that may lower a collection's length counts as invalidating its elements `[*]` (8.3.2); a whole-element write that contains a length counts the same way |
| 2 | ambiguity | stage-1 lowering always copies `&ps[0]` into a temporary for a `&P` parameter, tied or not, so 5.5's "when tied, it is a view" is not what the IR says; after M3, `let r = id(&ps[0]); ps.clear(); *r` reads a stale copy | when the result is tied, lowering passes the element pointer with `borrow.shared`, not a temporary; say so in 5.5 and stage 4 of section 12 |
| 3 | ambiguity | a by-value parameter's place is a `param^` root, but the callee owns and drops it: `fn f(x: &u32, v: Vec<u32>) -> Option<&u32> { return v.get_ref(0); }` | an owned (by-value) parameter's root counts as a local in 5.7; a returned or out-slot loan is allowed only if each of its paths lies under a tied reference parameter's root |
| 4 | precision | entry origins on plain paths make `fn set(o: &mut P, p: P) { *o = p; }`, `o.push(p)` (stage-1 accepted) and generated `Vec<P>.push` escapes | entry origins only on borrowed (reference or view) paths, together with fix 3 |
| 5 | precision | returning a text literal (`fn kw(i: u32) -> &str { … return "fn"; }`, stage-1 accepted, used by the lexer litmus) is rejected | loans on `rodata` roots are always allowed in returns and stores |
| 6 | note | under finding 1's mechanism a shared view can observe a write by a callee through a global | backends must not assume `&T` is read-only until 8.3.2 treats content writes under a view argument as conflicts (next to 8.5's `noalias` note) |

**What the four passes show.**
- The core of the design held in every pass. The IR as the checked form, the closed action table, loans as pointer values, the evaluation-order rules and the #71 class were not broken.
- Every blocking finding after pass 1 sits in one area: **interprocedural reasoning about globals and parameters** (8.3.2, 5.1, 5.6, 5.7, 5.9). That area is where the RFC departs from Rust: Rust makes mutable globals `unsafe` and has explicit lifetimes, and this RFC has neither.
- Two of the holes (pass 3 #1 and pass 4 #1) are **holes in stage 1 on `main` today**, not only in the design. They need issues and stage-1 fixes regardless of this RFC (ADR-0007 principle 2).

**Options for Lumina** (recorded in ADR-0013):
- (a) apply pass 4's fixes and run passes 5 and 6 under a new stop line;
- (b) narrow the scope: lift RFC-0007 §11 for local and parameter collections only, and keep views into **global** collections rejected (the §11 rule for globals), which removes the area where every late finding sits;
- (c) make borrowing a `global var` across a call to code that may touch it `unsafe`, as Rust does, and drop 8.3.2.

## 18. References

- ADR-0003 (memory model, conditions), ADR-0005, ADR-0007 (principles 3, 4), ADR-0010 (criterion 3c, decision 6)
- RFC-0001 §3, §4.7; RFC-0003 (a2); RFC-0006; RFC-0007 §10, §11; RFC-0008 U3; RFC-0011 §4.4, §4.6 (draft, PR #87); RFC-0012 §4.3, §4.5, §4.7.3 (draft)
- spec/syntax-v0.md §6; spec/ir-v0.md §1, §4, §6, §8
- `interp/src/front/lower.rs` (`check_borrows`, `borrows`, `ref_place`, `pure`, `no_storage_view`, `keep_across_await`); `interp/src/check.rs` (`verify`, `critical_depths`); `interp/tests/collections.rs` (`pr71_round4_reproducers_are_compile_errors`, `every_view_binding_is_checked_against_every_invalidation`)
- PR #71 comments of 2026-12-01 and 2026-12-02 (four fix rounds, the stop line, the rework)
- Prior art: Rust RFC 2094 (non-lexical lifetimes); Rust two-phase borrows (RFC 2025); Polonius (Matsakis, "An alias-based formulation of the borrow checker", 2018); Miri and Stacked Borrows (Jung et al., POPL 2020) for the dynamic tracker; the Rust Reference on evaluation order of assignment
