# ADR-0054: Grader limits per language for the stage-2 probe and run

- **Status:** Accepted on merge. Revision 2, after the judge's refutation on ground 3 (`debates/decisions/ADR-0054/judge.md@e65a747`); "Revision 2" at the end lists what changed.
- **Date:** 2026-12-07
- **Decided by:** the decision agent (for Lumina), CONSTITUTION 6.7, under ADR-0044 decision 2 rules 2, 3 and 4. Prompt: `onuri-lang/harness` `agents/decision/AGENT.md@1b7ef8a`. Lumina's word on this case: none since ADR-0044. The coordinator's brief relays, in its own English and not verbatim, that Fable-model usage is to be reduced and that progress is reported in percent.
- **Amends:**
  - **ADR-0020 decision 2.**
    - The native limits become CPU time, and a memory limit is added and stated.
    - The multiple, for the active tasks: ADR-0020's "about 10 times … at least 0.5 s" becomes decision 1's budget rule for Onuri and decision 2's `S + 1000 × (C − S)` for the native languages.
    - The active tasks state limits.
  - **ADR-0042 decision 9 and decision 12** (the compile child's limit becomes 30 s of CPU time with a 120 s wall net, instead of 30 s wall and `ulimit -t` = wall + 5). Also decision 12's tally: `over_time` is reported per language, and 4c twice (decision 3).
  - **ADR-0053 decision 1:**
    - the 2026-12-03 Python records are not reused, so the probe makes 48 new attempts, not 40;
    - a variant that is flagged (decision 2) is reviewed before it counts.
  - **ADR-0053 decision 5:** the probe has the new blockers of decision 4.

  Criteria 4a–4c keep their text.
- **Sources read:** issue #214, #212, #213, #211, #223, #226; `docs/status/step-cost-check-2026-12-07.md@8d6b7b9`; PR #224 at `bda552b` (body, `bench/stage2/README.md`); PR #219 at `ae89c7c` (body); PR #216's reviews (N1, N4, R3-N1); ADR-0007, ADR-0010 (decisions 3, 5, criteria 4a–4c), ADR-0020, ADR-0042 (decisions 3, 6, 9, 12, 13), ADR-0044, ADR-0048, ADR-0053 at `8d6b7b9`; `interp/src/pilot.rs@8d6b7b9` (`onuri_wall_limit`, `limited_command`, `run_cases`, `run_case`, `RUN_TIMEOUT`, `DEFAULT_ONURI_STEPS`, the Python word list, `task_flags`), `interp/src/bench.rs@8d6b7b9` (`limits`), `pilot/tasks/*.md@8d6b7b9`; the judge's verdict `debates/decisions/ADR-0054/judge.md@e65a747`. No hidden name, text or per-task result is used or stated here (ADR-0008 decision 2).

## Context

ADR-0053's probe and the 4a–4c run compare languages. A limit that depends on the machine, its load or the speed of a runtime measures those instead. Three findings show that the current limits do:

1. **Onuri on the active tasks is cut by a wall clock** (#214).
   - None of the 7 public active tasks states `**Time limit per case:**`. So an Onuri case gets `DEFAULT_ONURI_STEPS` (2·10^9) and the case child's 30 s wall clock.
   - At the measured 0.21–0.74 µs per step (load 15–21), the clock always comes first.
   - So Onuri's real limit is a wall clock on an interpreter about 15 times slower than CPython. It is not deterministic, and it is biased against Onuri.
2. **Native cases have no memory limit** (PR #224's builder).
   - Rust, Python and TypeScript cases run with only the 30 s wall clock; `run_cases` sets no `ulimit`. A Rust test program held about 8 GB after 20 s.
   - Onuri runs under the interpreter's `mem_limit` (2^25 units) and a 4 GiB address-space limit.
3. **Wall clocks failed honest work under load** (PR #216 review N4).

The judge's measurements on the active set (`judge.md@e65a747`) add three more:

4. **Native reference time is mostly start-up.** A program that only returns takes 0.01 s of CPU in Python and 0.11 s in TypeScript, and about 0 in Rust. The references' largest cases take 0.03–0.05 s (Python) and 0.18–0.23 s (TypeScript). Steps count no start-up.
5. **One unit of work costs differently in each language.** A step charges a `Map::get` 104, while a CPython dict lookup costs about what an addition does. The judge's counterexample is one complexity class worse than needed: a triple loop over 200 items with a map lookup inside.
   - **Onuri:** about 9·10^8 steps.
   - **Python:** 2.69 s of CPU.
   - Under revision 1 it failed only in Onuri.
6. **#212 is not bounded by the map's size alone.**
   - At 250 entries, one `Map::remove` costs about 24,300 steps: about 130 times a hand-written insert-and-remove pair.
   - A program that rebuilds a map on each command pays about 3.8·10^8 steps. Python does the same in milliseconds.

Also:
- **#211** (PR #219, in review) fixes the false `memory limit` failures. It keeps every reference's step count (238,996,645 in total).
- **The record's style factors:** `Map` 2.6–3.1×; hand-shifting against `Vec::insert` 84×.
- **The active references' largest cases** take 21,159 to 375,963 steps.
- **Input size.** Every public active task takes at most 250 input words, and none generates data beyond its input.

Measured for this decision on this machine (see "Measurements"):
- Node.js v24.11.1 starts with 1.27 GB of address space, 0.57 GB of it `VmData`.
- Python's `mmap.mmap(-1, n)` is not counted by `RLIMIT_DATA` (the judge's reproducer). `RLIMIT_AS` does bound it.

## Decision

Decided by: the decision agent (for Lumina).

**The principle.**
- Every language has a time limit and a memory limit. Each is stated in the task text and counted in a unit that does not depend on machine load.
- Each time limit gives the same multiple of the program's **own** work: start-up is not counted.
- Each task is checked across languages with the same naive variants, and the Onuri budget is raised wherever a variant passes in a native language and fails in Onuri.
- A wall clock remains only as a net. A cut by the net is reported apart and checked again on an idle machine.

| | Time (the limit) | Time (net) | Memory (the limit, stated) | Host net (not stated) |
|---|---|---|---|---|
| Onuri | Steps: decision 1's `B` | Case: `min(2,400 s, max(1,800 s, 2 × B × 0.74 µs))`. Compile: 30 s CPU, 120 s wall | `mem_limit` 2^25 slots | The child's 4 GiB address space |
| Rust | CPU seconds, `S + 1000 × (C − S)` | 2 × the limit + 30 s | `RLIMIT_DATA` 2 GiB | `RLIMIT_AS` 4 GiB |
| Python | as Rust | as Rust | `RLIMIT_DATA` 2 GiB | `RLIMIT_AS` 4 GiB |
| TypeScript | as Rust | as Rust | `RLIMIT_DATA` 3 GiB (1 GiB of it for Node.js's own start-up), V8 heap 2 GiB; stated as 2 GiB | `RLIMIT_AS` 8 GiB |

### 1. Onuri: step budgets in the task texts, checked against the other languages

**Budget.** Each of the 12 active tasks states its limits in the text (`**Time limit per case:**`, read by `bench::limits`). For Onuri:

  `B = max(1.5·10^8, 1000 × R, 2 × V)`, rounded up to two significant figures.

- `R` is the largest per-case step count over the task's Onuri references, on all cases.
- `V` is the largest per-case step count of an Onuri cross-language variant (below) whose counterpart passes in at least one native language.
- Both are counted on `main` after PR #219 and the #212 fix (below).

The first two terms give: minidb, billing, router, sched and transport 1.5·10^8; linker 2.3·10^8; regex 3.8·10^8. The `V` term will raise some of them. On the judge's counterexample, `sched` and `transport` rise to about 1.8·10^9.

**The floor.** At the arithmetic rate (0.21 µs per step, under load) the old 30 s clock allowed 1.43·10^8 steps, and more on an idle machine. 1.5·10^8 is above that. So for arithmetic-bound code the floor is about the old limit under load, not looser. For std-heavy code (0.74 µs per step) it is looser than the old clock. The `V` term is what protects code the meter charges more heavily.

**The cross-language check** (the builder, for each active task; the harness builder for the hidden ones, with the results recorded in the harness only):
- **Variants.** Each is written once per language, in that language's natural style, from the same algorithm:
  - (a) one complexity class worse than the reference, for example a nested scan with a map lookup inside;
  - (b) for a task with a map or dictionary: the map rebuilt on every command (removes and re-inserts);
  - (c) two classes worse.
- **Grading.** Every variant is graded in all four languages under the new limits.
- **Onuri direction.** A variant whose counterpart passes in some native language must pass in Onuri: that is `V`. It is satisfied by construction, and the PR shows it.
- **The other direction.** A variant that passes in Onuri and fails in every native language is recorded with its factor. `B` is not raised past what `V` requires, so a variant passes in Onuri only where `2 × V` lets it.
- **The record.** The PR lists every variant's steps and CPU seconds per language.

**k = 1000.**
- The factor 10 is ADR-0020's margin for the algorithm, and the factor 100 is above the 84× style factor measured between correct programs.
- k only sets a minimum. The cross-language check sets the rest, because the units differ: Context items 4 and 5 show that one k alone does not make the limits symmetric.

**#212 blocks the probe.** Judge's figures: a map rebuilt on every command costs about 3.8·10^8 steps in Onuri, over every active budget but regex's, while Python does the same in milliseconds. That is an O(n²)-operations program that Onuri's std makes O(n³), and it is a natural way to write some of these tasks. Fixing it also makes Onuri's binaries faster (rule 2), so a budget large enough to absorb it is not the better choice.
- **The fix.** The generated `Map::remove` deletes in O(1) expected steps, for example by backward-shift deletion.
- **Order.** It is merged before `R` and `V` are counted. Variant (b) then shows that the fix is enough.
- **Cost.** Every recorded count of a program that removes changes; `kvlog/a-map`'s 58,029,201 goes down. `kvlog`'s budget stays valid.

**The Onuri wall net.**
- **Case child:** `min(2,400 s, max(1,800 s, 2 × B × 0.74 µs))`. That is twice the budget's time at the natural-code rate, within the grade deadline. The text does not state it; the README documents it.
- **Compile child:** a 30 s CPU limit (`ulimit -t 30`) and a 120 s wall net. Before, it had a 30 s wall clock and `ulimit -t 35`.
- **A cut by a net** is reported with its own failure kind, `wall_net` (decision 3).

**In the text, not only in the grader's configuration.**
- An agent graded against a limit it cannot read is measured on a guess (ADR-0020 decision 2).
- The record would otherwise mix two versions of a text.
- The cost: the 8 Python attempts of 2026-12-03 no longer pass PR #224's reuse check, and are run again, for about USD 0.5 with the smaller model.

### 2. Rust, Python, TypeScript: CPU time over their own work, and a data limit, stated

**Time.**
- The stated native limits are **CPU seconds** (user + system), for the active tasks and for every task that states limits. `kvlog`'s 1, 4 and 3 s become CPU seconds.
- For each active task and language:

  `L = S + 1000 × (C − S)`, rounded up to whole seconds, and at least 1 s.

  - `C` is that language's reference's largest per-case CPU time.
  - `S` is the CPU time of the same runtime on a submission that only returns, including the grader's prelude.
  - Each is the median of 5 runs on the probe host, idle.
- There is no 30 s floor: subtracting `S` makes 1000 the same multiple of the program's own work as Onuri's k.
- **Enforcement.** `RLIMIT_CPU` = `L` on the case's processes, plus a wall net of `2L + 30 s`. A case ended by `RLIMIT_CPU` is `timed out`; one ended by the net is `wall_net`.
- **A limit above 600 s is not written**, because its net would reach the grade deadline. If one comes out above 600 s, the builder records it and the case comes back here.
- **The judge's counterexample under this rule.** For `sched` in Python, `C − S` is 0.02–0.04 s, so `L` comes to 21–41 s. The triple loop's 2.69 s passes in Python. The check then makes it pass in Onuri too, through the `V` term.

**Memory, the stated limit.**
- Every native case runs under `RLIMIT_DATA`, set by the same `/bin/sh` wrapper as the Onuri child, inside the `unshare` namespace. Rust and Python get 2 GiB.
- TypeScript gets 3 GiB, and Node.js runs with `--max-old-space-size=2048`. The extra 1 GiB is Node.js's own start-up data (0.57 GB measured). The explicit heap size removes V8's default, which depends on the host's physical memory.
- Native compile and check steps run under `RLIMIT_DATA` 4 GiB.
- Onuri's limit stays the interpreter's `mem_limit` of 2^25 slots.
- **Every active text** gets the paragraph `**Memory limit per case:** Onuri 33,554,432 interpreter slots; Rust 2 GiB; Python 2 GiB; TypeScript 2 GiB.` The README says that TypeScript's runtime start-up is not counted.
- **Why `RLIMIT_DATA`.** It counts private writable memory. `RLIMIT_AS` also counts reservations: Node.js reserves 1.27 GB at start, and WebAssembly guard regions are about 10 GB. cgroups need systemd delegation, which the grading `bwrap --unshare-all` view lacks.
- **Head-room.** The builder measures each reference's peak and requires the limit to be at least 10 times it (2 times for `rustc`); otherwise that task's limit is raised and the PR says so.

**Host safety, before the probe.** `RLIMIT_DATA` does not count everything a native program can fill:
- **Shared anonymous mappings.** Python's `mmap.mmap(-1, n)` filled 1.5 GiB under a 1 GiB `RLIMIT_DATA` (the judge's reproducer).
- **Files in the grading view's tmpfs** (#226).

So three bounds are added. None of them is a stated limit, and an honest program does not come near any of them:
1. **`RLIMIT_AS` as a host net** on every native case: Rust and Python 4 GiB, TypeScript 8 GiB. It bounds a shared mapping per process. Measured: under a 2 GiB `RLIMIT_AS`, Python's 3 GiB `mmap` is refused and a 1.5 GiB one works. Node.js starts and works at 2 GiB.
2. **The grading view's tmpfs gets a size** (`bwrap --size` before `--tmpfs`) of 1 GiB, and native cases get `RLIMIT_FSIZE` 256 MiB. This closes #226.
3. **Flagged words.** These are added to the words the graders flag for review:
   - Python: `mmap`, `multiprocessing`, `threading`, `_posixshmem`;
   - TypeScript: `child_process`, `worker_threads`, `cluster`;
   - Rust: `std::process`, `std::thread`.

   Python's `os.` and `ctypes` are already flagged. A flagged attempt is looked at by hand before it counts (as for the OS words today). This also exposes a program that spends CPU in several processes, which `RLIMIT_CPU` counts one process at a time.

**What is symmetric, and what is not.**
- **Symmetric:**
  - Every language has a stated time limit and memory limit.
  - Every time limit is at least 1000 times its own reference's work, start-up excluded.
  - Every variant that passes in a native language passes in Onuri.
  - Steps and CPU seconds do not depend on load; slots and `RLIMIT_DATA` do not depend on the machine's memory.
- **Not symmetric:**
  - Operation costs differ between languages (Context item 5), so one source moves each language's limit differently. The direction is against Onuri. The cross-language check bounds it on the active set: it covers the variants written, not every program.
  - Onuri's 2^25 slots are fewer values than 2 GiB of native scalars. The active references hold far less, which the builder records.

### 3. The host, the load, and the record

**The host.**
- The probe, the pilot and the full run grade on the agents' machine: Pop!_OS 22.04, 8 cores, 15 GiB, Node.js v24.11.1, Python 3.10.12, rustc 1.100.1.
- Its `sandbox.py preflight` passes (PR #224).
- The CI runner is not a grading host: it cannot create the namespace (#223 R3-N1).

**The load.**
- The session runs with no other agent's build or test; the coordinator pauses the lanes.
- Attempts are graded one at a time.
- `final.json` records the 1-minute load average before every grade.

**A cut by a net.**
- An attempt whose final grade failed by `wall_net` is graded again, with no model and no tokens, once the 1-minute load is below 2. The second grade is its result.
- A `wall_net` on the second grade is a failure of the attempt, not a harness failure.
- Both grades are recorded.

**The grade-deadline band.**
- A grade has 3,000 s in all (ADR-0042 decision 12). A program that is slow on every case, yet inside each case's limit, can pass that deadline and end `over_time`, which is not tallied.
- Where that happens depends on the language. On `regex` (107 cases), the judge computed it for revision 1's TypeScript limit: such a TypeScript program is between about 430 and 1,900 times its reference's work. Python's per-case limit comes first. With decision 1's net, an Onuri program near `B` on many cases ends there too.
- The builder computes the band for each task × language from the measured `S`, `C` and `B`, and records it in the texts' PR. The range runs from the work multiple at which the total passes 3,000 s to the multiple at which a case fails its limit.
- **The record.** The probe and the run report `over_time` per language, next to final success. 4c is reported twice: with `over_time` attempts left out (the rule of ADR-0042) and counted as failures. If the two give different 4c verdicts, the case comes to the decision agent before 4c is declared.

### 4. Order

**Built and merged before the probe** (builders, on Opus or the smaller tier under ADR-0052, not on Fable):
1. **PR #219** (#211), after its review.
2. **#212's fix:** O(1) expected `Map::remove` in the generated std. It has a test, and the record shows the step counts that change.
3. **The grader's limits** (`onuri`, one PR):
   - native `RLIMIT_CPU` and wall nets;
   - `RLIMIT_DATA` for cases and compiles, and Node.js's flag;
   - the native `RLIMIT_AS` host nets and `RLIMIT_FSIZE`;
   - the flagged words;
   - the Onuri compile child's CPU limit and its net, and the Onuri case net formula;
   - the parser for the memory paragraph;
   - the failure kinds `wall_net` and (where the error shows it) `memory_limit`;
   - the load figure, the regrade, `over_time` per language and the double 4c report in `guard.py` (or in PR #224, if it merges first);
   - the READMEs;
   - tests: each limit ends a program that passes it, in each language, and the judge's `mmap` reproducer fails under the grader.
4. **The tmpfs size** in `sandbox.py`'s grading view (#226).
5. **The public active texts** (`onuri`, after 1–4):
   - `S`, `C`, `R`, the cross-language variants and their results, `V`, the budgets, the memory peaks and the grade-deadline bands, all recorded;
   - the time and memory paragraphs;
   - a test that pins each active Onuri reference's largest-case step count.
6. **The hidden active texts** (`onuri-lang/harness`, one PR): the same rule and the same check. Values and results are recorded in the harness only. `bench-hidden` is rebuilt with 1–3 and the fail-closed change (harness #18).
7. **PR #224**, after its review. It reruns the 8 Python attempts, so the probe makes 48 new attempts.
8. The preflight passes on this machine at the probe's `main`, and the lanes are paused.
9. The token, pasted by Lumina (already on ADR-0053's list).

**Can follow** (before the full run): #213's documentation corrections and per-entry pins; #223 items 2–4.

## Measurements

This machine, 2026-12-07, load average 8.6–11.8. "Fails" means an allocation or start-up error.

| Runtime | At start | `RLIMIT_AS` | `RLIMIT_DATA` |
|---|---|---|---|
| Node.js v24.11.1 | VmSize 1,270,896 kB, VmData 572,904 kB, RSS 41,876 kB | Does not start at 512 MiB or 1 GiB. At 2 GiB it starts; a 1,500 MiB typed array fails. At 3 GiB a 1,500 MiB typed array works. | Does not start at 512 MiB. At 1 and 2 GiB it starts; a 1,500 MiB typed array fails. At 3 GiB it works. |
| Python 3.10.12 | VmSize 28,608 kB, VmData 3,872 kB | At 1 GiB a 1,500 MiB `bytearray` fails. At 2 GiB 1,500 works and 2,500 fails. | The same as `RLIMIT_AS` for `bytearray`. |
| Python shared `mmap` | | At 2 GiB (`RLIMIT_DATA` 1 GiB): a 3 GiB `mmap.mmap(-1, …)` is refused; 1.5 GiB is mapped and filled | **Not counted:** 1.5 GiB filled under 1 GiB (the judge's reproducer) |

The judge's figures (`judge.md@e65a747`):
- Python and TypeScript `S` and `C`.
- The triple loop: 2.69 s of CPU in Python, about 9·10^8 steps in Onuri.
- `Map::remove` per call: about 24,300 steps at 250 entries.
- The map rebuilt per command: about 3.8·10^8 steps.

The step and style figures are the record's. The per-task `S`, `C`, `R`, `V`, memory peaks and bands are the builder's (decision 4 item 5).

## Cost

- **Builders:** four pull requests in `onuri` (#212's fix; the grader's limits; the tmpfs size, which may go with the limits PR; the public texts with the variants) and one in the harness, plus their reviews.
- **Variants:** writing (a)–(c) in four languages for 12 tasks. This is mechanical work, which ADR-0052's smaller tier may do.
- **The probe:** 8 more smaller-model attempts, about USD 0.5. It waits for these builds.
- **What gives:**
  - progress, by about one or two sessions;
  - the Onuri grade time, where `V` raises a budget: a passing naive Onuri program may run for minutes per heavy case.
  - Agents writing correctly, and the size and speed of binaries, give nothing; #212's fix makes `remove` faster in compiled Onuri.

## Dissent and options not taken

- **Revision 1** (`26b8012`): `max(30 s, 1000 × C)` for the native languages and `max(10^8, 1000 × R)` for Onuri, with no cross-language check. Refuted by the judge on ground 3, with the measurements in Context items 4–6. Its cures 1–6 are adopted. Two changes go beyond the cures:
  - #212 blocks the probe outright, instead of only if a variant fails;
  - the floor is raised to 1.5·10^8, instead of only fixing the sentence.
- **Budgets only in the grader's configuration** (PR #224's builder). Not taken: an agent would be graded on a limit it cannot read, and the saving is USD 0.5.
- **ADR-0020's ~10× rule.** Not taken: style factors up to 84, and the operation-cost difference.
- **Keep wall clocks and require an idle machine.** Not taken: whether the machine was idle cannot be proven afterwards, and the fix rounds happen while the agent works.
- **Bound memory by `RLIMIT_AS` alone.** Not taken: it counts reservations, which differ by runtime. It is used as the host net only.
- **cgroup v2.** Not available inside the grading `bwrap`.
- **Risks accepted:**
  - **Operation-cost differences beyond the variants written.** The check covers three variants per task, not every program. The direction is against Onuri. The double 4c report (decision 3) and the per-language failure kinds would show a residue.
  - **CPU in several processes.** `RLIMIT_CPU` counts each process on its own. It is flagged for review (decision 2) and bounded by the wall net, not prevented.
  - **Programs that pass the grade deadline.** They are untallied, by language-dependent bands. They are recorded and reported, and 4c is reported both ways.

## Left open

- The step table's style asymmetry for a task with a tight limit (shape A).
- A CPU limit over a case's whole process tree.

## To revert

- **Decision 1.**
  - Remove the time and memory paragraphs from the active texts (public and harness). The active tasks fall back to `DEFAULT_ONURI_STEPS` and the 30 s case clock.
  - Restore the compile child's 30 s wall clock and `ulimit -t` = wall + 5, and the 1,800 s case net (`onuri_wall_limit`).
  - #212's fix may stay: it only lowers counts. To remove it too, restore the generated `remove` and its recorded counts.
  - The 2026-12-03 Python records become reusable again if the texts match their revision.
- **Decision 2.**
  - In `run_cases`, drop `ulimit -d`, `-v`, `-t` and `-f`, and Node.js's flag. Use the stated seconds as a wall clock again.
  - **And set the native seconds of the active texts to 30**, so that the earlier 30 s returns.
  - Drop the memory paragraph's parser, the tmpfs size and the added flagged words.
- **Decision 3.** Drop the load figure, the regrade and the double 4c report. The host choice needs no revert.
- **Decision 4.** The probe runs after ADR-0053 decision 5's list alone.

The failure kind `wall_net` may stay in every case: it only names a cause.

## Consequences

- ADR-0020 decision 2, ADR-0042 decisions 9 and 12, and ADR-0053 decisions 1 and 5 get a note pointing here when next edited.
- Issue #214 is answered by this ADR. #212 becomes a blocker of the probe. #226 is closed by decision 2's tmpfs size.
- `docs/decisions/LOG.md` has the line.
- No code or task text changes in this pull request.

## Revision 2 (after the judge's refutation, `judge.md@e65a747`)

1. Native limits: `S + 1000 × (C − S)`, no 30 s floor (cure 1).
2. The cross-language check with variants (a)–(c), and the `V` term in the Onuri budget (cure 2).
3. The symmetry claim replaced, and the operation-cost risk stated (cure 3).
4. #212: the bound is corrected, and #212 blocks the probe (cure 4, made stricter).
5. The floor is raised to 1.5·10^8, and the sentence is corrected (cure 5).
6. The grade-deadline band per language; `over_time` per language and 4c reported both ways (cure 6, extended).
7. The revert of decision 2 sets the native seconds to 30 (ground 5).
8. A second `wall_net` is a failure of the attempt (the regrade note).
9. The "Amends" line is complete.
10. Security: the shared-mapping gap is closed before the probe by `RLIMIT_AS` host nets and flagged words; #226 is closed before the probe by a tmpfs size and `RLIMIT_FSIZE`.
