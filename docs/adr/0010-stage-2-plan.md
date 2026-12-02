# ADR-0010: Stage 2 plan, budget and stop lines

- **Status:** Accepted
- **Date:** 2026-12-02
- **Decided by:**
  - Lumina (Claude Code session on 2026-12-02): the domains, the Web order, maintenance of embedded and server, the agents per lane, the money budget, and the three goals of the benchmark redesign.
  - Agents under ADR-0007 principle 6: the graduation criteria, the stop lines, the benchmark design and the CI needs. Lumina accepted them with "이대로 진행" ("proceed as is").
- **Required by:** CONSTITUTION 3.3 (budget, criteria and stop lines by ADR before a stage starts); ADR-0009 decision 3
- **Scope:** RFC-0010

## Context

Stage 1 graduated on 2026-12-02 (ADR-0009). RFC-0010 sets the scope of stage 2:
- Android (AArch64 `.so`, JNI) and Web (Wasm, JS boundary) as the two open domains;
- Web's lowering after Android's encoder and calling convention;
- embedded and server in maintenance;
- a core lane (boundary types, components in Onuri, borrow check) and a measurement lane (benchmark redesign).

Each decision below has a "To revert" note (ADR-0007).

## Decision

### 1. Domains and maintenance

Android and Web are the open domains of stage 2. Embedded and server are in maintenance, as RFC-0010 §3.2 defines it: bug fixes and oracle upkeep only, no new domain features.

To revert: a later ADR reopens embedded or server. Under CONSTITUTION 3.1, one of Android or Web must first meet its criteria (section 3) or move to maintenance.

### 2. Lanes and the Web gate

| Lane | Deliverable |
|---|---|
| **Android** | `cg-a64` (RFC-0010 §3.3): A64 encoder, AAPCS64 lowering, static ELF executables for the oracle, `ET_DYN` shared library for the NDK, JNI and NativeActivity boundaries. |
| **Web** | `cg-wasm` (RFC-0010 §3.4): `domains/web/VALUES.md` with L1 and L2, the module writer, the generated JS shim, the Node.js test host, then lowering. |
| **Core** | (1) the cross-target boundary types RFC, implemented in the frontend and interpreter; (2) the Thumb-2 instruction encoder in Onuri, then the IR parser; (3) a borrow check over IR or typed HIR that lifts RFC-0007 §11. |
| **Measurement** | The benchmark redesign (decision 5) and its run; domain measurements. |

**The Web gate.** Web lowers IR, or changes lowering code shared with another backend, only after both of these are on `main`:
1. the A64 encoder, with an encoding test for every instruction form it emits;
2. AAPCS64 calls (arguments, returns, callee-saved registers, stack frames), with at least 30 oracle programs that make calls passing on `qemu-aarch64` or a native arm64 runner.

Before the gate, Web builders work only on the items RFC-0010 §3.4 lists for that phase. If those are done, they may write benchmark tasks with the measurement lane. They do not work in `cg-a64`.

To revert: drop the gate (both lanes lower at once) by a new ADR; or close Web and give its agents to Android.

### 3. Graduation criteria

Each open domain graduates on its own criteria (CONSTITUTION 3.1). Stage 2 as a whole graduates when all four groups are met.

**1. Android** (all required)
- **1a. Oracle.** At least 100 IR/source programs, covering every IR instruction `cg-a64` supports, give the same results as static AArch64 executables (on `qemu-aarch64` or a native arm64 runner) and on the interpreter. Required pass rate: 100%. The stage-1 oracle programs of `cg-x64` are reused where they fit.
- **1b. Litmus.** L1 (touch cycles the color, survives pause and resume) and L2 (background work, result posted to the UI thread) are built as `.so` files and driven by a test host through the NativeActivity callback table (A1). The framebuffer log and the event trace match the interpreter's. The A7 compile error (UI-only API called from a background task) still holds.
- **1c. JNI round trip.** An exported `Java_…` function, loaded by a real JVM with `System.loadLibrary`, takes a `jstring`, reads it through the `JNIEnv` function table, converts it with RFC-0006 §4.9, and returns a new `jstring`. The A5 corpus (precomposed and conjoining Hangul, an IME composition sequence, non-BMP) comes back identical. `JNI_OnLoad` runs.
- **1d. Shared library form.** The L1 `.so` is `ET_DYN`, has no text relocations, aligns every load segment to 16 KiB, exports exactly its `#[export]` symbols, and is at most 16 KiB on disk. When the program uses no runtime feature, it has no `DT_INIT`/`DT_INIT_ARRAY` work (A6).
- **1e. Frame budget (A2).** L1's touch callback runs no runtime-inserted routine. This is checked on the generated code, as embedded 1c was.

