# ADR-0048: The agent decisions listed "for Lumina to confirm or revert": confirmed, amended or withdrawn

- **Status:** Accepted on merge (takes effect when ADR-0044 is on `main`)
- **Date:** 2026-12-07
- **Decided by:** the decision agent (for Lumina), under CONSTITUTION 6.7 and ADR-0044 decision 8
- **Applies to:** ADR-0013 decision 13, ADR-0019 to ADR-0043 as listed, ADR-0025's items for Lumina, the coordinator's readings on RFC-0013 stage 4; the lists of `docs/status/2026-12-03.md` and `docs/status/2026-12-04.md`
- **How it was read:** two reader agents digested the ADRs (decisions, stated gaps, revert notes, dissent); the decision agent read ADR-0007, 0010, 0017 and 0025 in full, the passages each row cites, and the pull requests and issues of ADR-0046, 0047 and 0049. A row that rests on a digest only says so in the last column.

## Context

ADR-0017 decision 2, step 4, had agent decisions "reported to Lumina to confirm or revert; work does not wait". The list grew to more than twenty ADRs and none was confirmed. ADR-0044 decision 8 ends the list: the decision agent confirms or reverts what is on it, once, here.

"Confirmed" means: the decision stands as a decision of the project; it no longer waits on anyone. It does not mean the code was reviewed again. Each ADR keeps its own "To revert".

"Stands (not re-read)" marks a row that rests on a reader agent's digest only (last column "digest"): the decision agent did not read that ADR in full, so the row says the decision stands, not that it was confirmed on a reading. It no longer waits on anyone either. These rows are listed for Lumina in `docs/decisions/LOG.md` ("Readings for Lumina to confirm or revert").

## Decision

### 1. The table

