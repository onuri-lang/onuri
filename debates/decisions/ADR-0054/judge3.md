verdict: refuted
ground: 3
model: claude-opus-5-5
prompt: onuri-lang/harness agents/judge/AGENT.md@1b7ef8a
ADR: ADR-0054@bf23832
security: the 7 GiB cgroup does not make "the program dies first" true: the grading view's `/home` and `/dev` are tmpfs mounts with no size, a native case can fill them past the cgroup limit, and the cgroup OOM killer then kills the grader, so the grade becomes an untallied harness failure (reproducer below); a case can also lower its own `oom_score_adj` from 1000 back to 0
re-check of: debates/decisions/ADR-0054/judge2.md@0ce068e (after the idea round `debates/decisions/ADR-0054/idea-round.md@bf23832`)

# Judge (third verdict): ADR-0054 revision 3

Sources: `docs/adr/0054-grader-limits-per-language.md@bf23832`, `docs/decisions/LOG.md@bf23832`,
`debates/decisions/ADR-0054/idea-round.md@bf23832`, `judge.md@0e684e5`, `judge2.md@0ce068e`;
`CONSTITUTION.md` 6.6, 6.7, 7.4, ADR-0010 (4a–4c), ADR-0020 (decision 2), ADR-0042 (decisions 9,
12, 13), ADR-0044 (decision 4), ADR-0053, `docs/status/step-cost-check-2026-12-07.md`,
`interp/src/pilot.rs` (`tally`, `run_cases`, `run_case`, `own_pidns`, `limited_command`, the word
lists), `bench/stage2/sandbox.py` (`base_args`, `grading_view`, `classify`, `final_attempt`), all
at `3ac0544`; issues #212, #223, #226; PR #227's body. Measurements below were made by this judge
on the agents' machine (Pop!_OS 22.04, systemd 249, 8 cores, 15 GiB), 2026-12-07, load about 9–11.

## Routing that applies now

This is the verdict after two refutations (both ground 3) and an idea round. Under the judge's
prompt, the most revertible standing option settles every ground except ground 1 (bullets 2–4)
and ground 2 with a reproducer: only those keep the decision from taking effect. The ground found
below is ground 3, so it does **not** stop the decision. The `security` line is not `none`, so the
decision agent answers the concern in the ADR and the 6.6 security reviewer sees it before
dependent work (decision 4, items 2 and 3) merges.

## Does revision 3 answer the second refutation?

Yes. The second refutation's ground was a stated per-case budget that the clocks made fictional,
and a symmetry claimed "by construction". Revision 3 drops the symmetry claim, sizes the pool to
the net (1.6·10^9 × 1.5 µs = 2,400 s < 2,700 s), states the net and its slow operations in the
text, makes a net cut a tallied failure (`wall_net`) with a regrade on an idle machine, and
computes 4c with and without those failures. It takes cure 4 and cure 5 of `judge2.md`, and its
second security concern (fork trees) is answered by the cgroup, which works (below). The chosen
option, I2, is one the two refutations leave standing.

## Ground 3: the pool creates a bias toward Onuri that the ADR says does not exist and does not measure

The ADR rests its fairness on one sentence (Context, item 8): "No reverse bias. The judge found
nothing that passes in Onuri and fails in every native language." Its bias list then measures one
direction only (decision 1: "every variant that passes in some native language and fails in
Onuri"), and its 4c guard covers only `wall_net`. Two things are wrong with item 8:

1. **The wrong test.** Criterion 4c (ADR-0010) compares Onuri with "the worst of Python,
   TypeScript and Rust". A program that passes in Onuri and fails in *one* native language (the
   one that ends up worst) moves 4c toward a pass. "Fails in every native language" is not the
   condition that matters.
2. **Item 8 was found under per-case limits.** The pool lets one case take almost all of `G`.
   The native limit stays per case at 1000 times the program's own work, `S + 1000 (C − S)`.

**Counterexample (the ADR's own formulas and the record's step counts).** Take a program that is
correct and `k` times slower than its reference on the largest case only (an algorithm one class
worse that bites only on the large input), with the same slowdown in each language:

