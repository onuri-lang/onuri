# ADR-0010: Stage 2 plan, budget and stop lines

- **Status:** Accepted
- **Date:** 2026-12-02
- **Decided by:**
  - Lumina (Claude Code session on 2026-12-02): the domains, the Web order, maintenance of embedded and server, the agents per lane, the money budget, and the three goals of the benchmark redesign.
  - Agents under ADR-0007 principle 6: the graduation criteria, the stop lines, the benchmark design, the CI needs, and the readings in decisions 8–10. Lumina accepted the first draft with "이대로 진행" ("proceed as is"). The coordinator's review of #86 changed it under the same principle.
  - Decision 10 (JS shim) is a reading of the constitution. Lumina confirmed it on 2026-12-03 (ADR-0015 decision 4).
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
| **Android** | `cg-a64` (RFC-0010 §3.3): A64 encoder, AAPCS64 lowering, static ELF executables for the oracle, `ET_DYN` shared library for the NDK, JNI and NativeActivity boundaries. `a64-sim`, an A64 subset simulator in Rust, as the local runner (decision 7). |
| **Web** | `cg-wasm` (RFC-0010 §3.4): `domains/web/VALUES.md` with L1 and L2, the module writer, the generated JS shim, the Node.js test host, then lowering. |
| **Core** | (1) the cross-target boundary types RFC, implemented in the frontend and interpreter; (2) the Thumb-2 instruction encoder in Onuri, then the IR parser; (3) a borrow check over IR or typed HIR that lifts RFC-0007 §11. |
| **Measurement** | The benchmark redesign (decision 5) and its run; domain measurements and reference figures (decision 9). |

**The Web gate.** Web lowers IR, or changes lowering code shared with another backend, only after both of these are on `main`:
1. the A64 encoder, with an encoding test for every instruction form it emits;
2. AAPCS64 calls (arguments, returns, callee-saved registers, stack frames), with at least 30 oracle programs that make calls passing.

Item 2 may be shown on `a64-sim` locally. The arm64 CI runner, or the `qemu-aarch64` fallback of decision 7, must confirm the same programs before the gate counts as met.

Before the gate, Web builders work only on the items RFC-0010 §3.4 lists for that phase. If those are done, they may write benchmark tasks with the measurement lane. They do not work in `cg-a64`.

To revert: drop the gate (both lanes lower at once) by a new ADR; or close Web and give its agents to Android.

### 3. Graduation criteria

Each open domain graduates on its own criteria (CONSTITUTION 3.1). Stage 2 as a whole graduates when all four groups are met.

**1. Android** (all required)
- **1a. Oracle.** At least 100 IR/source programs, covering every IR instruction `cg-a64` supports, give the same results as static AArch64 executables as on the interpreter. Required pass rate: 100%, on `a64-sim` and on the arm64 CI runner (or the `qemu-aarch64` fallback of decision 7). The stage-1 oracle programs of `cg-x64` are reused where they fit.
- **1b. Litmus.** L1 (touch cycles the color, survives pause and resume) and L2 (background work, result posted to the UI thread) are built as `.so` files. A test host, built natively on the arm64 runner, loads each `.so` and drives it through the NativeActivity callback table (A1). `cg-a64`'s tests provide stub `libandroid` and `liblog` libraries for the imports. Checks:
  - the framebuffer log and the event trace match the interpreter's;
  - the A4 destroy variant: after the destroy event, the surface is released and no handle survives;
  - the A7 compile error (UI-only API called from a background task) still holds.
- **1c. JNI round trip.** An exported `Java_…` function, loaded by a real JVM with `System.loadLibrary`, takes a `jstring`, reads it through the `JNIEnv` function table, converts it with RFC-0006 §4.9, and returns a new `jstring`. The A5 corpus (precomposed and conjoining Hangul, an IME composition sequence, non-BMP) comes back identical. `JNI_OnLoad` runs.
- **1d. Shared library form.** The L1 `.so` is `ET_DYN`, has no text relocations, aligns every load segment to 16 KiB, and exports exactly its `#[export]` symbols. Its file size is at most 16 KiB. When the program uses no runtime feature, it has no `DT_INIT`/`DT_INIT_ARRAY` work (A6).
- **1e. Frame budget (A2).** L1's touch callback runs no runtime-inserted routine. This is checked on the generated code, as embedded 1c was.