| ADR | Verdict | One line of reasoning; what changes | Read |
|---|---|---|---|
| 0013 decision 13 (RFC-0013 accepted after pass 8) | Stands (not re-read) | First pass with no blocking finding, two reviewers; the gate that remains is R3 on the implementation | digest |
| 0017 decision 2 (procedure, readings of 3.4 and 7.5) | Superseded | By ADR-0044 decision 8 and CONSTITUTION v0.3 | full |
| 0019 (Wasm lowering step 1) | Stands (not re-read) | Backend forms; refusals are named errors | digest |
| 0020 (harder build tasks, step budget) | Stands (not re-read), one condition | The Onuri step-cost table of decision 6 was derived by the deciding agent, for one language only. Before a run counts for criterion 4, an agent who did not write it checks the table against measured compiled cost and records the comparison | digest |
| 0021 (Wasm step 2) | Stands (not re-read) | Decisions 1–7 stand. The W9 allowlist entries (`replaceWith`, `click`, `input`) were added by a lane ADR although ADR-0015 decision 3 asks for an RFC; they are ratified here because neither can run code and the review checked W9. Any further entry goes through an RFC amendment with a security review | digest |
| 0021's reading "2d is met at the IR level" | Confirmed | Criterion 2d's text asks for the round trip on Node.js and names no frontend surface; "1c and 2d use it" is 3a's sentence, and 3a keeps it (ADR-0047 decision 1 item 3). Web has met 2a–2e | full (ADR-0010, ADR-0025) |
| 0022 (function-pointer class checks) | Stands (not re-read) | A run-time check where three static attempts were broken; cost stated in instructions | digest |
| 0023 (RFC-0013 stage 2, five readings) | Stands (not re-read) for M1 and M2; decision 5 see 0029 | No verdict changes in shadow mode | digest |
| 0024 (JNI round trip, interim) | Stands (not re-read) | Interim; decision 3 already superseded by ADR-0031; `unsafe`-gated and fail-closed | digest |
| 0025: opening AI/GPU | (Lumina's) | Not on the list | full |
| 0025: Web moves to maintenance; its seats move to AI/GPU | Confirmed | CONSTITUTION 3.1 allows two open domains; Web met its criteria; Android has not | full |
| 0025 decision 10: the reading of CONSTITUTION 2.1 for the GPU host path | Confirmed, with its limits | Decision 2 below | full |
| 0025: everything else marked (agent) | Confirmed | SPIR-V first, group 5, budget, stop lines as written; "needs-human" rows read as ADR-0044 decision 8 says | full |
| 0026 (Android L2, native host) | Stands (not re-read) | A7 by reachability is a compile error for RFC-0011 function pointers. The interim `export_addr` can hide a `ui_thread` export inside `unsafe`, with a backstop only in the test model: tracked (decision 4). Its reading that the system loader is a platform interface agrees with decision 2 | digest |
| 0027 (cg-spirv first subset) | Confirmed, with the gate restated | Decision 8 leaves reads of unwritten memory and out-of-range access undefined on a device. That is acceptable only because no source program reaches a device: `cg-spirv` rejects the frontend's kernels until RFC-0015 is accepted and built (ADR-0025 decision 4). That gate is hereby a condition of this confirmation, not only a sequencing note | digest; ADR-0025 full |
| 0029 (a read never conflicts with a live loan) | Stands (not re-read) for M1 and M2; **the language rule from M3 is not confirmed** | Decision 3 below | digest |
| 0030 (the `Map` seed read) and its two amendments | Stands (not re-read), one change | If `getrandom` and `/dev/urandom` both fail, the seed is silently 0 and hash-flooding resistance is lost with no sign. Changed: that case traps at the `Map`'s creation instead (fail closed). Unreachable on the supported platforms, so it costs nothing there. Filed (decision 4) | digest |
| 0031 (JNI export form) | Stands (not re-read), one condition | Decision 9's minimum of API 23 is stated, not checked. When the writer or the packaging gains a target API level, a level under 23 for a JNI library is a compile error; that is an entry condition of stage 3's APK work. ART behaviour is unverified until an emulator exists (stage 3) | digest |
| 0032 (RFC-0013 stage 3) | Stands (not re-read) | Decision 4's reading of the #71 suite stands: the 30 programs that do not lower get their IR verdict in stage 4, and `ctl` and `w[g(&mut w)]` must be rejected under O2 before M2 (ADR-0049). Decision 5's reading was completed by ADR-0035. Decision 7's exclusion of length loans is settled by ADR-0049 | digest |
| "#175 is a stage-4 entry condition" (coordinator, review of #178) | Confirmed | Met by #182 (ADR-0035) on `main`; its blind spots (#201) are entry conditions in ADR-0049 | full (#201) |
| 0033 (`irsmith` `gpu` profile) | Stands (not re-read) | The 11 NVIDIA mismatches it recorded were isolated and removed by ADR-0039 | digest |
| 0034 (`host.jni`) | Stands (not re-read) | Gaps are in a test oracle, each with an issue and a pinning test | digest |
| 0035 (dynamic loan tracker) | Confirmed | What a clean run does not show (#201; E0505, two-phase reservation, `suspend`, E8) limits the evidence, not the safety of `main`; ADR-0049 fixes what M2 may rest on | digest; #201 full |
| 0036 (length loans, PR #186) | **Withdrawn** | ADR-0049 | full (PR #186 body) |
| 0037 (`std::jni`) | Stands (not re-read) | As amended by ADR-0041 and ADR-0043 | digest |
| 0038 (verifier value types, PR #194) | Stands (not re-read) as a decision; the pull request merges on its own review | It rejects IR whose meaning `spec/ir-v0.md` does not define and on which backends diverged (35 programs). Read against CONSTITUTION 4.5: enforcing the specified meaning is a fix; giving a form a new meaning, or adding a form, is an RFC. The choices the spec had not settled (decisions 2, 5, 8) are written into spec §8 by the same pull request | digest |
| 0039 (two NVIDIA driver defects) | Confirmed | Both workarounds are correct on every driver by the specification text cited; the device stays under test. No judge run was needed. Reporting upstream: ADR-0051 | full (decisions 1–3) |
| 0040 (assignment over a global that owns resources) | Stands (not re-read) | Blocks a double drop shown on `main` | digest |
| 0041 (`std::jni` follow-ups) | Stands (not re-read) | Decision 3 rejects a native that uses a heap collection, a local `Vec` included: correct, since the heap has no lock and natives run on any thread. Winning it back is tracked (decision 4) | digest |
| 0042 (the meter ends every run, PR #197) | Stands (not re-read) as a decision; the pull request merges on its own review | No recorded count changes. Its three known limits had no issue: filed (decision 4) | digest |
| 0043 (C imports) | Confirmed | Decision 6's E3 question is decided by ADR-0047 decision 4 | full (decision 6) |

### 2. CONSTITUTION 2.1 and the GPU host path

Confirmed, as ADR-0025 decision 10 reads it: the Vulkan loader (`libvulkan.so.1`), the installed Vulkan drivers and the system dynamic linker are interfaces the platform provides. The C library enters the process as their dependency; the program imports nothing from it.

Why: 2.1 allows "interfaces the operating system or platform provides". On Linux the vendor's driver is the only interface to a GPU, and the loader is the documented way to reach it, as `libandroid.so` is for a NativeActivity (ADR-0010) and the JVM's table is for JNI. Onuri still emits its own SPIR-V and links nothing in (2.2, 2.3).

Limits of the reading:
- the host executable's only `DT_NEEDED` entry is the loader, bound dynamically, never bundled or linked from an archive (ADR-0025 decision 4's hardening list);
- it does not cover any other user-space library. A PTX path through `libcuda.so.1` gets its own reading when that lane opens.

So criterion 5d can count once it is built.

To revert: a new ADR reads 2.1 as excluding the loader; 5d is then rewritten around another host path (ADR-0025 decision 10's own revert).

### 3. ADR-0029's language rule from M3 goes through the RFC

ADR-0029 makes plain reads under a live `&mut` compile from M3, and says itself that this is "the second place … where Onuri's rule is weaker than Rust's exclusivity" and that it changes `spec/syntax-v0.md` §6.

- **Confirmed for M1 and M2.** The IR check may implement it now: in M1 it changes no verdict, and in M2 a program compiles only if the old checker accepts it too. It is what lets the program `a41`, which stage 1 accepted and which is safe, stay accepted (criterion 3c, last item; ADR-0007 principle 3).
- **Not confirmed as the language's rule after M3.** That is a change of the memory model's surface, so it needs RFC-0013 amended by its process before M3 (CONSTITUTION 6.2): an adversarial pass on the amended text and the core domains' review. The amendment must state two costs that ADR-0029 does not weigh: backends can then never derive a no-alias fact from `&mut` on a CPU target (the "small and fast binaries" ideal), and a program's result depends on evaluation order in more places. It must also say what an agent trained on Rust's rule will see.
- This is an entry condition of M3, not of M2 (ADR-0049 lists it).

Why not revert now: reverting makes `a41` a blocker under R4 again, with no gain while the old checker still decides.

To revert: after M3, the rule can only be tightened by an edition-style change, which is why it gets its pass before M3.

### 4. Gaps that had no issue

The digests found gaps that ADRs state but no issue tracks (ADR-0007 principle 2: a tracked defect has a way to block it later). One tracking issue lists them with the ADR and section of each: the conservative any-thread root rule (ADR-0022); `export_addr` hiding a `ui_thread` export (ADR-0026 decision 3); the seed-0 fallback, changed to a trap (ADR-0030); the API 23 floor (ADR-0031 decision 9); the unmeasured cost of ADR-0032 decision 1's generator changes; the trusted exemption of receiver pointers across a destructor (ADR-0036 decision 4, now ADR-0049's subject); natives and heap collections (ADR-0041 decision 3); the meter's three known limits (ADR-0042); the step-cost table check (ADR-0020).

### 5. Missing "To revert" notes

ADR-0019 decision 7, ADR-0022 (per decision), ADR-0031 decisions 7–9 and ADR-0035 decisions 2, 3, 5, 6 and 7 have no note. Until each ADR is next edited, the revert of such a decision is: revert the commits of its implementing pull request for that part and restore the rule it replaced. The author adds the note at the next edit.

## Consequences

- The status page's "For Lumina to confirm or revert" list is closed. No such list is kept (ADR-0044 decision 6).
- `README.md`'s Web row drops "listed for Lumina to confirm or revert", and its group 5 row drops the wait on 2.1's reading, at the next status page.
- ADR-0036 is not merged; PR #186 is closed as ADR-0049 says.
- Measurements: none new. Two are owed: ADR-0020's table check, ADR-0032 decision 1's cost.

Dissent: none recorded by the authors of the listed ADRs. The reader agents flagged tension in ADR-0020, 0021, 0026, 0027, 0029, 0030, 0031, 0035, 0036, 0038 and 0042; each flag is answered in the table or in decisions 2–5.

## To revert

Any row: a `decision-needed` request, or Lumina's word; the listed ADR's own "To revert" then applies. All of it: mark this ADR superseded; the rows go back to "decided by an agent, unconfirmed", and work continues as before, since nothing waited on them.
