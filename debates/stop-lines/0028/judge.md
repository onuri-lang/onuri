```
verdict: refuted
ground: 3 (primary; three defects, 3a–3c); no ground 1
model: claude-fable-5-1
prompt: onuri-lang/harness agents/judge/AGENT.md@1fdd88a
ADR: ADR-0028@960aa46 (PR #157, docs/adr/0028-rfc-0015-stop-line.md; RFC-0015 rfcs/0015-device-code.md@960aa46)
security: inside the v0 profile, a verifier-accepted kernel with no `bounds.check` (RFC-0015 §13.2 row T10) has its out-of-binding global access silently skipped on the device with no trap record, so the launch succeeds with dropped writes and zero reads while the interpreter fails the same run; §13.1's correctness asset ("no accepted program gives a result that depends on ... without it being flagged") does not hold on the device for this case. It attaches to decision 3 / objection S1, which is already routed to Lumina.
re-check of: none
```

# Judge verdict on ADR-0028 (RFC-0015 after pass 3: closed v0 profile, mandatory defensive lowering, mechanized gate)

Verdict: **REFUTED**, on ground 3: the gate that the whole sequencing rests on (decision 5) cannot be run before acceptance as the ADR describes, because the evidence it cites (RFC-0015 §16.3) puts the verifier and interpreter semantics the gate needs *after* acceptance; and neither the gate nor the new stop line (decision 6) carries a number (CONSTITUTION 3.3), while decision 6 silently removes the judged per-case ADR that ADR-0025 decision 7 requires for every blocking finding after pass 3. **No ground 1**: the ADR accepts nothing, routes the security part to Lumina, and touches no reserved item. The scope cut itself (decision 1) and the defensive lowering (decision 2) survive every ground I tried; the refutation is about decisions 5 and 6 and is revisable in one round. The security line is a concern inside decision 3, which is already Lumina's.

Sources: CONSTITUTION.md@6aa5cf0 (3.3, 3.4, 5.4, 6.2, 6.3, 6.4, 6.6, 7.3, 7.4); docs/adr/0003-memory-model.md@6aa5cf0 line 67 (kernel-aliasing condition); docs/adr/0007-decision-principles.md@6aa5cf0; docs/adr/0017-stop-line-delegation.md@6aa5cf0; docs/adr/0025-open-ai-gpu-domain.md@6aa5cf0 (decisions 4, 5, 7, 9, 10; criteria 5b–5e); spec/ir-v0.md@6aa5cf0 §4 (`elem.addr`, `copy.bytes`, atomics, memory in the interpreter), §8; litmus/ai-gpu/l1-matmul.a.onu, l2-reduce.a.onu@6aa5cf0 and their `oir dump` (target/debug/oir, built from main); interp/tests/gpu_l1.rs, gpu_l2.rs@6aa5cf0; PR #157 commits 01c405f, 6c89226, 0c507e7, 1356158, 8dea3fe, 960aa46; `gh api repos/onuri-lang/onuri/pulls/157/reviews` and `issues/157/comments` (both empty on 2026-12-04); origin/main@0c3d11f (ADR-0027, cg-spirv first subset, for context only).

## Ground 1 (out of scope for agents): does not hold

- **CONSTITUTION 6.2, no acceptance with a finding open.** RFC-0015@960aa46 header: "Status: Draft". ADR-0028 header: "Acceptance of RFC-0015 waits on her; the gate of decision 5 does not." Decision 1 amends a Draft RFC's text, which is the author's to do. Nothing is accepted. Holds.
- **ADR-0017, security goes to Lumina.** Decision 3's revert note is "by Lumina, who decides the security part"; decision 7 item 1 and RFC §14.3 item 0 route the five resolutions to her; RFC §16.1 schedules "a security re-review limited to the profile" before pass 4 ends. The 6.6 veto is not lifted by this ADR. Holds. One wording defect: decision 3 and §15.1 say the objections are "closed by" the mapping. A coordinator's mapping *answers* an objection; closure is the security reviewer's (re-review) and Lumina's. Say "answered" and let the re-review and Lumina close.
- **Other reserved items.** ADR-0003's kernel-aliasing condition is not changed (decision 7 item 2; RFC §14.3 item 1 already listed it). No reading of CONSTITUTION, no stage or domain opened or closed, no CI, credentials or spend, no irreversible action. Setting a stop line is not an ADR-0017 exclusion (ADR-0025 set its rows under a judge). Does not hold.
- **What does continue past the line.** The ADR lets "the gate of decision 5" proceed while Lumina holds the security part. Whether that work is lawful before acceptance is the substance of ground 3a below, not ground 1.

## Ground 3 (unsupported): holds

### 3a. The gate cannot run before acceptance as described; the cited evidence says the opposite of "test code"