**2. Web** (all required)
- **2a. Values.** `domains/web/VALUES.md` exists with hard constraints, L1 and L2, and stage-0 pass criteria; L1 and L2 run on the interpreter with a simulated host. The other core domains reviewed it for conflicts with their own hard constraints.
- **2b. Oracle.** The same 100-program rule as 1a, on Node.js. Every module passes `WebAssembly.validate`. Required pass rate: 100%.
- **2c. Litmus.** L1 and L2 run on Node.js through the generated JS shim and a test DOM host (no third-party packages). The trace matches the interpreter's.
- **2d. JS round trip.** On Node.js, text from a JS string into Onuri and back is identical on the A5 corpus. Lone surrogates behave as the boundary types RFC says. `i64` crosses as `BigInt`.
- **2e. Size and startup.** The L1 `.wasm` is at most 8 KiB. Its generated shim is at most 4 KiB. When the program uses no runtime feature, the module has no start function and runs nothing before the first export call.

Node.js is the only gating runtime. A run in a headless browser is an optional measurement, recorded if a human adds it to CI.

**3. Core** (all required)
- **3a. Boundary types RFC** decided by ADR, with no unresolved veto from any core domain. Web's advisory opinion is recorded. It is implemented in the frontend and interpreter, and 1c and 2d use it.
- **3b. Thumb-2 encoder in Onuri.** For every program of the `cg-thumb` oracle suite (331 at the start of stage 2), the Onuri encoder gives image bytes identical to the Rust encoder. It runs on the interpreter and on `cg-x64`, and the test runs in CI.
- **3c. Borrow check.**
  - The borrow check is specified by an RFC, or an amendment to RFC-0007 through an RFC, decided by ADR after core-domain review.
  - Views into `Vec` and `Map` buffers compile again (`as_slice`, `&v[a..b]`, `for x in &v`, `&v[i]`).
  - Every use-after-free program found in the four review rounds of PR #71 is rejected and kept as a regression test.
  - Then two independent adversarial reviews in a row find no new accepted program that reads or writes a freed buffer.
  - No program accepted in stage 1 becomes rejected unless it is shown unsafe (ADR-0007 principle 3).
- The IR parser in Onuri is the next component. It is a stage-2 goal, not a criterion.

**4. Benchmark** (all required)
- **4a.** The redesigned benchmark (decision 5) is run, and the result is recorded in `bench/results/<date>/` with every measure.
- **4b. The instrument separates something.** The primary test of decision 5 (final success, Opus 5.5 against the smaller model) gives p < 0.05. If even the models do not separate, the design has failed: 4b is not met, and a new design is written. 4b tests the instrument, using two models. A passed 4b does not mean that the languages separate.
- **4c. Core hypothesis.** With the primary model (Opus 5.5), Onuri's final success is not more than 20 points below the worst of Python, TypeScript and Rust. The smaller model's results are reported, not gated: its failures mostly measure the model's capacity.

Separation between languages is reported as found. It is not a criterion: the result of an honest measurement cannot be required in advance.

To revert: a later ADR changes a criterion (ADR-0007 principle 4); the README table follows it.

### 4. Budget

| Item | Value |
|---|---|
| Money | USD 0 extra: Lumina's Claude Max subscription only (ADR-0007 principle 5) |
| Standing agents | About 15 at once |
| Android | 6: 4 build, 2 review |
| Web | 4–5: 3 build, 1–2 review |
| Core | 3: boundary types RFC, components in Onuri, borrow check |
| Measurement | 2 |
| Embedded, server | No standing agents. Maintenance fixes come from the lane whose change caused them, or from core. |
| Benchmark attempts | Outside the ~15 standing agents. They run when the lanes are quiet, within the limit in decision 5. |
| CI | GitHub Actions; the new jobs in decision 7, added by a human |

