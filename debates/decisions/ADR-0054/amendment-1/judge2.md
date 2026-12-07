verdict: refuted
ground: 3
model: claude-opus-5-5
prompt: onuri-lang/harness agents/judge/AGENT.md@a535a51
ADR: ADR-0054 amendment 1@bb0df51
security: none
re-check of: debates/decisions/ADR-0054/amendment-1/judge.md@34bfb48

# Judge (re-check): ADR-0054 amendment 1, revised

Sources: `docs/adr/0054-grader-limits-per-language.md@bb0df51` (host nets 1 and 4, decision 2's
thread rule, section "Amendment 1"), `docs/decisions/LOG.md@bb0df51`,
`debates/decisions/ADR-0054/amendment-1/judge.md@34bfb48`, `debates/decisions/ADR-0054/judge2.md@b420d51`
(question 3, cited by host net 4 for "Rust with 64 threads works").

Measurements are this judge's own, on the agents' machine (8 cores, Node.js v24.11.1, Python 3.10.12,
rustc 1.100.1, glibc's default malloc), on 2026-12-07 at a 1-minute load of 2.3–3.8. They are memory
results, which do not move with load. Each program is a few lines. Limits are set with `prlimit` to the
grader's values: TypeScript `RLIMIT_DATA` 3 GiB and `--max-old-space-size=2048`; Rust and Python
`RLIMIT_DATA` 2 GiB and `RLIMIT_AS` 4 GiB.

## Does the revision answer the first refutation?

Yes, on both of its grounds.
- TypeScript's `RLIMIT_AS` is dropped, with the reasons the first judge measured; "Not covered" now
  names `.ts` workers; the grader-limits PR tests the self-file worker under the exact TypeScript
  limits; the revert names 8 GiB and says every `.ts` case fails under it.
- The 25% threshold is gone: every variant is graded again against the re-measured `L`, and the
  load of every run is recorded.

## Ground 3: "Rust and Python threads work under their nets" is contradicted

The revised decision drops TypeScript's net because a net that fails an allowed program within the
stated limits is "made by the harness and charged to" the language, "which moves 4c toward a false
pass for Onuri". Its third reason sets TypeScript against "Rust and Python threads [that] work under
their nets", and it keeps their 4 GiB net unchanged. That claim does not hold, and the same harness
failure stays in Rust and Python.

**Cause.** glibc's malloc gives each allocating thread its own arena, up to 8 × cores (64 here), and
each arena reserves 64 MiB of address space. Reservations count against `RLIMIT_AS` but not against
`RLIMIT_DATA` (VmData stays small). So threads use up the 4 GiB net without using memory. Host net 4's
measurement (`judge2.md`, question 3) had threads allocate a little each, and had no large allocation
after them.

**Reproducers** (each thread holds one 100 KB buffer and waits; then the main thread allocates a
buffer; no flagged word, no process, no I/O beyond `/proc/self/status` for the figures):

| Program | Threads | Main allocation | `DATA` 2 GiB only | `DATA` 2 GiB + `AS` 4 GiB |
|---|---|---|---|---|
| Rust (`Vec`) | 48 | 512 MiB | ok | ok (VmSize 3.10 GiB, VmData 0.10 GiB) |
| Rust | 56, 60, 64 | 512 MiB | ok (64: VmSize 4.07 GiB, VmData 0.13 GiB) | **abort: "memory allocation of 536870912 bytes failed"** |
| Python (`bytearray`) | 48 | 0.5 GiB | ok | ok (VmSize 3.40 GiB) |
| Python | 64, 100 | 0.5 GiB | ok (100: VmData 0.80 GiB) | **`RuntimeError: can't start new thread` after 60** |

So an honest Rust program with 56 threads and about 0.6 GiB of data, or a Python program with 64
threads and about 1 GiB, fails only because of the 4 GiB net, far inside the stated 2 GiB. Threads
are allowed (decision 2), the cgroup's `TasksMax` is 256, and a `.ts` program with as many workers
now runs with no `AS` net at all. By the amendment's own argument, this is a failure made by the
harness and charged to Rust and Python. Criterion 4c compares Onuri with the worst native language,
so it moves 4c toward a false pass for Onuri. Host safety is not at stake: the cgroup and
`RLIMIT_DATA` bind first.

**Cure (measured).** Run Rust and Python cases with `MALLOC_ARENA_MAX=2` in their environment (the
grader sets it, as it sets Node.js's flag), and keep the 4 GiB net. Under it, both reproducers pass:
Rust 64 and 128 threads with 512 MiB (VmSize 0.19 and 0.32 GiB), Python 64 and 100 threads with
0.5 GiB (VmSize 0.59 and 0.88 GiB). Python's 3 GiB shared `mmap`, the reason for net 4, is unaffected
by malloc arenas and is still refused. Then:
- replace "while Rust and Python threads work under their nets" with this measurement;
- add to the grader-limits PR's test: a Rust and a Python program, 64 allocating threads and then
  a 512 MiB allocation, pass under the grader's exact limits;
- revert: drop the variable (the state before), which fails these programs.

Other options the routing may weigh: raise Rust and Python's net to 8 GiB (64 arenas plus 2 GiB of
data fit; the cgroup still bounds a shared `mmap`), or drop their `RLIMIT_AS` as well and leave
the shared `mmap` to the cgroup and the flags. The environment variable changes no stated limit
and is one line to revert.

## Grounds tried that do not hold

- **1 (scope).** No human step, no protected article, no shown security objection waived; the author
  merged nothing of its own.
- **2 (principles), TypeScript without `RLIMIT_AS`.** I looked for a TypeScript memory path that
  `RLIMIT_DATA` does not count:
  - A program's own WebAssembly memory is reserved without being counted, but each `grow` is
    counted when it is committed: under `DATA` 3 GiB, 2 GiB of `WebAssembly.Memory` filled; growing
    past 2 GiB failed ("Unable to grow instance memory"); under `DATA` 1 GiB, the first grow failed.
  - Shared WebAssembly memory (`shared: true`): two 1 GiB memories filled, the third was refused.
  - `SharedArrayBuffer` and `ArrayBuffer`: counted (first judge).
  - Worker stacks and heaps are private writable mappings, so they count.
  - Files: `node:fs` and `"fs"` are flagged, writes are bounded by `RLIMIT_FSIZE` and the tmpfs
    size, and tmpfs pages are in the cgroup. Processes: `child_process` is flagged and forbidden;
    a process tree is bounded by the cgroup.
  So nothing escapes both `RLIMIT_DATA` and the cgroup, and dropping the net opens no hole for the
  host or for results. `security: none`.
- **3, the re-measure.** "Every variant at load below 2" is achievable: the amendment's own
  measurements were at 0.9 and 1.2, the cost is CPU time only, and with no threshold no variant is
  left out. The criterion samples load before a run; a run started at 1.9 can be loaded by another
  agent's start. A note, not a refutation: record the load after each run as well, and run again
  any run whose load rose above 2.
- **4 (veto, RFC).** No open veto; no core change.
- **5 (revert).** Correct. Restoring 8 GiB restores the state before the amendment (host net 4's
  original text, which the revision keeps in parentheses), and the measured consequence is stated.
  The re-measure's revert (accept PR #231's figures) is right.
- **6 (one recommendation).** One recommendation.

## Routing

This is the second refutation of amendment 1, on ground 3, with reproducers. The decision agent runs
an idea round and takes the most revertible option among those left standing. What stands
untouched: dropping TypeScript's `RLIMIT_AS`, its test and revert, and the full idle re-measure.
The open question is only the Rust and Python net under threads (options above). PR #233 should not
merge until the amendment states one of them and drops the contradicted sentence.