**2. Web** (all required)
- **2a. Values.** `domains/web/VALUES.md` exists with hard constraints, L1 and L2, and stage-0 pass criteria; L1 and L2 run on the interpreter with a simulated host. The other core domains reviewed it for conflicts with their own hard constraints.
- **2b. Oracle.** The same 100-program rule as 1a, on Node.js. Every module passes `WebAssembly.validate`. Required pass rate: 100%.
- **2c. Litmus.** L1 and L2 run on Node.js through the generated JS shim and a test DOM host (no third-party packages). The trace matches the interpreter's.
- **2d. JS round trip.** Text from a JS string into Onuri and back is identical on the A5 corpus. Lone surrogates behave as the boundary types RFC says. `i64` crosses as `BigInt`.
- **2e. Size and startup.** The L1 `.wasm` is at most 8 KiB. Its generated shim is at most 4 KiB. When the program uses no runtime feature, the module has no start function and runs nothing before the first export call.

**3. Core** (all required)
- **3a. Boundary types RFC** decided by ADR. Android (veto) reviewed it, with no unresolved veto. Web's advisory opinion is recorded. It is implemented in the frontend and interpreter, and 1c and 2d use it.
- **3b. Thumb-2 encoder in Onuri.** For every program of the `cg-thumb` oracle suite (331 at the start of stage 2), the Onuri encoder gives image bytes identical to the Rust encoder. It runs on the interpreter and on `cg-x64`, and the test runs in CI.
- **3c. Borrow check.** Views into `Vec` and `Map` buffers compile again (`as_slice`, `&v[a..b]`, `for x in &v`, `&v[i]`). Every use-after-free program found in the four review rounds of PR #71 is rejected and kept as a regression test. Then two independent adversarial reviews in a row find no new accepted program that reads or writes a freed buffer. No program accepted in stage 1 becomes rejected unless it is shown unsafe (ADR-0007 principle 3).
- The IR parser in Onuri is the next component. It is a stage-2 goal, not a criterion.

**4. Benchmark** (all required)
- **4a.** The redesigned benchmark (decision 5) is run, and the result is recorded in `bench/results/<date>/` with every measure.
- **4b. The instrument separates something.** At least one measure separates the two models (decision 5, "Separation"). If even the models do not separate, the design has failed: it is not met, and a new design is written.
- **4c. Core hypothesis.** For each model, Onuri's final success (after fix rounds) is not more than 20 points below the worst of Python, TypeScript and Rust.

Separation between languages is reported as found. It is not a criterion: the result of an honest measurement cannot be required in advance.

To revert: a later ADR changes a criterion (ADR-0007 principle 4); the README table follows it.

### 4. Budget

| Item | Value |
|---|---|
| Money | USD 0 extra: Lumina's Claude Max subscription only (ADR-0007 principle 5) |
| Agents | About 15 at once |
| Android | 6: 4 build, 2 review |
| Web | 4–5: 3 build, 1–2 review |
| Core | 3: boundary types RFC, components in Onuri, borrow check |
| Measurement | 2 |
| Embedded, server | No standing agents. Maintenance fixes come from the lane whose change caused them, or from core. |
| CI | GitHub Actions; the new jobs in decision 7, added by a human |

Reviewers never review a design they argued for in the same round (CONSTITUTION 7.1). The harness records these worker counts (CONSTITUTION 7.6); this ADR is the decision it needs.

To revert: a new ADR with other numbers; the harness follows it.

### 5. Benchmark design

**Tasks.** 12 new tasks, kept apart from the stage-0 and stage-1 sets:

| Kind | Public | Hidden | Shape |
|---|---|---|---|
| Build | 5 | 3 | A package of at least 4 files (RFC-0008 modules). The Onuri and Rust references are at least 600 non-blank lines. Examples of the kind: an assembler with a linker pass, a small database with an index, a regular expression engine, a protocol state machine with async. |
| Maintenance | 2 | 2 | A working multi-file program of 500–1,000 lines in each language, plus a change request (a new feature, or a bug report with a failing case). Graded on the new cases and on regression cases the change must not break. |

- The rules of ADR-0008 apply: references pass in all four languages; the text's examples match the grader; at least 3 plausible mistakes in each reference fail; hidden tasks live only in `onuri-lang/harness`, and public records give per-language totals for them.
- Tasks may use collections. Views into growable collections are allowed only after 3c.
- **Ceiling guard.** Before the full run, the smaller model writes Python for 3 build tasks, once each. If all 3 pass on the first try, the tasks are made harder before the run.

**Protocol.** One fresh agent per task × language × model × run.
- The agent may write files and run the compiler and the grader on the **visible** cases only. Hidden cases are never shown.
- A **fix round** is one grader run on visible cases followed by an edit. At most 5 rounds.
- After the last round, the program is graded on all cases.

**Models.** The current model (Claude Opus 5.5 at the time of writing) and a smaller one: the smallest Claude model that Claude Code offers under the subscription at the time of the run. The record names both.

**Runs.** 12 tasks × 4 languages × 2 models × 3 runs = 288 attempts.