Reviewers never review a design they argued for in the same round (CONSTITUTION 7.1). The harness records these worker counts (CONSTITUTION 7.6); this ADR is the decision it needs.

To revert: a new ADR with other numbers; the harness follows it.

### 5. Benchmark design

**Tasks.** 12 new tasks, kept apart from the stage-0 and stage-1 sets:

| Kind | Public | Hidden | Shape |
|---|---|---|---|
| Build | 5 | 3 | A package of at least 4 files (RFC-0008 modules). The Onuri and Rust references are at least 600 non-blank lines. Examples of the kind: an assembler with a linker pass, a small database with an index, a regular expression engine, a protocol state machine with async. |
| Maintenance | 2 | 2 | A working multi-file program of 500–1,000 lines in each language, plus a change request (a new feature, or a bug report with a failing case). Graded on the new cases and on regression cases the change must not break. |

- The task rules of ADR-0008 decision 1 apply: references pass in all four languages; the text's examples match the grader; at least 3 plausible mistakes in each reference fail.
- Hidden tasks live only in `onuri-lang/harness`, and public records give per-language totals for them (ADR-0008 decision 2, as amended below).
- Tasks may use collections. Views into growable collections are allowed only after 3c.

**Amended by ADR-0020 (2026-12-03).** The first guard gave "ceiling, 8/8". ADR-0020 sets a harder task shape (at least 6 files; interacting rules, interleavings, binary formats, resource limits, size, performance), time limits stated in the texts (a step budget for Onuri, wall clocks scaled per language), and a mini guard on two candidates before the 8 build tasks are replaced.

**Replaced by ADR-0053 decision 1 (2026-12-07).** After two Python ceilings, the guard below is replaced by a 4b feasibility probe: the smaller model, one attempt per task × language on the 12 active tasks (the 8 build tasks of the 2026-12-03 ceiling and 4 maintenance tasks), ceiling if fewer than 6 tasks have a failed attempt. ADR-0053 decision 4 makes the #209 fix a condition for grading any Onuri attempt.

**Ceiling and floor guard.** This runs first, before the pilot. The smaller model writes Python for all 8 build tasks, once each, with fix rounds.
- **Ceiling:** 8/8 final success: the tasks are made harder, and the guard runs again.
- **Floor:** 0/8 final success: the tasks are made easier, and the guard runs again.
- Otherwise the pilot (below) follows.

**Protocol.** One fresh agent per task × language × model × run.
- Each attempt runs in its own sandbox directory. It holds the task text, the files of a maintenance task, and the compiler or interpreter for its language. It has no checkout of `onuri` or `onuri-lang/harness`, and no `pilot/` reference.
- **The isolation is real, not by instruction.** The attempt runs in a container, a namespace sandbox (bubblewrap style), as a separate OS user, or in a Claude Code sandbox with read limits. Before the run, a check confirms that an attempt cannot read `~/onuri` or `~/onuri-harness`. The record names the mechanism and the check.
- The agent may write files and run the compiler and the grader. During fix rounds the grader runs only the **visible** cases and shows only their results. For hidden tasks, the split between visible and hidden cases is defined in the harness.
- A **fix round** is one grader run on visible cases followed by an edit. At most 5 rounds.
- After the last round, the program is graded on all cases, hidden ones included. Hidden-case results are never shown to the agent.

**ADR-0008 decision 2 is amended for this protocol.** Stage-1 hidden-task agents ran with no file or shell tools. Stage-2 attempts have tools, so the isolated sandbox and the visible-only grader above take that place. The rest of decision 2 (where tasks and results live, retiring a leaked task) is unchanged.

