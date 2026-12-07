# ADR-0054: Grader limits per language for the stage-2 probe and run

- **Status:** Accepted on merge
- **Date:** 2026-12-07
- **Decided by:** the decision agent (for Lumina), CONSTITUTION 6.7, under ADR-0044 decision 2 rules 2, 3 and 4. Prompt: `onuri-lang/harness` `agents/decision/AGENT.md@1b7ef8a`. Lumina's word on this case: none since ADR-0044. The coordinator's brief relays, in its own English and not verbatim, that Fable-model usage is to be reduced and that progress is reported in percent.
- **Amends:** ADR-0020 decision 2 (the native limits become CPU time; a memory limit is added and stated; the active tasks state limits); ADR-0042 decision 9 (the Onuri compile child's limit becomes CPU time). Criteria 4a–4c are unchanged.
- **Sources read:** issue #214, #212, #213, #211, #223; `docs/status/step-cost-check-2026-12-07.md@8d6b7b9`; PR #224 at `bda552b` (body, `bench/stage2/README.md`); PR #219 at `ae89c7c` (body); PR #216's reviews (N1, N4, R3-N1); ADR-0007, ADR-0010 (decisions 3, 5, criteria 4a–4c), ADR-0020, ADR-0042 (decisions 3, 6, 9, 12, 13), ADR-0044, ADR-0048, ADR-0053 at `8d6b7b9`; `interp/src/pilot.rs@8d6b7b9` (`onuri_wall_limit`, `limited_command`, `run_cases`, `run_case`, `RUN_TIMEOUT`, `DEFAULT_ONURI_STEPS`), `interp/src/bench.rs@8d6b7b9` (`limits`), `pilot/tasks/*.md@8d6b7b9`. No hidden name, text or per-task result is used or stated here (ADR-0008 decision 2).

## Context

ADR-0053's probe and the 4a–4c run compare languages. A limit that depends on the machine, its load or the speed of a runtime measures those instead. Three findings show that the current limits do:

1. **Onuri on the active tasks is cut by a wall clock** (#214). None of the 7 public active tasks states `**Time limit per case:**`, so an Onuri case gets `DEFAULT_ONURI_STEPS` (2·10^9) and the case child's 30 s wall clock. At the measured 0.21–0.74 µs per step (load 15–21), the clock always comes first. So the Onuri limit is a wall clock on an interpreter about 15 times slower than CPython. It is not deterministic, and it is biased against Onuri.
2. **Native cases have no memory limit** (PR #224's builder): Rust, Python and TypeScript cases run with only the 30 s wall clock (`run_cases` sets no `ulimit`). A Rust test program held about 8 GB after 20 s. Onuri runs under the interpreter's `mem_limit` (2^25 units) and a 4 GiB address-space limit. One language has a limit the others escape, and a native case can exhaust the host.
3. **Wall clocks failed honest work under load** (PR #216 review N4). At load 28–41, honest Onuri cases near the 30 s limit were `timed out`.

Also relevant:
- **#211** (in review as PR #219): correct natural Onuri programs met `memory limit` inside their budget. PR #219 gives a returned call's stack objects back, and keeps every reference's step count (238,996,645 in total, unchanged).
- **The step-cost record's style factors:**
  - std against hand-written: `Map` 2.6–3.1×; `Map::remove` 525× at 2,000 entries (#212, about 0.26 × the map's length);
  - hand-shifting against `Vec::insert`: 84× the other way;
  - `kvlog`'s three styles lie within 2.3×.
- **Head-room today:** the active references' largest cases take 21,159 to 375,963 steps (minidb 21,159; linker 220,184; regex 375,963; billing 34,718; router 37,323; transport 144,281; sched 126,952).
- **Task size.** Every public active task takes at most 250 input words (most "at most 200" items of each kind; minidb at most 120 rows). None generates data beyond its input. That rules out `kvlog`'s `GEN`, and `kvlog` is a candidate, not active.

Measured for this decision (this machine; see "Measurements"):
- Node.js v24.11.1 starts with 1.27 GB of address space, 0.57 GB of it `VmData`.
- It does not start under `RLIMIT_AS` 1 GiB or under `RLIMIT_DATA` 512 MiB. It starts and works under either limit at 2 GiB.
- Python 3.10.12 starts with 3.9 MB of `VmData`.

## Decision

Decided by: the decision agent (for Lumina).

The principle: **every language has a time limit and a memory limit, each stated in the task text and each counted in a unit that does not depend on machine load. A wall clock remains only as a safety net, far above the stated limit. A cut by that net is reported apart and checked again on an idle machine before it counts.**

| | Time (the limit) | Time (safety net) | Memory (the limit) | Stated in the text |
|---|---|---|---|---|
| Onuri | Interpreter steps (deterministic) | Case child: 1,800 s wall. Compile child: 120 s wall | `mem_limit` 2^25 units (deterministic); the child's 4 GiB address space stays as the host net | Steps and slots |
| Rust | CPU seconds (user + system), `RLIMIT_CPU` | 2 × the CPU limit + 30 s | `RLIMIT_DATA` 2 GiB | CPU seconds and 2 GiB |
| Python | CPU seconds, as Rust | as Rust | `RLIMIT_DATA` 2 GiB | as Rust |
| TypeScript | CPU seconds, as Rust | as Rust | `RLIMIT_DATA` 3 GiB, of which 1 GiB is an allowance for Node.js's own start-up memory; V8 heap `--max-old-space-size=2048` | CPU seconds and 2 GiB |

### 1. Onuri: step budgets in the task texts

**Budget.** Each of the 12 active tasks states its own limits (`**Time limit per case:**`, read by `bench::limits`). For Onuri:

  `B = max(10^8, 1000 × R)`, rounded up to two significant figures,

where `R` is the largest per-case step count over all of the task's Onuri references, on all cases, hidden ones included. For the public active tasks the record's counts give:

| Task | R | B |
|---|---|---|
| minidb | 21,159 | 100,000,000 |
| linker | 220,184 | 230,000,000 |
| regex | 375,963 | 380,000,000 |
| billing | 34,718 | 100,000,000 |
| router | 37,323 | 100,000,000 |
| transport | 144,281 | 150,000,000 |
| sched | 126,952 | 130,000,000 |

The builder recounts `R` on `main` after PR #219 merges, sets B from the recount, and records both. The hidden active tasks follow the same rule; their values are recorded in the harness only.

**Why k = 1000, and the floor.** These tasks were not designed as performance tasks: their limit has to stop a program that runs away, and must not decide a correct one.
- k = 10 × 100. The 10 is ADR-0020's margin for the algorithm. The 100 covers the largest style factor measured between correct programs (84: hand-shifting against `Vec::insert`) and #212's factor on these tasks (below).
- ADR-0020's ~10× rule, used for `kvlog`, would let a style factor of 84 fail a correct program.
- The floor 10^8 is about what the 30 s clock allowed at the measured rates (0.4–1.4·10^8 steps). So no task's Onuri limit becomes tighter than it is now.
- At the natural-code rate (0.74 µs per step), the largest B (3.8·10^8) runs out in about 280 s. That is far inside the 1,800 s safety net.

**#212 does not have to be fixed before the probe; the budget absorbs it on this set.**
- A `Map::remove` costs about 104 + 96·len + table/4 steps. Against a hand-written table that is a factor of about 0.26 × len.
- With at most 250 input words and no generated data, no map of an active task holds more than about 250 entries. So the factor is at most about 67, inside the 100 of k.
- **Condition.** A task whose maps can pass about 380 entries, where the factor passes 100, gets its budget only after #212 is fixed (O(1) expected `remove` in the generated std). This covers `kvlog` if it is activated, and every shape-A task of ADR-0053 decision 3.
- The harness builder checks this bound for each hidden active task and records it in the harness. A hidden task that fails it waits for #212.

**The wall clock for Onuri stays as a safety net.**
- The case child keeps the existing 1,800 s net, which already applies to a task with stated limits (`onuri_wall_limit`). The text does not state it as a limit; `bench/stage2/README.md` documents it.
- The Onuri compile child's 30 s wall clock (ADR-0042 decision 9) becomes a 30 s **CPU** limit (`ulimit -t`), with a 120 s wall net. The compiler runs one thread at a time, so its CPU time does not grow with the load.
- A case or compile ended by a net, not by its budget or CPU limit, is reported with its own failure kind (`wall_net`). Decision 3 says how such a cut is checked before it counts.

**In the text, not only in the grader's configuration.**
- ADR-0020 decision 2 put limits into the text so that "the agent sees exactly the limit it is graded under". An agent that writes against an unstated limit is measured on a guess.
- Reuse is the other side. With the texts changed, the 8 Python attempts of 2026-12-03 no longer qualify for reuse (PR #224's reuse check compares the task text), and are run again: 8 smaller-model attempts, about USD 0.5 at the 2026-12-07 rate.
- Mixing attempts made under two versions of a text would also break ADR-0020's rule that no result mixes two versions of a task. Fairness and a clean record are worth USD 0.5.

### 2. Rust, Python, TypeScript: CPU time and a data limit, stated

**Time.**
- The stated native limits become **CPU seconds** (user + system of the case's processes), not wall seconds. This holds for the active tasks and for every task that states limits (`kvlog`'s 1, 4 and 3 s become CPU seconds).
- For each active task and language: `max(30 s, 1000 × C)`, rounded up to whole seconds, where `C` is that language's reference's largest per-case CPU time, measured on the probe host. The same k as Onuri. The floor is today's 30 s.
- **Enforcement:**
  - `RLIMIT_CPU` = the limit, set on the case's processes.
  - A wall net of 2 × the limit + 30 s, for a program that sleeps or blocks.
  - A case ended by `RLIMIT_CPU` is `timed out`; one ended by the net is `wall_net` (decision 3).
- **A CPU limit above 600 s is not written.** It would make the per-case net (2 × 600 + 30 s) reach the grade deadline of 3,000 s. If one comes out above 600 s, the builder records it and the case comes back here. None is expected: the native references measured so far take under 0.4 s.

**Memory.**
- Every native case runs under `RLIMIT_DATA` (`ulimit -d`, set by the same `/bin/sh` wrapper as the Onuri child, inside the `unshare` namespace). Rust and Python get 2 GiB. TypeScript gets 3 GiB, and Node.js runs with `--max-old-space-size=2048`.
  - The extra 1 GiB is Node.js's own start-up data (0.57 GB measured), rounded up with room for its threads and JIT.
  - The explicit V8 heap limit removes V8's default, which depends on the host's physical memory.
- Native compile and check steps (`rustc`, `node --check`, Python's compile check) run under `RLIMIT_DATA` 4 GiB. A compile is also a way to exhaust the host.
- **Why `RLIMIT_DATA` and not the other mechanisms.**
  - `RLIMIT_AS`: it counts address space that holds no memory. Node.js's start-up reservation is 1.27 GB, and WebAssembly guard regions are about 10 GB. A limit generous enough for Node.js would be loose for Rust and Python, and one tight for Rust and Python would refuse to start Node.js.
  - `RLIMIT_DATA` counts writable private memory: what a program can actually fill (Linux 4.7 and later counts anonymous `mmap` too). Measured: Python fails cleanly with `MemoryError` at the limit; Node.js fails at the limit and starts at 1 GiB and above.
  - A cgroup memory limit would count resident memory exactly. But it needs systemd delegation, which the grading `bwrap --unshare-all` view does not have, and its availability differs by host.
- **Onuri's** memory limit stays the interpreter's `mem_limit` of 2^25 units, now stated in the text.
- **A memory paragraph in every active text**, after the time paragraph: `**Memory limit per case:** Onuri 33,554,432 interpreter slots; Rust 2 GiB; Python 2 GiB; TypeScript 2 GiB.` The README says that TypeScript's runtime start-up is not counted in its 2 GiB.
- **Head-room.** The builder measures each reference's peak (Onuri: slots held; native: peak `VmData` or RSS) on its largest case, and `rustc`'s peak on the Rust references. Each limit must be at least 10 times the reference's peak (2 times for `rustc`), otherwise that limit is raised for the task and the PR says so. The active tasks are small (at most 250 input words), so no reference is expected to come near.

**Symmetry.**
- No language escapes a time limit or a memory limit, and each limit is stated.
- Each time limit is the same multiple (1000×) of that language's own reference, so none tests a runtime's speed.
- Steps and CPU seconds do not depend on load. Slots and `RLIMIT_DATA` do not depend on the machine's memory.
- The units differ: Onuri slots hold one scalar each, so 2^25 slots is 128–256 MiB of native scalars. 2 GiB is the more generous budget in values, and that is accepted: Onuri's limit is the interpreter's existing one. The active references hold far less, which the builder records.

### 3. The host and the load

- **The probe, the pilot and the full run grade on the agents' machine:** Pop!_OS 22.04, 8 cores, 15 GiB, Node.js v24.11.1, Python 3.10.12, rustc 1.100.1. Its `sandbox.py preflight` passes (PR #224): the native PID namespace is created nested inside the grading `bwrap`, and the grader refuses without `unshare`.
- **The CI runner is not a grading host.** It cannot create the namespace (#223 R3-N1), so `pilot grade` refuses native submissions there with exit 2. CI tests say plainly that they skipped the native branch. That is #223's remaining item, and it does not block the probe.
- **Load.** The limits no longer depend on load, but the safety nets and the fix rounds' real time still do. So:
  - the session runs with no other agent's build or test on the machine (the coordinator pauses the lanes for it);
  - attempts are graded one at a time, since one grade can take about 4 GiB;
  - `final.json` records the 1-minute load average before every grade (PR #216 review N4's suggestion).
- **A cut by a net.** An attempt whose final grade failed by `wall_net` is graded again, with no model and no tokens, once the 1-minute load is below 2. The second grade is its result. Both grades are recorded, and the record counts such cuts per language. Steps and CPU seconds give the same result on a regrade, so only the nets can change it.

### 4. Order

**Built and merged before the probe** (builders; Opus or the smaller tier under ADR-0052, not Fable):

1. **PR #219** (#211), after its review.
2. **The grader's limits** (`onuri`, one PR):
   - native `RLIMIT_CPU` and wall nets;
   - `RLIMIT_DATA` for cases and compiles, with Node.js's flag;
   - the Onuri compile child's CPU limit and its 120 s net;
   - a parser for the memory paragraph (`bench::limits`);
   - the failure kinds `wall_net` and, where the error shows it, `memory_limit` for native cases;
   - the load figure in `final.json`, and the regrade rule of decision 3 in `guard.py` (or the record of PR #224's guard, if that merges first);
   - `bench/stage2/README.md` and `pilot/README.md`;
   - tests: each limit ends a program that passes it, in each language, and a reference passes under it.
3. **The public active texts** (`onuri`, after 1 and 2):
   - the time and memory paragraphs of the 7 public active tasks, derived by decisions 1 and 2;
   - the PR records `R`, `C` and the memory peaks on this host;
   - a test that pins each active Onuri reference's largest-case step count (the base of its budget), so that a change of the step table that moves a budget's base shows in CI (the part of #213 the probe needs).
4. **The hidden active texts** (`onuri-lang/harness`, one PR): the same paragraphs by the same rule, values and the #212 bound check in the harness only, and `bench-hidden` rebuilt with 2 and with the fail-closed change (harness #18).
5. **PR #224** (guard and preflight), after its review. Its reuse check will refuse the 2026-12-03 Python records, and the 8 are run again within the probe: 48 new attempts instead of 40.
6. The preflight passes on this machine at the probe's `main`, and the lanes are paused.
7. The token, pasted by Lumina (already on ADR-0053's list).

**Can follow** (before the full run, not the probe):
- #213's corrections of the documented formulas and its per-entry pins;
- #223 items 2–4;
- #212 (before any task whose maps can pass 380 entries, which includes every shape-A task).

ADR-0053 decision 5's other full-run conditions are unchanged.

## Measurements

This machine, 2026-12-07, load average 8.6–11.8. `ulimit` in a fresh `bash` per run. "Fails" means the runtime exits with an allocation or start-up error.

| Runtime | At start | `RLIMIT_AS` | `RLIMIT_DATA` |
|---|---|---|---|
| Node.js v24.11.1 | VmSize 1,270,896 kB, VmData 572,904 kB, RSS 41,876 kB | fails to start at 512 MiB and 1 GiB; at 2 GiB starts, a 1,500 MiB typed array fails; at 3 GiB a 1,500 MiB typed array works | fails to start at 512 MiB; at 1 and 2 GiB starts, a 100 MiB typed array works, a 1,500 MiB one fails; at 3 GiB a 1,500 MiB one works |
| Python 3.10.12 | VmSize 28,608 kB, VmData 3,872 kB | 1 GiB: a 1,500 MiB `bytearray` fails (`MemoryError`), 100 MiB works; 2 GiB: 1,500 MiB works, 2,500 fails | the same at the same values |

The step, rate and style figures are the record's (`docs/status/step-cost-check-2026-12-07.md@8d6b7b9`); the budget table above is computed from them. Native reference CPU times and every reference's memory peak are the builder's measurements (decision 4 item 3), not taken here.

## Cost

- **Builders:** three pull requests (grader limits; public texts; harness texts and `bench-hidden`) and their reviews.
- **The probe:** 8 more smaller-model attempts, about USD 0.5, unmeasured outside Python. The probe waits for the four builds.
- **What gives:** progress, by those builds, about one session.
  - Size and speed of binaries: nothing.
  - Agents writing correctly: nothing; the limits now say what they are.

## Dissent and options not taken

- **Budgets only in the grader's configuration** (PR #224's builder noted the reuse cost). Not taken: an agent would be graded on a limit it cannot read (ADR-0020 decision 2), and the record would mix two versions of a text. The saving is USD 0.5.
- **ADR-0020's ~10× for the active tasks.** Not taken: the style factors between correct Onuri programs measured up to 84, and #212's up to 67 on these tasks. 10× would let a style fail a correct program.
- **Fix #212 first.** Not taken for the active set: the bound above keeps its factor inside k. It is required before a task with larger maps.
- **Keep wall clocks and require an idle machine.** Not taken: idle is a condition the record cannot prove after the fact, and fix rounds happen while the agent works. The brief's goal is limits that do not depend on load.
- **`RLIMIT_AS` per language with a measured base** (the brief's `prlimit --as` option). Workable, but it counts reservations and guard regions, which differ by runtime version, not by program. `RLIMIT_DATA` counts what a program fills.
- **cgroup v2 `memory.max`.** Exact, but it is not available inside the grading `bwrap` without systemd delegation, and its availability depends on the host.
- **Risks this decision accepts:**
  - **Separate processes.** `RLIMIT_CPU` counts each process on its own, so a native program that forks workers could spend more CPU in total than its limit. The wall net (2× + 30 s) bounds it. The tasks do not reward it, but it is not prevented. Onuri cannot do it.
  - **Files.** A native program can still fill the grading view's tmpfs with files; that memory is not counted by `RLIMIT_DATA`. This is a host-safety gap. It does not bias a language, and it is tracked in #226.
  - **A slow but correct program can still go untallied.** A program near its limit on every case can pass the 3,000 s grade deadline (ADR-0042 decision 12, review N1; for example, 107 cases × 30 s). It becomes an untallied harness failure, as it is today, reported by count.

## Left open

- The style asymmetry of the step table (record finding 4) for a task with a tight limit (shape A). This decision makes it harmless only for k = 1000.
- A CPU limit over the whole process tree.
- A size limit on the grading view's tmpfs (#226).

## To revert

- **Decision 1:** remove the two paragraphs from the active texts (public and harness). The active tasks fall back to `DEFAULT_ONURI_STEPS` and the 30 s case clock. Restore the Onuri compile child's 30 s wall clock (`ONURI_COMPILE_TIMEOUT`, `ulimit -t` = wall + 5). The 2026-12-03 Python records become reusable again if the texts match their revision.
- **Decision 2:** in `run_cases`, drop `ulimit -d` and `ulimit -t` and Node.js's flag, and use the stated seconds as a wall clock again (`run_case`'s `timeout`). Drop the memory paragraph's parser.
- **Decision 3:** drop the load figure and the regrade. The host choice needs no revert.
- **Decision 4:** the probe runs after ADR-0053 decision 5's list alone.

The `wall_net` failure kind may stay in each case: it only names a cause.

## Consequences

- ADR-0020 decision 2 and ADR-0042 decision 9 get a note pointing here when next edited.
- Issue #214 is answered by this ADR. #212's comment records the bound and its condition.
- `docs/decisions/LOG.md` has the line.
- No code or task text changes in this pull request.