Decision 5's property is: "**if the verifier accepts a kernel**, then it has no race and no out-of-bounds access, its result is the same under every schedule, and the interpreter equals lavapipe." Evaluating it needs, at minimum:
- a verifier that decides acceptance under the profile: §3.1's `gpu_form` rules, rules G and S (§8.3), the uniformity analysis (§5.3) and the analysed form (inlining, promotion);
- the interpreter's span-aware exact race detector and bindings (§8.4, §11 items 1 and 7), zero-filled shared *and private* memory (§11 item 5; without it a generated kernel that reads before writing is a memory-safety error today, spec/ir-v0.md §4 "Memory in the interpreter", not a 0), and trapped mode (§6.4; without it any generated kernel with a `bounds.check` or `.trap` aborts at the first trap and no cross-schedule comparison is possible).

RFC-0015 §16.3 is titled "**Implementation plan (after acceptance)**" and lists exactly these as its steps 1–3: "`check::gpu`: the analysed form; uniformity; the G3 rule; ... the space rules ..." (step 1), "Rules G and S, the interpreter's race detector, launch checks and shared-memory zero-fill" (step 2), "Trapped mode in the interpreter" (step 3). §16.1 says of the gate: "It is built before acceptance, as test code." ADR-0028 Consequences name only "`irsmith` gains the generator ... and the interpreter gains its schedule-permutation mode as test infrastructure." The verifier is named nowhere as pre-acceptance work.

So one of two things is true, and the ADR does not say which:
1. The gate runs without the RFC's verifier. Then "if the verifier accepts" is vacuous or is decided by the generator's own constraints, and "zero failures" is reached trivially. The gate then gates nothing.
2. `check::gpu`, rules G/S, trapped mode and the zero-fill are implemented before the RFC is accepted. That is the core (IR verifier and interpreter semantics, spec/ir-v0.md §4 and §8, which the RFC "Amends") changing ahead of its RFC (CONSTITUTION 6.2), and it contradicts ADR-0025 decision 4's gate, which reserves for "before RFC-A is accepted" only "the IR subset that needs no core change" and puts "device traps and address spaces" after acceptance.

A charitable third reading, a test-only reference checker inside `irsmith`, is not in the text; it would also mean the gate certifies a second implementation rather than the verifier that ships, and the ADR would have to say so. The sequencing of the whole recommendation (gate → pass 4 → security re-review → acceptance) depends on the gate being executable before pass 4. The evidence the ADR cites for the gate (RFC §16.1 and §16.3) is inconsistent on that point, and §16.3 shows the opposite of §16.1. Ground 3.

**Fix in revision:** name where the gate's verifier and interpreter semantics live before acceptance (a test-only reference checker in `irsmith`, or the real `check::gpu` and interpreter changes on an unmerged PR that lands only with acceptance), reconcile §16.1 with §16.3, and state how that squares with ADR-0025 decision 4 and CONSTITUTION 6.2.

### 3b. The gate has no number

"Zero failures are required. The campaign size and its seeds are recorded with the result." A campaign of one program satisfies this. "Small-scope exhaustive: every kernel up to a fixed small size" names no size. "Hand-written profile IR" on lavapipe names no set. CONSTITUTION 3.3: "Numbers, not intentions." ADR-0025 5b, the closest precedent, fixed "at least 10,000 programs ... 0 mismatches" for the `irsmith` campaign. The ADR's claim that the gate is "mechanized" with "zero failures" as its criterion is only half a criterion without a denominator. **Fix:** state the exhaustive bound (forms × instruction count), a random-campaign minimum (ADR-0025 5b's 10,000 is the obvious number), and the device leg's required set (at least rows P1–P9, T10, M1–M4, T1–T6 of §13.2).

### 3c. Decision 6 is not a stop line in the 3.3 sense, and it conflicts with ADR-0025 decision 7 without amending it

Decision 6 row 1: "A blocking finding in pass 4, inside the profile → Narrow the profile again" (RFC §16.2: "by an amendment logged in 15.1"). No count, no judge, no end: pass 4 → narrow → pass 5 → narrow → ... until L1/L2 or the ADR-0003 condition would break. A stop line "is a number at which work halts or scope is cut" (3.3). This row has no number.

ADR-0025 decision 7, "RFC acceptance" row: "RFC-A or RFC-B has a blocking finding after 3 adversarial passes → A per-case ADR under ADR-0017 decision 2." A pass-4 blocking finding is a blocking finding after 3 passes. Under ADR-0025 it needs a judged per-case ADR; under ADR-0028 decision 6 it needs an RFC amendment by the coordinator. ADR-0028's "Amends" line lists only RFC-0015, so ADR-0025's row still stands and the two instructions conflict. As written, decision 6 widens agent authority: it removes the ADR-0017 judge from every subsequent narrowing of this RFC. **Fix:** either drop row 1 and let ADR-0025's row govern (each blocking finding → judged per-case ADR, which may narrow), or state that decision 6 amends ADR-0025 decision 7 for RFC-0015 and give it a number (for example: one further narrowing by judged ADR, then Lumina).