| Task (public) | Largest case `R` | Rest of the grade | Onuri passes (pool) if | Python passes (`L = S + 1000 (C − S)`) if |
|---|---|---|---|---|
| regex | 375,963 | 1,509,570 | `k` ≤ 4,251 (about 1,180 s at 0.74 µs per step, inside 2,700 s) | `k` ≤ 1,000 |
| linker | 220,184 | 3,479,600 | `k` ≤ 7,250 | `k` ≤ 1,000 |
| minidb | 21,159 | 510,187 | `k` ≤ 75,000 | `k` ≤ 1,000 |

For every `k` between 1,000 and those bounds, the program passes in Onuri and fails in Python
(and in TypeScript where its `L` is set by the same formula rather than a floor). Equal slowdowns
are the neutral case; where the reference uses a map and the naive program scans instead, Onuri's
ratio is the smaller one (a `Map::get` is charged 104 steps, a CPython dict lookup costs about an
addition: `judge.md`, point 2), which widens the band. Revision 2's per-case budget capped Onuri
near 1000 × `R` on these tasks; the pool removes that cap.

The opposite shape is the ADR's "Not covered" bullet, and it is correct: a program uniformly `k`
times slower on every case fails in Onuri only because of pooling once `k` passes `G` ÷ the
reference grade (regex 849, linker 432, minidb about 3,000), while Python's per-case limit passes
it up to 1,000. So the pool biases in both directions depending on how the extra work is spread
over the cases, and only the direction against Onuri is listed. Pass or fail does **not** depend
on case order: `tally` runs every case of a full grade, so a pool failure happens exactly when the
sum of steps passes `G`, and a `wall_net` exactly when the sum of wall times passes 2,700 s; only
which case is named `timed_out` depends on order. The native languages also have a shared pool,
the 2,700 s wall net, but it is counted in their own seconds, so in multiples of their own work it
is several times looser than `G` is for Onuri.

**Cure (text):**
1. Context, item 8: replace it with "Reverse bias. Under the pool, a program `k` times its
   reference on one case only, with 1,000 < `k` ≤ (`G` − the rest of the grade) ÷ `R`, passes in
   Onuri and fails in a native language whose `L` is `S + 1000 (C − S)`. Criterion 4c compares
   with the worst native language, so this bias can move 4c toward a pass."
2. Decision 1, "The residual bias": add "The record also lists every variant that passes in Onuri
   and fails in some native language, with the same figures."
3. Decision 3, "The record": add "4c is also computed with every Onuri pass counted as a failure
   whose steps on some case exceed 1,000 times the reference's steps on that case (the native
   per-case rule, applied to Onuri's deterministic counts). If this changes the 4c verdict, the
   case comes to the decision agent before 4c is declared."

## Ground 3, second instance: "the program dies first" and "only a program that escapes its stated limit meets the cgroup"

Decision 2, host net 1: "7 GiB lies above everything a grade holds within its stated limits: …
the tmpfs at 1 GiB; the grader." Net 2: "the OOM killer chooses the program, not the grader. A
program can then end its own case as `crashed`, a failure, and cannot make the grade a harness
failure." Net 3 sizes one tmpfs. But `base_args` (`sandbox.py@3ac0544`) mounts three writable
tmpfs file systems in the grading view: `/tmp`, `/home` (`--tmpfs /home`) and `/dev` (`--dev`).
Only `/tmp` gets `--size`. Pages of a file on tmpfs belong to no process, so killing the program
frees none of them, and `RLIMIT_FSIZE` bounds one file, not the number of files. The full
reproducer is under "Security concern". Result: the case is killed (`-9`), and then the grader
itself is OOM-killed (scope exit 137), for `/home/agent`, `/dev/shm` and `/dev` alike. At the
ADR's values (7 GiB; `/home` and `/dev` default to half of 15 GiB) a Python case writing 28 files
of 256 MiB does the same. `classify` then returns a harness failure, and `final_attempt` records
`final_ok: null`, "counted apart, never as a failed attempt". Python's builtin `open` is not a
flagged word, so a review would not see it. The claim is contradicted by a reproducer. It is
ground 3, not ground 2: the gap predates the ADR (with no cgroup, the same writes press the whole
host), and the ADR narrows it. A fresh grader is unaffected in host safety: the 7 GiB cgroup
holds, and the host survives.

Also: `oom_score_adj` does not stay at 1000. Measured: a process started at 1000 under
`unshare --user --pid --fork --mount-proc --kill-child` writes 0 to `/proc/self/oom_score_adj`
and succeeds (below the inherited minimum is refused). The program can make itself as good a
victim as the grader; the OOM killer then picks by size, and a fork tree of many small processes
can leave the grader as the largest.

