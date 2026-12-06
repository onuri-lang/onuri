# RFC-0013: Borrow check over the lowered IR

- **Status:** Accepted (ADR-0013 decision 13): the design is accepted after adversarial pass 8, in which two independent reviewers found no blocking item. Implementation may start with stage 1 of section 12. M3 still requires R3: two clean adversarial reviews of the implementation. History: Lumina narrowed the scope to local and parameter collections (option (b), 2026-12-03, 7.3). `main`'s rules for globals stay in force (ADR-0016, 8.3.2). Rust's rule for moving a unique loan was added after pass 6 (ADR-0017), and the weak update after pass 7 (ADR-0018). Section 17 lists every finding of passes 1–8 with its status.
- **Author:** core lane (drafted for Lumina)
- **Reviewers:** core domains with veto (Android, embedded, server, AI/GPU; CONSTITUTION 6.3); Web (advisory); security (6.6)
- **Depends on:** RFC-0001 (candidate A, ADR-0003), RFC-0003 (a2), RFC-0007 (§11), RFC-0010, ADR-0010 (criterion 3c); RFC-0011 (draft, PR #87) and RFC-0012 (draft) for the parts that mention them
- **Amends:** RFC-0007 §11 and ADR-0006 decision 3 (lifted in stage 4 of section 12, for local and parameter collections only, 7.3); spec/syntax-v0.md §6 (liveness becomes per instruction); spec/ir-v0.md §1 (the frontend now checks ownership on its lowered IR, with markers erased before the IR leaves it)
- **Decides:** where and how candidate A's borrow rules are checked once views into `Vec` and `Map` buffers return; the evaluation order that the check relies on; how the new check replaces the syntactic one

Citations are at `96c5848` (the `main` this RFC starts from) unless noted. "#71" is PR #71 (RFC-0007 collections), whose review history is quoted from its PR comments.

## 1. Summary

The borrow check moves from a syntactic pass before lowering to a dataflow pass over the IR that the frontend lowers. The pass sees the same instructions, in the same order, that the interpreter and every backend run.

- **Where:** on each function's lowered IR, after task lowering and before `check::verify`. Lowering adds six marker instructions (section 4.3) that tell the check where source references, moves, scope ends and suspensions are. The markers are erased before the IR leaves the frontend. IR v0 does not change for backends.
- **Model:** places are access paths. Every pointer value is a loan on a set of paths. A loan is live while some value or local that carries it is live (Polonius style: origins are sets of loans, and liveness is per instruction). An action that conflicts with a live loan is an error.
- **What the action is** comes from a closed table over IR instructions (section 5.4). The table is an exhaustive Rust `match`, so a new instruction cannot compile without a decision. Source constructs are not modelled one by one.
- **Evaluation order** is fixed in the spec (section 6): left to right, the base of a place before its index, the right side of an assignment before its place, and two-phase loans for method receivers. The order decides which programs are accepted. It never decides soundness: the check runs on the order that executes.
- **Views come back for local and parameter collections only** (7.3): `as_slice`, `as_mut_slice`, `&v[i]`, `&mut v[i]`, `&v[a..b]`, `for x in &v`, `for x in &mut v`, `for e in &m`, `get_ref`, `get_mut`, when the collection is a local (or a field of one), a temporary, a task local, a by-value parameter (or a field of one), or the referent of a `&C`/`&mut C` parameter. A view into a `global` collection, into a collection reached through a reference (`self.v` of a `&mut self`, a field of `*r`), into a collection nested in another collection's storage, or into a `Box` stays a compile error, as RFC-0007 §11 has it.
- **Globals:** this RFC adds no rule for globals. `main`'s rules stay in force in every migration phase. They include rule B (`global_borrow_call`, #109, built on #100's loan rules), `foreign_call_under_global_borrow`, `global_borrow_escapes`, `view_store_escape`, `value_scope_drop`, `global_reentrant_drop`, `move_out_of_global`, `move_while_borrowed`, `for_body_drop` and `view_holder_drop`, together with the v0 type rules listed in 8.3.2. They are part of the soundness argument (8.3.2), and V1–V4 do not weaken them. `main` passes `&G` and `&mut G` of a global collection to functions (#109). V3 rejects such a call when the callee forms a view of its parameter, and rule B governs it otherwise.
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
| R1 | Views into `Vec` and `Map` buffers compile (`as_slice`, `&v[a..b]`, `for x in &v`, `&v[i]`) when the collection is a local or a parameter (7.3) | ADR-0010 3c, ADR-0013 decision 8 |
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
- **Parameters start with a stored origin on borrowed paths.** At function entry, every **borrowed** path (a view or reference field, at any depth) under a pointer parameter's root, including a struct or enum passed by value (lowering passes it as a pointer to the caller's slot), has the stored origin {that parameter's loan}. A load, a `copy.bytes` or a move from such a path carries it. Plain and owning paths start with an empty origin (pass 4, finding 4). So `fn put2(o: &mut Scan, s: Scan) { let t = s; o.data = t.data; }` is `borrow_escapes`, a by-value `Option<&T>` parameter is tracked like a reference parameter, and `fn set(o: &mut P, p: P) { *o = p; }`, `o.push(p)` and the generated `Vec<P>.push` are not escapes.
- **Owned parameters are locals.** The root of a by-value parameter (a struct, enum, resource or collection that the callee now owns) counts as a local root of the callee for 5.7 and 7.3. The caller moved the value (a `move`, which is a write, 4.3) and holds no loan on it (pass 4, finding 3).
- **Path set of a parameter loan.** For a reference parameter `p` (`&T`, `&mut T`, a slice), the parameter loan's path set is `{p^}`. Its **kind** follows the parameter's type: shared for `&T` and `&[T]`, unique for `&mut T` and `&mut [T]`. The parameter loan of a by-value parameter is unique, since the callee owns the value (pass 8, M8-1). Pointers derived from `p` by `field.addr`, `elem.addr` and loads of owning pointers have paths under `p^`, as for any root. A by-value parameter's root is the owned slot (previous bullet). **Field loans** (pass 8, B F5). Each borrowed field under a parameter's root (a view or reference stored in a holder the caller lent or gave), at field path `π`, has one opaque **field loan**. Its kind follows the field's type: shared for `&[T]`, `&str` and `&T`, unique for `&mut [T]`. Its path set is `{ext(p, π)}`. A pointer loaded from that field carries the field loan, with the parameter loan as its parent. `ext(p, π)` is an opaque root, one per parameter and field path, that overlaps only itself and the paths under it. **Where `ext(p, π)` counts as under `p`** (pass 8, B F8): for 5.7's return test (a loan on `ext(p, π)` may be returned when `p` is tied to the result) and for the weak update (5.3), but not for V3. V3 needs exactly `{p^}`, so a view loaded from a holder parameter's field is never an R owner. Treating it as disjoint from every other root is sound for four reasons, all checked in the caller:
  - **Between arguments.** At the call, the caller's argument-overlap test runs on deep paths, which include stored loans (5.5). So no unique argument overlaps another argument's stored view.
  - **Between the fields of one holder.** The loans stored under one value pass the same overlap test among themselves (5.5, "Loans stored under one value"). So `ext(p, π₁)` and `ext(p, π₂)` for two fields of one holder never overlap where either is unique. They are disjoint by construction, or both shared.
  - **Against a loan the caller kept.** At the call, the holder argument is a deep access, and its stored loans take part in the argument-overlap test (5.3, 5.5). So a loan the caller still uses beside the holder, derived from or overlapping a unique loan stored in it, conflicts at the call. Storing or moving a value that carries a unique loan `U` is also a unique access to `U`'s paths for every other live loan derived from `U` (5.5, "Moving a unique loan"), so the conflict is reported where the holder is built.
  - **After the callee changed the holder.** A callee with `stores_borrowed(p)` may move loans between the borrowed fields under `p`. The caller's weak update (5.3) gives every such field the union, so no stale per-field record remains (pass 7, B7-1).
  - **Against the holder itself.** No holder stores a loan on its own root (5.7, "No self-reference"), so `ext(p, π)` never aliases anything under `p^`. A stored view of a global is `main`'s business (`global_borrow_call`, 8.3.2).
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
- into a call's result (5.6);
- **into the borrowed fields of a `&mut` argument** (pass 7, B7-1; ADR-0018). Take an argument bound to a unique parameter whose callee has `stores_borrowed` (5.6). This includes a reborrow passed on, and a holder reached through the argument's deep paths. After the call, every borrowed field under the argument's paths gets, as its stored origin, the union of all loans stored in **any** borrowed field under that argument (pass 8, B F2). An earlier text restricted the union to fields of the same view type. That restriction is unsound without `view_store_escape`, and buys nothing in v0, so it is dropped. `view_store_escape` stays load-bearing all the same (8.3.2). This is a weak update: it only adds loans. When the bit is clear, the stored origins stay. It is enough because a callee can put into a borrowed field under its parameter only loans that were already stored under it. Anything else is an escape (5.7), and `rodata` loans never dangle. So after `fn sw(o: &mut Pair) { o.a = o.b; }` and `sw(&mut p)`, both `p.a` and `p.b` carry the loans on `x` and `y`. Then `let s = p.a;` followed by growing `y` is a conflict, and so is passing `&mut y` beside `&p`. **Limitation in an intermediate frame** (pass 8, M8-2). The weak update changes stored origins. A load from a borrowed field under a *parameter* root gives the path set `ext(p, π)` of that field path (5.1), and the weak update does not merge those. So in `fn c(o: &mut P2) { dup(o); … o.m2[0] … &mut o.m1[0] … }`, after `dup(o: &mut P2) { o.m1 = o.m2; }`, `c` still sees `ext(o, .m1)` and `ext(o, .m2)` as disjoint. This is sound only because `main` never assigns or copies a `&mut` view field (8.3.2), so a callee can move only shared views between fields. The probe `d2.onu` is a must-reject test (11.10).

A value that is not a pointer (a `u32`, a `bool`) has an empty origin, even when it was computed from a loan. `v.len()` and `v[i]` of plain data carry nothing.

**A loan is live** at a point if a value or a stack path whose origin contains it is live there. Liveness is the usual backward dataflow over the control-flow graph. A `drop` of a holder whose type has a destructor is a use of the holder (its destructor reads its views).

**A deep access uses what is stored under it.** When an action reaches a path deeply (a call argument, a move, a destructor), every loan stored under that path is used at that action. "Stored under" is **transitive** (pass 8, B F7): the loans stored under the paths of a stored loan are stored under the value too, to any depth. **Origin of the access** (pass 8, B F4): for that one action, the loans a deep access uses through argument `a` count as part of `a`'s origin, so the access does not conflict with them. Loans **derived from** a stored loan still conflict: in `let d = &h.m[0..1]; f(&mut h); d[0]`, the loan `d` is derived from the loan stored in `h.m`, not stored under `h`, and it is rejected. `r1.onu` (`let r = idh(&mut p); sw(r);`) is accepted. So `f(&mut v, &sc)`, where `sc.data` holds a view of `v`, uses the view's loan at the call, and the argument-overlap rule (5.5) rejects it.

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
| `heap.alloc`, `heap.alloc_n` | none; the result is a root owned by whoever stores it. Once the result is stored at path `P`, the SSA value is not used again (lowering never does). If an IR producer does use it again, its paths become those of `P^` (pass 8, B F9) |
| `heap.try_alloc_n T, n, dst` | write `paths(dst)` through `dst` (it stores the new pointer); the escape rule applies |
| `heap.free p` | write every path under `paths(p)` through `p` |
| `drop %v` (spec only) | the v0 frontend emits no `drop`: a destructor runs as `call @glue(%slot)`, a call with a unique argument (next row). An IR producer that emits `drop` gets the same action |
| `call @f(args)` | per argument, a deep read (shared parameter) or deep write (unique parameter, by-value resource, or no marker) of every path under the argument's paths, through that argument; then `@f`'s summary. A resource passed by value is passed as a pointer to the caller's slot, so it is a deep write. A copyable (plain) struct or enum passed by value is a **deep read** of its source: the callee gets a copy (pass 8, B F11) |
| `call_indirect` | as `call`, with the union of the summaries of every address-taken function whose pointer type converts to the fnptr's type. Only a `cap(no_heap)` or `cap(ui_thread)` fnptr type has a complete target set (spec/ir-v0.md, `call_indirect`). A plain fnptr may hold a foreign address (an extern's result or argument, memory C wrote, `inttoptr` in a C library). So for a plain fnptr type the union also takes the summary of a foreign or unknown extern (8.3.3: it may re-enter every host-callable root) |
| `call_extern` | as `call`; the extern's summary is empty for Onuri memory, except for nested entries (8.3) |
| `critical.enter` / `critical.exit` | none; `critical.exit` ends loans on handler-shared globals (8.3) |
| `gpu.barrier` | none |
| `gpu.shared_alloc` | none; defines a root |
| arithmetic, compare, cast, `const`, `bounds.check`, `inttoptr` | none (`inttoptr` gives a raw pointer, 5.8) |
| `ret v` | a use of `v`; `v`'s origin must satisfy 5.7 |
| `br`, `cond_br`, `switch` | uses of their arguments |
| `trap`, `unreachable` | none |
| `mem::take`, `mem::replace` | not calls: lowering expands them into `load`, `store` and `copy.bytes` of the place, so the rows above give their actions, with no row of their own (pass 8, B F6). They are errors on a type that holds a reference or view (syntax-v0 §3) |
| markers (4.3) | as in section 4.3 |

A **deep** access to `P` reaches every path that starts with `P`, including paths through `^`. A call that takes `&mut v` may touch `v`'s buffer. A call that takes `&v` may read it.

### 5.5 The conflict rule

At each action `A` on paths `P` through access pointer `a` (or directly on a root), for each loan `L` that is live after the instruction and has a path that overlaps `P`:

| `A` is | `L` is shared | `L` is unique |
|---|---|---|
| read | allowed | allowed (ADR-0029) |
| atomic | allowed | error, unless `L` is in `a`'s origin |
| write | error, unless `L` is in `a`'s origin | error, unless `L` is in `a`'s origin |

"`L` is in `a`'s origin" means the access goes through `L` or through a pointer derived from it. That is how `r.f = 1` is allowed while `r = &mut s` is live, and `s.f = 1` is not.

**Reads under a unique loan** (ADR-0029, replacing the read row's earlier "error" and ADR-0023 decision 5's narrowing of it). A read does not change memory. Its result is a plain value with no origin (5.3), or a pointer, which is a loan of its own that any later write through the unique loan conflicts with while it is live. So a read by another pointer never conflicts within a function: `let s = &mut a[0..2]; s[0] = 3; let x = a[1]; s[1] = x;` is accepted, and `let t = &a[0..2]; s[1] = 5; t[1]` is rejected at the write. Across a call, rule B keeps a callee's read of a global by name under a unique argument that reaches it a conflict (8.3.2; ADR-0023 decision 4), because the callee sees the parameter and the global as separate roots. Atomic accesses keep the unique column (they may write), across calls too: a summary records the globals a function may access atomically by name and the parameters it may access atomically through, and a call checks those as atomic accesses, not reads (`popp(&q)` popping a `Ring` through `&Ring` while a written `&mut q` is used later is rejected).

**Within one call.** The arguments of one call act at the same time. Each argument's deep paths include the paths of every loan stored under it. Two arguments whose paths overlap conflict when either is unique. Derivation never excuses that: `f(r, r.as_slice())` and `f(r, r)` with `r = &mut v` are errors, as in Rust, because inside `f` the two parameters are separate roots. Two shared arguments never conflict. **Element references as arguments.** Where stage 1 passes `&v[i]` of a copyable plain-data element to a `&P` parameter as a copy in a temporary (RFC-0007 §11 table), it stays a copy, borrowed for the call, **but only when the call's result is not tied to that parameter** (5.6). When it is tied (`let r = id(&ps[0]);` with `fn id(p: &P) -> &u32`), `&ps[0]` is a view of `ps`, as stage 1 also treats it, and a later `ps.clear()` while `r` is live is rejected. **Lowering follows the tie** (pass 4, finding 2): for a tied parameter, lowering passes the element pointer itself with a `borrow.shared` marker (side-table kind `argument`, tied), not a copy in a temporary. Stage 1 always copies, so stage 4 (section 12) changes this lowering. The tied result is then a view loan, and 7.3 applies to its owner (`id(&ps[0])` with `ps` a global collection of resources is `view_owner_not_local`). So `h(&ps[0], &mut ps)` and `k(&mut ps, &ps[0])`, accepted in stage 1, stay accepted (R4); the second through the two-phase `&mut` argument (6.4). Everywhere else (`let r = &v[i];`, a holder field, a `&mut`, a non-copyable element) `&v[i]` is a view. This is the v0 argument-overlap rule, now on paths (`f(&mut s.v, &mut s)` and `f(&mut vv[0], &mut vv)` are errors; `f(&mut s.a, &s.b)` is allowed).