## Grounds tried that do not hold

### Ground 2 (against a principle): the profile and the lowering hold against the counterexamples I could build

**Pass 3's B1–B3, mapping checked.**
- **B1** (`atomic.store` vs commuting `rmw`): §3.1 admits only `atomic.rmw` with a commuting op, result unused, one op kind per object per phase; `atomic.load/store/cmpxchg` are `gpu_form` (row P3). A plain store on the same object is caught by rule G ("Otherwise" → `gpu_race`) on global and by rule S (atomic + plain is no row) on shared. Reading an atomic-only buffer through a second parameter is a launch overlap error (atomics count as writes, A5). Integer `add` commutes under wrapping, so the final value is schedule-independent; float `add` is flagged `order_dependent`. Closed.
- **B2** (`elem.addr` below `field.addr`; inner index past its dimension): decision 2's single flat-offset access form means the interpreter's flattened slots and the device address the same element even when a per-dimension index is out of range, so the disagreement B2 reported cannot arise; the §3.1 inner-index rule and `gpu_form` on `field.addr` (rows P1, P5) are then a second layer. Closed. (Note: §8.3 still says "through every `elem.addr` and `field.addr`" and "A `field.addr` inside one element does not change it"; stale for `global`/`shared`, true for `private`/`constant`. Mark it.)
- **B3** (`copy.bytes` spans): `copy.bytes` with a `global` or `shared` end is `gpu_form` (row P2); `private`→`private` copies are whole-span guarded unless provable from static facts. Closed.

**The five objections, mapping checked.**
- **S1** (elision trusting the length): decision 2 forbids elision on global and uses `OpArrayLength`. This holds only if RFC-B binds exact descriptor ranges (§12 (a)); the ADR says so. Honest, but it is a requirement on an unwritten RFC, not a closure in RFC-A. See the security line for the untrapped-frame residue (T10).
- **S2** (granularity): whole-span, unsigned 64-bit from the signed-converted index, atomics included, one flat form; `copy.bytes` and `field.addr` out (P9). I could not build a profile-admitted wrap: a negative `i32` index converts to a large `u64` and fails the guard; a `u32` offset near 2³² plus a size is computed in 64 bits.
- **S3** (uninitialized private): `stack.alloc` zero-initialized on both sides (`OpConstantNull` on `Function` variables is legal SPIR-V); promotable pointer slots are stored exactly once with the store dominating every load, so no pointer slot is read before it is written. Closed.
- **S4** (pointers loaded from global): parameters are scalars and scalar slices; no pointer-typed load or store except promotable slots; `inttoptr`, `host`, `volatile`, `fnptr` already rejected. The only pointer SSA sources left are parameters, `elem.addr`, `gpu.shared_alloc` and `global.addr` of `rodata`. Closed. (Defect, not a hole: §3.1 is a table of restrictions in eight areas, not a whitelist of instructions, so "closed" is not literal; when `bitcast` or a pointer `select` lands it is not automatically `gpu_form`. Give the profile an explicit instruction whitelist.)
- **S5** (RFC-B rows): rows (a)–(f) added to §12. This is a deferral with a hard requirement ("RFC-B cannot be accepted without these"), which is the right shape; label it "deferred to RFC-B", not "closed".

**Other attempts, all rejected by the profile or the rules:** cross-workgroup communication through global memory (own-index forbids any non-own read of a written buffer); a `U` loop count depending on memory (loads are `D`); a tree read `s[j + stride]` colliding with a write `s[i]` (`j + stride = i < stride` needs `j < 0`); shared reads before the first write (zero, deterministic); a trapped invocation's dropped atomic (launch fails with a record anyway); a `workgroup`-scope atomic on `global` (`gpu_scope_too_narrow`). None gives a silently wrong result inside the profile.

### Principle 3 and the honesty of the narrowing

The ADR's claim that the excluded forms are "a capability gap, not an imprecise checker" is not true of every form: a struct buffer `ptr<struct{f32,f32}, global>` written at `c[gid].x` is safe, and §8.3's own classified-index rule already handles `field.addr` "inside one element"; a `copy.bytes` from a private array into `c[gid*2..gid*2+2]` is safe strided ownership. Those are safe programs a more precise checker could admit, which is principle 3's case, and "re-admit by amendment" is "relax the rule later" by another name. The `fdiv`/`f64` analogies are backend-capability refusals, not checker imprecision.