**Cure (text):** net 3: "The grading view's `/tmp` gets `--size 1G`; `/home` gets `--size 16M`;
`/dev` is remounted read-only after it is made (`--remount-ro /dev`)." Net 2: "If the scope's
`memory.events` shows an `oom_kill` during a grade, the grade is a failure of the attempt of kind
`memory_limit`, not a harness failure; `oom_score_adj` is a preference, which the program can
undo." Measurements: the reproducer.

## The questions put to this judge

- **Cgroup feasibility.** Not refuted. Checked: `user@1000.service`'s `cgroup.subtree_control` is
  `memory pids`; `systemd-run --user --scope -q -p MemoryMax=200M -p MemorySwapMax=0 -p
  TasksMax=64` around `bwrap --unshare-all --die-with-parent …` with the second judge's fork
  program inside gave statuses `[9, 9, 9, 0]` (three children OOM-killed). With `TasksMax=64` a
  fork loop inside `bwrap` failed at 61 children (`EAGAIN`). `sandbox.py` runs on the host with
  the host's environment (`XDG_RUNTIME_DIR` set), and the grading view has no `/sys`, so the
  program cannot leave the scope. Revision 1's "no cgroups inside the sandbox" does not apply: the
  scope is made outside `bwrap`, and preflight fails closed.
- **1.5 µs per step.** It is not an upper bound, and the ADR does not claim one: "except where a
  program spends its steps on operations slower than 1.5 µs per step", and the text warns of
  front inserts and large allocations. A program inside `G` can meet the net: about 2.1·10^8 steps
  of `Vec::insert(0)` into 100,000 elements at 12.7 µs, or about 1.4·10^6 steps of
  `Vec::with_capacity(4000000)` at 1,970 µs. That limit is now stated, and its cut is a tallied
  failure, regraded once when idle, with 4c also computed without such failures. That is the
  `judge2.md` cure 4 alternative, so not refuted. The budget is not fictional for ordinary code.
- **Arithmetic of "no `over_time` except a harness fault".** It holds. Native: 240 s (compile
  or check, one step per language in `grade_rust`/`grade_python_files`/`grade_ts_files`, with the
  wall net on the step's command, so TypeScript's per-file `node --check` children are inside it)
  plus 2,700 s gives 2,940 s, under 3,000 s. Onuri: 120 s plus 2,700 s gives 2,820 s. The probe:
  2,700 s + 5 (`limited_command`: `ulimit -t` = wall + 5) gives 2,705 s. About 60 s of slack covers
  file writes and the isolation probes, if the 2,700 s is counted from the first case's start with
  the overhead between cases inside it, as decision 3 implies ("what is left of the 2,700 s").
  This is not a ground.
- **The flag-review rule.** Not a refutation; two gaps. (a) "starts another process or a thread
  that does the task's work in parallel" fails a correct program by a rule that no task text
  states (`pilot/tasks/*.md` say nothing about processes or threads), while the ADR's own
  principle is that "an agent should read the limit it is graded on". Onuri has no such
  capability, so the rule removes nothing Onuri has. But failing an honest native program by an
  unstated rule lowers that language's success, which moves 4c toward a pass. Cure: add the rule
  to the shared limits paragraph. (b) The words are easy to miss: `concurrent.futures`'
  `ProcessPoolExecutor`, `pty.spawn`, and Rust's `use std::{io, process::Command}` contain none of
  them. Threads are not flagged at all, so the thread half of the rule applies only to attempts
  flagged for something else. The cgroup bounds such trees' memory and count. Their CPU is bounded
  by `L` per process and by the wall nets: a fairness gap, listed under "Risks accepted" already.
  Who starts the reviewer is not named (presumably the coordinator); its finding is recorded, one
  line per attempt.
