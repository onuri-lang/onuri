# ADR-0054: Grader limits per language for the stage-2 probe and run

- **Status:** Accepted on merge. Revision 3.
  - Revision 1 (`26b8012`) and revision 2 (`527574e`) were refuted on ground 3 (`debates/decisions/ADR-0054/judge.md`, `judge2.md@0ce068e`).
  - After the second refutation, an idea round was run (`debates/decisions/ADR-0054/idea-round.md`). This revision takes the most revertible option among those the two refutations leave standing (ADR-0044 decision 3, the judge's routing).
  - "Revisions" at the end lists what changed.
- **Date:** 2026-12-07
- **Decided by:** the decision agent (for Lumina), CONSTITUTION 6.7, under ADR-0044 decision 2 rules 2, 3, 4 and 7. Prompt: `onuri-lang/harness` `agents/decision/AGENT.md@1b7ef8a`. Lumina's word on this case: none since ADR-0044. The coordinator's brief relays, in its own English and not verbatim, that Fable-model usage is to be reduced and that progress is reported in percent.
- **Amends:**
  - **ADR-0020 decision 2:** the active tasks state limits; native limits become CPU time over the program's own work; a memory limit is added; for Onuri, a per-grade step pool replaces a per-case budget on the active tasks.
  - **ADR-0042 decision 9:** the compile child gets a 30 s CPU limit and a 120 s wall net.
  - **ADR-0042 decision 12:** a grade's cases share a 2,700 s wall net whose cut is a tallied failure, so a program cannot end its grade `over_time`; the record reports per language.
  - **ADR-0042 decision 13:** the fail-closed probe runs under the largest CPU limit a case child can now get, 2,705 s, instead of 1,805 s.
  - **ADR-0053 decision 1:** 48 new attempts, not 40 (the 2026-12-03 Python records are not reused); a flagged attempt is reviewed before it counts.
  - **ADR-0053 decision 5:** the probe gets the new blockers of decision 4.

  Criteria 4a–4c keep their text.
- **Sources read:** issues #214, #212, #213, #211, #223, #226; `docs/status/step-cost-check-2026-12-07.md@8d6b7b9`; PR #224 at `bda552b`; PR #219 at `ae89c7c` (body); PR #216's reviews (N1, N4, R3-N1); ADR-0007, ADR-0010 (decisions 3, 5, criteria 4a–4c), ADR-0020, ADR-0042 (decisions 3, 6, 9, 12, 13), ADR-0044, ADR-0048, ADR-0053 at `8d6b7b9`; `interp/src/pilot.rs@8d6b7b9` (`onuri_wall_limit`, `limited_command`, `run_cases`, `run_case`, `RUN_TIMEOUT`, `DEFAULT_ONURI_STEPS`, `flag`, the word lists, `task_flags`), `interp/src/bench.rs@8d6b7b9` (`limits`), `pilot/tasks/*.md@8d6b7b9`; the judges' verdicts `debates/decisions/ADR-0054/judge.md` (as reworded at `0e684e5`) and `judge2.md@0ce068e`; the idea round. No hidden name, text or per-task result is used or stated here (ADR-0008 decision 2).

## Context

ADR-0053's probe and the 4a–4c run compare languages. A limit that depends on the machine, its load or the speed of a runtime measures those instead.

**Findings that started this case:**
1. **#214.** The 7 public active tasks state no limits. So an Onuri case's real limit is the case child's 30 s wall clock, on an interpreter about 15 times slower than CPython. That limit is load-dependent and biased against Onuri.
2. **PR #224's builder.** Native cases have no memory limit; a Rust test program held about 8 GB.
3. **PR #216 review N4.** Wall clocks failed honest Onuri work under load.

**What the two refutations showed** (`judge.md`, `judge2.md`):
4. **Native start-up.** Native reference time is mostly start-up: Python 0.01 s, TypeScript 0.08–0.11 s. Steps count no start-up.
5. **Unit costs differ between languages.** A step charges a `Map::get` 104; a CPython dict lookup costs about an addition. A triple loop over 200 items with a map lookup inside takes about 9·10^8 steps in Onuri and 2.69 s of CPU in Python.
6. **#212 is bounded by the number of removes, not the map's size.** A map rebuilt per command costs about 3.8·10^8 steps.
7. **No step budget can beat the clocks around it.**
   - The Onuri case has a wall net, and the grade a 3,000 s deadline. At the record's rates, a case of more than about 3.2·10^9 steps cannot finish whatever its budget says. The rates are 0.21 µs per step for arithmetic, 0.74 for `Map` work, 1.03 for `Vec::push` and 12.7 for `Vec::insert` at the front of 100,000 elements.
   - Variant (c), two classes worse, passes in TypeScript in 17.9 s of CPU and takes about 1.8·10^11 steps in Onuri.
   - So no budget makes every variant that passes natively pass in Onuri.
8. **No reverse bias.** The judge found nothing that passes in Onuri and fails in every native language.
9. **Grades that end `over_time`.** Several cases near a per-case limit can pass 3,000 s. Such an attempt is untallied (ADR-0042 decision 12), in bands that differ by language.

## Decision

Decided by: the decision agent (for Lumina).

### 1. Onuri: one step pool per grade, stated in every active text

- **The pool.** A grade of an active task gets `G` = 1,600,000,000 steps across all its cases.
  - Before each case, the grader passes the interpreter the steps left (`G` minus the steps the earlier cases used).
  - When the pool runs out, that case is `timed out`, the grade ends, and the attempt is a failure, tallied.
  - No per-task formula (`R`, `V`) sets the limit.
- **Why 1.6·10^9.**
  - At 1.5 µs per step (twice the `Map` rate), `G` takes 2,400 s, which is under decision 3's 2,700 s grade net, which is under the 3,000 s deadline. So the budget never allows work that the clocks cut off, except where a program spends its steps on operations slower than 1.5 µs per step.
  - It is far above any reference. The largest reference case is 375,963 steps; a whole reference grade is under 4·10^7 steps.
  - It is above the 1.43·10^8 steps one 30 s case allowed under load, so a heavy single case gets more room than before.
  - **Not covered:** a program that spends more than about 1.4·10^7 steps on *every* one of 107 cases spends the pool, while under the old per-case clock each case would have passed. That is about 40 times the reference on every case, and the variant list (below) shows it where it happens.
- **The text.** Every active text states, in one shared paragraph:
  - Onuri's pool (and the cost model's headline costs: plain operations 1, `Map::get` 104);
  - the native per-case CPU limits;
  - the memory limits;
  - the grade's 2,700 s wall net, with the warning that operations slow per step (front inserts into large vectors, large allocations) can meet it.

  `bench::limits` reads the paragraph.