**Fallback without isolation.** If no isolation mechanism is available, hidden tasks keep ADR-0008's protocol: no file or shell tools, first try only, graded only at the end. Public tasks still use fix rounds. Hidden and public results are then reported apart, and the hidden set gives first-try success only.

**Models.** The primary model is the current one (Claude Opus 5.5 at the time of writing). The smaller one is the smallest Claude model that Claude Code offers under the subscription at the time of the run. The record names both.

**Runs.** 12 tasks × 4 languages × 2 models × 3 runs = 288 attempts.

**Measures**, per language and model:

| Measure | Definition |
|---|---|
| Final success | All cases pass after at most 5 rounds. **Primary.** |
| First-try success | All cases pass before any fix round. |
| Rounds to pass | Fix rounds used until all visible cases pass; 6 if never. |
| Bugs per program | Counted only for programs that pass all cases. Mainly by differential testing: random inputs, program against reference. A bug that a fresh reviewer agent reports (one not told the hypothesis) counts only if a failing input confirms it. |
| Cost | Tokens and wall-clock time per attempt. Reported only; never a separation measure. |

**Statistics, fixed before any data.**
- **Primary test (criterion 4b):** final success, Opus 5.5 against the smaller model, pooled across languages, paired by task. The unit is the task (12 tasks): for each task, the difference in success rate between the models. A two-sided paired permutation test over tasks gives p < 0.05.
- **Secondary tests:** every other comparison, including every language pair under each model, on final success, first-try success, rounds to pass and bugs per program. All are task-clustered: success rates and rounds by a paired permutation test over tasks, bugs by a bootstrap that resamples tasks. Holm correction across the whole secondary family.
- **Power.** Results cluster by task, so the effective sample is closer to 12 tasks than to 36 attempts.
  - The primary test needs at least 6 tasks that differ, all in the same direction, for p < 0.05 (2/64 ≈ 0.031 when only those 6 differ).
  - For comparison, an unclustered Fisher exact test (not the primary test) separates a cell at the ceiling (36/36) from another only if that one is at 30/36 or below. Clustering makes this harder. A secondary result that is not significant is recorded as "no separation shown", not as "equal".
- The record reports every comparison, not only the significant ones.

**Pilot and budget.**
- First, a 16-attempt pilot: 1 build task + 1 maintenance task × 4 languages × 2 models × 1 run. Its token use is extrapolated to the full run.
- The full run must fit within 25% of one week's Max usage. If it does not, it is cut to 2 runs per cell. If that still does not fit, needs-human.

**Limits stated in advance:**
- The Onuri prompt carries the spec; the baselines rely on training data. This is unchanged from stage 1.
- 3 runs per cell are few (see "Power").

To revert: run the stage-1 design (first try, one model), and record criterion 4 as not separating, as ADR-0009 decision 2 says. ADR-0008 decision 2 then applies unamended.

### 6. Stop lines

| Signal | Threshold | Action |
|---|---|---|
| Lane progress | 40 agent work sessions in a lane with no graduation item of that lane met. For Web, sessions count from the gate. | Stop the lane; write a new ADR |
| Web gate wait | Web's pre-gate items are done and the gate is still not met after 20 more Android sessions | needs-human: Lumina decides whether to lift the order |
| Fix attempts | The same oracle mismatch, or the same class of review finding (for example, new use-after-free programs), unresolved after 3 fix attempts | needs-human (Lumina) |
| Usage | Weekly limit reached before half the week, 2 weeks in a row | About 10 agents: Android 4, Web 3, core 2, measurement 1 |
| Benchmark size | The full run does not fit within 25% of a week's Max usage, even at 2 runs per cell | needs-human |
| Benchmark design | 2 designs fail criterion 4b | needs-human |
| Core hypothesis | Criterion 4c broken (primary model) | No stage 3 until a design-review ADR |
| Missing CI | A CI job that decision 7 requires is absent when the first PR that needs it is ready | needs-human (CI is human-owned) |
| Web promotion | Web records "cannot use this" on 2 or more stage-2 core decisions | needs-human: review for promotion to core (CONSTITUTION 6.3), a constitution change |
| Maintenance | Embedded or server needs a change beyond RFC-0010 §3.2 | needs-human |
| JS shim | The shim needs more than decision 10 allows | needs-human |
| Constitution | A lane needs an amendment not covered here | needs-human |

