# ADR-0054: Grader limits per language for the stage-2 probe and run

- **Status:** Accepted on merge. Revision 3.
  - Revision 1 (`26b8012`) and revision 2 (`527574e`) were refuted on ground 3 (`debates/decisions/ADR-0054/judge.md`, `judge2.md@0ce068e`).
  - The third verdict (`judge3.md@30a284c`) refutes revision 3 on ground 3, which under the routing no longer stops the decision. Its security concern is answered here (decision 2, host nets), and its text cures are adopted.
  - After the second refutation, an idea round was run (`debates/decisions/ADR-0054/idea-round.md`). This revision takes the most revertible option among those the two refutations leave standing (ADR-0044 decision 3, the judge's routing).
  - "Revisions" at the end lists what changed.
- **Date:** 2026-12-07
- **Decided by:** the decision agent (for Lumina), CONSTITUTION 6.7, under ADR-0044 decision 2 rules 2, 3, 4 and 7. Prompt: `onuri-lang/harness` `agents/decision/AGENT.md@1b7ef8a`. Lumina's word on this case: none since ADR-0044. The coordinator's brief relays, in its own English and not verbatim, that Fable-model usage is to be reduced and that progress is reported in percent.
- **Amends:**
  - **ADR-0020 decision 2:** the active tasks state limits; native limits become CPU time over the program's own work; a memory limit is added; for Onuri, a per-grade step pool replaces a per-case budget on the active tasks.
  - **ADR-0042 decision 9:** the compile child gets a 30 s CPU limit and a 120 s wall net.
  - **ADR-0042 decision 12:** a grade's cases share a 2,700 s wall net whose cut is a tallied failure, so a program cannot end its grade `over_time`; the record reports per language.
  - **ADR-0042 decision 13:** the fail-closed probe runs under the largest CPU limit a case child can now get, 2,705 s, instead of 1,805 s.
  - **ADR-0053 decision 1:** 48 new attempts, not 40 (the 2026-12-03 Python records are not reused); flags are recorded and never change a result by themselves; a verdict they could change is `flag_sensitive` and comes to the decision agent (Amendment 4; it read "a flagged attempt is reviewed before it counts").
  - **ADR-0053 decision 5:** the probe gets the new blockers of decision 4.
  - **ADR-0010 (criterion 4c):** the text is unchanged; before 4c is declared, it is computed three ways (decision 3), and a disagreement comes to the decision agent.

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
8. **Bias runs both ways under the pool** (`judge3.md`).
   - **Toward Onuri.** A program `k` times its reference on one case only, with 1,000 < `k` ≤ (`G` − the rest of the grade) ÷ `R`, passes in Onuri and fails in a native language whose `L` is `S + 1000 (C − S)`. For regex that is `k` up to 4,251. Criterion 4c compares with the worst native language, so this bias can move 4c toward a pass.
   - **Against Onuri.** A program uniformly `k` times its reference on every case fails in Onuri once `k` passes `G` ÷ the reference grade (regex 849, linker 432), and in Python only past 1,000.
   - Under revision 2's per-case limits, the judge had found nothing that passes in Onuri and fails in every native language. That test was the wrong one: 4c compares with the worst native language.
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
  - **Not covered:** a program that spends more than about 1.5·10^7 steps on *every* one of 107 cases spends the pool, while under the old per-case clock each case would have passed. That is about 40 times the reference on every case, and the variant list (below) shows it where it happens.
- **The text.** Every active text states, in one shared paragraph:
  - Onuri's pool (and the cost model's headline costs: plain operations 1, `Map::get` 104);
  - the native per-case CPU limits;
  - the memory limits;
  - **the rule on processes and I/O:** a program reads only its input and writes only its output; it starts no other process. Threads are allowed. A program that breaks the rule is recorded; the sandbox, not a review, enforces it (Amendment 4; it read "fails after review". PR #231's seven texts and the README change with it);
  - the grade's 2,700 s wall net, with the warning that operations slow per step (front inserts into large vectors, large allocations) can meet it.

  `bench::limits` reads the paragraph.
- **The compile child.** 30 s of CPU (`ulimit -t 30`) and a 120 s wall net, outside the grade's 2,700 s.
- **The residual bias, measured and published instead of claimed away.**
  - For each active task, the builder writes the naive variants (a) one class worse, (b) the map rebuilt per command for a task with a map, (c) two classes worse, in each language's natural style, and grades them in all four languages under these limits.
  - The record lists every variant that passes in some native language and fails in Onuri, and every variant that passes in Onuri and fails in some native language, each with its steps and the native CPU seconds. Those lists are the measured bias, both ways, on this set.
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
1. **A cgroup for every grade, for every language.** (Its claim that only an escaping program meets it holds only together with net 3's sizes, `judge3.md`.)
   - `sandbox.py` runs each grader invocation, `bwrap` included, under `systemd-run --user --scope -p MemoryMax=7G -p MemorySwapMax=0 -p TasksMax=256`.
   - Measured on this machine: the user manager delegates the `memory` and `pids` controllers. A Python program forking 4 children of 150 MiB under `MemoryMax=200M` had 3 of them OOM-killed (signal 9).
   - The cgroup counts shared memory and tmpfs pages.
   - 7 GiB lies above everything a grade holds within its stated limits: Onuri's child at most 4 GiB of address space; a native case 3 GiB of data plus Node.js's reservations; the tmpfs at 1 GiB; the grader. So only a program that escapes its stated limit meets the cgroup.
   - `preflight` checks that the scope is created and fails closed if not. CI is not a grading host anyway (decision 4).
2. **An OOM kill is the attempt's failure, whoever dies.**
   - If the scope's `memory.events` shows an `oom_kill` during a grade, the grade is a failure of the attempt, of kind `memory_limit`, even when the grader itself was killed. It is not a harness failure.
   - This holds because the stated limits, the sized file systems (net 3) and the grader together fit under 7 GiB, so only a program that escapes its stated limits can make the scope kill.
   - The outcome therefore does not depend on which process the kernel chose. Each case's wrapper still sets `oom_score_adj` to 1000, as a preference: a program can lower it back to 0 (`judge3.md`, measured), and nothing rests on it.
3. **Every writable file system of the grading view is bounded** (`judge3.md`: `/home` and `/dev` were unsized tmpfs, and filling them got the grader OOM-killed under a 300 MiB scope).
   - `/tmp`: `--size 1G`.
   - `/home`: `--size 16M`.
   - `/dev`: remounted read-only after it is made (`--remount-ro /dev`). The device nodes the runtimes need (`/dev/null`, `/dev/zero`, `/dev/urandom`) stay readable and writable as nodes. `/dev/shm` becomes read-only, which only a program that starts processes needs.
   - Native cases get `RLIMIT_FSIZE` 256 MiB (#226).
   - The builders' PR re-runs `judge3.md`'s reproducer at the real 7 GiB under the full grading path: each directory must give the attempt's failure, never a harness failure.
4. **`RLIMIT_AS`.** None, in any language (Amendment 1; the original text set Rust and Python 4 GiB and TypeScript 8 GiB). Shared mappings are bounded by the cgroup (net 1), and their words are flagged (net 5).
5. **Flagged words.** *Superseded by Amendment 4's single word list (record-only); the list below is kept as the record of what was decided at first.* These were words for review, for process creation and I/O, which `RLIMIT_CPU` counts one process at a time:
   - Python: `fork`, `posix`, `import os`, `from os`, `multiprocessing`, `concurrent.futures`, `pty`, `spawn`, `open(` (plus the existing `os.`, `subprocess`, `ctypes`);
   - TypeScript: `child_process`, `cluster`, `spawn`, `node:fs`, `"fs"`;
   - Rust: `process`, `Command`, `std::fs`, `File::`, so that every import form of `std::process::Command` (such as `use std::{io, process::Command}`) is caught.

   **Threads are allowed and not flagged.** `RLIMIT_CPU` counts every thread of a process, so threads add no CPU beyond `L`; they can only shorten wall time, which matters only for the 2,700 s net. A thread started for a larger stack is the honest idiom for deep recursion in Python and Rust.

**The rule for flagged attempts** (Amendment 4; this replaced a review by a fresh reviewer agent):
- A flag is recorded and never changes a result by itself. There is no reviewer. A verdict that flagged passes could change is `flag_sensitive` (Amendment 4 item 5).
- The record holds, per attempt, the word and the file. Per language it holds the count of flagged attempts and of flagged **passes**. Hidden tasks' records stay in the harness.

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
- Per language: final success; failure kinds (`timed_out` for a spent pool or CPU limit, `wall_net`, `memory_limit`, `crashed`, `wrong_output`, `compile_error`); flagged attempts and flagged passes (an indicator, Amendment 4); the residual-bias variant list (decision 1).
- 4c is computed three ways:
  1. as the rule says;
  2. with `wall_net` failures left out;
  3. with every Onuri pass counted as a failure whose steps on some case exceed 1,000 times the reference's steps on that case. This is the native per-case rule, applied to Onuri's deterministic counts.

  If any two give different 4c verdicts, the case comes to the decision agent before 4c is declared.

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
   - the per-language record, the three 4c computations, and the per-language count of flagged attempts and flagged passes (no review step), and the `flag_sensitive` computation of the probe verdict and 4b (Amendment 4 item 5);
   - the `/home` size, the read-only `/dev`, and the reading of `memory.events` (`oom_kill` as the attempt's `memory_limit` failure), with `judge3.md`'s reproducer at 7 GiB.
4. **The public active texts** (`onuri`):
   - the shared limits paragraph, with each task's native `L` and the rule on processes and I/O;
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
- **The probe:** 8 more smaller-model attempts, about USD 0.5. (There is no reviewer for flagged attempts; Amendment 4.)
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
- **Processes inside one case.** The cgroup bounds their memory and number per grade, not their CPU. Process creation is forbidden by the stated rule and flagged (recorded; Amendment 4); a spelling that evades the words can still go unseen.
- **The pool's bias toward Onuri** (Context item 8). It is bounded by the third 4c computation, not removed.

## Left open

- The step table's style and unit-cost asymmetry, for a task with a tight limit (shape A).
- A CPU limit over a case's process tree.

## To revert

- **Decision 1.** Remove the limits paragraph from the active texts (public and harness): the active tasks fall back to `DEFAULT_ONURI_STEPS` and the 30 s case clock. Reset the steps per case in the grader (no pool). Restore the compile child's 30 s wall clock with `ulimit -t` = wall + 5. The 2026-12-03 Python records become reusable again if the texts match their revision.
- **Decision 2.**
  - In `run_cases`, drop the `rlimit`s, `oom_score_adj` and Node.js's flag. Set the native seconds of the active texts to 30, and `kvlog`'s back to 1, 4 and 3 s, both used as wall clocks.
  - Drop the flagged words added here and the rule on processes and I/O from the texts. Flags are then only noted, as before (Amendment 4 already made them record-only).
  - The 2026-12-03 Python records become reusable only if decision 1's revert restores the texts.
  - Reading `memory.events` and the file-system sizes may stay as host safety. The cgroup scope and the tmpfs size may stay as host safety. To remove them as well, drop the `systemd-run` wrapper, its preflight check and `--size`.
- **Decision 3.** Drop the native compile limits. Make the grade net per case again, with `over_time` as before; drop the load figure, the regrade and the double 4c. Set the decision-13 probe back to 1,805 s.
- **Decision 4.** The probe runs after ADR-0053 decision 5's list alone. ADR-0053 decision 1's count (40 new attempts, Python reused) returns with decision 1's revert.

## Consequences

- ADR-0020 decision 2, ADR-0042 decisions 9, 12 and 13, and ADR-0053 decisions 1 and 5 get a note pointing here when next edited.
- #214 is answered. #226 is closed by decision 2. #212 stays open for shape A.
- The 6.6 security reviewer sees decision 2's host nets, and `judge3.md`'s concern as answered here, before decision 4 item 2 (the grader-limits PR) and item 3 (the `sandbox.py`/`guard.py` PR that holds the cgroup, the file-system sizes and the `memory.events` reading) merge (ADR-0044 decision 4).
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
- **Final edits after `judge3.md`** (no new idea round):
  - the security concern is answered: `/home` and `/dev` are bounded, and an `oom_kill` is the attempt's failure whoever dies;
  - Context item 8 now states the bias both ways;
  - the bias list covers both directions, and 4c is computed a third way;
  - the rule on processes and I/O is in the texts, the flagged words are widened, threads are allowed, and the reviewer is named;
  - the revert gaps are closed, ADR-0010 is noted in Amends, and 1.4·10^7 is corrected to 1.5·10^7.

## Amendment 1 (2026-12-07): TypeScript's `RLIMIT_AS`, and an idle re-measure before the probe

Decided by: the decision agent (for Lumina), on the coordinator's brief. Revised once after the judge's refutation (`debates/decisions/ADR-0054/amendment-1/judge.md@34bfb48`), whose cures are adopted. The first version raised the net to 16 GiB and re-measured only near-limit variants.

### Why

PR #231 (the texts builder) found that Node.js v24.11.1 cannot run a `.ts` file under `RLIMIT_AS` 8 or 9 GiB. It fails with "WebAssembly.Instance(): Out of memory", because Node.js strips TypeScript types with WebAssembly, and each WebAssembly instance reserves about 10 GiB of address space. So host net 4's 8 GiB fails every TypeScript case: a failure made by the harness and charged to the language.

### Measured

On this machine, Node.js v24.11.1, `--max-old-space-size=2048`, `RLIMIT_DATA` 3 GiB.

By the decision agent, at load 0.9:
- **A two-line `.ts` program:** fails under `RLIMIT_AS` 8 and 9 GiB. It runs under 10, 12 and 16 GiB, and with no `RLIMIT_AS`.
- **After type stripping:** VmSize is 9,805,972 kB (9.35 GiB).

By the judge, at load 1.2:
- **A `.ts` program that starts workers on its own file** (`new Worker(new URL(import.meta.url))`, no WebAssembly, no flagged word): every worker fails under `RLIMIT_AS` 16 GiB, even with one worker, because each worker strips types again. With no `RLIMIT_AS`, 4 workers work.
- **`RLIMIT_DATA` 3 GiB counts `ArrayBuffer` and `SharedArrayBuffer`.** Two 1 GiB `SharedArrayBuffer`s are allowed; the third is refused, and so is one of 4 GiB.

### Decision

- **TypeScript gets no `RLIMIT_AS`.** (Rust and Python: see "Rust and Python's `RLIMIT_AS`" below; after the judge's re-check they get none either.)
- **Why the net goes rather than rises.**
  - For TypeScript, `RLIMIT_AS` bounds no real memory that the other limits leave open. `RLIMIT_DATA` counts `ArrayBuffer` and `SharedArrayBuffer`. Node.js has no shared-mapping path, the escape that motivated net 4 (it has no `mmap` API, `/dev/shm` is read-only, and `fs` is flagged). The 7 GiB cgroup bounds the rest.
  - A type-stripped process holds 9.35 GiB of address space. With at most 3 GiB of writable memory added, that is about 12.4 GiB. So any value above that binds only on reservations that are not memory, and there it fails programs.
  - Under 16 GiB it fails `.ts` workers, which ADR-0054 allows (threads), while Rust and Python threads work under their nets. Such a failure is made by the harness and charged to TypeScript, which moves 4c toward a false pass for Onuri. No constant fixes this: each `.ts` worker needs about another 10 GiB.
  - Safety first is kept by the 7 GiB cgroup and `RLIMIT_DATA`, which bind first, as measured.
- **Not covered.** A TypeScript program that reserves address space, such as its own WebAssembly or `.ts` workers, is no longer cut by a net it was not told about. Its real memory is bounded by `RLIMIT_DATA` and the cgroup.
- **The test.** The grader-limits PR (decision 4 item 2) adds two tests under the grader's exact TypeScript limits: a `.ts` reference passes, and the judge's self-file worker program passes.

### Rust and Python's `RLIMIT_AS` (after the judge's re-check, `judge2.md@a385cf7`)

**The finding.** The re-check confirmed decisions above and found a new defect: "Rust and Python threads work under their nets" is false. glibc gives each allocating thread its own arena reservation of 64 MiB, up to 8 × cores = 64 arenas = 4 GiB, and `RLIMIT_AS` counts it. Measured by the judge:
- Rust aborts at 56–64 allocating threads holding about 0.1 GiB of data.
- Python cannot start threads after the 60th, holding about 1 GiB.
- Both pass with no `RLIMIT_AS`.

That is a failure made by the harness and charged to the language, which moves 4c toward a false pass for Onuri.

**Idea round** (second refutation; three fresh `opus` idea agents, each given the same brief without the others' answers; the judge's cure entered as one unmarked candidate):

| Option | Agents | Kept or dropped |
|---|---|---|
| (1) `MALLOC_ARENA_MAX=2` for Rust and Python cases, keep 4 GiB (the judge's measured cure) | 2 of 3 | Dropped. It fixes glibc's arenas only. Thread stacks still count: up to 255 threads (`TasksMax` 256) × 8 MiB is about 2 GiB, and with 2 GiB of legal data that passes 4 GiB, a corner no measurement reached (reasoned by the idea agent, not measured). An allocator that ignores the variable (jemalloc or mimalloc in a Rust program; free-threaded Python, which uses mimalloc) brings the failure back. The arena cap also adds lock contention under `RLIMIT_CPU`. |
| (2) Raise to 8 GiB | 0 | Dropped. The arena count grows with the host's cores (16 cores: 8 GiB of arenas alone), and the limit is above the 7 GiB cgroup, where it bounds nothing. |
| (3) No `RLIMIT_AS` for Rust and Python either; flag shared-mapping words | 1 of 3 | **Kept.** |

**Decision: option (3).** Rust and Python get no `RLIMIT_AS`, the same as TypeScript.
- **Why.**
  - Nothing then counts address-space reservations, so thread counts, allocators, core counts and runtime versions cannot fail an honest program.
  - Host safety stays with the 7 GiB cgroup (`TasksMax` 256): a filled shared mapping is OOM-killed, and the kill is the attempt's `memory_limit` failure (net 2).
  - The remaining hole is a native program that holds more than its stated 2 GiB in a shared mapping, up to the cgroup's 7 GiB. It can only help a native language, so it biases against Onuri, not toward it, and it cannot make 4c pass falsely. It is also flagged:
    - **Flagged words (net 5):** Python `mmap`; Rust `mmap`, `MAP_SHARED`, `memmap`.
    - **Holding the task's data in a shared mapping** is recorded through these words; the cgroup bounds it (Amendment 4; this line first made it a failure under a review rule).
  - **Revertibility.** Among the options left standing, this is as revertible as (1), one setting per language, and it leaves no coupling to an allocator or a host's core count.
- **Tests** (the grader-limits PR, under the grader's exact limits): a Rust and a Python program with 64 allocating threads and then a 512 MiB allocation pass. Python's 3 GiB shared `mmap` is not refused any more; the test now shows that the cgroup's `oom_kill` makes the attempt's `memory_limit` failure.
- **To revert:** restore `RLIMIT_AS` 4 GiB for Rust and Python (the state before), which fails the threaded programs above. Optionally add `MALLOC_ARENA_MAX=2`, which leaves the stack corner. Drop the added words.

### Idle re-measure before the probe

- **The issue.** PR #231 measured `S`, `C` and the variants at load 1.2–6.7. Decision 2 asks for these figures to be measured on an idle host, and CPU time moves up to about 40% with load (`judge2.md`). Under load, a variant can look failed when it passes, and an inflated `C` raises `L`.
- **Decided:** before PR #231 merges, and so before the probe:
  - every `S` and `C` that sets a stated `L` is measured again at a 1-minute load average below 2 (median of 5);
  - **every** variant is graded again against the re-measured `L` at a 1-minute load below 2. A threshold is not used, since the load effect can be larger than any margin chosen.
  - If an `L` changes, the texts change in PR #231. If a verdict changes, the bias list changes.
  - The PR records the 1-minute load before and after every run, and runs again any measurement whose load rose above 2 during it (`judge2.md`).
- **Cost:** CPU time on the machine; no tokens.

### To revert

- **The limit.** Restore `RLIMIT_AS` 8 GiB for TypeScript, the state before this amendment. Under it every `.ts` case fails (measured: 8 and 9 GiB fail, 10 GiB runs).
- **The re-measure.** Accept the measurements of PR #231 as taken, under load.

## Amendment 2 (2026-12-07): a fixed stack limit for every case

Decided by: the decision agent (for Lumina), on the coordinator's brief.

### Why

The PR #232 builder found the cause of CI's Python `MemoryError`:
- `RLIMIT_DATA` counts thread stacks, which are private writable mappings.
- A pthread's default stack size is the soft `RLIMIT_STACK` that the case inherits from the host.

So a Python program's room under its stated 2 GiB depends on the host's stack limit times its thread count. That makes a failure that is the harness's, depends on the host, and is charged to one language. It also moves 4c toward a false pass for Onuri.

The main thread's recursion room in Rust and Python depends on the same inherited limit, and an agent cannot know it from the text. TypeScript's does not: V8 sets its own stack limit, measured at 12,545 frames under 2, 8 and 64 MiB alike (`amendment-2/judge.md@d631441`).

### Measured

**The builder** (64 Python threads, then 512 MiB, under `RLIMIT_DATA` 2 GiB; in `ubuntu:26.04`, which is CI's image with Python 3.14.4 and glibc 2.43, and on this host with Python 3.10 and glibc 2.35):
- **Soft `RLIMIT_STACK` 8 MiB:** passes (VmData 1.59 GB on 3.14).
- **16 or 32 MiB:** fails on both with `MemoryError`, exactly CI's failure.
- **Unlimited:** passes; glibc falls back to 2 MiB stacks.
- **`MALLOC_ARENA_MAX=2`:** changes VmData by only about 8 MB; arena reservations are `PROT_NONE` and not counted.
- **Rust:** unaffected; its std threads use 2 MiB stacks.

**The decision agent, on this host** (default stack 8 MiB):
- **64 idle Python threads + 512 MiB:** VmData 1,062,176 kB at an 8 MiB stack limit, and 1,586,464 kB at 16 MiB.
- **Python main-thread recursion under 8 MiB** (`sys.setrecursionlimit(10**7)`): 15,000 frames run, and 20,000 crash (`SIGSEGV`).
- **The thread idiom:** a thread with `threading.stack_size(512 << 20)` recurses 200,000 frames.
- **With the hard limit at 8 MiB,** a Python program cannot raise its own stack limit (`resource.setrlimit` raises "not allowed to raise maximum limit").

**Onuri's interpreter** runs a case on a thread whose stack size it sets itself (`interp::with_stack`, 512 MiB, `STACK_BYTES`), so `RLIMIT_STACK` does not change it. Its recursion room is `CALL_DEPTH_LIMIT` = 65,536 nested calls.

### Decision: option (a)

**The rule.** Every case child, in all four languages, runs with soft and hard `RLIMIT_STACK` = 8 MiB (`ulimit -s 8192`, set by the case wrapper with the other limits).
- **Why (a).**
  - It makes both the stated memory limit and the recursion room independent of the host, with one setting, the same for every language.
  - 8 MiB is the common Linux default and this host's. On it the builder's reproducer passes.
  - The hard limit stops a program from raising it.
- **Why not (b), raise Python's data limit or exclude stacks.** It would give one language a different memory limit, and the main-thread recursion room would still depend on the host.
- **Why not (c), leave it and record it.** It leaves a known harness-made failure that depends on the host.

**What the texts state** (in the shared limits paragraph, PR #231 or the texts' follow-up):

> "Stack: Rust and Python run with an 8 MiB main-thread stack that the program cannot raise (Python: about 15,000 frames after `sys.setrecursionlimit`; its default limit is 1,000). TypeScript's recursion room is set by Node.js itself, about 12,000 frames, and does not change. Threads get their runtime's default stack (Python 8 MiB, Rust 2 MiB, a Node.js `Worker` 4 MiB) unless the program sets a size, and each thread's full stack size counts toward the memory limit, used or not. Onuri allows 65,536 nested calls."

(The judge's wording, `amendment-2/judge.md@d631441`.)

The README records the measured Python figure: about 15,000 frames on the main thread, and more on a thread with a larger stack size, counted toward the memory limit.

**Onuri.** The rule changes nothing for Onuri. The grader-limits PR's test checks that, under the case child's limits, the interpreter gets its full 512 MiB stack: `with_stack` must not fall back to a smaller size, and a recursion of `CALL_DEPTH_LIMIT` calls reaches the limit's error, not a crash.

**Tests** (the grader-limits PR, under the exact limits):
- the builder's reproducer passes in Python: 64 threads, then 512 MiB;
- a Rust and a Python program cannot raise `RLIMIT_STACK`;
- the Onuri check above.

**Cost:**
- A program that relied on a host with a larger stack limit gets less recursion room. It now reads the limit in the text.
- One `ulimit` in the wrapper.

### To revert

Drop `ulimit -s` from the case wrapper, and remove the stack sentence from the texts. The stated memory limit and the recursion room then depend on the host again: on CI, Python's threaded programs meet `MemoryError`.


## Amendment 3 (2026-12-07): native limits that cover the measured spread between sessions

Decided by: the decision agent (for Lumina), on the coordinator's brief.
- Revision 1 was refuted (`debates/decisions/ADR-0054/amendment-3/judge.md@d2dc5dd`), and so was revision 2 (`judge2.md@422dbb1`, count fixed at `04b15c3`).
- After the second refutation, an idea round was run: three fresh `opus` idea agents, each given the same brief without the others' answers, with the judge's cures (A) and (B) as unmarked candidates. Under the routing, the most revertible option standing settles this amendment.
- This is kept apart from Amendment 2 (stack limit, PR #234), so that each can be judged alone.

### Why

PR #231 recorded three measurements of `L = S + 1000 × (C − S)` for each task and language (`pilot/variants/README.md`, "How stable `L` is"):
- *first*: load 1.2–4.8, consecutive runs per case, a fork-and-exec wrapper;
- *review*: the reviewer's run, load 2.3–3.3, changed values only;
- *idle*: 2026-12-07 21:03–21:15, load 0.74–1.99, passing amendment 1's gate.

They differ by up to about 2.5× in a cell (more once the reviewer's first pass is counted; see Amendment 6). Examples: billing Python 4.78 / 11.47 s; transport Rust 1.373 / 0.554 s; router TypeScript 48.1 / 116 / 42.8 s.

**The cause is not load.** Load can only add CPU time, and 13 of the 21 cells of the loaded *first* run are lower than the idle ones (`judge2.md`). The causes are:
- the measuring method (the first run's consecutive runs and wrapper);
- `C` being the largest of 39–107 noisy per-case medians;
- the multiplier of 1,000 on a `C − S` of a few milliseconds.

The CPU clock explains little: the judge measured full clock within the first 3 ms, and about 10% variance between runs at full clock.

**Why it matters.** A native limit set too low fails honest native programs. That makes the worst native language look worse, which is the direction that can make 4c pass falsely for Onuri. Revision 2 set transport Rust at 1 s, below the 1.373 s already recorded.

### The idea round

| Candidate | Agents | Kept or dropped |
|---|---|---|
| (A) A second gated session, `L` from the max of both, margin raised where a cell's ratio exceeds 1.5 | 0 | Dropped. It costs a session, and two draws can still miss a 2.5× noise draw. |
| (B) Keep 1.5 as a chosen constant, the unmeasured spread an accepted risk | 0 | Dropped. It knowingly accepts a risk in the false-pass direction. |
| Max over **every** recorded measurement × 1.5, grid | 2 of 3 | Dropped in favour of the next. 1.5 is below the measured spread of about 2.5, so a new draw could still fall above `L`. |
| Max over **every** recorded measurement × **2.5** (the largest measured spread), grid | 1 of 3 | **Kept.** |

All three agents: ungated values can only raise a limit. And they are valid samples of the method noise, since load is not what moved them.

### Decision

**The formula.** For each active task and language:

  `L` = the smallest value on the grid 1, 2, 5, 10, 20, 50, 100, 200, 500 s that is at least **2.5 ×** (**3.44 ×** since Amendment 6) the largest `S + 1000 × (C − S)` among **all** recorded measurements of that cell, gated or not.

- **Recorded values.** A cell with only a stated value (the review run's figures in parentheses) uses that stated value.
- **A later measurement**, gated or not, can only raise a limit.
- **A limit above 500 s** comes back to the decision agent.
- **Amendment 1's load gate.** For setting limits, this amends the gate: an ungated measurement counts, because it can only raise a limit. The gate still applies to the re-grading of variants and to the regrade of `wall_net` attempts.

**Why.**
- **Every limit is at least 2.5 times the highest value ever recorded for its cell.** That covers the largest spread measured between sessions, even if the next session's value is that much above the highest so far.
- **A looser native limit only biases against Onuri**, the safe direction for 4c.
- **The most revertible option standing.** It is one constant and one input set, with no new measurement, and it can absorb (A)'s second session later without redesign.

*Superseded: the limits in force are Amendment 6's table.*

**The limits this gives** (PR #231's builder confirms them):

| Task | Rust | Python | TypeScript |
|---|---|---|---|
| minidb | 2 s (0.575 → 1.44) | 50 s (10.592 → 26.5) | 100 s (38.404 → 96.0) |
| linker | 5 s (1.045 → 2.61) | 20 s (7.228 → 18.1) | 500 s (103 → 257.5; Amendment 6) |
| regex | 2 s (0.535 → 1.34) | 50 s (13 → 32.5) | 500 s (145 → 362.5; Amendment 6) |
| billing | 2 s (0.540 → 1.35) | 50 s (11.474 → 28.7) | 200 s (52.307 → 130.8) |
| router | 5 s (0.826 → 2.07) | 100 s (26 → 65; Amendment 6) | 500 s (116 → 290) |
| transport | 5 s (1.373 → 3.43) | 20 s (7.645 → 19.1) | 100 s (31.808 → 79.5) |
| sched | 5 s (1.191 → 2.98) | 50 s (11.747 → 29.4) | 200 s (49.587 → 124.0) |

Each cell gives `L`, then (the largest recorded value → × 2.5).
- Router TypeScript is 500 s, set by the reviewer's run at load 5.5. Its case net is 2 × 500 + 30 = 1,030 s, inside the grade's 2,700 s.
- No limit is above 500 s or above decision 2's 600 s.

**For PR #231.**
1. Replace the stated native limits in the seven texts, `NATIVE_LIMITS` and the READMEs with this table.
2. Grade every variant again under it, at load below 2 before and after each grade.
3. Update the bias list if a verdict changes. It can move only toward native passes. For example, `regex/worse2` in Rust (1.497 s) now passes under 2 s.
4. State in the README that the limits come from this amendment.

**Accepted risk.** (Superseded by Amendment 6: a held-out draw exceeded what 2.5 gave, and the multiplier is now 3.44.) A spread larger than 2.5× between sessions has not been seen, and would not be covered. The record keeps the CPU time of every native case that ends on its limit, so it would show.

### To revert

Set each `L` to the idle measurement rounded up to whole seconds: the state of PR #231 at its round-2 comment.

## Amendment 4 (2026-12-07): flagged words are recorded, not reviewed, and narrowed

Decided by: the decision agent (for Lumina), on the coordinator's brief, from the independent review of PR #232 (N4, `https://github.com/onuri-lang/onuri/pull/232#issuecomment-7483592361`). Revised once after the judge's refutation (`debates/decisions/ADR-0054/amendment-4/judge.md@e4046b8`); its cures 1–6 are adopted.

### Why

The words of decision 2 (net 5, as widened after `judge3.md`) fire on honest references:
- `Command` in 5 Rust references (billing, minidb, router, sched, kvlog), as an enum or type name;
- `open(` in 2 Python references;
- `spawn` in sched, in Python and TypeScript.

So most Rust attempts on the active tasks would need a reviewer agent. That has a token cost, and it makes the outcome depend on a model's reading of legitimate code.

The words are also trivially evaded (`exec(bytes.fromhex(...))`, `use std::{fs}`, `eval`).

**What protects the host and the result does not depend on the words:**
- the PID and user namespace of each case, with `--kill-child`;
- the case's view of the files, with the grader hidden (#230);
- the 7 GiB cgroup with its `TasksMax` and its `oom_kill` rule;
- the sizes of `/tmp` and `/home`, and the read-only `/dev`;
- `RLIMIT_FSIZE`, `RLIMIT_DATA`, `RLIMIT_CPU`;
- `classify`'s one-line rule against forged grades.

**What a review would still add.** It would catch a native program that does one of these:
- gains CPU through extra processes;
- holds data past its stated 2 GiB in a shared mapping;
- breaks the text's rule in another way.

**How far that is bounded without a review.**
- **CPU.** `RLIMIT_CPU` counts each process on its own; measured by the judge, a 4-worker `multiprocessing.Pool` under a 2 s CPU limit used 6 s of CPU in 1.6 s. So for extra processes the bound is the case's wall net (`2L + 30 s`) times the cores, inside the case's own PID namespace, which `--kill-child` ends with the case. `TasksMax` bounds only how many processes there are.
- **Shared mappings:** up to the cgroup's 7 GiB.

Each of these helps only the native language.

### Decision

1. **No reviewer, and a flag never changes a result by itself** (item 5 sends a verdict that flags could change to the decision agent). The parts of this ADR that ordered review are amended in place:
   - decision 1's text rule;
   - decision 2's rule for flagged attempts;
   - decision 3's record;
   - decision 4 item 3;
   - the "Amends" line on ADR-0053 decision 1.

   PR #231's seven texts and README follow: "A program that breaks this rule is recorded; the sandbox, not a review, enforces it."
2. **The code that follows** (`guard.py`, from #230, before the probe; decision 4 item 3):
   - remove the verdict effect of `apply_reviews`, the `pending_review` state and the `rule_violation` outcome;
   - add per language, to `by_language` and the public summary, the count of flagged attempts and of flagged passes;
   - add a test that a flagged pass with no review file gives the probe's ordinary verdict.
3. **One word list, record-only.**
   - **The words before ADR-0054 are kept as they are:**
     - Rust: `unsafe`, `std::env`, `std::fs`, `std::process`, `extern`;
     - Python: `os.`, `sys.` (except `sys.setrecursionlimit(`), `subprocess`, `ctypes`, `gc.`, `__import__`, `builtins`;
     - TypeScript: `process.`, `fs`, `child_process`, `require(`, `import(`, `globalThis`, `prototype`;
     - plus each task's forbidden libraries.
   - **Added**, qualified forms that no honest reference contains (checked by the decision agent against `pilot/reference` and `pilot/maintenance` on `main`: 0 files):
     - Python: `os.fork`, `os.system`, `os.exec`, `os.spawn`, `from os import`, `posix`, `multiprocessing`, `ProcessPoolExecutor`, `import pty`, `from pty`, `mmap`;
     - TypeScript: `node:cluster`, `"cluster"`, `'cluster'`;
     - Rust: `process::Command`, `libc::`, `mmap`, `MAP_SHARED`, `memmap` (the last two from Amendment 1's list, kept).
   - **Dropped** from net 5's widened list: Python `fork`, `import os`, `concurrent.futures`, `pty`, `spawn`, `open(`; TypeScript `cluster`, `spawn`, `node:fs`, `"fs"`; Rust `process`, `Command`, `File::`. `std::fs` and `fs` stay, because they are words from before ADR-0054.
   - The texts' builder checks the list against every naive variant and records any hit.
4. **The count is an indicator.** It counts flagged passes. It is neither an upper bound (the words are evaded) nor a count of violations (honest uses of the older words are counted).
   - **4c is safe because of the direction:** an extra native pass makes 4c harder for Onuri.
   - **The probe's verdict and 4b are not covered by that argument.** The same passes feed them: extra native passes can move a "floor" to "stands", or "stands" to a ceiling, and can weaken 4b's separation between models.
   - That is accepted. The bound is the wall net times the cores, the cgroup and the namespace. The count per language is published next to the probe's verdict, and the guard computes whether flagged passes could have decided it (item 5).
   - If the flagged passes of a language could change the probe's verdict, the case comes to the decision agent before the verdict is acted on.

5. **Flag-sensitive verdicts are computed** (settled by an idea round after the second refutation, `amendment-4/judge2.md@797fcbd`).
   - **Two verdicts.** `guard.py`'s `probe_verdict` also returns `verdict_if_flagged_fail`: the verdict with every tallied flagged pass counted as a failure. New and reused attempts count for separation; only new ones count for the floor.
   - **If the two differ,** the guard's verdict is `flag_sensitive`. It lists both verdicts and the flagged attempts, with the word, the file and line, and the task; hidden tasks' attempts are listed only in the harness. The coordinator does not act on it; the decision agent decides.
   - **At the full run,** 4b is computed the same way, normally and with flagged passes as failures. If the pass/fail outcome differs, 4b is `flag_sensitive` and comes to the decision agent.
   - **4c always uses the ordinary counts.** Counting flagged native passes as failures would lower the worst native language and make 4c easier for Onuri, the unsafe direction. Ordinary counts can only make 4c harder.
   - **Tests** in `guard.py`:
     - 5 separating tasks plus one flagged pass on a task whose attempts all passed gives `flag_sensitive`;
     - the same flagged pass on a task that already separates gives `ceiling`;
     - every new pass flagged gives `flag_sensitive`.
   - **The idea round** (three fresh `opus` agents, the judge's cure entered unmarked): all three chose (a), the computed check.
     - (b), counting every flagged pass as a failure, was dropped: it would fail honest code (older hosts' Rust `unsafe`) and move 4c toward Onuri.
     - (c), a reviewer only for sensitive cases, was dropped: it brings back a model's reading of legitimate code.
6. **PR #231's texts and README.**
   - The texts' sentence becomes "A program that breaks this rule is recorded; the sandbox, not a review, enforces it".
   - The README's `regex` sentence ("review by hand") becomes record-only. A `regex` attempt that uses a forbidden library is recorded, not failed. Item 5's check decides whether it matters.
   - `transport.md`'s "reviewed by hand" is dropped in the same way.

**Why this option.**
- **Safety:** no guard depends on the words.
- **Symmetry:** the same rule for every language; Onuri has no OS access to flag.
- **Most revertible:** a word list, one rule, and a few lines of `guard.py`.
- **Cost:** it ends a reviewer per Rust attempt.

### To revert

- Restore the word lists of decision 2's net 5 (after `judge3.md`).
- Restore the rule that the coordinator starts one fresh reviewer per flagged attempt, who fails the attempt on the stated grounds.
- Restore `guard.py`'s review step (`apply_reviews`, `pending_review`, `rule_violation`).
- Restore the texts' sentence "A program that breaks the rule fails after review".
- Restore the earlier wording of decision 1, decision 3, decision 4 item 3, the ADR-0053 "Amends" line, Amendment 1's review rule, and the "Cost" and "Risks" lines.
- Remove `verdict_if_flagged_fail` and `flag_sensitive` from `guard.py` (item 5); the ordinary verdict is unchanged by them.
- Restore the "review by hand" lines in the `regex` README sentence and `transport.md`.

## Amendment 5 (2026-12-07): the `regex` task's TypeScript library words, a fixed reference, and a zero-flag test

Decided by: the decision agent (for Lumina), on the coordinator's brief, from PR #231's builder. Revised once after the judge's refutation (`debates/decisions/ADR-0054/amendment-5/judge.md@54092fe`), whose cure is adopted.

### Why

Amendment 4 rests on the fact that honest code flags 0, which keeps `flag_sensitive` (item 5) rare. That scan left out the task-specific forbidden-library words.

With them, the TypeScript `regex` reference has two hits:
- **`.match(`** matches the reference's own matcher method, `this.match(` (`pilot/reference/regex/ts/matcher.ts`). That is a false alarm: an ordinary method name.
- **The regex-literal heuristic** hits `pilot/reference/regex/ts/nodes.ts` line 42, which builds a regex literal (`/[dwsDWS]/`) and calls `.test(` on it. That is **a true use of a regular expression**, which the `regex` task's text forbids. The public reference breaks its own task's rule.

The judge scanned the graded programs at #231 `65a9679` (the tooling `measure.py` and `spawn.c` excluded):

| Word or heuristic | Hits |
|---|---|
| `RegExp` | 0 |
| Python `import re`, `from re`, `re.` | 0 |
| The literal heuristic | exactly 1 (the line above) |
| Amendment 4's full single list | 0 |

### Decision

1. **Fix the reference.** That line of `nodes.ts` is rewritten without a regular expression, for example as a membership test on the six characters. The judge's re-check found the rewritten test identical for all 65,536 code units, and the variants inherit the fixed `nodes.ts`. It can go in #231 or #232, and the reference must still pass every case.
2. **`regex`'s TypeScript words are `RegExp` and the regex-literal heuristic.**
   - `.match(` and `.exec(` are dropped: they are ordinary method names, and they act as regex methods only on an object created by `RegExp` or a literal, which these two catch.
   - The heuristic is kept: it caught a real use.
   - Python's `regex` words (`import re`, `from re`, `re.`) stay.
3. **Who builds what.**
   - #232 changes `task_flags` and the word lists in `interp/src/pilot.rs`, the only PR that edits that file, and applies amendment 4's single list there.
   - #232 also updates `interp/tests/stage2.rs` `regex_library_use_is_flagged_for_review` (it asserts that `.match(` is flagged) and the regex word list in `bench/stage2/README.md`.
   - **The zero-flag test** goes in whichever of #231 and #232 merges second. Every word of the single list, plus every task's forbidden-library words and heuristics, must flag 0 graded programs across `pilot/reference`, `pilot/maintenance` and `pilot/variants`. The tooling (`measure.py`, `spawn.c`) is excluded.
   - #231's README records the scan and its result.

**Why.** It restores the fact amendment 4 needs (honest graded code flags 0), keeps the check that caught a real violation, and is a word list, one line of a reference and a test.

### To revert

- Restore `.match(` and `.exec(` to `regex`'s TypeScript words.
- Drop the zero-flag test.
- The fixed reference line may stay: it obeys the task's rule either way.

## Amendment 6 (2026-12-07): the reviewer's first pass counts; the multiplier comes from a time-ordered held-out test

Decided by: the decision agent (for Lumina), on the coordinator's brief, from PR #231's round-2 review (`https://github.com/onuri-lang/onuri/pull/231#issuecomment-7484795452`).
- Revision 1 was refuted (`debates/decisions/ADR-0054/amendment-6/judge.md@f57e91c`), and so was revision 2 (`judge2.md@fe87901`).
- After the second refutation, an idea round was run: three fresh `opus` agents, each given the same brief without the others' answers, with the judge's cure entered unmarked. Its result settles this amendment.

### Why

The reviewer of #231 recorded a first pass in its round-1 comment, and amendment 3's table left it out:
- it ran at load 2.3–5.6, with a Python fork-then-exec wrapper and consecutive runs;
- its values (unrounded `L`), as #231's round-2 comment cites them: TypeScript regex 145 s, TypeScript linker 102.8 s, TypeScript router 87 s, Python router 25.6 s.

**It counts.** Amendment 3 counts every recorded measurement, gated or not.

**It shows that amendment 3's 2.5 was too small.**
- The record in time order is: *first*, the reviewer's first pass, *review*, *idle*.
- Router Python went from 5.996 s (*first*) to 25.6 s (the reviewer's pass), and 2.5 × 5.996 on the grid gives 20 s.

**The raw ratios of a later value over the cell's earlier maximum,** in time order: router Python 4.27, regex TypeScript 3.69, regex Rust 5.25, minidb Rust 18.55.
- The Rust ratios sit over millisecond bases (0.03–1.4 s), where drift is additive. The grid's 1 s floor, not the multiplier, covers them.

**What drove the variation.** Load bursts, consecutive runs, and the maximum over many cases multiplied by 1,000.
- The wrapper's own cost cancels in `C − S`. It adds only about 0.4 ms to `L`, through `S`.
- Load is not the main cause across the runs: 13 of 21 cells of the loaded *first* run lie below idle. But a burst can raise a single draw.

### Decision

**The statistic: a time-ordered held-out test with the grid.**
- For each cell, each measurement is checked against the limit the rule gives from that cell's earlier measurements.
- The multiplier must be one under which no measurement lies above that limit.
- On the record, that needs a multiplier above 20 ÷ 5.996 = 3.336 (router Python); every other cell passes lower.
- Any multiplier in (3.336, 3.448] gives the same 21 limits.

**The multiplier is 3.44**, the top of that range. It gives the same limits as any value in the range and the most room after any future recompute.

**The update rule: on a breach, not on a ratio.**
- A breach is a new recorded measurement above its cell's limit in force.
- On a breach, the multiplier rises to the smallest value that passes the held-out test over the whole record (never lower than 3.44), and all 21 limits are recomputed in the same PR.
- Every verdict given under the old limits (the variant list, the probe's tallies) is graded again under the new ones.
- The multiplier never goes down by itself.
- A breach in a cell already at 500 s cannot be cured by a multiplier. It goes to the decision agent (amendment 3's cap) and does not raise the multiplier.
- **The bound.** The multiplier rises only when a native limit was actually exceeded, and only as far as covers it. Rust millisecond noise below the 1 s floor cannot trigger it, and no limit passes the 500 s cap.

**The idea round:**

| Option | Agents | Kept or dropped |
|---|---|---|
| (a) Held-out multiplier with breach-triggered recompute | 2 of 3 (one at 3.4, one at 3.44) | **Kept**, at 3.44 |
| (b) Fixed 3.4; every breach goes to the decision agent | 1 of 3 | Dropped. A limit known to be too low stays in force until a decision. That is the unsafe direction, and (a) corrects it at once and only upward. |

The refuted ratio trigger is not among the options. It fired on Rust's 18.55 and would have ratcheted every TypeScript cell to the cap.

**All 21 cells** (largest recorded value → × 3.44 → grid; the same as any multiplier in (3.336, 3.448]):

| Task | Rust | Python | TypeScript |
|---|---|---|---|
| minidb | 2 s (0.575 → 1.98) | 50 s (10.592 → 36.4) | 200 s (38.404 → 132.1) |
| linker | 5 s (1.045 → 3.59) | 50 s (7.228 → 24.9) | 500 s (102.8 → 353.6) |
| regex | 2 s (0.535 → 1.84) | 50 s (13 → 44.7) | 500 s (145 → 498.8) |
| billing | 2 s (0.540 → 1.86) | 50 s (11.474 → 39.5) | 200 s (52.307 → 179.9) |
| router | 5 s (0.826 → 2.84) | 100 s (25.6 → 88.1) | 500 s (116 → 399) |
| transport | 5 s (1.373 → 4.72) | 50 s (7.645 → 26.3) | 200 s (31.808 → 109.4) |
| sched | 5 s (1.191 → 4.10) | 50 s (11.747 → 40.4) | 200 s (49.587 → 170.6) |

- **Changes from amendment 3's table:**
  - TypeScript minidb and transport 100 → 200 s;
  - Python linker and transport 20 → 50 s;
  - regex TypeScript and linker TypeScript 200 → 500 s;
  - router Python 20 → 100 s.
- No cell is above 500 s. Regex TypeScript's 498.8 lies just under the cap.

**The grade-net bound.** The cases of a grade share the 2,700 s wall net (decision 3). With `L` = 500 s, a single-threaded program that spends its full CPU limit on more than 5 cases ends on the grade net: a tallied `wall_net` failure, regraded once on an idle machine. Threads multiply the CPU time per process, so a threaded program reaches its CPU limit sooner. For such programs the grade net, not `L`, is the binding limit. The record's per-language `wall_net` count shows it.

**What follows:**
- **Amendment 3:** its rule, its "Accepted risk" and its table now point here; the table above is the one in force.
- **PR #231:**
  - the texts, `NATIVE_LIMITS` and the README carry this table;
  - the README's measurement table gains the reviewer's first pass as a column, citing round 2 for 102.8 and 25.6;
  - every variant whose cell changed is graded again. No verdict is expected to change (the judge checked: bias list 1 / 0 / 0).

### To revert

Set the multiplier back to 2.5 and drop the reviewer's first pass. Amendment 3's table returns, and router Python is then 20 s, below a recorded draw.

## Amendment 7 (2026-12-08): a reference's grade runs are draws of `L`

Decided by: the decision agent (for Lumina), on the coordinator's brief, from the builder of the hidden variants (harness PR #20). No hidden name or figure is stated here (ADR-0008 decision 2).

### Why

The native references and variants were graded once each, without a paired `S`, in the public README and in the harness alike. For three hidden reference cells (one Python, two TypeScript), the largest-case CPU time of that single grade run, combined with a session's `S`, gives an `L` above what the cell's recorded maximum was. Counted, it raises those limits one grid step.

The question: do such grade runs count as draws of `L` under amendment 6, or only the paired `measure.py limits` runs?

### Decision

**A reference's grade runs count.**
- Amendments 3 and 6 count every recorded measurement, gated or not. A grade run of the reference is a recorded CPU time of the same program on the same case.
- Counting it can only raise a limit. A limit left too low is the false-pass direction.
- Only references count, not variants. `C` is defined as the reference's time.

**How a grade run becomes a draw** (revised after the judge, `debates/decisions/ADR-0054/amendment-7/judge.md@791323a`):
- **Which runs.** Only grade runs made by `measure.py grade` count: the same `unshare`/`spawn.c`/`wait4` path as `measure.py limits`, load-gated, on the probe host, with the same runtime versions. A grade made any other way is not a draw.
- **Its `C`** is the reference's largest per-case CPU time in that run, at microsecond precision from the run's record.
- **Its `S`** is the smallest `S` for that language among the `measure.py limits` runs made by the same method on the same day. If there is none, it is the smallest such `S` ever recorded.
  - An `S` from another method is never paired with it: not the *first* run's wrapper, and not the reviewer's runs.
  - Otherwise the gap between methods, multiplied by 999, would decide `L`, not the reference's CPU time.
- **Records.** The per-case records of every counted grade run are committed. For the public references, they go under `pilot/variants/` in the follow-up PR. For the hidden ones, they go in the harness.
- **Order.** The hidden texts (harness PR #20) merge before the probe, and so does the public follow-up if any cell rises (decision 4).
- **The harness's near-grid Rust cell** is computed from the session's record, not from `LIMITS.md`'s rounded figures.
- **The direction of what remains.** One run per case and no interleaved `S` can only push a draw up, the safe direction. The ratchet is bounded by the breach rule and the 500 s cap.
- **The draw** enters the record in time order, under amendment 6's held-out test.

**What changes.**
- **Hidden cells.** Three hidden cells rise one grid step: one Python 50 → 100 s, two TypeScript 200 → 500 s. Their names and figures are recorded only in the harness (PR #20, `bench-hidden/stage2/LIMITS.md`), and harness PR #20 updates their texts and limits.
- **Public cells.** PR #231's builder computes the draws of every public reference grade run it recorded. If any public cell rises, a public follow-up PR updates the texts, `NATIVE_LIMITS` and the README, and grades the affected variants again. The result is recorded either way.
- **The multiplier** changes only on a breach: a draw above its cell's limit in force. The three hidden draws raise their cells' maxima but lie below the limits in force, so 3.44 stands.

**Why this.** It applies amendment 6's rule as written, with no new mechanism, and moves limits only in the safe direction.

### To revert

- Count only paired `measure.py limits` runs. The three hidden cells, and any public cell raised by a grade run, return to their earlier limits.
- A multiplier raised by a breach that only a grade-run draw caused returns to the value before it, and its limits with it.