This is not a refutation, because the ADR does not need principle 3: CONSTITUTION 3.3 defines a stop line as the point where "scope is cut", ADR-0025 decision 7's row says the per-case ADR "decides scope", and ADR-0007's Consequences say the constitution wins over the principles. A scope cut is the lawful response to this crossed line. **Fix:** rest decision 1 on 3.3 and ADR-0025 decision 7, and record the principle-3 debt in §8.6 item 3 (it is already listed there), instead of arguing principle 3 does not apply.

Narrowing instead of splitting the RFC is honest: every ADR-0025 5e item is satisfiable inside the profile, §8.6 item 3 tracks each excluded form with an issue, and the RFC's nine items keep their decisions. The summary table and "83 attack programs" should be marked "v0 profile" so a reader does not take the item-level decisions as settling the open forms.

### R5 (L1/L2 unchanged): verified

`oir dump` of `litmus/ai-gpu/l1-matmul.a.onu` and `l2-reduce.a.onu` on `main@6aa5cf0`: no `field.addr`, `copy.bytes`, `atomic.load`, `atomic.store`, `inttoptr` or volatile access; `stack.alloc`s are `f32`, `u32`, `bool`; shared objects are `[f32; 16]`, `[f32; 16]` and `[f32; 64]` (one dimension); L2's one atomic is `%t56 = atomic.rmw add %t51, %t55, relaxed, device` and `%t56` has no use. The `gpu_l1.rs`/`gpu_l2.rs` variants substitute scalar shared arrays and one `atomic_add` whose result is discarded. `oir dump` cannot select candidate B; I accept the author's scratch run for it as stated. R5 holds, and the ADR-0003 condition is untouched.

### Ground 4 (bypasses a veto or an RFC): does not hold on the ADR's text

No domain veto is open (reviews not yet run); the security veto is routed, not lifted; the ADR itself changes no core by commit. The risk that the gate forces a core change ahead of acceptance is ground 3a, because the ADR's text does not decide it.

### Ground 5 (no usable revert): weak, not refuting

Each decision has a note. Two are defective: decision 1's "re-admit a form by an RFC-0015 amendment with its own adversarial pass" is a forward path form by form, not a revert; the revert is "restore RFC-0015 to its scope at 1356158 and reopen pass 3's B1–B3 as open blocking findings, which re-crosses ADR-0025 decision 7's row" (compare ADR-0017 decision 1's note, "reopen pass 6's finding B1"). Decision 3's "by Lumina" names who, not what: "Lumina reopens any of the five objections; acceptance then waits on its new resolution." Fix both in the revision.

### Ground 6 (not one recommendation): does not hold

One recommendation: profile + mandatory lowering + gate + stop line, with the security part routed.

## Evidence defect (CONSTITUTION 5.4)

The pass-3 findings and the five security objections exist only as the RFC author's summaries in §15.1 and in the ADR's Context. PR #157 has no review and no comment, and the tree has no `debates/` or review file for them. The ADR's central claims ("B1 said ...", "objection 1 said ...") therefore cite no primary source. The revision should attach the review texts (or their harness run ids) under `debates/` so the next judge, the security re-review and Lumina read the objections as written, not as paraphrased.

## Security concern, in full

RFC-0015 §13.2 row T10 (hand-written IR storing to `c[gid]` with no `bounds.check`, launched with a length argument larger than the bound buffer): "Inside the profile, so the verifier accepts it. On the device, the store outside the binding is skipped by the unelided whole-span guard ... The interpreter skips it the same way in a trapped frame and reports a memory-safety error otherwise." §6.3: "a guard never records a trap." So on the device the launch **succeeds** (no trap record, no error) with the write dropped and any such load reading 0, while the interpreter fails the run. R2 excludes such runs from the oracle comparison, and §13.1's asset "device memory outside a launch's buffers" does hold. But §13.1's correctness asset ("no accepted program gives a result that depends on scheduling, driver choices or races without it being flagged") does not hold on the device for a verifier-accepted kernel: nothing flags it. The attacker in §13.1 includes an author of IR, and the frontend is not the only producer. Two cheap closures, either of which also makes the gate's device leg meaningful for this row: (i) a guard failure in an untrapped invocation records a trap of a new kind ("extent") so the launch fails like the interpreter's run; or (ii) the verifier requires every `global` access to be dominated by a `bounds.check` against that parameter's length (making T10 a `gpu_form` error). This is a concern inside decision 3 / objection S1, which is already routed to Lumina; it does not block the ground-3 revision.

## Routing

Ground 3 → the coordinator revises once (3a: where the gate's verifier lives before acceptance and its reconciliation with §16.3 and ADR-0025 decision 4; 3b: campaign numbers; 3c: decision 6 vs ADR-0025 decision 7, with a count), and a fresh judge re-checks. The `security` line is not `none`, so the security part goes to Lumina, as the ADR already provides; this verdict adds the T10 residue to what she sees.