**Measures**, per language and model:

| Measure | Definition |
|---|---|
| First-try success | All cases pass before any fix round. |
| Final success | All cases pass after at most 5 rounds. |
| Rounds to pass | Fix rounds used until all visible cases pass; 6 if never. |
| Reviewer bugs | A fresh reviewer agent, which is not told the hypothesis, reads each final program and lists bugs. A bug counts only if another agent writes an input on which the program and the reference differ. Reported per 1,000 lines. |
| Cost | Tokens and wall-clock time per attempt. |

**Separation.** Two cells (two languages under one model, or two models under one language) are separated on a measure when:
- for success rates: a two-sided Fisher exact test gives p < 0.05;
- for rounds and reviewer bugs: the 95% bootstrap interval of the difference in means, resampling tasks, excludes 0.

These tests are fixed now, before any data. The record reports every pair, not only the separated ones.

**Limits stated in advance:**
- The Onuri prompt carries the spec; the baselines rely on training data. This is unchanged from stage 1.
- 3 runs per cell are few. One failure moves a 36-attempt rate by about 3 points.

To revert: run the stage-1 design (first try, one model) and record criterion 4 as not separating, as ADR-0009 decision 2 says.

### 6. Stop lines

| Signal | Threshold | Action |
|---|---|---|
| Lane progress | 40 agent work sessions in a lane with no graduation item of that lane met. For Web, sessions count from the gate. | Stop the lane; write a new ADR |
| Web gate wait | Web's pre-gate items are done and the gate is still not met after 20 more Android sessions | needs-human: Lumina decides whether to lift the order |
| Fix attempts | The same oracle mismatch, or the same class of review finding (for example, new use-after-free programs), unresolved after 3 fix attempts | needs-human (Lumina) |
| Usage | Weekly limit reached before half the week, 2 weeks in a row | About 10 agents: Android 4, Web 3, core 2, measurement 1 |
| Benchmark size | The run does not fit in the measurement lane's share of one week | Cut to 2 runs per cell first; below 2 runs, needs-human |
| Core hypothesis | Criterion 4c broken for either model | No stage 3 until a design-review ADR |
| Maintenance | Embedded or server needs a change beyond RFC-0010 §3.2 | needs-human |
| Constitution | A lane needs an amendment not covered here (for example, promoting Web to core, or a JS shim beyond 2.4) | needs-human |

A "work session" is one agent run on one issue, as logged in its PROGRESS.md (ADR-0001). A crossed stop line goes to Lumina (CONSTITUTION 3.4); ADR-0007 does not change that.

To revert: a new ADR with other thresholds. Only Lumina can lift a crossed line.

### 7. CI needs (human-owned)

CI configuration is owned by humans (CONSTITUTION 7.4). No agent edits `.github/`. A human needs to add:

| Job | What it runs | For |
|---|---|---|
| `a64-native` (preferred) | On a GitHub-hosted arm64 runner (`ubuntu-24.04-arm`, free for public repositories): the `cg-a64` oracle natively, L1 and L2 through the test host, and the JNI round trip on an arm64 JDK (OpenJDK from apt) | 1a, 1b, 1c |
| `qemu-aarch64` (fallback) | `qemu-user` from apt; the `cg-a64` oracle as static executables. Needed only if the arm64 runner is not available. | 1a |
| `wasm-node` | Node.js LTS (apt or `actions/setup-node`); the `cg-wasm` oracle, `WebAssembly.validate`, L1 and L2 through the shim, the JS round trip | 2b, 2c, 2d |
| existing `test` | also runs the Onuri Thumb-2 encoder against the Rust one on the `cg-thumb` oracle | 3b |

Like `qemu-thumb`, each job prints a fixed pass line, and the job greps for it, so that a skipped test cannot pass silently.

Locally, the agents' machine has neither `qemu-aarch64` nor Node.js. A human installing `qemu-user` and Node.js LTS there would let agents run the oracles before CI. Without them, the lanes write a local runner (as `thumb-sim` was for stage 1) or rely on CI.

Not needed for graduation: an Android emulator job. If a human adds one, its results are recorded as measurements.

To revert: none needed; this lists requests, not decisions.

## Consequences

- RFC-0010 is decided.
- `domains/web/VALUES.md` is written by the Web lane in stage 2. Web stays advisory (CONSTITUTION 6.3).
- The harness needs an `expert-web` agent (advisory) and the worker counts of decision 4 (CONSTITUTION 7.6). That change is made in `onuri-lang/harness` and cites this ADR.
- A third domain may open once Android or Web meets its criteria (CONSTITUTION 3.1), by a new ADR.
- The README table of graduation criteria moves to these criteria once ADR-0009 is merged.
- Known limitations carried from stage 1 are listed in RFC-0010 §3.7.

Dissent: none recorded.

To revert: mark this ADR and RFC-0010 superseded by a new stage 2 plan.