A "work session" is one agent run on one issue, as logged in its PROGRESS.md (ADR-0001). A crossed stop line goes to Lumina (CONSTITUTION 3.4); ADR-0007 does not change that.

To revert: a new ADR with other thresholds. Only Lumina can lift a crossed line.

### 7. Runners and CI needs

**Local runner.** The agents' machine has Node.js v24 through nvm (`~/.nvm/versions/node/v24.11.1`, not on the non-interactive `PATH`, so tools call it by full path), an x86-64 OpenJDK 17, and no QEMU.
- The Android lane builds `a64-sim`, an A64 subset simulator in Rust, as `thumb-sim` was for stage 1. It runs static AArch64 executables with the syscalls the runtime uses.
- `a64-sim` counts locally for the oracle and for the Web gate's 30 programs. The arm64 CI runner, or the `qemu-aarch64` fallback below, confirms every result before a criterion or the gate counts as met.
- The Web lane uses the local Node.js.
- The JNI round trip (1c) and the `.so` test host (1b) need an arm64 machine, so they run only in CI.

To revert: drop `a64-sim` and rely on CI alone, or on `qemu-user` if a human installs it.

**CI.** CI configuration is owned by humans (CONSTITUTION 7.4). No agent edits `.github/`. A human needs to add:

| Job | What it runs | For |
|---|---|---|
| `a64-native` | On a GitHub-hosted arm64 runner (`ubuntu-24.04-arm`, free for public repositories): the `cg-a64` oracle natively, the native test host for L1 and L2, and the JNI round trip on an arm64 OpenJDK from apt | 1a, 1b, 1c, the Web gate |
| `wasm-node` | Node.js LTS (apt or `actions/setup-node`); the `cg-wasm` oracle, `WebAssembly.validate`, L1 and L2 through the shim, the JS round trip | 2b, 2c, 2d |
| `selfhost-thumb2` | `ONURI_SELFHOST_FULL=1 cargo test --release -p cg-thumb --test selfhost`: the Onuri Thumb-2 encoder against the Rust one on every `cg-thumb` oracle image, on the interpreter and natively (the plain `test` job runs it natively and on an interpreter sample) | 3b |

Like `qemu-thumb`, each job prints a fixed pass line, and the job greps for it, so that a skipped test cannot pass silently. If the arm64 runner is not available, `qemu-aarch64` from apt `qemu-user` is the fallback for 1a; 1b and 1c then need a human decision.

Not needed for graduation: an Android emulator job, or a headless browser job. If a human adds one, its results are recorded as measurements.

To revert: none needed; this lists requests, not decisions.

### 8. Reading of the Android VALUES rows (ADR-0007 principle 4)

Some stage "1+" rows of `domains/android/VALUES.md` need an APK and an emulator or device, which stage 2 does not build (RFC-0010 §3.3):
- A2 frame budget measured on a device or emulator;
- L1: frame timing and APK size against the Kotlin baseline;
- L2: no ANR on an emulator.

These rows are read as deferred to stage 3, when APK packaging is in scope. In stage 2, A2 is checked on the generated code (1e), A4 by the destroy variant (1b) and A6 by the `.so` form (1d).

To revert: a later ADR puts APK packaging and an emulator job into stage 2 and adds these rows to criterion 1.

### 9. Reference figures for the ideal (ADR-0007 principle 1)

The measurement lane records, as figures and not as gates:
- the size of an L1 `.so` built from C with the NDK, and of an L1 `.wasm` built with `clang` or `rustc`;
- one speed figure: the time of an oracle program that does real work, Onuri against the same program in C (AArch64) and in Rust (Wasm).

Those outside builds are references only (CONSTITUTION 2.5). They never enter the toolchain or a shipped program.