**Moving a unique loan** (Rust's E0505; pass 6, finding B1; ADR-0013 decision 11; refined by pass 7, M7-1). Storing or moving a value whose origin contains a unique loan `U` is a **unique access to `U`'s paths for every loan the value does not carry**: every live loan derived from `U`, or overlapping `U`'s paths, except `U` itself and every other loan in the moved value's origin (pass 8, M8-3). This covers a `store` or `copy.bytes` of the value, a `move` of it, passing it by value, putting it in a struct literal, and returning it. "Passing it by value" includes a copyable `Option<&mut T>`, such as `get_mut`'s result: passing it by value counts as a move of the loan it carries, even though the `Option` itself is copied (pass 8 verification). If such a loan is live after that point, it is `borrow_conflict`. `U` itself is not in conflict: `let q = r; q[0] = 4; r[0] = 5;`, accepted on `main`, stays accepted. In `let r = &mut a[0..2]; let d = &r[0]; let h = Holder { m: &mut r[0..2] }; output(*d);` the holder literal stores a loan derived from `r` while `d` is live, so it is rejected. So is passing `h` by value while `d` is live. Reborrowing through `U` (`&mut *r` passed to a `&mut` parameter, then `r` used again) is not a move of `U`, as in Rust.

**Loans stored under one value** (pass 6, finding B1; ADR-0013 decision 11). The loans stored under one value must pass the argument-overlap test among themselves: two that overlap conflict when either is unique. "One value" means the fields of a struct or enum literal, and the loans stored under one call argument (its deep paths, 5.3). A store into a field of an existing value is tested against the loans already stored under that value. So `Holder { m: &mut v[..], s: &v[..] }` is rejected, and so is `h.s = &v[..]` while `h.m` holds `&mut v[..]`. **One unique loan stored twice conflicts with itself:** `H { a: r, c: r }` with a unique `r` is rejected, as in Rust and as `main`'s `borrows_together` does. Shared loans never conflict, so `H { a: s, c: s }` with a shared `s` is accepted. (ADR-0018 kept this text, against a proposed exemption that the judge showed unsound.) This is the argument-overlap rule of 5.5 applied inside one value. It is what makes the opaque roots of different fields of one holder parameter disjoint (5.1). The exception for moving a holder's own views between its fields is in 5.7 (pass 8, M8-1).

### 5.6 Calls

**Summaries.** Each function gets a summary, computed to a fixpoint over the call graph (whole program, as code generation already is, RFC-0008 U3):
- the globals it may read and may write by name, through any callee, any destructor its `drop`s run, any generated collection method and any re-entering extern (8.3.3). Effects through a parameter are not by name: they are the caller's deep access to that argument (5.4);
- for each pointer parameter `p`, whether it may write through it (this must match the parameter's type: a write through a `&T` parameter is an error), the bit `views(p)` (7.3, V2), and the bit `stores_borrowed(p)`. **`stores_borrowed(p)`** (pass 7, B7-1; ADR-0018) is set when the function may write a value whose origin contains a loan into a borrowed field (a view or reference field) at any path under `p^`. The write may be a `store`, a `copy.bytes`, a move or an out-slot store. It is also set when the function passes `p`, or a pointer derived from it (`&mut *p`, `&mut p.h`), to a callee parameter with the bit. It is computed to a fixpoint. It is set conservatively for `call_indirect`, for a host intrinsic or extern that forwards its caller's argument to Onuri code (7.3, V2), and for any callee whose summary is not known. The caller's weak update is in 5.3.

**Results.** A call result that may hold a reference carries the origin of each argument its signature ties it to, together with every loan stored under that argument's paths. Its **path set includes the tied argument's paths** (pass 8, M8-5). So a deep access or a weak update (5.3) through the result reaches the caller's place: after `let r = idh(&mut p); sw(r);` with `fn idh(o: &mut Pair) -> &mut Pair`, `p`'s borrowed fields get the union. So `pick(&sc)`, returning `&sc.data[0..1]`, carries the loan on `v`'s buffer that `sc.data` holds. Without lifetime annotations (syntax-v0 §6), the elision rule applies: with one reference parameter, the result is tied to it. Generated collection methods state their ties exactly (`get_ref(&self, i)` ties the result to `self` only). A result tied to nothing may not hold a reference, and the callee is checked for that (5.7).

**Out-slot returns.** Lowering returns a struct or enum through a hidden out pointer (`%ret.out`, `front/lower.rs`). A store through it is a return for 5.7, checked against the signature's ties. In the caller, the call updates the origin of the destination slot with the tie origin (a strong update when the destination is one exact local path, 5.3). So `let r = v.get_ref(0); v.push(9); match r { Some(x) => … }` is rejected. Lowering may also let a callee write the result straight into `%ret.out` (`return v.get_ref(0);` passes the caller's out slot to `get_ref`). A call whose result destination is not a local path (`%ret.out`, a parameter, a global) is therefore itself an out-slot store of the result's tie origin, and 5.7 checks it at that call. So `fn first(x: &u32) -> Option<&u32> { let v = …; return v.get_ref(0); }` is `borrow_escapes`: the tie names `v`, a local.

**Generated code is checked.** The methods that lowering generates for `Vec`, `Map` and the Fixed types are IR like any other and pass the same check. This is what makes re-entrant destructors safe by construction (7.2).

### 5.7 Escapes

The rule applies to every instruction that writes memory: `store`, `copy.bytes`, `heap.try_alloc_n`'s write to `*dst`, atomics, and out-slot stores. A value whose origin is not empty may be stored only into a local stack path or the task state's locals (and then 8.1 applies), or returned as the signature allows. Since parameters carry parameter loans (5.1), storing data from one parameter through another (`s.data = d`, `*o = Some(d)`) is an escape unless the signature ties them. Storing it into a global, into the heap, or through a pointer parameter is an error (`borrow_escapes`). Returning a loan that the signature does not allow is the same error. **What a return may carry:** a returned or out-slot loan is allowed only if each of its paths lies under the root of a reference parameter that the signature ties to the result. An owned parameter's root is a local (5.1), so `fn f(x: &u32, v: Vec<u32>) -> Option<&u32> { return v.get_ref(0); }` is `borrow_escapes` (pass 4, finding 3). **Static data:** a loan whose paths are all under `rodata` roots (a text literal, an array const) may always be returned or stored, so `fn kw(i: u32) -> &str { … return "fn"; }` stays accepted (pass 4, finding 5). **No self-reference.** A store, `copy.bytes`, move or out-slot store whose value's origin contains a loan `L` may not write a path that has the same root as one of `L`'s paths: `p.s = p.v.as_slice()`, `p.h = Holder { s: &p.a }`, or moving a holder that views `p.v` into `p.h`. The error is `borrow_escapes`. This is what keeps the opaque roots of 5.1 disjoint from `p^` (pass 5, finding 5). **Exception: moving a holder's own views between its fields** (pass 8, M8-1). The exemption covers **only the field loans themselves**: a value whose origin is exactly `p`'s parameter loan and one or more of `p`'s field loans (loans on `ext(p, ·)`, 5.1), with no loan derived from them, stored into a borrowed field under `p^`. Such a value is exempt from this rule and from 5.5's "Loans stored under one value". Example: `o.a = o.b` in `fn sw(o: &mut Pair)`. The same holds for a by-value holder parameter `s` (`s.a = s.b`). **Derived cases are not exempt.** `o.m1 = &mut o.m2[..]` and `o.a = &o.b[1..]` store a loan derived from a field loan. They are rejected by `main`'s rules that a `&mut` view field is never assigned or copied (`not_assignable`) and that a stored view is assigned only from a view field of the same holder (`view_store_escape`). Both rules stay (8.3.2, section 10), and the RFC relies on them for these cases. Such a store only moves loans the caller already stored under `p` between `p`'s fields. The caller's weak update (5.3) accounts for it, and `main`'s rule that a `&mut` view field is never assigned or copied (8.3.2) keeps a unique loan from being duplicated by it. `main`'s `view_store_escape` (#100) rejects these programs today, and it stays (8.3.2). This is v0's rule (references cannot be stored in globals, arrays or other resources, syntax-v0 §6), now checked on what the IR stores, not on syntax.

It keeps origins inside one function's frame. That is why the check is modular: a caller never has to know what a callee stored.

**Tasks and threads.** Starting a task (`t::start(slot, args…)`), sending a value to another thread, or passing it to a thread-creating extern stores the arguments where the current frame cannot see them. So an argument that carries a loan is `borrow_escapes`. Under a2 there is no structured scope that joins a child before the parent's frame ends, so there is no exception. In particular an `async fn` never receives a reference parameter from its starter: its parameters are values moved into the task state. If structured scopes come later (RFC-0003 candidate b), they need their own rule.

### 5.8 What the check does not cover

- **Raw pointers.** `inttoptr`, and `addr_of` inside `unsafe`, give raw pointers. They carry no loan and are not checked. Writing through one may break a safe loan; that is the `unsafe` contract, as in Rust.
- **Candidate C class objects.** A `class` value is shared through counted pointers, so any copy may change it out of the check's sight. Views into storage reached through a class object stay rejected (the RFC-0007 §11 rule). A class object is reached through a counted pointer, a `^`, so it is never an admissible owner (7.3). Candidate C is a recorded experiment (ADR-0003); new work targets A.
- **Moves and initialization.** Whether a place is initialized or moved-from stays with the frontend's existing move check. The borrow check only treats a move as a write (4.3).
- **Data races between GPU invocations.** The check is per invocation. ADR-0003's GPU kernel-aliasing condition stays open and separate (8.5).
- **Volatile and MMIO.** `volatile.load` and `volatile.store` are only a read and a write for the check. The check never reorders, merges or removes them (E7). MMIO through `inttoptr` is raw and unchecked.
- **DMA and other hardware readers.** A view turned into an integer address (to program a DMA engine) loses its loan, while the hardware keeps reading the buffer. Keeping the buffer alive until the transfer ends is the `unsafe` code's duty, as in Rust.

### 5.9 Length loans

An access is safe only if the index was checked against the current length. A length is an integer, so it has no origin of its own. The check therefore tracks lengths separately.

- An integer loaded from memory through a pointer, and used (directly or through arithmetic) as the bound of a `bounds.check`, as the index of an `elem.addr` with no check, or as an elided bound (O6), carries a **length loan**: a shared loan on the path it was loaded from.
- The length loan is live from the load to the last access it justifies.
- A write or invalidation of that path while the length loan is live is an error, by the rule of 5.5 locally. Across calls, for a global, `main`'s `global_borrow_call` applies (8.3.2).
- A slice parameter's length (a separate IR parameter, spec/syntax-v0 §7) counts as a length loan on the slice parameter's paths when it is used as a bound or for an elided check.

So a generated `truncate` that reads `self.len` once and then runs destructors that pop the same collection is rejected, whether its later accesses have a `bounds.check` or not. A view formed by `view()` reads its length with its base, so the length loan is live across any call in its bounds.

#### 5.9.1 Amendment: the reading as implemented (ADR-0036; an agent decision, to confirm)

Read literally, the third point rejects the generators' own `pop`, `truncate` and `push` (issue #174). The rule as it runs:

- **Which loads.** An integer `load` from a field of a std collection's header is a candidate; its use decides. A view's length copied out of a holder field or a local is part of a view value, not a length loan.
- **Live until.** A length loan is live while a value carrying it (computed from the load by integer arithmetic, also through block arguments) is still going to justify an access: as the index of an `elem.addr`, or as the bound of the `bounds.check` such a value passed earlier in the access's block. A value that passes a `bounds.check` is justified by that check's bound, not by the lengths it was computed from.
- **What ends it.** Any write of the path that the function cannot see into: a call that writes it through an argument or by name, a `copy.bytes`, a `move`, a `storage.dead`, a free. The function's own `store` to the path ends it too, **unless the stored value is derived from that very load**: then the function still knows the length (`pop` stores `len - 1` and moves out the slot at `len - 1`).
- **Calls.** A call with a source signature writes everything under a `&mut` argument (5.4). A call without one (generated code calling generated code) writes the fields of the pointee that the callee's summary names (two levels deep), so `push` keeps the length across `grow` and `Map.insert` across `reserve_total`.
- **Destructors in a generated collection method.** Its receiver may be a whole global (ADR-0023 decision 4). A call there that may change a global by name ends every length loan on the receiver (7.2 rule 2, now checked for lengths).
- **Slices.** A slice's length is an SSA value; the fourth point needs no rule (the slice pointer's loan protects the elements).

A view of elements is a pointer and has its own loan (5.2): a shrink under a live view is a conflict of that loan with the shrinking call's `&mut` receiver. The length loan adds the integer case only. The rule id is `length_loan_conflict`.

## 6. Evaluation order

### 6.1 The rules

These rules are part of the language. The spec (syntax-v0 §6, to be moved to the semantics spec) states them, and lowering follows them.

- **O1. Left to right.** The operands of a call, a binary operator, a struct literal, an enum variant and a list literal are evaluated left to right. A method's receiver comes first.
- **O2. Base before index.** For a place `b[i]`, `b[a..c]`, `b.f`: the base `b` is evaluated first, down to its address. For an element of a growable collection, that includes loading the buffer pointer. Then the index or bounds, then the bounds check, then the access.
  - *O2 against `main`* (pass 6, finding M3). For a place in growable storage reached by a plain path (`v[f(x)]`), `main` evaluates the index before it reads the buffer pointer (RFC-0007 §11, "Evaluation order"). O2 reads the buffer pointer first. Lowering switches to O2 only at stage 4 of section 12, so stages 1–3 keep byte-identical IR (11.5). The two orders give different results only when evaluating the index could change the base's buffer. Such a program is rejected under both orders: as overlapping access on `main`, and by 5.5 here. On `main` a global `Vec` or `Map` exists (#109). A call that may change one by name while the base is evaluated is rejected by rule B (`global_borrow_call`, "accesses to a global collection" span the statement part), so the two orders still agree on every accepted program. So no accepted output should change, and the `order_*` family (11.6) and the differential run (11.5) check this. The IR does change for these places, which 11.5's same-bytes test has to allow for at stage 4.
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
| `fn f(x: &mut Vec<u32>) -> u32 { let s = x.as_slice(); return s[0]; }` called as `f(&mut v)` with a local `v` | accepted | owner `x^` (form R, 7.3); `v` is form L at the call (V3) |
| the same `f` called as `f(&mut self.v)` with `self: &mut S` | rejected | V3: `self^.v` is not an admissible owner |
| `for c in &G` on `global var G: FixedVec<Conn, 8>` | rejected | V1: a global root (7.3); index it instead |
| `let s = make().as_slice(); output(s[0]);` | rejected | the temporary is dropped at the end of its statement (7.4); bind it first |

The `a[h(&mut a)]` row is stricter in stage 1, which rejected it syntactically. Accepting it is ADR-0007 principle 3.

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
2. **Generated methods hold no loan across a destructor call.** #71's fix (685feca) made `clear` and `truncate` drop like repeated `pop`: lower the length, move the element out, run the destructor, read the length again. Generated methods are checked IR like any function (5.6), and 5.5 and 5.9 check what they do locally. The property that `clear` and `truncate` on a whole global hold nothing across a destructor that changes that global is interprocedural. It stays a property of the generator, as in stage 1, pinned by #121's must-run tests (`ok01`–`ok05`) and by the physical poisoning of 11.4. `clear` or `truncate` on storage inside a global, when a reachable destructor may change that global, is rejected by `main`'s `global_reentrant_drop` (#121, 8.3.2).
3. **Drop order follows declaration order in reverse.** A holder declared after its source is dropped first, so a holder's destructor never sees a freed source. A holder declared before its source would make the source's `drop` conflict with the holder's later `drop` (a use of the holder's loans). The error names both.

### 7.3 Scope of the lift: local and parameter collections (ADR-0013 decision 8)

On 2026-12-03 Lumina accepted option (b) of section 17: RFC-0007 §11 (ADR-0006 decision 3) is lifted **only for collections that are locals or parameters**. Views into global collections, into collections inside structs reached through references, and every other shape stay rejected. This section says exactly which IR places that is.

**Terms.**
- **Guarded storage** of a collection value `C` is the storage RFC-0007 §11 protects: for `Vec<T>` and `Map<K, V>`, every path under `C.buf^` (the owning buffer field, as the side table marks it); for `FixedVec<T, N>` and `FixedMap<K, V, N>` whose element or entry type is not plain data, every path under the inline element array `C.data` (including `C.data[*]`). Plain-data fixed collections, `FixedString`, `Ring` and arrays have no guarded storage. Their views keep stage 1's rules, and `main`'s global rules (8.3.2) protect them across calls.
- A path **enters** guarded storage at the first projection that goes into a collection's guarded storage. The prefix before it is that collection's place, the path's **owner**. A path can enter guarded storage more than once (`vv.buf^[*].buf^[*]`, a `Vec` inside a `Vec`).
- A **view loan** is a loan with a path that enters guarded storage and that is one of:
  - (a) made by a `borrow.shared`, `borrow.unique` or `borrow.two_phase` marker, **except** a receiver autoref (side-table kind `receiver`) whose call result is not tied to it;
  - (b) a call result tied (5.6) to an argument whose paths enter guarded storage or name a collection place that has guarded storage (`v.as_slice()`, `v.get_ref(0)`, `m.get_mut(&k)`, the loop loan of `for x in &v`);
  - (c) a loan derived from (a) or (b), or loaded from a borrowed field that stores one (5.2).

  Not view loans: the internal pointers lowering makes to compute one place (no marker); a receiver autoref whose result is not tied (`vv[i].push(x)`, `self.v.len()`); an element copied for a `&P` argument (5.5). These are stage-1 forms. A reborrow of a view parameter (`&s[0]` with `s: &[Conn]`) is not a view loan in the callee either: its paths do not enter guarded storage in the callee's IR. The caller's view, which V1 checked in the caller, is live for the whole call (5.4). The stage-1 forms are checked by 5.5 and, on globals, by `main`'s rules (8.3.2).

**Admissible owners.** These are the IR places that count as a "local or parameter collection". Paths are those of 5.2, so a load of a local reference or of a borrowed field gives the paths of the stored loans: `let r = &mut v; r.as_slice()` has owner `v`, not `r^`.