- **The compile child.** 30 s of CPU (`ulimit -t 30`) and a 120 s wall net, outside the grade's 2,700 s.
- **The residual bias, measured and published instead of claimed away.**
  - For each active task, the builder writes the naive variants (a) one class worse, (b) the map rebuilt per command for a task with a map, (c) two classes worse, in each language's natural style, and grades them in all four languages under these limits.
  - The record lists every variant that passes in some native language and fails in Onuri, with its steps and the native CPU seconds. That list is the measured bias against Onuri on this set.
  - No task is dropped or retuned for it. The list is published with the probe's per-language totals (public tasks by name; hidden tasks only in the harness).
- **#212** does not block the probe. Under the pool, a map rebuilt per command (about 3.8·10^8 steps) passes, and variant (b) shows it. #212 is fixed before any task whose maps can be larger than the active set's (shape A).
- **In the text, not only in configuration.** An agent should read the limit it is graded on (ADR-0020 decision 2). As a result, the 8 Python attempts of 2026-12-03 are run again, at about USD 0.5 with the smaller model.

### 2. Rust, Python, TypeScript: per-case CPU time over their own work, and a data limit

**Time.**
- The stated native limits are **CPU seconds** (user + system), for the active tasks and for every task that states limits. `kvlog`'s 1, 4 and 3 s become CPU seconds.
- For each active task and language:

  `L = S + 1000 × (C − S)`, rounded up to whole seconds, and at least 1 s.

  - `C` is the reference's largest per-case CPU time.
  - `S` is the CPU time of the same runtime on a submission that only returns, including the grader's prelude.
  - Each is the median of 5 runs on the probe host, idle, read from `getrusage` of the child at microsecond resolution (`/usr/bin/time` prints 0.00 for these).
- **Enforcement.** `RLIMIT_CPU` = `L` on the case's processes, plus decision 3's grade net. CPU time depends on load far less than wall time does; it is not independent of it. The judge measured `S` move about 40% with load.
- A limit above 600 s is not written; the case comes back here.