To revert: stop recording them; nothing depends on them.

### 10. Reading of CONSTITUTION 2.4 for the JS shim (confirmed by Lumina, 2026-12-03)

CONSTITUTION 2.4 accepts "a thin, compiler-generated JS shim for web DOM access". This ADR reads it as allowing only:
- imports and exports between the module and JS;
- the text conversion that DOM calls need;
- scheduling on the JS event loop (callbacks, timers, polling RFC-0003 tasks).

Anything beyond that, such as program logic, a runtime, or a library in JS, crosses the "JS shim" stop line (section 6). This is a reading of the constitution, so it goes to Lumina for confirmation. Work proceeds under it until she answers.

To revert: if Lumina reads 2.4 more narrowly or more widely, update this decision and RFC-0010 §3.4; the shim generator follows.

Confirmed by Lumina on 2026-12-03, together with ADR-0011 decision 6 and the W9 checks of #98 (ADR-0015 decision 4).

## Consequences

- RFC-0010 is decided.
- `domains/web/VALUES.md` is written by the Web lane in stage 2. Web stays advisory (CONSTITUTION 6.3) unless the promotion stop line triggers a review.
- ADR-0008 decision 2 is amended for stage-2 benchmark attempts (decision 5). ADR-0008 carries a note saying so.
- The harness README (lines 15–16, the hidden-task protocol) is updated by a harness PR that cites this ADR.
- The harness needs an `expert-web` agent (advisory) and the worker counts of decision 4 (CONSTITUTION 7.6). That change is made in `onuri-lang/harness` and cites this ADR.
- A third domain may open once Android or Web meets its criteria (CONSTITUTION 3.1), by a new ADR.
- The README status line and its criteria table move to stage 2.
- Known limitations carried from stage 1 are listed in RFC-0010 §3.7.
- The reading in decision 10 was confirmed by Lumina on 2026-12-03 (ADR-0015).

Dissent: none recorded.

To revert: mark this ADR and RFC-0010 superseded by a new stage 2 plan.

## Amendment notes

### 2026-12-03: criterion 2e and the shim's stack guard (reviews of #120)

- **Decided by:** agents (the coordinator of the reviews of #120), under ADR-0007 principle 4 (agents may update stage criteria) and principle 2 (a security hole is blocked before merge, so security comes before size).
- **Change:** criterion 2e's "generated shim at most 4 KiB" no longer counts the shim's **stack guard**. That block is the same in every shim and does not depend on the program. It has its own cap of **1.25 KiB** (1280 bytes, `cg_wasm::shim::STACK_GUARD_MAX`, checked by the `inventory_and_size` test). The rest of L1's shim still counts against 4 KiB.
- **Why:**
  - In V8, `Error.prepareStackTrace` receives `CallSite` objects, and `getThis()` of a Wasm frame is the `WebAssembly.Instance`. That hands the memory and the raw exports to JS (RFC-0011 §4.6, B5-1).
  - The guard closes this route in the shim's realm. It makes `Error.prepareStackTrace` of the intrinsic `%Error%` an accessor that hides the `this` and the function of Wasm frames.
  - With the rest of the hardening in #120, it does not fit in 4 KiB for L1. With the guard, L1's shim is 4513 bytes: the guard is 1178 bytes and the rest is 3335.
- **Scope of the shim.** The guard and the loader's fixed `WebAssembly.Instance.prototype.then` change intrinsics for the whole page. They go beyond the list in decision 10 and the closed list of ADR-0011 decision 6. Both are allowed in the shim's scope: confirmed by Lumina on 2026-12-03 (ADR-0017). They are a separate `ShimKind::Guard` in the shim's inventory (W3).
- **To revert:**
  - Count the guard in the 4 KiB again (the `inventory_and_size` test) and compact the shim until L1 fits.
  - Dropping the guard instead would ship a known security hole, which ADR-0007 principle 2 forbids. That path goes to Lumina.