| Form | Root (IR) | Projections from the root to the owner | Source examples |
|---|---|---|---|
| **L** local | a `stack.alloc` slot of the current function: a `let`/`var` binding, a hidden temporary of RFC-0012 §4.5 (`front/temps.rs`, #118, ADR-0012 step 6), or a slot lowering makes for a value (a call's out-slot destination, a by-value argument's copy) | field projections `.f` only (zero or more) | `v.as_slice()`, `&s.v[0..2]` for a local struct `s`, `for x in &make()` (a temporary) |
| **T** task local | a task-state local of an `async fn`'s poll function (a local, or a by-value parameter moved into the state) | `.f` only | `for x in &v` between two `await`s |
| **O** owned parameter | the root of a by-value parameter (5.1) | `.f` only | `fn f(v: Vec<u32>) { for x in &v {…} }`, `fn g(s: S) { s.v.as_slice() … }` |
| **R** reference parameter | `p^` where `p: &C` or `p: &mut C` and `C` is the collection type itself | none | `fn f(x: &mut Vec<u32>) { let s = x.as_slice(); … }`, `x.get_ref(0)` |

**What form O relies on.** A by-value argument is always a place the caller owns and gives up: the move check rejects moving out of a `global`, out of a place behind a reference, and out of collection storage (spec/syntax-v0 §3, "v0 limits"; RFC-0007 §11). So a by-value parameter's root is never a global and never shared with another live name. If the frontend ever accepts such a move, that is a move-check bug, and 11.10 has a test for each of the three.

Everything else is **not admissible**, and RFC-0007 §11's rejection stays for it:
- a root at a global (`global.addr`), including a fixed collection of resources and its nested collections (`G.as_slice()`, `&G[0]`, `G.get_ref(0)` on a `global var G: FixedVec<Conn, 8>`);
- a `^` between the root and the owner: a collection inside a struct reached through a reference (`self.v.as_slice()` with `self: &mut S`, `(*r).v` with `r: &S`), the content of a `Box`, a field of a `&T` parameter whose `T` is not the collection itself, an opaque parameter loan;
- an owner that is itself inside guarded storage: a collection nested in another collection (`vv[i].as_slice()`, `for x in &vv[i]`, a `Vec` field of a `Vec` element);
- a raw-pointer root (5.8);
- a path set that mixes owners, where any one is not admissible (a block parameter or `if` value joining a local view and a global one).

**Rules.**
- **V1 (owner).** For each view loan, every path in its path set enters guarded storage **exactly once**, and its owner is of form L, T, O or R. Otherwise: `view_owner_not_local` (section 9), at the instruction that makes the loan.
- **V2 (parameter bit).** `views(p)` is set in `f`'s summary when V1 accepts in `f` a view loan with owner `p^` (form R), or when `f` passes a value whose paths are exactly `{p^}` (`p` itself, `&*p`, `&mut *p`) to a callee parameter `q` with `views(q)`. Bits are computed to a fixpoint with the summaries (5.6). `call_indirect` takes the union over every function whose address is taken. Generated methods get their bits from their IR like any function (`as_slice`, `get_ref`, `get_mut` and the iteration loan set `views(self)`; `push`, `len` and `clear` do not). **Callbacks through host code.** A host intrinsic or extern that calls an Onuri function `g` with an argument its own caller supplied forwards that argument. RFC-0011's `with_local_frame(env, cap, f)` with a `&mut C` context is one, if it is a host intrinsic rather than Onuri code. The call of the intrinsic is checked by V3 as if the caller called `g` directly, with `g`'s `views` bits. When `g` is not known at compile time, every `&C` or `&mut C` argument the intrinsic forwards counts as bound to a parameter with `views` set (default deny, 4.2).
- **V3 (call site).** For each argument (a receiver included) bound to a parameter `q` with `views(q)`, every path of the argument must itself be an admissible owner: L, T or O with field projections only, or the caller's own `p^` (form R, which sets the caller's `views(p)` by V2). Otherwise: `view_param_alias`. So `f(&mut v)` and `f(&mut s.v)` with local `v`, `s` are accepted, and `f(&mut self.v)` and `f(&mut vv[0])` are rejected when `f` forms a view of its parameter. `f(&mut G)` with a global collection `G` is legal on `main` (#109), and V3 rejects it when `f` forms a view of its parameter, because a global root is not an admissible owner. When `f` forms no view of its parameter, `main`'s rule B (`global_borrow_call`) governs the call (8.3.2). **Where the chain starts.** No function with a `views` bit can be called from outside the program with a reference to a collection: `#[export]` functions take C-ABI types only, interrupt and event handlers take no references, task parameters are values (spec/syntax-v0 §3, §5), and a host intrinsic that calls back forwards its caller's argument under V3 (V2). So every chain of V3 checks ends at a frame that owns the collection (L, T or O). A future signature that lets a host pass `&C` must add a rule here.
- **V4 (invalidation).** There is no new action. Everything that may grow, shrink, reorder, move, drop or free an admissible owner's storage reaches it through an action of 7.1 on a path that overlaps the view loan, and 5.5 rejects it while the loan is live. Section 7.4 shows that no other route exists.

### 7.4 Why an admissible owner cannot change while its view is live

The narrowing replaces the interprocedural records of the earlier drafts (every late finding sat in them) with one structural fact: **no code can reach an admissible owner except through the frame that owns it, and that frame's IR shows every such access as an action.** The table lists each route and what closes it.

| Route by which an owner's storage could grow, move, be dropped or be freed while a view of it is live | What closes it |
|---|---|
| An instruction of the same function: `v.push(x)`, `v.clear()`, `v = Vec::new()`, `consume(v)`, `v[i] = x` under a shared view, a call with `&mut v` | the action of 7.1 overlaps the view loan; 5.5 |
| The same, through an R owner: `x.push(1)`, `*x = Vec::new()`, `x.clear()` with `x: &mut Vec<u32>` | the store or call goes through `x`, and the view is derived from `x`, not the reverse, so the view is not in the access pointer's origin; 5.5 rejects it |
| A callee, through an argument (`g(&mut v)`, a holder `&mut sc` that stores a unique view of `v`) | the call's deep access to the argument's paths, including the loans stored under it (5.3, 5.4), at the call. Two arguments of one call are covered by argument overlap (5.5). Two loans stored under one argument are covered by the same test inside one value (5.5, "Loans stored under one value"), so the callee's `ext(p, π)` roots for different fields are disjoint. A unique loan moved into the holder leaves no live derived loan in the caller (5.5, "Moving a unique loan"). After a callee that may move loans between the holder's borrowed fields (`stores_borrowed`, 5.6), the caller's weak update (5.3) leaves no stale per-field record (pass 7, B7-1) |
| A callee or a destructor, by naming a global | it cannot reach an admissible owner. L, T and O roots are slots of a live frame or of task state, never `global.addr`, and 5.7 forbids storing a pointer to them in a global. An R owner is one of these in an ancestor frame (V3 by induction). `main` does pass `&G` and `&mut G` (#109), but V3 rejects such an argument for a parameter with `views`, so an R owner is never a global. Summaries (5.6) therefore never contain an effect on it. This RFC adds no global rule for these owners; `main`'s rules (8.3.2) still run and can only reject more |
| `&mut` parameters: the callee changes the collection behind its parameter | in the callee, the action goes through its own parameter (row 2). In the caller, passing `&mut v` is a deep write of `v` at the call, so a view the caller holds across the call conflicts there |
| Method receivers | a receiver is an argument: two-phase for `&mut self` (6.4), shared for `&self`. Generated methods are checked IR (5.6). Their `views(self)` bit comes from their IR (V2), so a view a generated method returns is checked at the call site by V3 and in the caller by V1 |
| Temporaries (RFC-0012 §4.5, #118) | a hidden temporary is an L slot. Its drop-glue call and `storage.dead` at the end of its temporary scope are actions on its paths. So a view that outlives the scope is `borrow_outlives_drop` (`let s = make().as_slice();`: the temporary ends with the statement; fix: bind it first). `let r = &make();` extends the slot to the end of `r`'s block, a `for` iterable's temporary lasts until the end of the loop, and a scrutinee's until the end of its `match`, exactly as #118 lowers them. The check relies on #118's requirement (c): each temporary is dropped once on every path, at its scope's end |
| Early exits: `return`, `?`, `break`, `continue`, a `return` from inside a branch value | lowering emits the drops and `storage.dead` of every scope the edge leaves, and the check runs on the control-flow graph, so a view still used after such an edge conflicts there. A view that leaves the frame is a return or a store, which 5.7 allows only for an R owner whose parameter the signature ties to the result, never for L, T or O. A trap runs no code after it. A lowering test pins the markers on each exit edge (11.10) |
| Async suspension | 8.1: no loan on task state or on the poll frame may be live at a `suspend`, so a view of a T or L owner in an `async fn` never crosses an `await`. R owners occur only in synchronous functions, which have no `suspend`. Cancel drops task state only while the task is suspended, so it never meets a live view |
| Interrupt handlers, threads, other tasks | they see globals and what they were given at start. 5.7 forbids storing a loan in a global, the heap, a task's arguments or a thread send, so none of them holds a pointer into a frame |
| Nested entries (an extern calls back into an export or an event handler) | a re-entered root sees only globals and C-ABI values. It has no route to a frame's locals. A host intrinsic that calls back with its caller's argument (`with_local_frame`) is a forwarding call under V2 and V3 |
| A stack slot reused for another local | not proved by the check; it is a **requirement on backends**. The check assumes that two `stack.alloc` slots never share memory while a pointer to either (or derived from it) may still be used. A backend may give two slots the same memory only if, judged on the IR it receives, no pointer to one is used where the other is live. The erased `storage.dead` markers never reach a backend, so a backend that wants to share slots by scope needs lifetime markers in its IR (14.2 item 1) |
| Raw pointers, `unsafe`, DMA | not covered, as in Rust (5.8) |

What V1–V4 do **not** claim: anything about loans on non-guarded storage, internal pointers, or the stage-1 forms on globals. Those are 5.5 and `main`'s rules (8.3.2).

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

**8.3.2 Globals: `main`'s rules stay in force (ADR-0016).** The drafts before 2026-12-03 had per-parameter records here (held, re-used, stale index). The narrowed draft (2bbd159) replaced them with three coarse rules, G1–G3. Adversarial pass 5 found holes in G2 and G3 (section 17). On the evening of 2026-12-03 Lumina decided (ADR-0016) that this RFC adds **no global rule of its own**. The rules on `main` stay in force, unchanged, and are part of this RFC's soundness argument:

| Rule (`"rule"`) | From | What it rejects |
|---|---|---|
| `global_borrow_call` (rule B), `foreign_call_under_global_borrow`, `global_borrow_escapes` | #109 (RFC-0012 §4.7.3), built on #100's loan rules (#100 named it `global_loan_across_call`) | lending a borrow of a `global var`, including `&G` and `&mut G` arguments, to a function that may name that global. The borrow may be a direct argument, a `let` view, a holder passed by `&` or by value, or a holder literal or call result. "May name" comes from `global_touches`: transitive, every function treated as possibly running any destructor, an unknown non-extern call as touching every global. It also rejects holding such a borrow across a call, a mutating collection method, a scope end or `let _ = x;` whose destructors may name the global, or an `await`; and a view of a global used as an index base, range base or receiver while a later part of the same expression may change it |
| `view_store_escape` | #100 | assigning a stored view field from anything other than a view field of the same holder |
| `value_scope_drop` | #113 | a block, branch or arm whose value holds a view or reference reaching its end while still owning a resource |
| `global_reentrant_drop` | #121 | `clear` or `truncate` on storage inside a `global var` (`G[0].clear()`, through any index or field path or a reference into it) when a destructor reachable from the element type may change that global |
| `move_out_of_global` | #121 (as `global_whole_value`), #109 | moving or copying a whole `global` collection or movable global out as a value: `let w = G;`, `f(G)` by value, `x = G;`, `match G`, branch and block values. Use `mem::take` or `mem::replace` |
| `move_while_borrowed` | #125 | moving a `&mut` loan while a loan derived from it is live (pass 6's stage-1 `h1`) |
| v0 type rules (pass 8, B F3) | `front/lower.rs`, syntax-v0 §3 and §6 | a resource that holds a view cannot be returned; a holder cannot be an element of a `Vec`, `FixedVec`, array or `Option`; a resource's reference fields are only `&[T]`, `&mut [T]` or `&str`; no `Vec<&[T]>` or `Option<&[T]>` local. 5.1's field loans, the weak update (5.3) and 7.4 rely on these limits |
| `&mut` view fields are never assigned or copied | `front/lower.rs` (`is_copy`, `not_assignable`) | assigning or copying a `&mut [T]` view field (`o.m1 = o.m2`; `let t = o.m1;`). A copy is a shared view, also through a block, `if`, `match` or `unsafe` value (`let t = { o.m1 };`; borrow fuzzer seed 90007785, which made two writable copies that way). This keeps a unique view from being held twice. The weak update's intermediate-frame limitation (5.3) relies on it (pass 8, M8-2) |
| `for_body_drop`, `view_holder_drop` | #122 | a `for` body's end, a holder's drop, or a later binding's drop whose destructor may change a global that a live view borrows |

What this means for the IR check:
- These rules run in every migration phase, M1 through M3 and after (section 10). In M2 a program is accepted only if they accept it, whatever the IR check says. Nothing in 7.3 switches them off. The §11 errors that M2 switches off for admissible owners are `storage_ref`, `no_storage_view` and the simple-expression rule, and none of the rules above.
- The IR check keeps its own treatment of globals: the summary row of 7.1 (a loan under `G` that is live after a call or drop whose summary may write `G` is a conflict), E8 (8.3.1) and nested entries (8.3.3). These can only add rejections.
- **V1–V4 do not weaken them.** V1 rejects every view loan whose owner is rooted at a global, a global `Vec` or `Map` included (#109). V3 accepts an argument only if it is an admissible owner, so it never accepts a global. `main` passes `&G` and `&mut G` (#109), but never to a parameter with `views`. The table of 7.4 needs no global rule for admissible owners. For the stage-1 forms on globals that remain (views of plain-data fixed collections, method calls on a global collection or on a collection inside it, element access), the soundness argument is these rules, as reviewed in #100, #109, #121, #122 and #125. The rule ids are `main`'s as of `18e169a`.
- Replacing any of them with an IR rule needs its own RFC amendment, its own adversarial passes and an ADR (14.2 item 8).

The two stage-1 holes that review found (pass 3 finding 1, `put2`; pass 4 finding 1, a slice parameter's stale length) were fixed on `main` by #100 (`view_store_escape`; `global_borrow_call`, with the reviewers' `put_s1`, `put_mv`, `slen1` and `slen2`).

**8.3.3 Nested entries.** An extern call may re-enter the program: a JS listener fired by `focus()` or `dispatchEvent`, a JNI up-call through `CallVoidMethod`.
- **Default: may re-enter.** An extern with no mark is treated as possibly calling any root the host can call: every `#[export]` function, every `handler(event)`, and every address-taken function whose pointer may reach foreign code (ADR-0022's routes, `check::foreign_route`: handed to an extern, in an export's signature, stored to memory, `inttoptr` memory, or any address-taken function of a C library; #161). Its summary is the union of the summaries of those roots. This follows the default-deny rule (4.2).
- **Interrupt handlers are not such roots.** Hardware entry is E8's business (8.3.1), and vector-table entries do not count as address-taken functions for `call_indirect`. So a program whose only roots are `entry` and interrupt handlers (embedded firmware calling a C HAL) has externs with empty summaries, with no mark needed.
- **`#[no_reentry]` on an extern.** The extern declares that it never calls back into the program (`ANativeWindow_lock`, `ASensorEventQueue_getEvents`, a DOM getter). Its summary is then empty for Onuri memory. The mark is a trusted claim about the host, like an extern's signature. The Web shim generator and the Android stub libraries set it for the calls they know cannot re-enter. A wrong mark is an `unsafe`-level bug in the declaration, and the dynamic loan tracker (11.4) checks it in tests: a host callback during a `no_reentry` extern is a test failure.
- **The `Map` seed read** (ADR-0030). `@rand_seed() -> u64` called by a `Map`'s generated functions re-enters nothing, in a C library too: its summary is empty. A `cg-a64` shared library reads the seed with the runtime's own `getrandom` routine and imports no `rand_seed`, so no host can call back from it; only a C library built some other way, whose host gives it `rand_seed`, relies on the host contract of syntax-v0 §3. A call of `rand_seed` the source wrote keeps the default, and its declaration must be `() -> u64`.
- **RFC-0012's entry guard** is a separate run-time mechanism (a flag and a trap, `reentrant_entry`). This RFC does not depend on it. If RFC-0012 adopts the guard, it is a run-time cost of RFC-0012, outside R5. With the guard in place, a guarded root's effects may be left out of the summaries above; without it, the default stands. The guard set must then be computed from this RFC's loans, including loans held through a parameter, with each re-entering extern treated as writing every global its possible roots write. A guard set from named borrows only would miss `f(&mut G)` with an import inside `f`.
- The diagnostic names the path: "`dom_focus` may call back into `on_event`, which writes `BLOCKS`."

**8.3.4 Atomics and `Ring`.** Atomic actions conflict only with unique loans. `Ring` uses only atomics. A shared view of an `Atomic` global is allowed outside `critical`, as Rust allows `&AtomicU32`.

### 8.4 Embedded

The check adds no instruction (R5). Markers are erased. `cg-thumb` sees the same IR as before. The stack bound (E3) does not change. Views into `FixedVec` of plain data stay as they are. Views into `FixedVec` of resources (removed by RFC-0007 §11 to close `g1`) come back only for local and parameter `FixedVec`s (7.3). A `global` `FixedVec` of resources keeps §11's rule: `g1` is rejected by V1 before any call is examined.

### 8.5 GPU

Kernels are checked like any function. The check is compile-time only (G1). `gpu.shared_alloc` is a root, and `gpu.barrier` is not an action. Loans keep the address space of their pointer type; the check never converts it (G2). Paths in different address spaces never overlap.
- **Launch sites.** A kernel launch from host code is a call, so the argument-overlap rule (5.5) applies there: `k(&x, &mut x)` is rejected. This is the one guarantee across invocations that this RFC gives.
- **Asynchronous launches and transfers.** IR v0 has no launch or transfer instruction; the interpreter's host launches synchronously. When an asynchronous launch or host-device copy is added, it must return a handle tied (5.6) to its view arguments, and the matching sync must consume that handle. The views then stay borrowed until the sync, so `v.push(x)` before it is rejected. That rule is a condition on the future launch API, and its generated-corpus case comes with it.
- **No aliasing facts for backends.** Backends may not derive `noalias`, read-only or non-coherent loads from kernel `&` or `&mut` parameters until ADR-0003's kernel-aliasing condition is decided (14.2, item 1). Outside kernels, a backend may not treat a `&T` parameter as read-only either, until a later RFC states when that holds (pass 4, note 6).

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
| `view_owner_not_local` | V1 (7.3): a view into the growable storage of a global, of a collection reached through a reference, or of a nested collection | index it (`v[i]`, `for i in 0..v.len()`), copy the value out, or move the collection into a local first and back afterwards; names the owner's shape ("`G` is a `global`", "`self.v` is reached through `self: &mut S`") |
| `view_param_alias` | V3 (7.3): an argument to a parameter whose function forms a view of it is not a local or parameter collection | pass a local collection, or change the callee to take a slice formed by its caller; names the callee's view and the argument's shape |
| `global_borrow_call`, `foreign_call_under_global_borrow`, `global_borrow_escapes`, `view_store_escape`, `value_scope_drop`, `global_reentrant_drop`, `move_out_of_global`, `move_while_borrowed`, `for_body_drop`, `view_holder_drop` | `main`'s rules (8.3.2), unchanged | as on `main` |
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
| **M2. Both** | accept only if both accept. The RFC-0007 §11 errors (`storage_ref`, `no_storage_view`, the simple-expression rule for places in collection storage) are switched off **per loan, not per program** (pass 6, finding M2). The gate works **in place**, because `main`'s frontend stops at its first error (pass 7, M7-2). Where the old checker would raise a §11 error at a place expression (`no_storage_view`; `storage_ref`, from `ref_place`; `storage_order`, the simple-expression rule; pass 8, M8-4), it first applies a **syntactic owner-form test** to the place's base (pass 8, B F10). The base is admissible only if it is one of these: a local binding, a hidden temporary or a by-value parameter, followed by field accesses only (L, T, O); or a `&C` or `&mut C` parameter itself (R). The test also asks the side table that the expression is one view loan, which V1 then checks. If so, it skips that one error and continues, and the new checker decides that loan alone. Every other check of the old checker runs as before, including §11 errors on other loans of the same program. An expression that cannot be mapped to one loan keeps its error (default deny, 4.2). For every other owner the §11 errors stay, and V1 gives the same verdict. `main`'s rules of 8.3.2 apply in every phase. Views return here, for local and parameter collections only | criterion 3c: R2 met; the fuzz and parser exit of 11.7; then two adversarial reviews in a row with no new accepted use after free |
| **M3. New only** | the new checker | none; the old code is deleted |

**Disagreements in M1 and M2:**
- *Old accepts, new rejects.* Either the new checker is too strict (a bug to fix before M3, ADR-0007 principle 3), or the program is unsafe. To count as unsafe, a run must show it: an interpreter memory error, a dynamic loan error (11.4), or a native divergence. Such a program is recorded in the ADR as a stage-1 hole, with its reproducer. This is the only way R4 allows a newly rejected program.
- *Old rejects, new accepts* (outside §11). The program stays rejected until M3. Each such program is listed with a reason. Most are expected to be precision gains: field-disjoint borrows, liveness per instruction (syntax-v0 §6 notes `x = *r + 1` on the last use of `r`), arrays indexed by a call that changes them (6.3).

**Disagreement is a test failure.** In M1, a CI test lists the differences on the corpora and fails on a new one. A difference is fixed, or recorded with a reason in `interp/tests/borrowck/disagree.txt`.

**What goes away in M3:** the parts of the syntactic pass that check loans on locals and parameters: `check_borrows*`, `chk_let`, `borrows`, `holder_ty` remnants, `ref_roots`, the `pure` whitelist, the parts of `acc_*` that do not implement the rules below, and the syntactic §11 errors. V1 takes over §11's verdict for owners that are not admissible (7.3), and the candidate C case (5.8) stays.

**What stays in M3:** the move check, and every rule of 8.3.2 with the code that implements it: `global_touches`, the global-change cases #100 added to `acc_expr` and `acc_stmt`, `scope_drops` and `drop_changes`. The rules are the v0 type rules of 8.3.2 (pass 8, B F3), the rule that a `&mut` view field is never assigned or copied (`is_copy`, `not_assignable`; pass 8, M8-2), `global_borrow_call`, `foreign_call_under_global_borrow`, `global_borrow_escapes`, `view_store_escape`, `value_scope_drop`, `global_reentrant_drop`, `move_out_of_global`, `move_while_borrowed`, `for_body_drop` and `view_holder_drop`, together with #118's temporary rules. They are removed only by a later RFC that replaces them, with its own adversarial passes and ADR.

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
- **owner:** `Vec<u32>`, `Vec<P>`, `Vec<Vec<u32>>`, `Map<u32, u32>`, a `global` `FixedVec<Conn, N>`, `FixedString`, an array, a struct field, a task local, and each owner form of 7.3 (L, T, O, R, a #118 temporary) beside each non-admissible shape (a global, `self.v` through `&mut self`, `(*r).v`, `vv[i]`, a `Box`, a join of a local and a global view). Every view of a non-admissible owner is expected rejected, with or without an action;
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

As built (14.6, ADR-0035): in this mode the interpreter runs each source function's marked IR, so a `borrow.*` marker makes the loan and `move` and `storage.dead` are events at run time; every `elem.addr` and `field.addr` makes a loan of its own under the pointer it was computed from, so generated functions are tracked without markers. Each slot remembers the last write and the loan it went through; an access through a loan is a violation when the slot was written, after the loan or one of its parents was made, through a pointer not derived from it. A `move`, a `&mut` or by-value argument of a call and the emptying of a slot count as a write of everything under the pointer (the whole extent of a view and the buffers the value owns), and each of those slots is checked against the pointer's loan before it is recorded as written through it. Reads invalidate nothing (ADR-0029). Every source function runs this way, a task's poll function and a function with an indirect call included; one that could not would be counted by the fuzzer and its clean runs not taken as evidence (14.6 item 8). The tracker is off in every normal run and no back end sees it.

The tracker shares the rules of 5.4 and 5.5, so a mistake in those rules would pass both. The ground truth therefore also has a **physical** part that does not depend on the rules:
- in test mode, every growth of a `Vec` or `Map` reallocates, and the old buffer is freed and poisoned, so any stale pointer into it is a memory error;
- `truncate`, `clear`, `pop` and `remove` poison the slots past the new length;
- the interpreter marks slots uninitialized after a move-out and after a destructor runs;
- the interpreter marks a call's stack objects dead when it returns, so a read through a pointer into a returned frame is a memory error. Today it is not (the third adversarial pass read 7 out of a dead frame), which also weakens the evidence that section 10 asks for.

A generated or fuzzed program counts as safe only if both the tracker and the physical checks pass.

### 11.5 Differential: interpreter against native

Every accepted program of 11.1–11.3 runs on the interpreter and on `cg-x64`. `no_heap` ones also run on `cg-thumb`, and all of them on `cg-a64` and `cg-wasm` (Node.js) once they have an oracle. Accepted kernels run on the interpreter's workgroup simulator, in more than one invocation order where the simulator allows it.

**Global `Vec` and `Map`** (#109, pass 8, B F6). `global_state` (`interp/tests/global_state.rs`), `global_vec_map.onu`, `global_holder_param.onu` and `task_vec.onu` are part of the differential corpus. Every view into a global `Vec` or `Map` stays rejected by V1.

**Same bytes.** From stage 1 to M3, a CI test checks that the IR after erasing markers is byte-identical to the IR without markers, on the whole stage-1 corpus. Stage 4's switch to O2 (6.1) is the one allowed change. The test then compares against IR that is regenerated once at stage 4, with a list of the functions whose order changed. For each listed program, the outputs of the interpreter and every backend must match the outputs before stage 4. Any change in embedded L1 or L2 is recorded, with its cause. For embedded L1 and L2 the `cg-thumb` flash size, RAM size and stack bound are recorded before and after each stage; any change fails the test. Outputs must match (CONSTITUTION 5.3). A use after free that the interpreter misses shows up natively as a wrong value or a crash.

### 11.6 Evaluation order

An `order_*` oracle family pins O1–O5, over local and global collections alike, global `Vec` and `Map` included (#109). Each program prints from every operand with a side effect, for each place form and each call form. The interpreter and native output must match the order the spec states.

**Temporaries through references (#149).** syntax-v0 §6 (*Order*) reads a place written before a temporary that changes it first. #118's pass knew only a place the temporary borrows `&mut` itself, so with `let ra = &mut a;` it made `&mkm(ra)` before reading `a` in `a + peek(&mkm(ra))`: `(a + 10) + (a + 10)` instead of `a + (a + 10)`. The old checker rejects that program, so nothing ran wrong; the IR check accepts the read under `ra`'s unique loan while nothing has written through it (ADR-0023 decision 5), so from M3 it would have run with the wrong value. The pass now tracks, per function, what each binding that may hold a reference, view or holder reaches (`&x…`, `&mut x…`, a view method's receiver, a reborrow, a pattern bound from a borrowed scrutinee, a `for` variable over a view, a reference parameter), scoped like the bindings (a name resolves to its innermost binding, so a reused name does not inherit what an earlier binding reached). A name the temporary changes for certain brings in everything it reaches, and so does every reference, view or holder passed to any call in the temporary (through a function pointer's `&mut` parameter, or a holder moved by value into a writer: review of #160). A possibly changed place is only read first: a whole array is bound early as a copy, and a borrow of it stays in place for the IR check to judge; only a place changed for certain keeps `temporary_order`. A binding that is exactly `&mut x…` of a binding `x` that is no reference changes `x` for certain when it is passed on, as `&mut x…` written in the temporary would (`let ra = &mut a; rd(&a, &mkm(ra))` is `temporary_order`, Rust's E0502; review of #160). `tests/temporaries.rs` (`reads_through_a_reference_before_a_temporary_come_first`) runs these programs with the old checker off and checks §6's values (it printed 22 011 for 12 011 before the change), and checks that the IR check alone rejects the forms where a write or reborrow went through the reference first. Before and after, every `.onu` file and package of the repository (2,233 compiles, the review's programs `att160r_*` included) lowers to the same IR with the old checker on, and with it off only `att118b_n19`, `att118b_n20`, `att160r_b1` and `att160r_b2` change.

### 11.7 Fuzzing

A typed random program generator produces programs with collections, views, holders, calls, globals, `critical` and `await`. It runs locally in batches of 10,000 (CI is human-owned, CONSTITUTION 7.4). Each failure is reduced and added to 11.1's directory as a new regression test.

**Measurable exit for M2.** Besides the adversarial rounds (11.9), M2 ends only when:
- at least 100,000 fuzzed programs and the whole generated corpus show zero tracker violations and zero physical violations among accepted programs;
- server L1's parser, rewritten to parse through views of a `Vec<u8>`, passes its fuzz run with no violation (S1).

### 11.8 Diagnostics

A golden JSON per rule. The fix check of section 9. A test that every borrow error has non-empty `loan`, `conflict`, `use` and `fix` fields.

### 11.9 Adversarial review (R3)

After M2, fresh reviewer agents, each not involved in the design or the code, try to write accepted programs that read or write freed memory. They get the RFC, the code, the corpora and an interpreter and native build. Each accepted use after free found restarts the count. Two reviews in a row with none found meet R3. The ADR-0010 stop line applies: the same class of finding unresolved after 3 fix attempts goes to Lumina.

### 11.10 Scope of the lift (7.3, 7.4, 8.3.2)

Each of these is a file under `interp/tests/borrowck/scope/` with its expected verdict, and the run ones are oracle programs on the interpreter and `cg-x64`.
- **Admissible owners.** For each form L (a binding, a field of a local struct, a #118 temporary in each of its scopes: statement, `let r = &e;` extension, `if`/`while` condition, `&&`/`||` operand, `match` scrutinee, `for` iterable), T, O and R, and each loan form of 11.3: accepted and run without a conflicting action; rejected with each action of 11.3.
- **Non-admissible shapes.** A `global` `FixedVec<Conn, N>` (`as_slice`, `&G[0]`, `get_ref`, `for c in &G`), `self.v` through `&mut self`, `(*r).v`, `vv[i]` of a local `Vec<Vec<u32>>`, the content of a `Box`, and a join of a local view and a global one: each `view_owner_not_local`, with no action needed.
- **V3.** `f(&mut G)`, `f(&mut self.v)` and `f(&mut vv[0])` for an `f` that forms a view of its parameter, directly, through two forwarding wrappers, and through `call_indirect`: `view_param_alias`. `f(&mut v)`, `f(&mut s.v)`, `f(&mut make())`, an `f` called from an `async fn` with a task local, and a chain of three R parameters ending at a local: accepted and run.
- **Exit edges.** A lowering test asserts, for `return`, `?`, `break`, `continue` and a `return` from inside a branch value, that every scope the edge leaves has its drop-glue calls and `storage.dead` markers on that edge. It extends #118's `temp_exits.onu` with collection locals and temporaries that have live views before the exit.
- **`main`'s rules stay.** The `global_loans`, `global_drops` and `scope_drops` suites, #100's `collections.rs` tests and their oracle programs keep their verdicts in M1, M2 and M3, with the IR check on. The pass-5 programs on G2 and G3 (`slen2` with a holder loaded after the write, a slice parameter forwarded after the write, a by-value holder parameter, `f(&mut G)` with `x[0].clear()`) are rejected by `main`'s rules.
- **Form O.** Passing a `global` collection, `*r` and `v[i]` (a resource element) by value is a move-check error, so no by-value parameter's root is a global or an alias. `let w = G;` for a `global` collection is rejected too (`move_out_of_global`, #121 and #109), so no local aliases a global's storage.
- **v0 type rules** (pass 8, B F3). Each is a must-reject test: returning a resource that holds a view; a holder as an element of a `Vec`, `FixedVec`, array or `Option`; a resource field `&T` other than `&[T]`, `&mut [T]` or `&str`; a `Vec<&[T]>` or `Option<&[T]>` local.
- **Pass 8, reviewer B.** `let d = &h.m[0..1]; f(&mut h); d[0]` rejected; `r1.onu` accepted (F4). A by-value plain struct argument beside a shared view of its source accepted (F11).
- **Test mode** (pass 8, B F12). The "old checker off" mode used above exists from stage 2 of section 12, the shadow phase. It is test-only and never reachable from a build.
- **Self-reference and parameter path sets.** `p.s = p.v.as_slice();`, `p.h = Holder { s: &p.a };` and a move of a holder that views `p.v` into `p.h` are `borrow_escapes` (5.7), and `view_store_escape` on `main`; the pass-5 program `p.s = p.v.as_slice(); f(&mut p)` is rejected. `fn f(x: &mut Vec<u32>, h: &Holder)` reading `h.s` after `x.push(1)` is accepted and run when the caller's `h` views another local; the call is rejected when `h` views the collection behind `x` (deep-path overlap, 5.5).
- **Pass 6.** B1: a holder literal with a unique and an overlapping loan; a store into a holder field that overlaps a unique loan already stored there; a unique loan moved into a holder or passed by value while a loan derived from it is live. All are `borrow_conflict`, and the callee-side program that exploited them is rejected at its call. M1: pass 6's `h1` (stage-1 aliasing, fixed on `main` by #125, `move_while_borrowed`) is rejected by both checkers. M3: the `order_*` family (11.6) covers `v[f(x)]` on a `Vec` before and after stage 4.
- **Pass 7.** With the old checker off (a test mode), the IR check alone must reject: both B7-1 forms (`sw(&mut p); let s = p.a;` then growing `y`; and passing `&mut y` beside `&p` after `sw`), the same through a forwarding wrapper `w(o: &mut Pair) { sw(o); }` and through `&mut big.p`, and `H { a: r, c: r }` with a unique `r` (5.5). It must accept and run: `sw` itself as in `a_stored_view_is_assigned_only_from_the_same_holder`; `adv(&mut s)`, whose callee has no `stores_borrowed`; and `let q = r; q[0] = 4; r[0] = 5;` (M7-1). The M2 gate test: a program with one V1-accepted view and one view of a global collection reports the second view's §11 error, not a first-error stop at the first view (M7-2).
- **Pass 8.** `d2.onu` (`dup(o: &mut P2) { o.m1 = o.m2; }` inside an intermediate frame `c`) is rejected, by `main`'s `&mut` view-field rule, in every phase (M8-2). `r1.onu` (`let r = idh(&mut p); sw(r);`), extended to grow `y` after reading `p.a`, is rejected by the IR check alone through the tied result's paths (M8-5). `sw` and a by-value `s.a = s.b` are accepted (M8-1). Moving a value that carries two loans of one holder is not a conflict between those loans (M8-3). The M2 gate test covers `storage_ref` and `storage_order` as well as `no_storage_view` (M8-4).
- **Host callbacks.** If `with_local_frame` is a host intrinsic: a callback that forms a view of its `&mut C` context, called through it with a local `C`, is accepted; with a context that is not an admissible owner, it is `view_param_alias`.
- **Passes 4 and 5.** The reviewers' programs go into `adversarial-r4/` and `adversarial-r5/` with the verdicts of section 17.

## 12. Implementation plan

| Stage | Work | Done when | Sessions (estimate) |
|---|---|---|---|
| 1. Markers and table | Lowering emits the six markers and the side table; erase pass; lexer columns; `borrowck::effects`, the exhaustive table; `oir dump --markers` | every existing test passes with markers emitted and erased; IR after erase is byte-identical to before | 3 |
| 2. Core check, shadow (M1) | paths, loans, origins, liveness, the conflict rule, escapes, argument overlap; diagnostics; corpus hook; disagreement report | the stage-1 corpus is accepted; the round-4 reproducers (with §11 switched off in a test mode) are rejected | 5 |
| 3. Calls and context | summaries, ties, generated methods checked, two-phase loans, globals and E8 (8.3), `suspend` and the `keep_across_await` agreement test, RFC-0011 rules if it has landed | the #71 suite (11.1) has its expected verdicts; the dynamic tracker (11.4) runs | 5 |
| 4. Views back (M2) | lift RFC-0007 §11 for admissible owners only (7.3: L, T, O, R); V1–V4, 5.1's path sets and 5.7's self-reference rule, with `main`'s rules of 8.3.2 unchanged; tied `&v[i]` lowering (5.5); `as_slice`, `as_mut_slice`, `&v[i]`, `&mut v[i]`, `&v[a..b]`, `for x in &v`, `for x in &mut v`, `for e in &m`, `get_ref`, `get_mut`; oracle programs; generated corpus | 11.2, 11.3, 11.5 and 11.6 pass; ADR-0010 3c's first three items met | 4 |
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

### 14.1 Decided (items 1–4 by the coordinator in review, 2026-12-02; items 5 and 6 by Lumina, 2026-12-03)

1. **`get` stays a copy.** `v.get(i)` and `m.get(&k)` keep returning `Option<T>` copies, as in stage 1, so no stage-1 program is rejected (R4). `get_ref` and `get_mut` return `Option<&T>` and `Option<&mut T>` views. When `get`'s result is used as a reference (`*x`, passed to a `&T` parameter, `x.f` on a resource element that cannot be copied), the diagnostic names `get_ref` (or `get_mut`) as the fix. RFC-0007 §11's promise of `get -> Option<&T>` is met by `get_ref`.
2. **The four round-1 assignment programs are safe.** `v[0] = g(&mut v)`, `v[0] += …`, `s.v[0] = g(&mut s.v)` and `s.v[0] = gs(&mut s)` were use after free only under the evaluation order before 27524a7. Under the order stage 1 ships (O4), they are safe. They stay accepted and are kept as run tests (11.1). The deciding ADR records this reading of criterion 3c.
3. **Cross-RFC notes for RFC-0012.** Once this check is implemented, RFC-0012 rule B's entry-guard set comes from this RFC's loans, including loans held through parameters (8.3.3). Generated collection methods do run user code: drop glue, through `clear`, `truncate`, `pop` results dropped, and reassignment. RFC-0012's statement that they call no user function does not hold for those methods; 7.2 and 8.3.2 cover them here.

4. **`&v[i]` as an argument keeps stage 1's copy** for copyable plain-data elements passed to a `&P` parameter, **unless the call's result is tied to that parameter**. Then lowering passes the element pointer with `borrow.shared` and the result is a view (5.5; pass 4 fix 2; ADR-0013 decision 7, which says the same). This was found by the second adversarial pass: making it a view would reject `h(&ps[0], &mut ps)`, which stage 1 accepts (R4). Decided by the RFC author under ADR-0007 principle 6, recorded in the deciding ADR.

5. **Scope narrowed to local and parameter collections** (Lumina, 2026-12-03, ADR-0013 decision 8). After pass 4 crossed the stop line, Lumina accepted the recommendation, option (b) of section 17: RFC-0007 §11 is lifted only for admissible owners (7.3). The per-parameter records of the old 8.3.2 are removed. Pass 4's fixes 2–5 are applied (5.1, 5.5, 5.7).
6. **`main`'s global rules stay; this RFC adds only V1–V4** (Lumina, evening of 2026-12-03, ADR-0016). Pass 5 found holes in the coarse rules G1–G3 that the narrowed draft had added for globals. `global_borrow_call` does G2's job, `view_store_escape` stays, and #113's, #121's and #122's rules stay. All of them are part of the soundness argument (8.3.2). One more adversarial pass (pass 6) runs on this text.

### 14.2 Open

1. **Markers in IR v1?** They are frontend-only here. Keeping them in IR v1 would let a second frontend reuse the check. Letting backends assume no aliasing from them is a separate step: it is not allowed for kernel parameters until ADR-0003's kernel-aliasing condition is decided (8.5). That is an IR decision for later.
2. **Lifetime annotations.** The check uses elision only, as v0 does. Explicit `&'a T` in signatures would refine ties (5.6). It is a separate RFC, and nothing here blocks it.
3. **Task-owned heap across `await`.** A view into a buffer the task owns could survive a suspension, since nothing else can change it. That needs the pointer stored in the task state, which a2 avoids. Network N2 wants it. Deferred.
4. **Constant indices.** `&mut a[0]` and `&a[1]` conflict under `[*]`. Distinguishing constant indices is a small precision gain. Deferred until a program needs it.
5. **`split_at_mut`.** The std way to get two disjoint unique views. Proposed for stage 4 as a generated method with an exact tie.
6. **Handlers of different priority.** On Cortex-M a higher-priority handler can preempt a lower one, and both may share a global. IR v0's E8 rule distinguishes only main and interrupt context. This belongs to the E8 rule, not to this RFC.
7. **Compile time.** If the check takes longer than the rest of the frontend on any measured program (13), the design of liveness is revisited (for example, coarser liveness for functions with no loan on growable storage). *Stage 2 measured the trigger (14.4 item 12); the redesign of 14.4 item 13 brings the check under half of a plain compile on the Thumb-2 encoder and the corpus, with the same verdicts. Liveness was not the cause and is unchanged.*
8. **Widening the scope.** Three shapes stay rejected by V1 that may be safe: a collection nested in a local's storage (`vv[i].as_slice()`, whose owner is reached only through the local's owning pointers), a collection field of a reference parameter (`self.v` of `&mut self`, which the Thumb-2 encoder's methods would want), and views into a global's guarded storage. Each needs its own RFC amendment, its own adversarial passes and an ADR. The first two need only an extension of V1–V3's induction; the third brings back the interprocedural problem that the narrowing removed.

### 14.3 Stage 1 as implemented (agent, ADR-0007)

Stage 1 of section 12 (markers and table) left these points open. The implementing agent decided them under ADR-0007 principle 6; each can be changed by a later stage PR.

1. **Stage 1 runs no check.** Section 12 puts paths, loans, liveness, the conflict rule, the disagreement report and the test mode with the old checker off in stage 2 (M1), and 11.10 says the test mode exists from stage 2. So stage 1 produces no verdict: the old checker decides alone, nothing can disagree, and `interp/tests/borrowck/disagree.txt` exists with its format and no entries. The review probes of 11.10 (`d2`, `r1` and `r1` extended, both B7-1 forms, the wrapper and `&mut big.p` forms, `H { a: r, c: r }`, `sw`, `adv`, `let q = r; …`) are in `interp/tests/borrowck/probes/` with `main`'s verdict, checked now, and the IR check's expected verdict, for stage 2 to check.
2. **The marker encoding.** Inside the frontend a marker is an instruction that calls a reserved name, `@#<marker>.<site>`; no source or IR name holds `#`. A `borrow.*` marker defines `%bk.<site>`, which lowering uses in place of the pointer it borrows. Its counter is separate from lowering's, so erasing the markers and renaming `%bk.<site>` back gives the IR lowered without markers, name for name. `check::verify` rejects a call to a name that starts with `@#`, so a marker left in the IR fails closed. `ir::Op` and every backend are unchanged.
3. **Byte-identical, checked three ways.** A test compiles every `.onu` file of the repository, as a program and as a C library, and every package directory, with and without markers, and compares the `ir::Module` values (stronger than text) and the errors. Inside lowering, the markers check (`ONURI_MARKERS_CHECK=1` for a process, `borrowck::with_markers_check` for a thread) makes every compile also lower without markers and assert the same. One test always runs it on the `interp/tests/data` corpora and the x86-64 oracle programs, so CI exercises it, and `cargo test --workspace` with the variable set runs it on every source string the tests compile. The adversarial corpus of #134 (1,220 programs) was also run with it on, with no difference and no change of verdict. The repository sweep also checks the scopes (11.10, "Exit edges"). For every slot lowering gives a scope (each binding, each temporary, each by-value parameter), every `stack.alloc` slot a `borrow.*` marker borrows from, and every slot with a `storage.dead`, no path from a use of the slot reaches a `ret` without its `storage.dead`. A `ret` after a `suspend` is the exception: it keeps the task's locals. A negative test removes the `storage.dead`s of each local in turn and shows the check reports it.
4. **Where the check sees an `async fn`.** The marked poll function is kept after the state machine is built and before `keep_across_await`'s rewrite. That rewrite only recomputes addresses of `rodata` and reloads plain integers spilled to the state, which carry no loan on Onuri memory, and the straight-through edge from each `suspend` to its resume block (5.3) stands for it. Each `suspend`'s side-table entry names its resume block.
5. **Candidate A only.** Markers are emitted only under candidate A; candidates B and C (no references; class objects are out of scope, 5.8) lower exactly as before.
6. **Which sites are marked.**
   - `borrow.*` (each with its role):
     - `&p`/`&mut p` bound with `let` (`let`);
     - `&p`/`&mut p` written as a call argument (`argument`; two-phase for a `&mut` parameter, O5);
     - `match &x`, `match &mut x` and `if let … = &x` (`temporary`, for the whole match);
     - a view where `view` forms it, at its base (O3: `&a[i..j]`, `as_slice`, `as_mut_slice`, `as_str`, `&a`, a text or byte literal; the role is `let`, `argument`, `holder`, `loop` or `temporary` from the context);
     - the receiver of every std collection method (`receiver`; two-phase for a method that changes it, shared otherwise). `Ring` methods, which are atomics only, are not marked.

     A reference parameter passed on without `&` gets no marker: its kind is inferred (5.2).
   - `move`: a resource passed by value (a temporary moved into a by-value parameter included), `let w = v;`, a move into a place (struct field, `return`), a `match` on a resource by value, and the operand of `?`.
   - `storage.dead`, always on a root slot, never on a derived pointer:
     - A scope ends every root slot bound in it, shadowed bindings, `let _ = …` of a resource and copied `match` payloads included. A per-scope list is kept beside `scope_res`.
     - A statement ends its temporaries: every slot it made and bound to no name, such as a byte literal, a by-value scrutinee, a `?` operand or an argument's copy. A `let`'s temporaries last to the end of its scope instead, as #118 extends them.
     - An exit edge (`return`, `?`, `break`, `continue`) ends the scopes and the temporaries it leaves, after the drop glue.
     - The entry records the line the scope or statement ends on: the statement's own line, a block's or body's last statement's line.
     - **What counts as a root** (review of #135, B1). A root is a `stack.alloc` slot that lowering made, or a by-value parameter of a resource type that the caller moved. A reference parameter (`&T`, `&mut T`, a slice) is the caller's object and never gets `storage.dead`. Neither does a copyable struct passed by value, because lowering may pass the caller's own slot (B F11), nor the destructor's own parameter, which is the caller's slot being destroyed.
     - **Async exception.** In an `async fn`'s poll function, a local is a field of the task state (`field.addr %task.st, k`), not a `stack.alloc` slot, so its `storage.dead` names that field address. The `ret` on the `Pending` edge that follows a `suspend` keeps the task's locals and ends none of them.
     - **One capture per function.** Only the program's own lowering is captured. Side lowerings run with `without_capture`: a package's per-module checks, and the lowering that folds a `const`. A second capture of the same name panics, so any new side path fails in tests.
     - A test checks two things on every accepted program of the repository sweep. Every `storage.dead` names such a root. And no path uses the slot, or a pointer derived from it, after its `storage.dead` until a store, copy or result-slot call writes it again.
   - `suspend`: on the edge where the poll returns `Pending`.
   - Side-table text is the source sliced by the tokens' byte offsets (`Expr::text`); an expression the frontend made is rendered instead.
7. **Call entries.** A call lowered from source (functions and externs) carries the callee's source name and one kind per IR argument: `shared`, `unique`, `owned`, `copy` (a copyable struct passed by value), `value`, or `out` (a result slot). A call to a generated collection method carries an entry too: the receiver's kind as its marker gives it, `out` for result slots, `owned` for an element moved in, `copy` for a map key, and `value` for indices. So a read-only call such as `v.get(i)` is not a deep write of `v`. Drop glue and the text library have no entry, so their arguments count as deep writes by default (4.2). The table maps `out` to `OutSlot`, the strong update of the destination's origin with the out-slot escape check (5.3, 5.6, 5.7). It maps a `borrow.*` marker to `Borrow { kind, ptr }`, so stage 2 reports a conflict at the borrow site.
8. **The action table** is two exhaustive matches over `ir::Op`: `borrowck::def` (what a result is: a root, a derived pointer, a loaded value, a raw pointer, a call result, a loan) and `borrowck::effects` (the actions of 5.4), with `term_effects` for terminators. When `fnptr.null`, `fnptr.is_null` and `call_indirect` arrived on `main` (#139), the matches refused to compile until each had a row. `call_indirect` is a call whose summary is the union over the address-taken functions whose pointer type converts to the fnptr's type. For a plain fnptr type (neither `cap(no_heap)` nor `cap(ui_thread)`), it also takes the summary of a foreign or unknown extern (8.3.3), because such a pointer may hold a foreign address (`IndirectSummary`, 5.4). The effect carries the fnptr operand so that stage 2 reads its type. A function pointer is a code address, so it carries no loan.
9. **Columns** are byte columns, 1-based, on each token (`lex::Token::col`). The token dump that the compiler litmus reproduces is unchanged.
10. **Compile time** (13). Over the 4,142 compiles of the repository sweep (2,060 files and 22 packages, the adversarial corpus of #134 included), lowering with markers, capture and erase took 5.78 s against 5.46 s without (debug test build, on a loaded machine; earlier, smaller sweeps measured 2.95 s against 2.84 s and 3.76 s against 3.81 s). The marker work costs about 5% of lowering at most, close to noise. The check itself is measured from stage 2, as 13 says.
11. **Standalone use.** `borrowck::compile_marked` (and `with_marked` around any compile) returns the final module and each source function's marked IR and side table, and `oir dump --markers` prints them, so a tool such as a borrow-check fuzzer can run the analysis without `oir`.

### 14.4 Stage 2 as implemented (agent, ADR-0007; ADR-0023)

Stage 2 of section 12 is migration step M1 of section 10: the IR check runs in shadow mode beside the old checker and changes no verdict. These points were left to it. Items 3, 6, 7, 8 and 9 change what the check accepts once it decides (M2, M3), so they are recorded in ADR-0023 with how to revert each; the rest are decided here under ADR-0007 principle 6.

1. **Where it runs.** `front::loans` implements section 5 on the marked IR of stage 1: paths, loans with parents and inferred kinds, origins with strong and weak updates, liveness of values and of stored locations, the conflict rule, argument overlap, the move rule, the loans stored under one value, the escape and return rules, two-phase loans, summaries (globals by name, `stores_borrowed`, ties) to a whole-program fixpoint, `IndirectSummary` and the `suspend` rule with the straight-through edges. `borrowck::shadow` compiles a program with both checkers; `oir borrowck FILE [--dump]` prints both verdicts (and the marked IR and summaries); `oir-fuzz-borrow shadow PATH…` and `fuzz --shadow` run the comparison with the debug checks as ground truth. It does not run inside every compile: in M1 its verdict is never acted on, so the corpus test and the fuzzer are where it "runs on every program and logs where they differ" (section 10).
2. **The test mode with the old checker off** (11.10, B F12) is `borrowck::test_only_without_old_checker`. It switches off:
   - the whole syntactic loan pass, `check_borrows` and everything it reaches (`chk_let`, `borrows`, `acc_*` as it calls them). That includes the parts of `main`'s 8.3.2 rules that `check_borrows_in` applies to `let`-bound views and holders: `global_borrow_call` and `foreign_call_under_global_borrow` for a held view, `global_borrow_escapes`, the frontend's `a2_borrow_across_await` for a held view, `view_holder_drop` for a holder bound in the block, and `move_while_borrowed`;
   - the loan checks lowering makes on the way: argument overlap at a call and at a method receiver, an index or range bound that changes its base, a `for` body that changes what the loop borrows, the source of a returned reference, and `view_store_escape` (all of it);
   - for locals and globals alike.

   Still on: the v0 type rules (including `not_assignable` and the holder-placement rules), RFC-0007 §11's errors, rule B where call lowering applies it to an argument (`global_borrow_call`, `foreign_call_under_global_borrow`), `value_scope_drop`, #118's temporary rules, `global_reentrant_drop`, `move_out_of_global`, `for_body_drop`, the `a2` check of `keep_across_await`, and the capability and IR verifier checks. A program those reject has no IR to check. The mode is test-only in effect: nothing that compiles or runs a program calls it. `oir borrowck` and `oir-fuzz-borrow shadow` do call it, to print the IR check's verdict beside the frontend's; they produce no module.
3. **Ties come from the callee's IR** (ADR-0023 decision 1). A call result is tied to the parameters whose loans may reach the callee's result or a result slot in the callee's IR, to a fixpoint, instead of to every reference parameter by elision (5.6). The callee is checked against its signature (5.7), so this only narrows a result's origin to what the callee can return; generated methods get exact ties this way with no table. A callee whose summary is not known ties every pointer argument.
4. **Default deny where lowering marks nothing.** A pointer joined at a block parameter (an `if`, `match` or block value of a reference) is a loan of its own, with the joined loans as parents (found by `value_scope_loans/c04.onu`, which the IR check first accepted). A task's poll function computes the address of its state in its first block on every poll; those pointers are the task-state root (5.1), not loans live across `suspend`. Owning pointers are known by layout: a `Vec`'s buffer, a `Map`'s index table and a class object; moving one carries no loan (5.1).
5. **Reborrow and use markers.** syntax-v0 §6 makes `let q = r;` of a `&mut` reference or view name a reborrow, and stage 1 marked nothing there, so `q` and `r` were one SSA value and one loan (`reborrow_used_after_parent.onu` was accepted by the IR check). Lowering now emits `borrow.unique` (role `let`) for that binding and (role `holder`) for a `&mut` view name stored in a holder field. A shared scalar reference (`let r = &a[0];`, `let r = f(&mut a);` with a `&u32` result) is read once at its binding (`bind_ref_ptr`), so its pointer had no use after it and its loan ended there: `var a = [1u32, 2]; let r = &a[0]; a[0] = 7; output(*r);` printed 1, against syntax-v0 §6 (review of #150, B2). Lowering now emits a `borrow.shared` marker on the reference's pointer at each use of the binding, so the loan lives to the reference's last use and the IR check rejects these. The markers are erased like any other, so the IR after erasing is unchanged (the stage-1 sweep checks it).
6. **The loans stored under one value** (5.5; ADR-0023 decision 2). Each stored value acts as an argument of its field's type: unique for a `&mut` view field, shared for a `&` one, the loan's own kind elsewhere. A stored value is represented by its canonical loans: a copy of a stored loan stands for that loan, and an internal pointer stands for the loan it was derived from. Derivation never excuses an overlap ("Derivation never excuses that", as for arguments). This rejects `H { a: a, b: id(a) }` with a unique `a` (adversarial `p6_q_A5.onu`, a stale read under the debug checks), which the first version let through.
7. **The move rule moves canonical loans** (5.5, E0505; ADR-0023 decision 3). The unique loans a stored or moved value carries are its canonical loans (item 6), walking up internal pointers to the marker, parameter or result they came from. Parents that the value only reborrowed are not moved: storing `&r[0..1]` (a shared reborrow of a unique `r`) beside a live `&r[2..3]` is accepted, as in Rust.
8. **Runtime imports and rule B on the IR** (ADR-0023 decision 4). An extern that RFC-0012 §4.7.3 calls a runtime import (`input`, `output`, `net_*`, …, with its exact signature) has an empty summary outside a C library, as the frontend's rule B assumes. So, in any module, does the seed read of a `Map`'s generated functions (`@rand_seed() -> u64` called by `@Map<…>`), which the frontend never counts as foreign-reaching and never guards (ADR-0030; the host contract of syntax-v0 §3 covers a C library's `rand_seed`). Every other extern takes the union of the exports' summaries (8.3.3). RFC-0012's entry guard is not modelled. At a call, an argument whose deep paths reach a global that the callee may change by name, or read by name (directly or through a re-entered export) under a unique argument, is a conflict: rule B seen on the IR. A unique argument counts as unique here even when the callee never writes through it (review of #150, B1: `fn rdg(p: &mut [u32]) -> u32 { return G[0] + p[1]; }` called with `&mut G[0..4]`). It skips a whole global passed as the receiver of a generated collection method, whose `clear` and `truncate` hold nothing across a destructor (7.2, rule 2). These only add rejections; rule B itself stays (8.3.2).
9. **Kinds and activation** (ADR-0023 decision 5). An unmarked loan is unique when a write, a free, a unique argument, a result slot or a move goes through it or a pointer derived from it, except through a two-phase loan: such parents stay shared (6.4). A copy of a stored loan (a borrowed-field load) makes no parent unique. Every unique loan is reserved, as a two-phase one is, until the first write-like use through it, and a loan kept live only by a shared reborrow of it counts as shared for reads. A call with no side-table entry (drop glue, the text library) is a deep write of an argument only when the callee's summary may write through that parameter (5.6); the first version made `text.range_ok`'s arguments unique.
10. **Not in stage 2.** Length loans (5.9), E8 at `critical.exit` (8.3.1), V1–V4 (7.3, stage 4), errors inside generated functions (their summaries are used; stage 3 checks them), the four-part diagnostics of 9 (the message names the loan, its line and paths, the conflicting action and the instruction), the `keep_across_await` agreement test, and `#[no_reentry]` (no extern has it yet).
11. **Results.** Over 2,075 programs of the corpora (the stage-1 corpus of 11.2: every `.onu` file and package under `interp/tests`, `cg-x64/tests`, `litmus`, `pilot`, `bench/results` and `selfhost`; the adversarial corpus, the borrow fuzzer's reproducers, the 11.10 probes and the stage-2 attack list): 725 both accept, 476 both reject, 842 are rejected by a rule that runs before there is IR to check (a v0 type rule, RFC-0007 §11 or a rule of 8.3.2 that stays), 31 the old checker rejects and the IR check accepts, and 1 the old checker accepts and the IR check rejects (`a41_read_under_written_mut_view.onu`, from fuzz seed 9130325: a read of `G` under a written `&mut` view of it that is used later; memory safe; accepted since ADR-0029, item 14). Each program the old checker rejects and the IR check accepts is listed in `interp/tests/borrowck/disagree.txt` with its reason and ran clean under the debug checks with the old checker off; `interp/tests/borrowck_shadow.rs` fails on any new difference. Fuzzing with `oir-fuzz-borrow fuzz --shadow` (3 threads, 450 s each): 40,232 programs (7,626 accepted) and, as C libraries, 38,684 programs (6,735 accepted). No hole in either checker. Of the 2,976 programs the old checker rejects and the IR check accepts, none faulted under the debug checks with the old checker off. One program the old checker accepts was rejected by the IR check: a `&mut G` argument to a callee that never writes through it, while a re-entered export reads `G`. The IR check keeps rejecting it (item 8; the review of #150 decided against exempting such an argument). A confirmation run (200 s each): 19,308 and 18,724 programs (as C libraries), no hole of either checker. After the review fixes of #150 (420 s each): 40,822 programs (7,554 accepted) and 39,771 as C libraries (7,053 accepted); no hole of either checker; 1,547 and 1,489 programs the old checker rejects and the IR check accepts, all clean with the old checker off; one C-library program the old checker accepts and the IR check rejects (seed 30009323: `f0(&mut G)` whose `Map::insert` reads the seed through the host import `@rand_seed`, which then had the foreign summary and so could re-enter an export that truncates `G`; the old checker never counts that call as foreign-reaching. Accepted since ADR-0030, item 8).
12. **Compile time** (13). Release build, the whole shadow run (compile with markers, summaries, check) against a plain compile: the Thumb-2 encoder package (`selfhost/thumb2`) 0.57 s against 0.06 s, the compiler litmus lexer 0.05 s against 0.01 s, embedded L1 and L2, server L1 and Android L1 under 0.01 s each. The check takes longer than the rest of the frontend on the two largest programs, which is open question 7's trigger (14.2): liveness is per instruction with dense bit sets, and summaries iterate over the whole program: each round of the summary fixpoint (at most 256 rounds, then the check fails closed) analyses every function again, so its cost is rounds × the whole program, on top of the per-function check. It is not a gate in M1, where the check runs only in tests and the fuzzer; the liveness design is to be revisited before M2 makes the check run on every compile. Item 13 does that.
13. **Compile time for M2** (open question 7). Profiling showed three costs, none of them liveness: building each function's value types copied the whole type map once per instruction (quadratic in the function's size); the summary fixpoint analysed every function again each round; and each function was analysed twice more for its errors. Now:
    - **Summaries bottom-up.** The call graph's strongly connected components are visited callees first (Tarjan). A function's dependencies are its direct callees, every export when it calls an extern that may re-enter one (the foreign summary, 8.3.3), and the address-taken functions and every export at a `call_indirect` (`IndirectSummary`). A function outside a cycle is analysed once; the functions of a cycle are analysed again until none of their summaries grows (at most 256 rounds, then the check fails closed, as before).
    - **One dataflow per function.** Outside a cycle every summary a function reads is final when it is analysed, so the forward dataflow that gives its summary also gives its errors: summary mode and check mode differ only in what they add to the summary and in the checks, which need the live sets and run after the dataflow. A function of a cycle is checked once more after its component converges.
    - **Constant factors.** Types are built against the map instead of a copy of it; per-function maps use a fast hash and borrowed names; each instruction's actions, the type and loan of its result and the block of each label are looked up once; a value's paths and origin are shared instead of copied at each read; the instruction text for a message is printed only when an error is reported; the live sets per instruction are kept in one buffer; and the memory a load reads is listed only in the pass that computes liveness.

    **Same verdicts.** The first version's pipeline is kept as `loans::reference_check` (rounds over the whole program, then a fresh analysis per function). `borrowck_shadow.rs` compares the two on every program of the corpora that has IR to check: the same errors, message for message, and the same summaries, except that the first version could keep a stale read. In an early round a call of a callee whose `writes_through` was not known yet was a deep read, so the caller's summary read the global it passed; once the callee's summary was known the call was a deep write, and the union over rounds kept both. Bottom-up, the callee's summary is final first, so only the write is recorded. A write of a global conflicts wherever a read of it does (5.5), so on the corpora no verdict or error changes. Where the first version gave up (more than 256 rounds: a 300-function cycle, `att159r_cycle_fwd_bad`), it failed closed with `internal_no_fixpoint`; the bottom-up order and the worklist below reach the fixpoint there, so such a program now gets its real verdict (a precision gain; `att159r_*` and `borrowck_shadow.rs::long_chains_and_cycles_reach_their_fixpoint`). **Order inside a cycle** (review of #159): a component's members start in the order Tarjan's stack pops them (callees first), then a worklist analyses a member again only when a summary it reads grew. The number of analyses is bounded by the component's lattice height (each growth adds a global read or written, or a parameter in `ties`, `stores_borrowed` or `writes_through`) instead of a flat 256 rounds; past that bound the check still fails closed. `oir-fuzz-borrow fuzz --shadow --reference` makes the same comparison on generated programs. Before and after this change, every program of the corpora (2,076: the stage-1 corpus, `tests/adversarial`, the borrow fuzzer's reproducers, the 11.10 probes and the stage-2 attack list) and 5,000 generated programs (3,000 plain, 2,000 with `--c-library`) gave the same frontend verdict, IR-check errors (JSON, in order) and verdict of the frontend with its loan pass off: no difference. The summaries differed only on 24 corpus programs, all by such a stale read.

    **Numbers** (release build, one pinned CPU (`taskset -c 3`), the best of 10 runs per program, three runs; "plain" is `compile_dir`/`compile_with` without markers; "M2" is what every compile pays once the check runs on it: the compile with markers plus the check):

    | Program | Plain | M2 | Ratio | Before (shadow) |
    |---|---|---|---|---|
    | Thumb-2 encoder (`selfhost/thumb2`) | 45.3–45.9 ms | 66.9–67.1 ms | 1.46–1.48 | 570 ms (12.9×) |
    | compiler litmus lexer | 5.8–6.2 ms | 12.3–13.0 ms | 2.0–2.1 | 49 ms (8.1×) |
    | the corpora (2,076 programs, summed) | 1,410–1,424 ms | 1,954–1,975 ms | 1.39 | 10,545 ms (7.4×) |

    As processes (`oir check` against `oir borrowck` on the encoder, median of 30): 65.4 ms against 73.3 ms (1.12×; before, 0.06 s against 0.56 s). The lexer, one file whose functions are large, is the one measured program above 1.5×; it is not a gate. Shadow mode over the corpora takes 3.2 s (2.3× plain) because for the 1,349 programs the old checker rejects it compiles twice (with the old checker, then without it); M2 never does that. What remains is spread over the per-function dataflow (forward about 30%, the checks with liveness about 35%, building the function's types and loans about 20%); the next step, if needed, is to number values once per function instead of hashing their names.

14. **R4 before M3** (ADR-0029). The one program of the corpora that the old checker accepted and the IR check rejected, `a41`, and the borrow fuzzer's class of it ("forming the loan … reads it": a read of `G` while a written `&mut` view of `G` is live) are memory safe: a read never invalidates a loan, and a pointer it keeps is a loan that the unique loan's next write conflicts with. The read row of 5.5 is now "allowed" for unique loans too; writes, atomics, the arguments of one call, rule B across a call and every rule of 8.3.2 are unchanged. The attack list `a42`–`a52` pins the boundary (accepted: a read between two writes of the view, on a global and on a local, and a length read under `&mut G`; rejected: a view formed by the read and in use across a write, a unique argument, `clear`, a call that changes `G` by name, or a holder, and both views as arguments of one call).

### 14.5 Stage 3 as implemented (agent, ADR-0007; ADR-0032)

Stage 3 of section 12 ("Calls and context") is still migration step M1: the IR check runs in shadow mode and changes no verdict. Stage 2 had already done the summaries, the ties, two-phase loans, the globals of a callee's summary and the `suspend` rule (14.4 item 1). ADR-0032 records the readings below with how to revert each.

1. **Pre-conditions.** Before the stage, on `main` at 1f0e5b6: no program of the corpora that the old checker accepts and the IR check rejects; `oir-fuzz-borrow fuzz --shadow` on fresh seeds (150 s, 4 threads each) gave 24,235 programs and 20,809 as C libraries with `old_accepts_ir_rejects` 0 and `ir_holes` 0. No R4 item was open.
2. **Generated code is checked** (5.6). `loans::check` runs the conflict rule on every function of the module: the functions lowering generates (collection methods, drop glue, the text library, a task's `start` and `cancel`) as well as those lowered from source. An error there has a `generated` field naming the function and fails closed like any other. The escape and return rules (5.7) are not applied inside generated functions, which have no source signature; their ties come from their IR (14.4 item 3). The first run over the corpora found three shapes (148 errors), all memory safe, all conflicts under 5.5: `swap` kept two element pointers of one buffer across a write through either (5.1: indices are not distinguished); `Map.insert` kept the address of the map's entries across `reserve_total(%m, …)`; and `Map.insert` and `Map.rebuild` passed `Map.place` a pointer to a key inside the map beside the map itself for writing. The generators changed, not the rule (ADR-0032 decision 1): `swap` takes the second address again, `insert` computes the entries' address again after the call, and `place(%m, idx)` reads its key from entry `idx - 1`. `borrowck_shadow.rs` fails on any error in a generated function on any corpus program, and `loans`' unit tests keep the three old shapes as IR that must be rejected.
3. **E8** (8.3.1). At the `critical.exit` that brings the function's depth to 0, a live loan on a global shared with an interrupt handler is `e8_borrow_outlives_critical`, unless its pointer is only ever the pointer of an atomic access (8.3.4). The shared set and the depths are `check::check`'s (`handler_shared_globals`, `critical_depths`). That a loan on such a global is formed only inside `critical` stays `check::check`'s rule. No source program reaches the exit rule today (`critical` is a statement, a view bound in it ends with its block, and `check::check` rejects a shared global's address that escapes a function or a section, issue #110), so it is tested on IR text (`loans::tests`); `tests/adversarial/borrowck_stage3/e8_*` pin the source forms and what rejects each.
4. **The `a2` checks agree** (8.1). In the test mode `borrowck::test_only_collect_lost`, `keep_across_await` records each value it cannot keep instead of rejecting the program. For every poll function in which such a value is a pointer, the IR check, on that function as it was before that pass, must report `a2_borrow_across_await` (`borrowck_stage3.rs`): on every async program of the corpora, and on nine written forms (a view, a `&mut` view and a reference of a task local, a view of a global, a tied call result, in a loop, on one branch). A lost value that is no pointer (a view's length used alone after the `await`) is `keep_across_await`'s rejection alone.
5. **The #71 suite** (11.1). `interp/tests/borrowck/pr71/` holds the 64 distinct programs of #71's rounds that `main` has as tests, each with `main`'s verdict and the IR check's alone (the first line of each file; `borrowck_stage3.rs`). 14 are accepted by both, return their recorded values, and run clean under the debug checks (the four round-1 assignment programs of 14.1 item 2 among them). 18 are rejected by both. 30 are rejected before there is IR, by a rule that stays in every phase: views into a `Vec` do not lower before stage 4, so h1–h13 get their IR verdict then. Two are rejected on `main` and accepted by the IR check: `ctl` (`output(v[h(&mut v)])`) and round 1's `w[g(&mut w)]`, because `main` runs the index before it reads the buffer pointer (6.1, "O2 against main"); they are `order` entries of `disagree.txt`, run clean with the loan pass off, and must be rejected once stage 4 switches lowering to O2 (6.3). Round 3's enumeration stays generated (`collections.rs`) until it becomes 11.3's generator; the 175 files of the later probes are not in the repository.
6. **The dynamic tracker** (11.4). The ground truth is the interpreter's debug checks (`interp::dbg`, #133) and, new, a physical mode: `borrowck::test_only_tight_growth` makes a `Vec` grow to exactly what it needs, so every growth reallocates and frees the old buffer, and a pointer kept across a growth is a use after free even where the normal capacity had room. A program only the IR check accepts counts as safe only if it runs clean in both modes (`oir-fuzz-borrow --shadow`, the entries of `disagree.txt`, the #71 suite). The loan tag on every pointer and the poisoning after a move-out or a destructor came after the stage (issue #175; 14.6).
7. **Not in stage 3** (ADR-0032 decision 7). Length loans (5.9; issue #174): read literally they reject the generator's own `pop` and `truncate`, which lower the length and then move out the slot at the old length (7.2 rule 2), so 5.9 needs a reading for a function's own store to a length it loaded; this blocks M2. `#[no_reentry]` (8.3.3; issue #176): no extern has it. The four-part diagnostics and golden files (9, 11.8; issue #176): with stage 4, when the check's messages become user-visible. RFC-0011's rules (8.2): its typed handles have not landed in the frontend.
8. **A joined view stored in a `&` holder field** (4.3; ADR-0032 decision 6). The fuzzer's shadow mode found, on the final build, one safe program the old checker accepts and the IR check rejected (seed 83001606; `main` rejected it too): a view joined from the branches of an `if`, stored in a `&` field while a `for` loop's shared view of the same `&mut` parameter was live. The joined pointer had no marker, so the store read as a move of the unique parameter loan (5.5). `store_view` now emits `borrow.shared` on the joined view of an `if`, `match` or block stored in a `&` field; a `&mut` field still moves. `tests/adversarial/borrowck_stage3/join_*` pin both sides.
9. **Results.** On the corpora (2,227 programs at the merge of the stage, 8849efd; corrected by 14.6 item 7): both accept 767, both reject 523, not lowered with the loan pass off 896, old rejects and IR accepts 41 (each an entry of `disagree.txt`), old accepts and IR rejects 0, errors in generated functions 0. The agreement test: 76 async programs, 47 lowered, 7 lost pointers, each an `a2` loan. `oir-fuzz-borrow fuzz --shadow --reference` on the final build (150 s, 4 threads each, plus the 3,000 programs from seed 83000000): 11,186 programs and 8,021 as C libraries; `old_accepts_ir_rejects` 0, `ir_holes` 0, `reference_mismatches` 0, with each IR-only acceptance (506, 307 and 113) run clean in both growth modes. Cost of checking generated functions, as a process on the encoder (`oir borrowck selfhost/thumb2`, release, one pinned core, median of 31, on a machine with other load): 75.7 ms before, 77.2 ms after; `oir check`, which does not run the IR check, is unchanged (68.8 and 68.2 ms).

### 14.6 Before stage 4: the dynamic tracker and the follow-ups of #178's review (agent, ADR-0007; ADR-0035)

Still M1: nothing here changes a verdict or a normal run. Issue #175 (the tracker of 11.4) is an entry condition of stage 4; items 2, 3, 4 and 6 of issue #181 ride along.

1. **The tracker** (11.4; ADR-0035). `interp::dbg` now has two layers. The physical checks are those of 14.5 item 6. The loan tracker is new: `oir-fuzz-borrow` runs each source function's marked IR (`borrowck::loan_funcs`, `Machine::enable_loan_tracker`), every pointer value carries a loan tag with its parent, each slot remembers the last write and the tag it went through, and an access through a tag whose slot was since written through a pointer not derived from it is a `dynamic loan violation`. A `move`, a `&mut` or by-value argument and the emptying of a slot write everything under their pointer. Slots are poisoned after `storage.dead`, after a destructor or drop glue returned, and past the stored length when a collection method calls a destructor.
2. **It catches the class.** 17 programs hold a view across the end of its loan while every slot it touches stays allocated and filled. Ten are source programs that both checkers reject, run with the loan pass off (`fuzz-borrow/tests/data/tracker/`): a `FixedVec` slot removed by `remove`, `swap_remove`, `pop` or `clear` and filled again by `push`; a `push` into spare capacity under a `&mut` view; the owner moved to another name and into a callee; a destructor run on a value whose frame is live; a write by name under a shared view; a write through the parent of a reborrow. Seven are a view into a `Vec`, which does not lower from source before stage 4, so the view is an IR edit of an accepted program (the last read goes through the buffer pointer loaded for the first): `remove`, `swap_remove`, `pop`, `truncate` and `clear` then `push`, a `push` in place, and the `Vec` moved. With the physical checks alone each of the 17 runs clean; with the tracker each faults. The same edit with no change between the reads runs clean. On 600 generated programs (seeds 175100000 and up), 171 are rejected by the frontend and lower with the loan pass off; run that way, the physical checks fault on 42 and the tracker on 57.
3. **No false fault.** Every program of the corpora that the frontend accepts gives the same verdict with the tracker as without (722 programs run, 563 to the end and clean, the rest stop at an extern the fuzz host lacks; the two that fault, `a59` and `att109r_r03`, are faults of the physical checks known before). The first version ran 424 of the 425 source functions of the fuzzer's corpora as marked IR; since the review of #182 every source function is (item 8). The whole test suite was run once with the tracker forced on for every `Machine` (`ONURI_TEST_LOAN_TRACKER`, read only by a build with the cargo feature `test-loan-tracker`, item 8): of 1,216 tests 15 fail, none on a program lowered from candidate-A source that the checker's assumptions hold for. Five back-end oracles and `irsmith` fail on hand-written or random IR that is not loan-disciplined (`copy_bytes.oir` copies between two element pointers of one array; 2 of 1,000 random programs); two corpus tests on `att109b_y01` and `att109r_r03`, whose stale view arises only when the test host breaks the documented host contract (`spec/syntax-v0.md`, the runtime imports): for `y01` it re-enters the export `grow` from the runtime import `output`, and for `r03` it enters `ex`, which the program does not export, from `ext_call` inside a destructor; neither is a hole of a checker; three fuzzer tests that run a stale view on purpose and expect the plain interpreter's answer; four candidate-C class tests, whose reference-counted objects are aliased by design and outside this RFC. `oir-fuzz-borrow fuzz --shadow --reference` on the first version's build (item 8 has the run on the corrected tracker), 22,000 programs each from seeds 175100000 and, as C libraries, 175200000: 4,108 and 3,994 accepted programs run with `holes` 0; `old_accepts_ir_rejects` 0, `ir_holes` 0, `reference_mismatches` 0, with each IR-only acceptance (909 and 927) run clean in both growth modes. Four false faults were found and fixed on the way, each a place where the model was wrong, not the program (ADR-0035 decisions 3 and 4): a kill attributed to nobody, an owning pointer stored with an address tag, the re-entered whole-global receiver, and a buffer filled before its address is stored.
4. **Not modelled** (ADR-0035 decision 2): E0505, the reservation of a two-phase loan, `suspend` and E8 have no run-time counterpart. Generated functions have no markers and are followed by their address tags only. (The first version also ran a task's poll function and a function with a `call_indirect` as plain IR; item 8.) The physical list of 11.4 gains the `Map` index table, which moves at every growth in the tight mode. Missing: the wrong-`#[no_reentry]` test (no extern has the mark, issue #176) and the 175 later probe files of #71, which are not in the repository.
5. **`a2` agreement per pointer** (issue #181 item 2). The test of 14.5 item 4 now requires, for each pointer `keep_across_await` loses, that pointer's own loan among those the IR check finds live across a `suspend` (`loans::a2_loans_of`), and has a case with two lost pointers in one function.
6. **E8** (issue #181 item 4). IR tests for the exit rule: a pointer stored to a slot and loaded again after the exit, a write after the exit, an exit inside a loop, and a section entered in the handler. A function whose section depths `check::critical_depths` cannot compute is reported as `internal_critical_depths` instead of being checked with the rule off.
7. **Corpus and numbers** (issue #181 items 3 and 6). `tests/adversarial/borrowck_stage3/join_mut_view_in_two_shared_holders_ok.onu` pins the IR-only acceptance the review found, with its `disagree.txt` entry. 14.5 item 9 said 2,214 programs with 764 accepted by both and 886 not lowered; the test on `main` at 8849efd prints 2,227, 767 and 896, and item 9 now says so. On this branch (2,238 programs): both accept 767, both reject 533, not lowered with the loan pass off 896, old rejects and IR accepts 42, old accepts and IR rejects 0, errors in generated functions 0; the agreement test: 76 async programs, 47 lowered, 7 lost pointers, each with its own `a2` loan.

8. **Review round 1 of #182: two holes in the tracker itself, closed** (ADR-0035 decisions 1, 2 and 8). The tracker is the ground truth of stage 4, so a violation it misses makes its clean runs worthless as evidence.
   - *A stale `&mut` loan whose first use is a call argument.* A deep write (a `&mut` or by-value argument, a `move`) stamped everything under its pointer as written through the pointer's loan, but checked that loan only for the slots the pointer itself points at; the stamp then erased the record of an earlier conflicting write to any other slot of a view, or to a buffer the value owns. Every slot is now checked before it is stamped, at the call and at the callee's entry, over the whole extent of a view. `let s = &mut a[0..4]; a[2] = 7; touch(s);`, the same on a `FixedVec`'s `as_mut_slice`, on a `&mut Vec` written by index (passed to a function, and used as `push`'s receiver) and on a view of two-field structs with one field written by name: five programs that both checkers reject ran clean and now fault, with two controls (the write to the first slot; the stale view read directly).
   - *A task's poll function and a function with an indirect call ran as plain IR*, so no loan marker, `move` or deep write was seen there, and a view stored in a holder lost its tag. About one generated program in five has an `async fn`. The cause for an indirect call was the interpreter's table of `call_indirect` types, keyed by the instruction's address in the module; for a poll function, that its marked IR is captured before `keep_across_await` rewrites it and before it is marked `nonblocking`, so it never matched the module's function. The same silent exclusion covered every function the frontend rewrites after the capture (a root with the entry guard, a bracketed foreign call, null-checked function-pointer parameters) and every function with a function-pointer type in an instruction. All of these now run as marked IR: the markers are put back into the module's function, and the result is used only if erasing them gives that function exactly. Six programs (a view after its owner moved, a `&mut` view across a `push` into spare capacity, in an `async fn` after an `await`; the same two and a holder view across `remove` + `push` and across a write by name, in a function with an indirect call) ran clean and now fault, and a stale view in a guarded root faults.
   - *What is not followed is counted.* A source function whose marked IR cannot be lined up with the module's is listed (`LoanFuncs::untracked`); `oir-fuzz-borrow` prints `untracked_programs` and `untracked_functions` for every campaign and keeps the programs, and reports the IR-only acceptances that ran clean with such a function apart from the others, as not evidence. The tests require zero on the corpora (727 accepted programs), in the smoke campaign and on the 21,176 source functions of the fuzzer's corpora and of 1,200 generated programs (76 of them rewritten after the capture, 74 of those poll functions).
   - *The evidence, run again on the corrected tracker.* `fuzz-borrow/tests/data/tracker/` now holds 23 source programs (30 with the seven `Vec` edits of item 2); each runs clean under the physical checks alone and faults under the tracker. No false fault on the corpora (727 accepted programs run, 563 clean to the end, the same two physical faults). `oir-fuzz-borrow fuzz --shadow --reference`, 20,000 programs each from seeds 182100000 and, as C libraries, 182200000: 3,690 and 3,406 accepted programs run with `holes` 0; `old_accepts_ir_rejects` 0, `ir_holes` 0, `reference_mismatches` 0; each IR-only acceptance (831 and 806) ran clean in both growth modes with every function tracked (`ir_only_clean_untracked_not_evidence` 0); `untracked_programs` 0. The stricter tracker faults on no program that either checker accepts. On the 600 programs of item 2 the counts are unchanged (171 lowered with the loan pass off, 42 physical faults, 57 tracker faults).
   - *Smaller points.* `ONURI_TEST_LOAN_TRACKER` is read only by a build with the cargo feature `test-loan-tracker`; the `oir` that ships ignores it (the first version read it on every `Machine::new`). A `Map`'s index table is part of a deep write. The four E8 cases of item 6 are four tests.
9. **Review round 2 of #182: a loan put back on the wrong instruction, closed** (ADR-0035 decisions 1, 2 and 9). `borrowck::remark`, which puts the markers back into a function the frontend rewrote after the capture (item 8), matched a captured instruction with the first instruction on the same line that was the same "up to operand names". In a poll function `keep_across_await` inserts a spill `store %keep.slot.x, %x` right after the definition of `%x`; when the next captured instruction was a marked store on that line whose stored value the rewrite renamed, the marker's loan went to the spill and the real store ran with none, while erasing the markers still gave the module's function, so nothing was counted as untracked. A write through a stale `&mut` between two `await`s ran clean.
   - *The fix.* Each rewrite (`keep_across_await`, `guard_calls`, `guard_roots`, the null checks of function-pointer parameters) reports the instructions it inserted and the operands it renamed (`borrowck::rewrote`, `MarkedFunc::rewrite`). `remark` matches against that report exactly: an instruction of the module's function is skipped only if it is reported as inserted, every other one is the next captured instruction, and an operand differs only by a reported rename. A post-condition is checked on the result alone (`borrowck::remark_holds`): every `%bk.N` is used by exactly the instructions and terminators whose captured form used it. A function that fails either is untracked and counted. A marker whose operand has no value in the frame is no longer skipped silently (`Machine::loan_markers_skipped`, counted with the untracked functions; zero everywhere).
   - *The model, stated* (ADR-0035 decision 2): the tracker is per slot. A stale `&mut` used only on slots not written since runs clean; a stale view stored in a holder is checked when it is dereferenced, not when the holder is passed; a zero-length view covers no slot.
   - *The evidence.* `fuzz-borrow/tests/data/tracker/` holds 26 source programs: the reproducer and its two controls fault (`a_loan_stays_on_its_store_when_a_spill_shares_its_line`), the safe twin is accepted by both checkers and runs clean; three unit tests of `remark` and of the post-condition on hand-made misalignments (`front::borrowck::tests`). Marked IR: 21,230 of 21,230 source functions of the fuzzer's corpora and of 1,200 generated programs run as marked IR (79 rewritten after the capture, 77 of them poll functions), none untracked. `oir-fuzz-borrow fuzz --shadow --reference`, 10,000 programs each from seeds 182300000 and, as C libraries, 182400000: 1,901 and 1,774 accepted programs run with `holes` 0; `old_accepts_ir_rejects` 0, `ir_holes` 0, `reference_mismatches` 0; each IR-only acceptance (404 and 424) ran clean with every function tracked; `untracked_programs` 0. The stricter tracker faults on no program that either checker accepts.
10. **Review round 3 of #182: a reborrow checks no slot** (ADR-0035 decisions 2 and 10). A `borrow.*` marker checked the one slot its operand points at. Its operand is the place a view is formed from, before the range is applied, so for the empty view `&mut s[0..0]` of `s = &mut p.x[2..2]` that slot was `p.y`, and a sound program (accepted by the IR check) faulted after `p.y = 7`; and `&mut s[2..4]` of a stale `s` passed, because slot 0 was the one checked. The marker now checks nothing: the new loan is a child of its operand's and is ended wherever the parent is, so every access through the reborrow is checked (`let q = &mut s[2..4]; q[0] = 1;` faults at the write), and a deep write at a call checks every slot under the pointer as before. ADR-0035's list of what the per-slot model means is corrected, and each sentence of it is a case of `a_loan_is_checked_at_the_slots_touched_and_a_reborrow_touches_none`. Also: `remark_holds` checks the order of a block's instructions; `Machine::loan_markers_skipped` has a test; `oir-fuzz-borrow fuzz` exits with failure when it found anything. Campaigns after the change (`fuzz --shadow --reference`): seed 182500000, 4,000 programs, 706 accepted, 147 accepted by the IR check only (all run clean, tracked), 1,093 rejected by both; seed 182600000 with `--c-library`, 4,000 programs, 751 accepted, 149 IR-only (clean, tracked), 1,040 rejected by both; in both: holes 0, IR-check holes 0, old-accepts-IR-rejects 0, reference mismatches 0, untracked 0.

### 14.7 Before stage 4: length loans (agent, ADR-0007; ADR-0036, to confirm)

Still M1. Issue #174 is the second entry condition of stage 4 that 14.5 item 7 left.

1. **The reading** is 5.9.1; ADR-0036 has the reasons and how to revert each part. It is an agent decision that waits for confirmation (ADR-0017).
2. **In the check.** `front::loans` computes, per function, which collection-header lengths are live after each instruction and reports `length_loan_conflict` on a write of a live length's path (`Fa::len_analysis`, `Fa::len_conflict`). Summaries gain the fields a callee writes under each pointer parameter (internal). No generator changed.
3. **Both directions.** Unsafe, rejected: a `store` of another value to the length between the load and the access it bounds; a callee that writes the length where `push` calls `grow`; an access after a destructor call at an index from the length read before it, in a generated method (each an edit of a generated function, `loans::tests::a_length_loan_*`); in source, a view used after `pop`, `truncate`, `clear` or `remove`, a view whose bound clears the collection, a global's view used after a callee cleared it (`tests/adversarial/length_loans`, six programs, each with `length_loan_conflict` from the IR check). Safe, accepted: every generated function as emitted; the same store after the access; the destructor that cannot change a global; the shrink after the view's last use; an index from an old length that is checked against the new one (it traps); `truncate` of a global whose destructor clears, pops and pushes that global (six programs).
4. **Results.** On the corpora (2,250 programs with the twelve new ones): both accept 773, both reject 539, not lowered with the loan pass off 896, old rejects and IR accepts 42 (the same 42 as before the rule: no IR-only acceptance was lost), old accepts and IR rejects 0, errors in generated functions 0. `oir-fuzz-borrow fuzz --shadow --reference`, 22,000 programs each from seeds 174100000 and, as C libraries, 174200000: `old_accepts_ir_rejects` 0, `ir_holes` 0, `reference_mismatches` 0, `holes` 0, with 891 and 871 IR-only acceptances run clean under the tracker of 14.6 in both growth modes. The first run of the rule, with every integer load a candidate and one level of fields, rejected `Map.insert` in 34 corpus programs and the safe copy of a view out of a holder (`a02_copy_out_then_consume`); both were the rule, and are decisions 2 and 3 of ADR-0036.
5. **Left.** Pointers into the receiver held across a destructor in a generated method are still trusted to the generators (ADR-0036 decision 4); the tracker checks them at run time. `Ring`'s indices are atomics, not loads, and are no length loans.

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

**A stage-1 hole found on the way.** Stage 1, on `main`, accepts `fn put2(o: &mut Scan, s: Scan) { o.data = s.data; }`. A caller that passes a view of its own local array can then read it through `keep.data` after its frame is gone; the reviewer's run read 7 out of a dead frame (its scratch directory, `put_s1.onu`, `put_mv.onu`). The interpreter does not flag reads of dead frames (11.4 now asks for it). Under ADR-0007 principle 2 this is a memory-safety defect to track and block. It is reported in the PR for an issue and a stage-1 fix (reject storing a by-value parameter's view field through another parameter). The new check rejects it by 5.1 and 5.7. (Fixed on `main` by #100, `view_store_escape`.)

### Pass 4 (2026-12-02, on 18197fa) — stop line reached; resolved by the narrowing

A fourth fresh agent attacked the text after fix attempt 3. It found 3 blocking findings, 2 precision findings and 1 note. ADR-0010 decision 6 allows 3 fix attempts for the same class of finding ("new use-after-free programs"), so these are **recorded, not fixed**. The proposed fixes below are the reviewer's, written down for whoever takes the case next. The reviewer's files are in its scratch directory (`r4t/`).

| # | Kind | Finding | Proposed fix (not applied) |
|---|---|---|---|
| 1 | hole | a view's length goes stale when a callee only writes content: `fn f(s: &[u32]) -> u32 { bump(); return s[3]; }` with `bump` running `G.clear(); G.push(9)`, called as `f(G.as_slice())`. 8.3.2 treats `clear` of `u32` elements as a content write, and a slice parameter's length is an integer parameter, not a length loan. **Stage 1 had this hole** (fixed on `main` by #100) (FixedVec of `u32`; both programs run and read `s[3] = 4` after `G` was cleared to length 1) | any write that may lower a collection's length counts as invalidating its elements `[*]` (8.3.2); a whole-element write that contains a length counts the same way |
| 2 | ambiguity | stage-1 lowering always copies `&ps[0]` into a temporary for a `&P` parameter, tied or not, so 5.5's "when tied, it is a view" is not what the IR says; after M3, `let r = id(&ps[0]); ps.clear(); *r` reads a stale copy | when the result is tied, lowering passes the element pointer with `borrow.shared`, not a temporary; say so in 5.5 and stage 4 of section 12 |
| 3 | ambiguity | a by-value parameter's place is a `param^` root, but the callee owns and drops it: `fn f(x: &u32, v: Vec<u32>) -> Option<&u32> { return v.get_ref(0); }` | an owned (by-value) parameter's root counts as a local in 5.7; a returned or out-slot loan is allowed only if each of its paths lies under a tied reference parameter's root |
| 4 | precision | entry origins on plain paths make `fn set(o: &mut P, p: P) { *o = p; }`, `o.push(p)` (stage-1 accepted) and generated `Vec<P>.push` escapes | entry origins only on borrowed (reference or view) paths, together with fix 3 |
| 5 | precision | returning a text literal (`fn kw(i: u32) -> &str { … return "fn"; }`, stage-1 accepted, used by the lexer litmus) is rejected | loans on `rodata` roots are always allowed in returns and stores |
| 6 | note | under finding 1's mechanism a shared view can observe a write by a callee through a global | backends must not assume `&T` is read-only until 8.3.2 treats content writes under a view argument as conflicts (next to 8.5's `noalias` note) |

**What the four passes show.**
- The core of the design held in every pass. The IR as the checked form, the closed action table, loans as pointer values, the evaluation-order rules and the #71 class were not broken.
- Every blocking finding after pass 1 sits in one area: **interprocedural reasoning about globals and parameters** (8.3.2, 5.1, 5.6, 5.7, 5.9). That area is where the RFC departs from Rust: Rust makes mutable globals `unsafe` and has explicit lifetimes, and this RFC has neither.
- Two of the holes (pass 3 #1 and pass 4 #1) are **holes in stage 1 on `main` today**, not only in the design. They need issues and stage-1 fixes regardless of this RFC (ADR-0007 principle 2). (Both were fixed on `main` by #100 on 2026-12-03.)

**Options for Lumina** (recorded in ADR-0013):
- (a) apply pass 4's fixes and run passes 5 and 6 under a new stop line;
- (b) narrow the scope: lift RFC-0007 §11 for local and parameter collections only, and keep views into **global** collections rejected (the §11 rule for globals), which removes the area where every late finding sits;
- (c) make borrowing a `global var` across a call to code that may touch it `unsafe`, as Rust does, and drop 8.3.2.

Lumina chose (b) on 2026-12-03 (ADR-0013 decision 8).

### Narrowing (2026-12-03): status of every finding of passes 1–4

Lumina's decisions narrow the lift to admissible owners (7.3, ADR-0013 decision 8) and remove the old 8.3.2 records. After pass 5, `main`'s rules for globals stay in force instead of G1–G3 (8.3.2, ADR-0016). The section numbers in the pass tables above refer to the text as it was at that pass. This table gives each finding's status under the current text. "Kept" means the rule that fixed it is unchanged and still applies, now to local and parameter owners. "`main`" means a rule on `main` that stays in force (8.3.2).

| Finding | Kind | Status | Closed by |
|---|---|---|---|
| 1.1 view in a holder argument, `f(&mut v, &sc)` | hole | closed, kept | 5.3 (a deep access uses stored loans), 5.5 |
| 1.2 tied result dropped stored loans, `pick(&sc)` | hole | closed, kept | 5.6 |
| 1.3 derivation excused overlap, `f(r, r.as_slice())` | hole | closed, kept | 5.5 |
| 1.4 no liveness or origin flow across `suspend` | hole | closed, kept | 5.3, 8.1; 7.4's async row depends on it |
| 1.5 `G[0].clear()` with a destructor that pops `G` | hole | closed by `main`. It is a receiver, not a view, so the narrowing alone does not close it | `global_reentrant_drop` (#121) |
| 1.6 out-slot returns | ambiguity | closed, kept | 5.6 |
| 1.7 empty parameter origins; `copy.bytes`, `heap.try_alloc_n` skipped the escape rule | ambiguity | closed, kept, refined by pass 4 fix 4 and the path sets of 5.1 | 5.1, 5.7 |
| 1.8 `for x in &v` reload; elided bound | ambiguity | closed, kept | O6 |
| 1.9 strong update through several paths | ambiguity | closed, kept | 5.3 |
| 1.10 RFC-0012 guard set; merging records for `call_indirect` | ambiguity | closed, rewritten | the guard set comes from this RFC's loans, including loans held through parameters (8.3.3); `call_indirect` takes the union of the `views` bits (V2) |
| 1.11, 1.12 | precision | kept | 6.4; 5.2 |
| 2.1 call-site test saw only the argument's own path (a holder of a view of `G`, `Option<&Conn>` from `G.get_ref`, a holder's destructor) | hole | **closed by the narrowing** for `G`'s guarded storage: `G.get_ref(0)` and a view of `G`'s `Conn` elements are V1 errors. For plain-data globals, closed by `main` | V1 (7.3); `global_borrow_call` (a holder passed by `&` or by value, #100), `view_holder_drop` (#122) |
| 2.2 records did not pass through a forwarding wrapper, `w(&mut G[0])` | hole | closed by `main`; V3 as well when `w` forms a view | `global_reentrant_drop` (#121), which follows references into a global; V3 |
| 2.3 `return v.get_ref(0);` writes `%ret.out` directly | hole | closed, kept; for an owned `v`, also pass 4 fix 3 | 5.6, 5.7 |
| 2.4 summaries had no invalidation paths | ambiguity | moot: the records it served are gone | the summaries keep per-global may-write sets for 7.1; the global rules are `main`'s (8.3.2) |
| 2.5 generated `truncate` reading the length once | ambiguity | closed by `main` and by tests | 7.2 rule 2: a property of the generator, pinned by #121's must-run tests and 11.4's poisoning; `global_reentrant_drop` for storage inside a global |
| 2.6, 2.7 | precision | kept | 5.1; 5.5, 14.1 item 4 |
| 3.1 `put2`: a view inside a by-value parameter stored through another parameter | hole | closed, kept, refined by pass 4 fixes 3 and 4. The stage-1 hole was fixed on `main` by #100 | 5.1, 5.7; `view_store_escape` (#100) |
| 3.2 element copy used when the result is tied, `let r = id(&ps[0]); ps.clear(); *r` | stale view | closed: rule kept, and its lowering fixed by pass 4 fix 2 | 5.5; section 12 stage 4 |
| 3.3 a length read once and used as a present bound | ambiguity | closed: locally kept; across calls on globals by `main` | 5.9; `global_borrow_call` (#100) |
| 3.4 | precision | kept | O5, 6.4 |
| 3.5 is an `Option<&T>` a holder for forwarding | ambiguity | **closed by the narrowing** for guarded storage (no `Option<&Conn>` of a global exists); for plain data, by `main` | V1; `global_borrow_call` (#100) |
| 4.1 a slice parameter's length goes stale when a callee clears the plain-data global it views, `f(G.as_slice())` | hole | **not closed by the narrowing** (`FixedVec<u32>` has no guarded storage). Closed on `main` by #100 (`slen1`, `slen2`) | `global_borrow_call` (#100) |
| 4.2 stage-1 lowering copies `&ps[0]` even when the result is tied | ambiguity | closed: fix applied | 5.5 (lowering follows the tie); section 12 stage 4 |
| 4.3 a by-value parameter's root is `param^`, but the callee owns it | ambiguity | closed: fix applied | 5.1 (owned parameters are locals), 5.7 (what a return may carry); 7.3 form O relies on it |
| 4.4 entry origins on plain paths | precision | fix applied | 5.1 |
| 4.5 returning a text literal | precision | fix applied | 5.7 (static data) |
| 4.6 a shared view may see a callee's write through a global | note | **open as a backend restriction.** For admissible owners it cannot happen: no by-name write reaches them (7.4) | 8.5: backends derive no read-only or `noalias` facts from `&T` |

### Pass 5 (2026-12-03, on 2bbd159) — stopped; resolved by ADR-0016

A fifth fresh agent attacked the narrowed text. Its blocking findings were in G2 and G3, the coarse global rules that the narrowed draft added. Under ADR-0015 decision 3, a blocking finding stops #94 and goes to Lumina; it is not a new fix attempt. On the evening of 2026-12-03 Lumina decided (ADR-0016): keep `main`'s rules unchanged (`global_borrow_call` does G2's job, and `view_store_escape` stays). RFC-0013 adds only V1–V4 on top of them, and one more adversarial pass (pass 6) runs on this text.

| # | Finding | Resolution |
|---|---|---|
| 1 | G2 missed a holder loaded after the write (#100's `slen2`) | G1–G3 removed; #100's `global_borrow_call` stays (8.3.2) |
| 2 | G2 missed a slice parameter forwarded after the write | as 1 |
| 3 | G2 missed by-value holder parameters | as 1: #100 counts a holder passed by value |
| 4 | G3 did not follow parameters: `f(&mut G)` with `x[0].clear()` inside `f` | `main` passes a global collection only as a view or element by element, never as `&G` or `&mut G`, and `global_reentrant_drop` (#121) rejects the inner `clear`. The RFC now says so (8.3.2, V3). (Since #109, `main` does pass `&G`/`&mut G`; rule B and V3 govern it, pass 8 B F1.) |
| 5 | a self-referential holder, `p.s = p.v.as_slice(); f(&mut p)`, was blocked only by `view_store_escape` | the no-self-reference rule of 5.7, which is what makes the opaque roots of 5.1 disjoint from `p^`; `view_store_escape` stays as well |
| 6 | ADR-0013 decision 9, 8.3.2 and this section said the two stage-1 holes were open | they were fixed by #100; the text now says so |
| 7 | 11.10's form-O tests lacked `let w = G;` | added; `main` rejects it with `move_out_of_global` (#121) |
| 8 | 7.4's slot-reuse row stated what backends do | restated as a requirement on backends (7.4) |
| 9 | 5.1 did not give the path set of a parameter loan | given (5.1) |
| 10 | `with_local_frame` (RFC-0011) passing a `&mut C` context through foreign code | V2 forwards `views` bits through host intrinsics, and an unknown callee counts as forming a view (7.3) |

**Next.** Pass 6 attacks V1–V4, 5.1's path sets, 5.7's self-reference rule and 7.4, together with `main`'s rules as the 8.3.2 table states them. A blocking finding there stops #94 again, and the case goes to Lumina (ADR-0015 decision 3); it is not a new fix-attempt count.

### Pass 6 (2026-12-03, on 66a613f) — one blocking finding; resolved by Lumina (ADR-0017, pending)

| # | Kind | Finding | Resolution |
|---|---|---|---|
| B1 | blocking | 5.1's argument that `ext(p, π)` roots are disjoint covered other arguments and the holder's own root, but not two fields of one holder. It also did not cover a unique loan moved into a holder while a loan derived from it stayed live in the caller. So a callee could write through one field's view while reading an overlapping one | Lumina's decision (ADR-0013 decision 11, ADR-0017 pending): Rust's rule (E0505), "Moving a unique loan", and the overlap test among "Loans stored under one value" (5.5). 5.1's disjointness argument and 7.4's row 3 now rest on them |
| M1 | medium | the stage-1 aliasing program `h1` had no test | 11.10 adds it. Fixed on `main` by #125 (`move_while_borrowed`) |
| M2 | medium | M2's "the new checker decides alone" read as per program | per loan, not per program (section 10) |
| M3 | medium | O2 differs from `main`'s order for indices into growable storage, and 11.5's same-bytes test did not say so | 6.1 (the O2 note) and 11.5 (stage 4 is the one allowed IR change) |
| M4 | medium | it was unclear whether 5.7 allows narrowing a stored view in place through the same `&mut` | it does (5.7) |

### Pass 7 (2026-12-03, on abe2f5d) — one blocking finding; resolved by ADR-0018

Under ADR-0017 decision 2, the coordinator wrote a per-case ADR (ADR-0018) with one recommendation. The first version kept the old checker permanently. A judge refuted it under ADR-0007 principle 3 (`debates/stop-lines/0018/judge.md`). The revision kept M3 and fixed B7-1 in the IR model. A second judge refuted it on ground 3, with a security note on a proposed exemption, "a loan never conflicts with itself" (`debates/stop-lines/0018/judge2.md`). The case went to Lumina, who accepted the revision without that exemption.

| # | Kind | Finding | Resolution |
|---|---|---|---|
| B7-1 | blocking | `fn sw(o: &mut Pair) { o.a = o.b; }` (allowed by `view_store_escape`, required by R4) leaves the caller's per-field stored origins stale. After `let s = p.a;`, `y` can grow while `s` is live. A second form gets past argument overlap. `main` rejects both only through `check_borrows`' whole-holder model, which M3 deletes | the `stores_borrowed(p)` summary bit (5.6) and the caller's weak update (5.3); 5.1 and 7.4 row 3 cite them; M3 kept |
| M7-1 | medium | the move rule's text rejected safe copies of a `&mut` view (`let q = r; q[0] = 4; r[0] = 5;`), and its example `Holder { m: r }` was not v0 | `U` itself is excluded; valid example (5.5); 5.1 part 3 rests on argument overlap and deep access |
| M7-2 | medium | `main` stops at its first error, so the M2 gate cannot drop an error after the fact | the gate skips the §11 error in place and continues (section 10) |
| minor | minor | one loan stored twice counted as overlapping itself | **kept as it is**: a unique loan stored twice conflicts with itself, as in Rust (5.5). The proposed exemption was unsound (judge run 2) |
| minor | minor | 5.7's in-place narrowing permission (`h.s = &h.s[1..]`) was dead text, because `view_store_escape` rejects it | dropped, together with its 11.10 expectation |

**Next.** Pass 8 attacks the full IR rule set, including `stores_borrowed` and the weak update. A blocking finding there is handled under ADR-0017 decision 2.

### Pass 8, reviewer A (2026-12-03, on 7703dce) — no blocking finding

The first pass with no blocking finding. A second, independent pass-8 reviewer ran on the same commit. Most fixes below are text. M8-1 and M8-3 are **rule changes that accept more programs**: the field-loan exemption, and the move rule excluding every loan the moved value carries. They rest on `main`'s listed rules (`not_assignable`, `view_store_escape`, 8.3.2).

| # | Kind | Finding | Resolution |
|---|---|---|---|
| M8-1 | medium | the self-reference rule (5.7) and the stored-loans test (5.5) literally rejected `o.a = o.b` in `sw` (the value carries `o`'s parameter loan, rooted at `o^`), and a by-value `s.a = s.b`; the parameter loan's kind was not stated | explicit exception for values carrying only `p`'s parameter loan and loans from `ext(p, ·)`, stored into a borrowed field under `p^` (5.7, 5.5); the kind of a parameter loan by parameter type (5.1) |
| M8-2 | medium | the weak update does not merge `ext(p, π)` roots in an intermediate frame (`d2.onu`); soundness there rests on `main`'s rule that a `&mut` view field is never assigned or copied, which was not listed | the rule is listed among the rules kept (8.3.2, section 10); the limitation is stated (5.3); `d2.onu` is a must-reject test (11.10) |
| M8-3 | medium | the move rule excluded only `U`, not the other loans the moved value carries | it excludes every loan in the moved value's origin (5.5) |
| M8-4 | medium | the M2 gate named only `no_storage_view` | it names `storage_ref` (`ref_place`) and `storage_order` as well, matching the mechanism (section 10) |
| M8-5 | medium | a tied call result's paths were not said to include the tied argument's paths, so a weak update through `let r = idh(&mut p); sw(r);` (`r1.onu`) did not reach `p` | stated (5.6) |

### Pass 8, reviewer B (2026-12-03, on 7703dce; model Fable) — no blocking finding

An independent second reviewer of the same commit: 0 blocking, 6 medium, 6 minor. Most fixes are text. F5 (with M8-1) and F4 are **rule changes that accept more programs**: the exemption for field loans, and stored loans counting as the deep access's own origin. They rest on `main`'s listed rules (8.3.2). F2 makes the weak update coarser, so it rejects more.

| # | Kind | Finding | Resolution |
|---|---|---|---|
| F1 | medium | `main`'s guard for `&G`/`&mut G` arguments is rule B, `global_borrow_call` (#109), and `main` does pass them. The text named `global_loan_across_call` and quoted a message that no longer exists | rule ids and the claim fixed in section 1, 7.3 (V3), 7.4 row 4, 8.3.2 and section 9 |
| F2 | medium | the weak update's per-view-type union is unsound without `view_store_escape` and buys nothing in v0 | union over all borrowed fields under the argument (5.3); `view_store_escape` still listed as load-bearing |
| F3 | medium | the v0 type rules that the model relies on were not listed | listed in 8.3.2 and section 10 ("What stays"), with tests in 11.10 |
| F4 | medium | whether the loans used by a deep access count as the access's origin was unstated | they do for that action; loans derived from them still conflict (5.3); `r1.onu` accepted |
| F5 | medium | the per-field model after M8-1 needed to be explicit | field loans: one per borrowed field, kind from the field type, paths `{ext(p, π)}`; the parameter loan is excluded from the self-reference and stored-twice tests (5.1, 5.7) |
| F6 | medium | "no global `Vec`/`Map`" was stale after #109; `mem::take` and `mem::replace` had no stated action | corpus listed (11.5, 11.6); `mem::take`/`replace` are not calls (5.4) |
| F7 | minor | "stored under" was not said to be transitive | it is (5.3) |
| F8 | minor | whether `ext(p, π)` counts as under `p` | for 5.7's return test and the weak update, not for V3 (5.1) |
| F9 | minor | a heap root's SSA value after it is stored | not used again; if it is, its paths become `P^` (5.4) |
| F10 | minor | the M2 gate's mechanism was unnamed | a syntactic owner-form test (L, T, O, R), otherwise the error stays (section 10) |
| F11 | minor | a by-value plain struct argument's action | a deep read of the source (5.4) |
| F12 | minor | rule ids, the stage that has the test mode, drift between 14.1 item 4 and ADR-0013 decision 7 | fixed (8.3.2, 11.10, 14.1) |

**Capture–recapture.** Reviewer A reported 5 findings and reviewer B 12, all non-blocking. They overlap on two or three: F5 and M8-1 (the per-field model), F10 and M8-4 (the M2 gate), and partly F4 and M8-5 (`r1.onu`). The Lincoln–Petersen estimate is 5 × 12 / 3 = 20 to 5 × 12 / 2 = 30 non-blocking issues in total, so about 5 to 15 have not been found. Both reviewers found zero blocking issues, so the same estimate for blocking issues is undefined (0 × 0 / 0). Two independent clean reviews are evidence that no blocking design hole remains, not proof. That is why M3 still requires R3: two clean adversarial reviews of the implementation (11.9).

## 18. References

- ADR-0003 (memory model, conditions), ADR-0005, ADR-0006 (decision 3), ADR-0007 (principles 3, 4), ADR-0010 (criterion 3c, decision 6), ADR-0012 (step 6), ADR-0013
- PR #118 (borrowed temporaries, `front/temps.rs`); PR #100 (`view_store_escape`, `global_borrow_call`), #113, #121 and #122 (the rules of 8.3.2); ADR-0015 decision 3; ADR-0016; ADR-0017; ADR-0018 (with `debates/stop-lines/0018/`)
- RFC-0001 §3, §4.7; RFC-0003 (a2); RFC-0006; RFC-0007 §10, §11; RFC-0008 U3; RFC-0011 §4.4, §4.6 (draft, PR #87); RFC-0012 §4.3, §4.5, §4.7.3 (draft)
- spec/syntax-v0.md §6; spec/ir-v0.md §1, §4, §6, §8
- `interp/src/front/lower.rs` (`check_borrows`, `borrows`, `ref_place`, `pure`, `no_storage_view`, `keep_across_await`); `interp/src/check.rs` (`verify`, `critical_depths`); `interp/tests/collections.rs` (`pr71_round4_reproducers_are_compile_errors`, `every_view_binding_is_checked_against_every_invalidation`)
- PR #71 comments of 2026-12-01 and 2026-12-02 (four fix rounds, the stop line, the rework)
- Prior art: Rust RFC 2094 (non-lexical lifetimes); Rust two-phase borrows (RFC 2025); Polonius (Matsakis, "An alias-based formulation of the borrow checker", 2018); Miri and Stacked Borrows (Jung et al., POPL 2020) for the dynamic tracker; the Rust Reference on evaluation order of assignment