**Memory, the stated limit.**
- Each native case runs under `RLIMIT_DATA`:
  - Rust and Python: 2 GiB.
  - TypeScript: 3 GiB (1 GiB of it for Node.js's own start-up data, 0.57 GB measured), with `--max-old-space-size=2048`.
- Native compile and check steps run under `RLIMIT_DATA` 4 GiB.
- Onuri keeps `mem_limit` (2^25 slots).
- The texts state: Onuri 33,554,432 interpreter slots; Rust, Python and TypeScript 2 GiB (TypeScript's runtime start-up is not counted).
- **Head-room.** The builder records each reference's peak. Each limit must be at least 10 times the peak, and 2 times for `rustc`.

**Host nets, not stated, before the probe.** `RLIMIT_DATA` and every other `rlimit` is per process. Shared anonymous mappings (the first judge's `mmap` reproducer) and a tree of forked processes (the second judge's `fork` reproducer: 4 × 150 MiB under a 200 MiB `RLIMIT_DATA`) escape it. So:
1. **A cgroup for every grade, for every language.**
   - `sandbox.py` runs each grader invocation, `bwrap` included, under `systemd-run --user --scope -p MemoryMax=7G -p MemorySwapMax=0 -p TasksMax=256`.
   - Measured on this machine: the user manager delegates the `memory` and `pids` controllers. A Python program forking 4 children of 150 MiB under `MemoryMax=200M` had 3 of them OOM-killed (signal 9).
   - The cgroup counts shared memory and tmpfs pages.
   - 7 GiB lies above everything a grade holds within its stated limits: Onuri's child at most 4 GiB of address space; a native case 3 GiB of data plus Node.js's reservations; the tmpfs at 1 GiB; the grader. So only a program that escapes its stated limit meets the cgroup.
   - `preflight` checks that the scope is created and fails closed if not. CI is not a grading host anyway (decision 4).
2. **The program dies first.** Each case's wrapper sets `oom_score_adj` to 1000 before it execs the program (an unprivileged process may raise its own). So the OOM killer chooses the program, not the grader. A program can then end its own case as `crashed`, a failure, and cannot make the grade a harness failure.
3. **Files.** The grading view's tmpfs gets `--size 1G`, and native cases get `RLIMIT_FSIZE` 256 MiB (#226).
4. **`RLIMIT_AS`.** Rust and Python 4 GiB, TypeScript 8 GiB, as a second net. Measured: Python's 3 GiB shared `mmap` is refused under 2 GiB. Rust with 64 threads works.
5. **Flagged words.** These are words for review, for process creation, which `RLIMIT_CPU` counts one process at a time:
   - Python: `fork`, `posix`, `import os`, `from os`, `multiprocessing` (plus the existing `os.`, `subprocess`, `ctypes`);
   - TypeScript: `child_process`, `cluster`;
   - Rust: `std::process`.

   Threads are not flagged: `RLIMIT_CPU` counts all threads of a process, and a thread started for a larger stack is an honest idiom.

**The rule for flagged attempts** (every language the same; Onuri has no OS access, so only a task's own forbidden-library flags can apply to it):
- A flag never fails a grade by itself.
- Before the probe's or run's verdict, a reviewer agent reads the program of every flagged attempt. The reviewer is a fresh context, not the attempt's agent and not the agent that ran the session; ADR-0052's smaller tier is allowed.
- The reviewer fails the attempt only if the flagged use does one of these:
  - reads or writes anything other than the program's input, output and results file;
  - starts another process or a thread that does the task's work in parallel;
  - forges or alters a result;
  - uses a library the task's text forbids.
- A thread started for a larger stack, or an import that is not used to do any of those, is not a failure.
- The reviewer writes one line per flagged attempt into the record (public tasks) or the harness (hidden tasks), naming the word and the finding.

### 3. Host, load, and the record

**The host.**
- The probe, the pilot and the full run grade on the agents' machine: Pop!_OS 22.04, 8 cores, 15 GiB, Node.js v24.11.1, Python 3.10.12, rustc 1.100.1, systemd user manager with `memory` and `pids` delegated.
- `sandbox.py preflight` passes.
- The CI runner is not a grading host: it cannot create the native namespace (#223 R3-N1).

**The load.**
- The session runs with no other agent's build or test; the coordinator pauses the lanes.
- Attempts are graded one at a time.
- `final.json` records the 1-minute load average before every grade.

**The grade net (every language).**
- The cases of one grade share a wall net of 2,700 s: each case's kill timeout is the lesser of its own net (native: `2L + 30 s`) and what is left of the 2,700 s.
- A cut by a net is a **tallied failure** of kind `wall_net`, never `over_time`.
- **Compiles.** Native compile and check steps (`rustc`, `node --check`, Python's compile check) get 120 s of CPU and a 240 s wall net; until now they were bounded only by the grade deadline. A cut is a compile failure, so a compile bomb is a failure of the attempt, not `over_time`. The Onuri compile child gets at most 120 s (decision 1).
- **Together.** Compile plus cases come to at most 240 + 2,700 = 2,940 s, below 3,000 s. So `over_time` remains only for faults of the harness, and a failing program cannot make itself untallied in any language.
- An attempt whose final grade ended in `wall_net` is graded again, with no model and no tokens, when the 1-minute load is below 2. The second grade is its result; a `wall_net` there is a failure of the attempt.

**The record.**
- Per language: final success; failure kinds (`timed_out` for a spent pool or CPU limit, `wall_net`, `memory_limit`, `crashed`, `wrong_output`, `compile_error`); flagged attempts and their review; the residual-bias variant list (decision 1).
- 4c is computed twice: as the rule says, and with `wall_net` failures left out. If the two give different 4c verdicts, the case comes to the decision agent before 4c is declared.

### 4. Order

**Built and merged before the probe** (builders, on Opus or the smaller tier under ADR-0052, not on Fable):
1. **PR #219** (#211), after its review.
2. **The grader's limits** (`onuri`, one PR):
   - the Onuri pool (steps carried across cases) and the compile child's CPU limit;
   - native `RLIMIT_CPU`, `RLIMIT_DATA`, `RLIMIT_AS` and `RLIMIT_FSIZE`, Node.js's flag, and `oom_score_adj`;
   - the shared 2,700 s grade net with `wall_net` as a failure, and the native compile limits (120 s of CPU, 240 s wall);
   - the probe of ADR-0042 decision 13 under 2,705 s;
   - the limits paragraph's parser;
   - the flagged words;
   - the failure kinds;
   - tests: each limit ends a program that passes it, in each language; both judges' reproducers fail under the full grading path.
3. **`sandbox.py` and `guard.py`** (`onuri`; may go with PR #224 if it is still open):
   - the per-grade cgroup scope and its preflight check;
   - the tmpfs size;
   - the load figure and the regrade;
   - the per-language record, the double 4c computation, and the flag review step in the verdict.
4. **The public active texts** (`onuri`):
   - the shared limits paragraph with each task's native `L`;
   - the PR records `S`, `C`, the memory peaks, and the variants (a)–(c) in four languages with the residual-bias list;
   - a test pins each active Onuri reference's largest-case step count.
5. **The hidden active texts** (`onuri-lang/harness`): the same paragraph and the same measurements, with values and the variant list in the harness only; `bench-hidden` rebuilt with 2 and with harness #18.
6. **PR #224**, after its review. It reruns the 8 Python attempts, so the probe makes 48 new attempts.
7. The preflight passes on this machine, and the lanes are paused.
8. The token, pasted by Lumina (already on ADR-0053's list).

**Can follow:** #212 (before shape A); #213's documentation corrections and per-entry pins (before the full run); #223 items 2–4.

## Measurements

This machine, 2026-12-07.

| Check | Result |
|---|---|
| Node.js v24.11.1 at start | VmSize 1,270,896 kB, VmData 572,904 kB, RSS 41,876 kB |
| Node.js under `RLIMIT_AS` | does not start at 512 MiB or 1 GiB; starts at 2 GiB (a 1,500 MiB typed array fails); a 1,500 MiB array works at 3 GiB |
| Node.js under `RLIMIT_DATA` | does not start at 512 MiB; starts at 1 GiB; a 1,500 MiB array needs 3 GiB |
| Python 3.10.12 at start | VmData 3,872 kB |
| Python `bytearray` | `MemoryError` at the limit under either `rlimit` |
| Python shared `mmap` | not counted by `RLIMIT_DATA` (1.5 GiB filled under 1 GiB); under `RLIMIT_AS` 2 GiB, 3 GiB is refused |
| User cgroup | `memory pids` delegated to `user@1000.service`. A Python program forking 4 children × 150 MiB under `systemd-run --user --scope -p MemoryMax=200M -p MemorySwapMax=0 -p TasksMax=64`: one child finished, three were killed with signal 9 |

The judges' figures are in their verdicts. The rates are the record's. The per-task `S`, `C`, peaks and variant results are the builders' (decision 4 items 4 and 5).

## Cost

- **Builders:** three PRs in `onuri` (the grader's limits; sandbox and guard; the public texts with the variants) and one in the harness, plus their reviews and a 6.6 security review of items 2 and 3. Writing the variants is mechanical work for ADR-0052's smaller tier.
- **The probe:** 8 more smaller-model attempts, about USD 0.5, and a reviewer for each flagged attempt.
- **What gives:**
  - Progress: about one or two sessions.
  - A program that is about 40 times its reference on every case fails in Onuri where the old per-case clock passed it. The variant list shows where.
  - Agents writing correctly, and the size and speed of binaries, give nothing.

## Dissent and options not taken

**The idea round** (`debates/decisions/ADR-0054/idea-round.md`). Candidates:
- (a) the judge's per-task cap with tasks sent back;
- (b) steps only with fewer cases per grade;
- (d) dropping tasks whose variants do not fit;
- I1 a per-task cap plus a grade pool;
- I2 a single grade pool with a cumulative wall net that counts as a failure;
- I3 trimming cases and surcharging the cost model.

Kept: I2, extended to the native languages, because it is the most revertible option that both refutations leave standing:
- two constants and one shared paragraph;
- per-case budgets return by resetting two counters;
- no task, case or cost changes.

Why the others lost:
- (a) leaves the `over_time` band and an open case.
- (b), (d) and I3 change the measured set or the cost model, and undoing them invalidates graded attempts.
- I1 does what I2 does with a per-task derivation added.

**The refuted revisions.**
- Revision 1: one multiple for every language over different units.
- Revision 2: a budget raised past what the clocks let finish, and a symmetry "by construction" that the clocks contradicted.

This revision claims no symmetry it cannot show. It states every limit, removes the `over_time` escape for every language, and publishes the measured bias against Onuri.

**Options not taken earlier.**
- Limits only in the grader's configuration (an agent would not see its limits).
- ADR-0020's ~10× rule.
- Wall clocks on an idle machine.
- `RLIMIT_AS` as the stated memory limit (it counts reservations).

**Risks accepted.**
- **The unit-cost bias against Onuri, beyond the variants written.** Measured and published, not removed. Removing it would need a faster interpreter or a different cost model, both out of scope now (the record's finding 4).
- **The 2,700 s net is a wall clock.** It binds only for operations slow per step, and the regrade on an idle machine and the double 4c computation expose it.
- **Processes inside one case.** The cgroup bounds their memory and number per grade, not their CPU. Process creation is flagged and reviewed.

## Left open

- The step table's style and unit-cost asymmetry, for a task with a tight limit (shape A).
- A CPU limit over a case's process tree.

## To revert

- **Decision 1.** Remove the limits paragraph from the active texts (public and harness): the active tasks fall back to `DEFAULT_ONURI_STEPS` and the 30 s case clock. Reset the steps per case in the grader (no pool). Restore the compile child's 30 s wall clock with `ulimit -t` = wall + 5. The 2026-12-03 Python records become reusable again if the texts match their revision.
- **Decision 2.** In `run_cases`, drop the `rlimit`s, `oom_score_adj` and Node.js's flag, and set the native seconds of the texts to 30 used as a wall clock. Drop the flagged words added here. The cgroup scope and the tmpfs size may stay as host safety. To remove them as well, drop the `systemd-run` wrapper, its preflight check and `--size`.
- **Decision 3.** Drop the native compile limits. Make the grade net per case again, with `over_time` as before; drop the load figure, the regrade and the double 4c. Set the decision-13 probe back to 1,805 s.
- **Decision 4.** The probe runs after ADR-0053 decision 5's list alone.

## Consequences

- ADR-0020 decision 2, ADR-0042 decisions 9, 12 and 13, and ADR-0053 decisions 1 and 5 get a note pointing here when next edited.
- #214 is answered. #226 is closed by decision 2. #212 stays open for shape A.
- The 6.6 security reviewer sees decision 2's host nets before the grader-limits PR merges (ADR-0044 decision 4).
- `docs/decisions/LOG.md` has the line.
- No code or task text changes in this pull request.

## Revisions

- **Revision 2** (`527574e`), after `judge.md`: native `S + 1000 × (C − S)`; cross-language variants; floor raised; #212 blocking; band and double 4c; revert and Amends fixes; `RLIMIT_AS` and flags for `mmap`.
- **Revision 3**, after `judge2.md` and the idea round:
  - the per-task budget (R, V) is replaced by one grade pool of 1.6·10^9 steps;
  - the false claim of symmetry by construction is replaced by a published bias list;
  - a shared 2,700 s grade net that counts as a failure, for every language, so no grade ends `over_time`;
  - #212 no longer blocks the probe;
  - a per-grade cgroup (measured) and `oom_score_adj` against fork trees;
  - process-creation words flagged, thread words dropped, and the review rule stated;
  - ADR-0042 decision 13 added to "Amends" and to the revert;
  - the clock resolution of `S`, and "far less" instead of "does not depend on load".