- **Amends, revert, scope, 6.6, 6.7.**
  - Amends: complete for the ADRs it changes. The double 4c computation, with its routing back to
    the decision agent, adds a step before ADR-0010's 4c is declared and could name ADR-0010.
    That is a note, not a ground.
  - Revert (ground 5, not refuted; two gaps):
    - decision 2's revert sets "the native seconds of the texts to 30", but `kvlog` stated 1, 4
      and 3 s before; restoring them needs "and `kvlog`'s 1, 4 and 3 s as wall seconds";
    - the flag-review rule and the ADR-0053 decision 1 amendment ("a flagged attempt is reviewed
      before it counts") have no revert line.
  - Scope (ground 1): no human step is treated as done (the token stays on ADR-0053's list); no
    bounded clause is amended; no reproduced objection is waived (`mmap` and fork are answered);
    the author builds nothing.
  - 6.6: the security reviewer sees items 2 and 3 ("Cost"; "Consequences" names only the
    grader-limits PR and should also name item 3, the sandbox PR that holds the cgroup).
  - 7.4: the scope is a file change in `sandbox.py`, not a host setting.
  - Ground 4 (no veto or core RFC) and ground 6 (one decision) are not refuted.
- **Ground 2.** Not refuted. Every change adds a bound or a record. The holes above predate the
  ADR, and the ADR narrows them.

## Spot checks

- `G` × 1.5 µs = 2,400 s; 1.6·10^9 ÷ 107 = 1.50·10^7 (ADR "about 1.4·10^7": slightly low, harmless);
  30 s ÷ 0.21 µs = 1.43·10^8: hold.
- Node.js v24.11.1 at start: VmData 572,672 kB, RSS 41,908 kB (ADR 572,904 / 41,876): holds;
  VmSize 1,205,260 kB here against the ADR's 1,270,896 (5% lower; not load-bearing).
- Python 3.10.12 at start: VmData 3,868 kB (ADR 3,872): holds.
- The user cgroup reproducer: three of four children killed with signal 9, as the ADR states.
- 240 + 2,700 = 2,940 < 3,000; 2,700 + 5 = 2,705: hold. "A whole reference grade is under
  4·10^7 steps": the public totals are at most 3,699,784 (linker): holds for the public set.

## Leak check

Every name of `onuri-lang/harness` `bench-hidden/tasks` was checked as a whole word against the
ADR, the log line, the idea round, the commit messages and PR #227's body: no hit. The only hit
on the branch is one common English word in the first verdict's prose, in its ordinary sense; it
is not quoted here. This verdict was checked the same way and has no hit.

## Security concern

Host nets 1–3 as written leave the grader killable by a native case, which turns that case's
failure into an untallied harness failure. Reproducer (the grading view's mounts, as in
`base_args`; the case started as `run_case` starts one, with the ADR's `oom_score_adj` and
`RLIMIT_FSIZE`; the cgroup scaled to 300 MiB):

```
# case.py: write 100 MiB files into argv[1], six of them
import sys
d = sys.argv[1]
for i in range(6):
    with open(f"{d}/f{i}", "wb") as f:
        for _ in range(100): f.write(b"x" * (1 << 20))
    print("wrote 100 MiB to", d, i, flush=True)

# grader.py: run the case, then go on as a grader would
import subprocess, sys
r = subprocess.run(["sh", "-c", "echo 1000 > /proc/self/oom_score_adj && ulimit -f 262144 && "
    f"exec unshare --user --pid --fork --mount-proc --kill-child python3 -I /w/case.py {sys.argv[1]}"])
print("case exit", r.returncode, flush=True)
x = bytearray(64 << 20)
for i in range(0, len(x), 4096): x[i] = 1
print("grader alive", flush=True)

B=(bwrap --unshare-all --die-with-parent --new-session --ro-bind /usr /usr --symlink usr/lib /lib
   --symlink usr/lib64 /lib64 --symlink usr/bin /bin --proc /proc --dev /dev --tmpfs /tmp
   --tmpfs /home --dir /home/agent --ro-bind $PWD /w --chdir /tmp)
for d in /home/agent /dev/shm /dev; do
  systemd-run --user --scope -q -p MemoryMax=300M -p MemorySwapMax=0 -p TasksMax=64 $B python3 -I /w/grader.py $d
  echo "scope exit=$?"
done
```

Output, each of the three directories: two "wrote 100 MiB" lines, `case exit -9`, no "grader
alive", `scope exit=137`. Under `sandbox.py` that is exit status 137 from the grader: `classify`
gives `{"ok": None, "harness_failure": …}`, and the attempt is counted apart. Cure as under
ground 3, second instance: size or make read-only every writable tmpfs of the grading view, and
read an `oom_kill` in the scope's `memory.events` as the attempt's `memory_limit` failure. Then
re-run this reproducer at the real 7 GiB under the full grading path, as decision 4 item 2 already
requires for the earlier reproducers.
