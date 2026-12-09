# Stage-2 benchmark: tasks, sandbox and guard (ADR-0010 decision 5)

This directory holds the tools of the stage-2 benchmark and the design of its public tasks.
The 5 hidden tasks (3 build, 2 maintenance) are specified only in `onuri-lang/harness`
(`bench-hidden/stage2/DESIGN.md`); this file names none of them.

| File | What it does |
|---|---|
| `sandbox.py` | Lays out an attempt, proves it isolated, runs commands or one Claude Code agent inside it, answers `grade` requests on the visible cases, grades first try and final state on all cases. |
| `gate_check.py` | The gate mode's checker step: a draft's prototype Python checker on saved outputs, in a view of its own (`guard.py gate`). |
| `guard.py` | The 4b feasibility probe (ADR-0053, `--probe`): the smaller model on the 12 active tasks in all four languages, then the verdict (ceiling, floor, stands, or incomplete). Without `--probe`, ADR-0010's ceiling and floor guard (Python, the 8 build tasks), kept for ADR-0053's "To revert". `guard.py gate`: one untallied attempt on a draft task (ADR-0056 amendment 4 item 1, "The gate mode" below). |

## Isolation (ADR-0010 decision 5, "The isolation is real")

**Mechanism: bubblewrap (`bwrap` 0.6.1 on the agents' machine), no root needed.** The kernel
allows unprivileged user namespaces, so `bwrap --unshare-all` gives each attempt its own user,
mount, PID, IPC, UTS, cgroup **and network** namespaces, in every mode. The sandbox's root is
an empty tmpfs; only these host paths are mounted:

| Inside | From the host | |
|---|---|---|
| `/usr`, `/etc` (and the `/bin`, `/lib*` links) | the system | read-only |
| `/opt/node` | `~/.nvm/versions/node/v24.11.1` | read-only |
| `/opt/rust` | the `stable` toolchain under `~/.rustup/toolchains` | read-only |
| `/opt/bin` | the attempt's `tools/`: the `grade` client and public tools such as `oir` | read-only |
| `/opt/replies` | the attempt's `replies/`: the grader's answers | read-only |
| `/work` | the attempt's `work/`: the task text, `solution/`, the `grade` request queue | writable |
| `/home/agent` | a fresh tmpfs (`HOME`) | writable |
| `/opt/claude/claude` | the Claude Code binary, in `agent` mode only | read-only |
| `/opt/proxy/sock` | the egress proxy's Unix socket, from a private `mkdtemp` directory under `$XDG_RUNTIME_DIR` (or `/tmp`), in `agent` mode only | read-only mount |
| `/opt/secret/token` | the run's token, from a pipe (`--ro-bind-data`), in `agent` mode only | read-only, 0400 |

The user's home directory is not mounted, so `~/onuri`, `~/onuri-harness`, `~/.claude`
(sessions, transcripts, memory), `~/.config` (the `gh` login) and `~/.ssh` do not exist inside.
`/proc` is the sandbox's own PID namespace, so `/proc/<pid>/root` cannot reach the host. The
network namespace has only its own loopback: host loopback services and the host's abstract
Unix sockets (which belong to the network namespace) are out of reach, and there is no route
out.

**The check.** Before every `exec` and `agent`, `sandbox.py check` runs a probe inside the
same sandbox:
- for each protected path, `lstat` on the path itself and on `/proc/*/root/<path>`;
- `/proc/self/mountinfo`: no mount is a protected path, lies inside one, or is a directory
  above one;
- a TCP listener the check opens on the host's `127.0.0.1` and an abstract Unix socket it
  opens on the host: both must be unreachable; a direct connection to `1.1.1.1:443` must fail;
- in agent mode, `CONNECT example.com:443` through the proxy must be refused (and whether
  `api.anthropic.com:443` is allowed is recorded).

The result, with the mechanism and every mount, is written to `check.json`; an attempt whose
check fails does not start. `sandbox.py selftest` shows that the check and the runner hold:
1. the plain view passes;
2. `~/onuri` mounted in place, `~/onuri` mounted elsewhere, and the home directory mounted
   elsewhere are each caught;
3. a view sharing the host network (`--share-net`) is caught;
4. from inside the sandbox it plants symbolic links to a host file at every name the runner
   uses (`/work/.grade/<id>.tmp`, `<id>.reply`, `.<id>.tmp`, `<id>`) and in `solution/`, then
   asks for a round: the host file stays untouched and the round is refused, not read;
5. it replaces `/work/.grade` with a link to a host directory: the runner does not follow it;
6. it nests 1100 directories in `solution/`: the round is refused without using a round, a
   later round still grades, and `final` still writes `final.json` (failed) with them present;
7. the grader's `preflight` (below, "How to run it"): each language grades in the grading view,
   and the grader refuses a native program when no PID namespace can be made.

Result on the agents' machine (2026-12-02): `check` passes in both views (every protected path
`FileNotFoundError`, no exposing mount, host loopback and abstract socket
`ConnectionRefusedError`, no route out, proxy refuses `example.com`, allows the API);
`selftest` passes all 11 cases.

**What the runner trusts.** Everything under `work/` is made by the sandbox, so the runner
never follows a path there. It reads `work/` only through directory descriptors opened with
`O_NOFOLLOW` (the request queue, the snapshots of `solution/`, which also refuse links, devices
and FIFOs and stop at 500 files and directories, 16 MB or 16 levels), takes request names only if they match
`[A-Za-z0-9_-]{1,64}.req`, removes them with `unlinkat`, and never writes into `work/` while
the sandbox runs. Replies go to `replies/`, which only the runner writes (with
`O_CREAT|O_EXCL|O_NOFOLLOW`, then a rename) and the sandbox sees read-only. Snapshots,
logs and results also go to runner-only directories. Whatever a request causes, the runner
answers it and keeps serving: a failed snapshot is removed and uses no round, `final` counts
only graded rounds, and `guard.py` records an attempt that broke as failed, goes on, and gives
the verdict "incomplete" so the run is repeated rather than counted.

**Two views.** The grader binaries are *not* in the agent's view. A `pilot` or `bench-hidden`
binary prints hidden-case detail on stderr when run without `--visible-only`, and a
`bench-hidden` binary contains every hidden task's text. So the agent's `grade` is a client:
it drops a request in `/work/.grade/`, and `sandbox.py`, outside, snapshots `/work/solution`,
grades the snapshot in a second sandbox (the frozen grader binary, the toolchains, a read-only
copy of the submission, no network) with `--visible-only`, and writes only that stdout line to
`/opt/replies/<id>`. After 5 rounds `grade` answers "no rounds left". Every snapshot and its
full output stay in `rounds/<n>/`, outside the agent's view.

**Claude Code agents.** Sub-agents of a running Claude Code session (the Agent tool, workflow
agents) share their parent's process and file access, so no OS mechanism can confine them;
"isolation: worktree" is a separate checkout, not a sandbox. An attempt therefore runs as its
own `claude -p` process *inside* the sandbox (`sandbox.py agent`), with a fresh `HOME` and the
built-in tools `Bash, Read, Write, Edit, Glob, Grep` only (no web tools, no MCP servers, no
sub-agents, no slash commands).

- **Permission mode: `bypassPermissions`.** Inside the sandbox the agent runs every tool call
  without asking: shell commands, file writes, anything. This is acceptable **only because of
  the isolation above**: what the agent can reach is the attempt's `work/`, read-only
  toolchains, and the API through the proxy. The same mode outside the sandbox would give an
  unattended agent the user's whole account; never run attempts that way.
- **Network: an allowlisting egress proxy, not the host network.** The sandbox has its own
  network namespace. A small CONNECT proxy in `sandbox.py`, on the host, listens on a Unix
  socket that is bind-mounted into the sandbox (`/opt/proxy/sock`). The socket lives in a short
  private directory (mode 0700) outside the attempt, removed when the proxy stops: a Unix socket
  path is limited to 108 bytes, and on 2026-12-03 an attempt under a long scratch directory
  failed with "AF_UNIX path too long" (that run used a short symbolic link to the attempts
  instead). A launcher inside bridges
  a loopback port to it and starts `claude` with `HTTPS_PROXY` pointing there. The proxy
  allows only `api.anthropic.com:443`, resolves the name on the host, refuses addresses that
  are not global, and logs every decision to `proxy.log`. Claude Code needs only that host with
  `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC`, telemetry, error reporting and the updater off
  and no MCP servers: a run with an invalid token (2026-12-02) started, contacted
  `api.anthropic.com` four times, tried no other host, and stopped with "401 Invalid bearer
  token". If a later version needs another host, it shows as `refused` in `proxy.log`; allow it
  for a run with `ONURI_PROXY_ALLOW=host:443` after checking what it is. Without the proxy (for
  example if it cannot start), agent mode does not run.
- **The token.** Use a token made for the benchmark with `claude setup-token`, never the user's
  own login (`~/.claude` is never read or mounted). `sandbox.py` takes it from
  `CLAUDE_CODE_OAUTH_TOKEN` or `--token-file`, never from or into a command line: it reaches
  the sandbox through a pipe as the read-only file `/opt/secret/token`, is removed from the
  environment bwrap itself gets, and the launcher puts it in the environment of `claude` alone.
- **The runner's environment stays outside (security review of #278, S3).** Every view starts
  with `--clearenv` and sets its own `PATH`, `HOME`, `LANG` and `TMPDIR`. But bwrap itself is the
  sandbox's PID 1, and the agent can read its `/proc/1/environ`; so can `systemd-run`'s scope
  wrapper around it.
  - So bwrap, `systemd-run` and `unshare` get only an allowlist (`sandbox.HOST_ENV_ALLOW`) of
    exact names, no prefixes: `PATH`, and the `XDG_RUNTIME_DIR` and `DBUS_SESSION_BUS_ADDRESS`
    that `systemd-run --user` needs (#281, N2).
  - The allowlist is in the command lines themselves (#281, N1). Every sandbox's bwrap
    (`base_args`) and every cgroup scope (`scoped`) starts with `env -i` and the allowlist
    (`launch_prefix`). So it does not depend on each caller's `env=`: whatever environment the
    runner starts a line with, those processes get only this.
  - The scope wrapper also drops systemd's own unit variables.
  - Before this, only the token was removed: an API key, `GH_TOKEN` or a session token in the
    operator's shell was readable from the agent view.
  - `test_stage2.AgentEnvironment` checks this. A probe in the agent view, through the agent's
    scope too, and in the grading view reads every `/proc/*/environ` it can and finds no variable
    outside the allowlist. Its control finds the canaries when bwrap gets the whole environment
    without the prefix. Two more tests go through the real paths:
    - `sandbox.py agent`, its runner started with canaries: the stand-in Claude Code
      (`fake_claude.py`, `MODE: environ`) reads every `/proc/*/environ`;
    - a `run_grader_as` grade whose grader is a compiled probe.

    With the prefix and `run_streamed`'s `env=` both removed, the first of them fails.
  `agent.json` is written with the token replaced by `<token>` wherever it appears.
  **The agent can still read its own token** (the file, or its process's environment): the
  isolation keeps it from sending it anywhere but the API, but a run's token must be treated as
  exposed to the model. The official Claude Code documentation gives no way to revoke a
  `setup-token` token, so revoking it is not a control this design relies on (ADR-0016). After
  each run, instead:
  - keep the evidence that the token stayed in the sandbox: `proxy.log` shows only
    `api.anthropic.com`, and a search over the run's scratch and results directories for the
    full token and for every 24-byte piece of it finds nothing;
  - empty the local token file.

  Runs reuse one token: it cannot be revoked through any documented path, so minting a new one
  per run only adds live credentials. A human pastes it into the token file when a run is
  ready. Revoke it if claude.ai settings lists it; otherwise ask Anthropic support. Once a
  revocation path is documented or confirmed, "revoke after each run, new token per run" comes
  back (ADR-0016 decision 5).

**First run with a model (2026-12-03).** The ceiling and floor guard ran with a valid token:
the smaller model solved all 8 build tasks (8/8), a **ceiling**, so the tasks are being
redesigned to be harder and the guard runs again (ADR-0010 decision 5, ADR-0016 decision 4).
The token stayed in the sandbox (`proxy.log`; token search) and the local file was emptied.
Before that, on 2026-12-02, everything except a model run was run: both checks, `selftest`,
toolchains inside (`python3` 3.10, `node` v24.11.1, `rustc` compiling and running), `grade`
rounds, the round limit, the link refusals, `final`, and Claude Code inside the sandbox with an
invalid token (above).

**Mini guard (2026-12-07, ADR-0020 decision 4).** The smaller model ran the two candidates
(one public, one hidden), Python, one attempt each: **ceiling, 2/2, both on the first grade**;
the shape is still too easy (ADR-0053 decides what follows). Both attempts were isolated
(`check.json` ok); `proxy.log` of both shows only `api.anthropic.com:443` (and the isolation
check's refused `example.com:443` probe); a search of all 132 output files of the run for the
token and for each of its 24-byte pieces found nothing; the local token file was emptied, so
the next run needs it pasted again. The per-task record is in `onuri-lang/harness`.

**Fallback (ADR-0010 decision 5).** If `bwrap` is missing or user namespaces are disabled,
`sandbox.py` stops with an error and `check` fails. Hidden tasks then keep ADR-0008's
protocol (no file or shell tools, first try only, graded at the end), public tasks keep fix
rounds, and the two sets are reported apart.

## Host nets of every grade (ADR-0054 decision 2)

Every grader run (fix rounds, `final`, `regrade`, the preflight, reuse checks) goes through
`sandbox.py` `run_grader_as`, which runs it, `bwrap` included, under these nets:

| Net | Where it is set | What a program meets | Test |
|---|---|---|---|
| A cgroup scope per grader run: `MemoryMax=7G`, `MemorySwapMax=0`, `TasksMax=256` | `grading_command`: `systemd-run --user --scope`, made outside `bwrap` (the grading view has no `/sys`) | its whole process tree, tmpfs pages included, in 7 GiB and 256 tasks | `HostNets` (fork tree of 8 × 1 GiB, one 8 GiB process); preflight `host_nets` |
| An OOM kill in the scope is the attempt's `memory_limit` failure, whoever died | `SCOPE_WRAPPER` reads `memory.events`; a keeper process holds the cgroup if the wrapper dies (`scope_report`); `with_oom` | a failed grade of kind `memory_limit`, never a harness failure | `HostNets.test_memory_past_the_scope_...`; `Record.test_failure_kinds_...` |
| `/tmp`: tmpfs of 1 GiB | `SIZED_MOUNTS` in a user and mount namespace (`unshare --user --map-root-user --mount`) around `bwrap`, which binds it (`bwrap` 0.6.1 has no `--size`) | `ENOSPC` past 1 GiB | `HostNets` (`tmp`); preflight |
| `/home`: tmpfs of 16 MiB, `noexec` | the same | `ENOSPC` past 16 MiB; nothing runs from it (`/tmp` stays exec: the grader builds and runs Rust case binaries there) | `HostNets` (`home`, `judge3.md`'s reproducer); preflight |
| `/dev` read-only (`--remount-ro /dev`); `/dev/null`, `/dev/zero`, `/dev/urandom` still work as nodes | `base_args(grading=…)` | no new file in `/dev`, no write to `/dev/shm` | `HostNets` (`dev`, `dev_shm`); preflight |
| `/` (and `/opt`) read-only | `grading_view`: `--remount-ro /` as the view's last mount (security review of #230, O1) | `EROFS` outside `/tmp` and `/home` | preflight `host_nets` (writes to `/` and `/opt` refused) |
| **A native case cannot read or run the grader**, nor see `/sub` | `CASE_SHIM`, bound as `/opt/bin/unshare`, first on the grading view's `PATH`: the grader starts every native case as `unshare --user --pid --fork --mount-proc --kill-child setsid …` (`pilot::own_pidns`); the shim makes the same namespaces, covers `/opt/grader`, `/sub` and `/opt/bin` with an empty read-only tmpfs, and drops every capability (`setpriv`) before the program runs; any other use of `unshare` is refused. Without it, a native program ran the grader in its view on Onuri programs of its own and read every case's expected output, hidden ones included, and a `bench-hidden` binary would show every hidden text (security review of #230, V1) | `EACCES` on `/opt/grader`; no capability to unmount; no nested user namespace | `SecurityReview.test_the_oracle_never_passes` (the oracle in Python, Rust and TypeScript grades false; without the cover the Python one passes); preflight `case_view` (fails closed) |
| **Nothing in the grading view can read the grader**, at run time or compile time | `exec_only`: the grader is bound as a copy with mode 0111, made for each grade in its work directory under `$XDG_RUNTIME_DIR` (a tmpfs of the user's, 1.6 GiB on the agents' machine; the copy is the grader's size, about 7 MiB for `pilot` and 8 MiB for `bench-hidden`, removed after the grade) (run, never read; the bind is read-only, so it cannot be `chmod`ed back). Without it, a Rust program copied the grader into itself with `include_bytes!` at compile time and ran that copy at case time (security review of #230, round 2) | `rustc`: "couldn't read /opt/grader/grader: Permission denied" | `SecurityReview.test_the_oracle_never_passes` (`oracle_embed.rs` does not compile; with the grader readable and no shim it passes); preflight `compile_view` (the probe's compile error must name the refused read of `/opt/grader/grader`, and the same probe on a readable file must compile: a broken probe fails the check) and `host_nets` ("read the grader") |
| **Every process of a native case ends at its limit**, and the case cannot signal `unshare` (#223, R3-N2 and R3-N4) | `pilot::own_pidns`: `setsid` makes the program (process 1 of the case's PID namespace) lead a session and process group of its own, so `kill(0)` and `kill(-1)` reach only the case's processes (before, `kill(0)` also reached `unshare`, same process group). `pilot::end_case`: at the case's limit the grader stops `unshare`, kills its child (the program: the kernel then kills every process of the namespace), then kills `unshare`. `--kill-child` alone was not enough: the program can clear its parent-death signal (`prctl`, Python through `ctypes`, Rust through `unsafe`) and ran on after its case outside this view; inside it, `bwrap --die-with-parent` and the scope ended it with the grade | the case's processes end at its limit; `kill(0)` does not end `unshare` | `pilot_native_cases` (a program that clears the signal, starts a helper in a session of its own and sends `kill(0)`: nothing left after the grade, the case cut at the net); preflight `case_view` (`share a process group outside the case`) |
| The case runs unmapped (uid 65534) | `CASE_SHIM` ends with `setpriv` (no capabilities, no new privileges) then `unshare --user` with no mapping, no fork: the program stays pid 1 and cannot make a user namespace of its own (round 2, O5) | `unshare(CLONE_NEWUSER)`: EPERM | checked by hand through `grading_command` |
| Only the scope's own OOM is the attempt's | `own_oom`: `memory.events` `oom` > 0 as well as `oom_kill`; an `oom_kill` by the host's global OOM killer is a harness failure (O2) | — | `SecurityReview.test_only_the_scopes_own_oom_...` |
| The agent view in a scope of its own: 4 GiB, no swap, 512 tasks | `run_agent`: `scoped(...)`; `agent.json` `agent_scope`. With a 7 GiB grade during a fix round, at most 11 GiB of this 15 GiB host (O2) | its whole process tree | the stand-in Claude Code test (`ONURI_SANDBOX_TESTS=1`) reads the scope's limits |
| The 1-minute load before every grade | `run_grader_as` (`LAST_SCOPE`) → `final.json` `*_detail.load_before`, `rounds/<n>/load` | — | `HostNets` |

`guard.py` also waits, before each attempt, until the host has room for the agent's scope and a
grade's (`MemAvailable` of at least 11 GiB; `--mem-wait`, 1 hour), and stops before the attempt
otherwise: the two scopes at their limits cannot drive the host into a global OOM.

The preflight (`sandbox.py preflight`, `selftest`, and `guard.py` before any token) checks the
nets as a grade makes them: the scope with its three limits, the two sizes, the read-only `/dev`
and working device nodes. If one is missing, `guard.py` refuses to start (fail closed). On the
agents' machine (2026-12-07): all pass. `judge3.md`'s reproducers at the real 7 GiB through
`run_grader_as` and `classify` (`ONURI_PILOT=… ONURI_SCOPE_TESTS=1`): `/home`, `/dev/shm`,
`/dev` and `/tmp` fills each give a failed grade (`ENOSPC` or read-only) with no OOM kill; the
fork tree (8 × 1 GiB) and one 8 GiB process each give `memory_limit` (`oom_kill` 2 and 1, peak
7 GiB). The agent view is unchanged (its `/tmp` and `/home` are unsized tmpfs mounts).

## Running an attempt

```
cargo build --release --bin pilot --bin oir
cp target/release/{pilot,oir} RUN/bin/            # frozen graders and tools for the run
target/release/pilot prompt minidb python --agentic > RUN/minidb.python.md
bench/stage2/sandbox.py new RUN/minidb.python.1 --task minidb --lang python \
    --grader RUN/bin/pilot --prompt RUN/minidb.python.md [--tool RUN/bin/oir] [--files START]
bench/stage2/sandbox.py agent RUN/minidb.python.1 --model haiku --token-file RUN/token   # 0600, emptied after
bench/stage2/sandbox.py final RUN/minidb.python.1
```

**Where attempts live.** Attempt directories (and the run's tools) must be **outside** the
`onuri` and `onuri-lang/harness` clones: those are protected paths of the isolation check, and
`sandbox.py agent` refuses an attempt inside one ("… is inside the protected path …; put
attempts and tools elsewhere"; the first start of the 2026-12-07 mini guard failed this way,
before any model call). Copy the records into the harness afterwards. To build `bench-hidden`
against a given `onuri` checkout (its `Cargo.toml` points at a sibling `../../onuri/interp`),
override the path in the harness's `bench-hidden/`:

```
cargo build --release --config 'paths=["<onuri checkout>/interp"]'
```

`final.json` gives `final_ok` (primary measure), `first_try_ok` (the first program sent to
`grade`, graded on every case), `rounds_used` and `rounds_to_pass` (6 if the visible cases
never passed). A grade the harness could not finish (the grader killed after
`GRADER_TIMEOUT` = 3,600 s, a grader that cannot run, or a grade past the grader's own
deadline of 3,000 s, `"grade_timed_out": true`) has its `final_ok` or `first_try_ok` **null**,
and `harness_failure` says which and why (null otherwise); `harness_rounds` lists the fix
rounds the harness could not grade. A grader run is a grade only if it exited with 0 or 1 and
printed a grade line (`compiled` and `ok`); exit 2 (no isolation), 3 (`grade_timed_out`, or
`harness_error`: a fault of the grader, such as a child it could not start), a crash or a kill
is the harness's; a line that is not the grader's own (more than one line, or `ok` with a
nonzero exit) is the program's failure. Native cases run in a PID namespace and a session of
their own (`unshare`, `setsid`), so a program cannot kill or forge the grader, nor signal
`unshare`; at a case's limit the grader kills every process of the case; where none can be made, `pilot
grade` refuses native submissions (exit 2). Such an attempt is a failure of the harness, never of the language: report
it apart and run it again (ADR-0042 decision 12). An attempt whose grade ends past the
deadline is not tallied: grading it again gives the same result, so it is reported by count,
per language, in the run's record and goes to the decision agent. A program within every
stated limit can reach the deadline: `regex` (107 cases of 30 s) is bounded at 3,240 s. `guard.py` does
(`harness_failures`, verdict `incomplete`). A program the grader cannot read (no source file
of its language in `solution/`, or one that is not UTF-8: `pilot grade` exits with 2 on it) is
not graded and is the program's failure (`"error": "not graded: …"`), not the harness's. So is a `solution/` that
cannot be copied for a reason the program can cause (a link, a mode-000 file or directory, a
name too long); a fault of the host while copying (no space) is the harness's. A
failed grade has `final_failure_kind` (and `first_try_failure_kind`): `timed_out`,
`memory_limit`, `wrong_output`, `compile_error`, `crashed` or `other`, read from the first
failing case's error in the grader's stderr line (only that case's error is recorded).
`python3 bench/stage2/test_stage2.py` tests this without a sandbox. `agent.json` gives tokens, cost and turns as Claude Code reports them, and
`wall_s`. Attempts of hidden tasks are stored in the harness, as ADR-0008 decision 2 says.

## The 4b feasibility probe (ADR-0053 decision 1)

The smaller model makes one attempt per task × language, with fix rounds, on the 12 active
tasks (`stage2::active()` and the harness's active hidden set: 8 build, 4 maintenance) in all
four languages (`onuri`, `rust`, `python`, `ts`). A task **can separate** if at least one of
its attempts fails final success.

- **ceiling**: fewer than 6 of the 12 tasks can separate (ADR-0053 decision 3: shape A);
- **floor**: none of the new attempts passes (the reused ones do not count);
- otherwise the set **stands**: the full run follows after the pilot's budget check;
- **incomplete**: an attempt has no result (`final_ok` null: the harness could not finish its
  grade; or the runner broke). It is never tallied, it is counted apart per language, and it is
  graded or run again after a fix (ADR-0053 decision 4). `verdict_if_complete` gives the
  verdict when the tallied attempts decide it however those end;
- **invalid**: an attempt was not isolated.

### How to run it

Make a clean checkout (or worktree) of onuri `main` at the grading revision, ONURI (not
`~/onuri`, which stays as it is), and a harness checkout at the revision to build, HARNESS.
Build `pilot` and `oir` in ONURI, and `bench-hidden` in HARNESS against ONURI (harness README,
"Building the grader for a run"); copy the three binaries to `RUN/bin/`. RUN must be outside
both clones and outside ONURI; copy the records into the harness afterwards.

```
bench/stage2/guard.py --probe --out RUN/probe --model haiku \
    --onuri ONURI --pilot RUN/bin/pilot --oir RUN/bin/oir \
    --harness HARNESS --bench-hidden RUN/bin/bench-hidden \
    --built-from-onuri <ONURI revision> --built-from-harness <HARNESS revision> \
    --token-file RUN/token \
    --reuse ~/onuri-harness/bench-hidden/results/2026-12-03/guard \
    --reuse-onuri-rev 777f27f --reuse-harness-rev 2ef9e35 \
    public:minidb public:linker public:regex public:transport public:sched \
    public:billing public:router \
    hidden:<build 1> hidden:<build 2> hidden:<build 3> hidden:<maintenance 1> hidden:<maintenance 2>
```

The hidden names are in `onuri-lang/harness` (`bench-hidden/stage2/DESIGN.md`). **ADR-0054**
(proposed in #227), if accepted, adds time limits to the task texts: the 2026-12-03 records'
grading inputs then differ and the guard refuses them at step 5 below, as it should. Drop the
`--reuse` lines then and run those 8 Python attempts again (48 new attempts).

Before anything costs a token, the guard checks, and refuses to start when one fails:

1. the token is there;
2. ONURI and HARNESS are at the revisions the binaries were built from (`--built-from-*`,
   recorded in `guard.json` `graders` with each binary's SHA-256), clean in every task's
   grading inputs; and the tasks are exactly the active ones of both registries
   (`stage2::active()` in onuri and in the harness), so no candidate stands in for one;
3. every prompt of a language carries the same language material: `bench-hidden` reads it from
   `ONURI_ROOT`, which the guard sets to `--onuri`, so hidden and public prompts give the same
   spec (a `bench-hidden` without that reads an older sibling checkout and is refused). Each
   attempt records its prompt's SHA-256;
4. `sandbox.py preflight` for each grader in the run's languages (#223 item 1): a trivial
   program per language graded in the grading view exactly as `final` grades, which must be a
   grade, not exit 2 (`pilot::isolate_onuri_runs_checked` for every language, and for Rust,
   Python and TypeScript `isolate_native_runs_checked`: a user and PID namespace made by
   `unshare` nested in bwrap's); and one more grade with `unshare` hidden in the view, which
   must be refused (exit 2): the grader fails closed. It refuses to start a run with a native
   language if either fails, and any run if the Onuri check fails. `sandbox.py selftest` runs
   the same preflight. Result on the agents' machine (2026-12-07, `pilot` at `8d6b7b9`): every
   check passes; the namespace can be made nested in the grading view;
5. the attempts to reuse (`--reuse`). ADR-0053 reuses the 8 Python build attempts of
   2026-12-03 if their Python grading is unchanged. An attempt is reused only if: the earlier
   run was a model run (not `--fake-agent`) of the same `--model`, with 5 fix rounds and (when
   recorded) the same max turns; its task and language appear once there; the harness graded
   it; its task's grading inputs (the task text, the grader's model of the task, the
   language's prelude, a maintenance task's starting program) are the same git objects at the
   revisions it was graded with (recorded by `guard.py` since this change, and a recorded
   digest must match them; for the 2026-12-03 records: onuri `777f27f`, harness `2ef9e35`,
   from their README) as now; and its final program, graded again now by the current grader in
   the grading view, gets the recorded result and case counts (this covers the rest of the
   grader). Otherwise the guard names the attempts and refuses: drop `--reuse` to run them
   again. On 2026-12-07 all 8 Python records passed against `8d6b7b9`. With reuse, the probe
   makes 40 new attempts (24 build attempts in TypeScript, Rust and Onuri; 16 maintenance
   attempts).

**Not results.** An attempt whose final grade the harness could not finish, or whose runner
broke, is never tallied: it is counted apart per language and the verdict is `incomplete` until
it is run again. `sandbox.py agent` runs Claude Code with `--output-format stream-json` and
appends every line, as it arrives, to `agent.stream.jsonl` on the host, outside the agent's
view; `agent.json` carries a summary (`host_stream`). No command of the agent runs before its
tool call is in that record, and a line the agent writes into Claude Code's stdout can add
events but not remove one. An agent run counts as the runner's fault only on positive
evidence: no normal result while that record shows no tool call, or an API error status with
API retry events in it. Such an attempt is run again **once**; a second runner error on the
same task and language is tallied on what was graded (`graded_final_ok`), since an agent can
fake those lines after it acted (its commands share Claude Code's user and PID namespace).
Any other run without its normal result (`kill $PPID`, `pkill node`, a program the OOM killer
answers by ending `claude`) is tallied on its grade and flagged `agent_crashed`.
`by_language` and `public_summary` count, per language, crashes, runner errors seen, reruns,
and attempts tallied after a second runner error. A runner's own failure (bwrap, the proxy,
the sandbox script) is a runner error too, rerun once, and stays untallied if it breaks again.

**Wall-net cuts, flags and 4c (ADR-0054 decision 3).**
- An attempt whose final grade ended in `wall_net` is graded again (`sandbox.py regrade`, no
  model, no tokens) once the 1-minute load is below 2; that grade is its result. If the load
  does not fall below 2 within `--idle-wait` seconds (3 hours), the first grade stands, tallied as
  the `wall_net` failure (`wall_net_regrade_skipped`), never a fresh model run.
- **Flags are record-only** (ADR-0054 Amendment 4). A flag (a word of the grader's list, its
  `flags` field) never changes a result, and there is no reviewer. `guard.json`
  `flagged_attempts` lists each flagged attempt with its words and where they occur (file and
  line, found in the final program by the grader's own word rule: identifier boundaries, Python's
  `sys.setrecursionlimit(` left out; at most 10 places per word). Every entry of the grader's
  `flags` counts, a heuristic's included, even with no location; an attempt with no result is
  never a flagged pass. `by_language` and `public_summary` count, per language,
  flagged attempts and flagged passes (an indicator: the words can be evaded, and honest code
  uses some). Hidden tasks' flagged attempts are listed only in this record, which goes to the
  harness; `public_summary` lists the public ones.
- **`flag_sensitive`.** `probe_verdict` also gives `verdict_if_flagged_fail`: the verdict with
  every tallied flagged pass counted as a failure (new and reused attempts for separation, only
  new ones for the floor). If it differs from the ordinary verdict, the verdict is
  `flag_sensitive`, with both (`verdict_ordinary`, `verdict_if_flagged_fail`) and the flagged
  attempts: the coordinator does not act on it, the decision agent decides. An incomplete probe
  settles (`verdict_if_complete`) only when both ways settle on the same verdict. For the full run,
  `criterion_4b` gives 4b (the two-sided paired permutation test over tasks) as the rule says
  and with flagged passes failed, `flag_sensitive` if the pass/fail outcome differs, and the same
  pair per language (ADR-0053 decision 2: reported, not gated). 4c always
  uses the ordinary counts (counting flagged native passes as failures would make it easier for
  Onuri).
- `criterion_4c` (in `guard.json` and `public_summary`) gives 4c three ways: as the rule says;
  with `wall_net` failures left out; and with every Onuri pass counted as a failure whose steps
  on some case exceed 1,000 times the reference's on that case (the references' per-case steps
  are graded once, with no model, into `reference_steps.json`). If two ways disagree,
  `to_decision_agent` is true: the case goes to the decision agent before 4c is declared.

**The runner's own bounds.** Claude Code's output is read as bytes, invalid UTF-8 replaced; a
line is kept up to 4 MiB (`long_lines` counts longer ones), the stream file up to 64 MiB and
`agent.stderr` up to 16 MiB (`truncated`, `stderr_truncated`), and only the last 8,000
characters of stderr stay in the runner's memory; the token is redacted from each line as it is
written. A fault of the runner itself still writes `agent.json`
(`runner_exception`) and exits with 3 (2 for a failed isolation check), which `guard.py` records
as a runner error. `ONURI_SANDBOX_TESTS=1` also runs the installed Claude Code against a local
stand-in of the API (`testdata/fake_api.py`: empty `HOME`, a dummy key, an environment built
from nothing, never a real token) and checks that it still prints the events the runner reads.

**Where the output goes.** Everything the guard prints, refusals and tracebacks included, goes
in full to `RUN/probe/guard.log`; the console shows hidden task names as `hidden-<n>`, so a
terminal capture carries none. `--out` in any clone, worktree or fork's clone of the public repository
(any remote naming it, or its root commit) is refused. The
log and `guard.json` name hidden tasks: both go to the harness with the attempts.

`RUN/probe/guard.json` holds `verdict`, `verdict_text`, `tasks_that_can_separate`,
`new_attempts_passed`, `by_task`, `by_language` (attempts, new, reused, passes, failures,
harness failures, runner errors, failure kinds, harness rounds) and every attempt's record
(`final_ok`, `failure_kind`, `harness_rounds`, `grading`: revisions, task digest, grader
SHA-256). `public_summary` is what the public record may carry: the verdict, the count of tasks
that can separate and per-language totals, with no task name (ADR-0008 decision 2).

**Cost.** About USD 0.06 per smaller-model attempt (the mini guard of 2026-12-07, Python), so
40 attempts are about USD 2.40. Attempts in TypeScript, Rust and Onuri are unmeasured and are
expected to take more turns; budget about 2 to 3 times that. The pilot's 8 primary-model
attempts in the same session (ADR-0053 decision 5) are not run by `guard.py` and are
unmeasured. All of it is within the Max plan (ADR-0007 principle 5). Regrading the reused
attempts costs no tokens.

**What the probe waits for** (ADR-0053 decision 5):
- **#214 decided: NOT done yet** (ADR-0054, #227, proposed). The active tasks state no step
  budget, so their Onuri limit is the case child's 30 s wall clock. If the decision adds a
  `**Time limit per case:**` line to the task texts, the texts change and the 2026-12-03 Python
  records can no longer be reused (the guard refuses them; run them again: 8 more attempts).
- `bench-hidden` rebuilt with the fail-closed change and `ONURI_ROOT` (onuri-lang/harness#18):
  the preflight refuses a `bench-hidden` that grades a native program without a PID namespace,
  and the prompt check refuses one that reads an older spec, so a probe with hidden tasks
  cannot start without it.
- The token, pasted by Lumina into the token file (emptied after the session).

**Native programs have no memory limit of the grader's.** Rust, Python and TypeScript cases
run with the 30 s clock only (Node.js keeps its own heap limit): a Rust program that allocates
without bound held about 8 GB after 20 s on the agents' machine (2026-12-07), and every case
runs it again, so one attempt can exhaust the host's memory. Such a failure shows as `crashed`
or `timed_out` rather than `memory_limit` when the kernel kills the process. Run the probe with
no other heavy jobs on the machine; a memory limit for native cases is a grader change of its
own.

### Probe of 2026-12-08

The real probe ran on 2026-12-08, 08:54 to 11:40: 12 tasks (7 public, 5 hidden) x 4 languages,
48 new attempts, the smaller model (`haiku`), up to 5 rounds, nothing reused. Graders built from
onuri `ee1cf64a33180ab9c7ada9d733600f991742627c` and harness
`ff2cbd0b105ad353372f891a6a309744768283de`.

**Verdict: ceiling** (3 of 12 tasks can separate, fewer than 6; ADR-0053 decision 3: shape A).
45 of 48 attempts passed. By language: Onuri 12/12, Rust 11/12, Python 10/12, TypeScript 12/12.
The 3 failures are all `wrong_output`. 0 harness failures, 0 runner errors, 0 flagged attempts.
Criterion 4c's worst-baseline rate (83.3%) was met under all three computations; the verdict stays
ceiling. Cost: USD 2.96.

Public tasks (final result after up to 5 rounds):

| Task | Onuri | Rust | Python | TypeScript | Can separate |
|---|---|---|---|---|---|
| `minidb` | pass | pass | fail (`wrong_output`) | pass | yes |
| `linker` | pass | pass | pass | pass | no |
| `regex` | pass | pass | pass | pass | no |
| `transport` | pass | pass | pass | pass | no |
| `sched` | pass | pass | pass | pass | no |
| `billing` | pass | pass | pass | pass | no |
| `router` | pass | pass | pass | pass | no |

5 hidden tasks: 2 separable; their per-task results are in the private harness.

Token hygiene: the 48 proxy logs hold 192 allowed `api.anthropic.com:443` connections and 48
refused `example.com:443` (the isolation probe); a search of 12,367 files for the full token and
its 85 24-byte pieces found 0 hits; the token file was emptied after the run.

What follows (ADR-0053 decision 3): the shape A fallback (ADR-0053), pending the decision agent's
decision.

### Without `--probe`: the ceiling and floor guard (ADR-0010 decision 5, replaced)

```
bench/stage2/guard.py --out GUARD --model haiku --onuri . --pilot RUN/bin/pilot \
    --bench-hidden RUN/bin/bench-hidden --harness ~/onuri-harness public:minidb public:… hidden:… (8 build tasks)
```

`GUARD/guard.json` gives the verdict: **ceiling** (8/8), **floor** (0/8) or **proceed**. A
guard with hidden tasks writes its per-task results under the harness; the public record carries
the verdict and the count only.

`--fake-agent DIR` replaces the model by copying `DIR/<task>/<language dir>/` (else
`DIR/<task>/`) into `solution/` and running `grade` once, to test the pipeline without tokens.
`pilot/reference` has that layout: `--probe --allow-partial --fake-agent pilot/reference
public:router public:minidb` gave 8/8 isolated passes in all four languages (2026-12-07).

## The gate mode (ADR-0056 amendment 4 item 1)

`guard.py gate` runs the gate's Haiku side through the benchmark's own runner: **one attempt**
(`--sequential`: a second, only if the first passed; amendment 3 item 2) on a **draft task** that
has no registered task. The attempt is an ordinary one: `sandbox.py new`, `agent`, `final`, the
same sandbox, egress proxy, token file and hygiene, and 5 fix rounds. No network or credential
path is new. **Its results are never tallied.**

```
bench/stage2/guard.py gate --out RUN/gate-<draft> --draft DRAFT \
    --onuri ONURI --pilot RUN/bin/pilot --built-from-onuri <ONURI revision> \
    --token-file RUN/token [--sequential]
```

**The draft** (`--draft`, outside every public clone; the wave-1 drafts are private) is a
directory of exactly three files:

| File | What it is |
|---|---|
| `TASK.md` | the task text only. `pilot draft prompt` puts the benchmark's prompt around it exactly as for a registered task: the language notes, the text between rules, and the agentic ending. The text states ADR-0054's shared limits paragraph with the gate's limits, Rust 5 s, Python 100 s and TypeScript 200 s (`shape-b/design/gate/limits-para.md`); `pilot` checks it word for word |
| `cases.json` | `{"visible": [[u32, ...], ...], "hidden": [...]}`, each input at most 256 words. A case's **output is limited to 256 words** (`pilot::DRAFT_OUTPUT_MAX`): a longer one is the program's `wrong_output`, decided inside `pilot`, and only its length leaves the grader. A case's error text is cut to 1,024 bytes there too (`DRAFT_ERROR_MAX`) |
| `checker.pyz` | the prototype checker: a zip with a top-level module `checker` (`checker.py` or `checker.pyc`) defining `check(case_input, output)`. Both arguments are lists of u32 words. It returns `None`, `True` or `(True, _)` for a valid output, and a reason `str`, `False` or `(False, reason)` for an invalid one. Anything else it returns, any exception, and a check past 10 s are **checker faults** (`gate_check.py`) |

**Fixed settings, the same for every draft** (`guard.gate_settings`, recorded in `gate.json`
`settings`): model `haiku`, Python, 200 max turns, 5 fix rounds, the agent's reply format
(`sandbox.AGENT_NOTE`), the limits above, and the checker's limits. `gate.json` also records the
prompt template (the prompt with the task text replaced by `{TASK_TEXT}`) and its SHA-256, the
prompt's SHA-256, the draft files' digests, the grader's digest and revision, and both preflights.

**Grading, in two steps that never meet** (`sandbox.draft_grade`):
1. **The cases.** `pilot draft run` runs the program in the grading view, under the grade's host
   nets. It runs every case as `pilot grade` runs a registered Python task's: the same prelude,
   limits, PID namespace, case shim, deadline and wall-clock net. It checks nothing. The draft's
   text and the grade's cases file are bound under `/opt/grader/`, which `CASE_SHIM` covers before
   any case runs, so no case can read them, hidden cases included. A fix round binds only the
   visible cases' file. The checker is not in this view.
2. **The check.** `gate_check.py` runs with `python3 -I` in a view of its own (`checker_view`)
   and checks the saved outputs with `checker.pyz`. That view has no network, a read-only `/`, and
   the grade's cgroup scope and sized `/tmp` and `/home`. It holds only the bundle, the runner and
   the outputs. No program runs there. `sandbox.checker_preflight` proves it before any token is
   spent: a probe checker there finds no protected path, no grader, no program, no writable `/`,
   and no route out.

**The agent's view never holds the checker or a case.** The attempt's copy of the draft is in
`ATTEMPT/draft/` (mode 0700). Only the runner reads it, and the agent view mounts only `work/`,
`tools/` and `replies/`, with a cleared environment. A fix round's reply carries visible-case
results only. Every output and verdict goes to runner-only files: `final/outputs.txt`,
`rounds/<n>/outputs.visible.txt`, and the first try's `rounds/<n>/outputs.txt`. The tests check
all of this: `SecurityReview.test_the_gate_oracle_never_passes` runs a program that looks for the
checker and the cases from the agent's view and from a case's view. Both fail, and their controls
(the draft leaked into the agent view; the case shim taken away) pass.

**A checker fault** holds the grade. A held grade is a fault of the harness, never the program's.
- **The agent never saw the fault** (it is in the final or first-try grade only): the saved
  outputs are checked again (`sandbox.py draft-recheck`). No program runs. A grade that is still
  held stays untallied.
- **The fault reached a fix round the agent saw:** the attempt is run again once. If it happens
  again, the attempt has no result (`held_round_twice`).

A runner error is run again once, as in every guard.

**Never tallied.**
- The summary goes only to `--out/gate.json`, marked `"gate": true, "tallied": false`, as is every
  attempt in it.
- `--out` must be new or empty, and no directory at or above it may hold a `guard.json` or a
  `gate.json`.
- `summarize` refuses gate records, `untallied` counts every one as no result, and `guard.py
  recheck` refuses a gate directory. So no gate attempt reaches a verdict, a probe or a ceiling
  (`test_stage2.GateRuns`).
- `outcome` is what the attempts show, for the decision agent: `a_failure` (amendment 4 item 2:
  the draft passes the gate's Haiku side), `all_passed`, or `incomplete`.

**How the gate's grade differs from a registered task's.** The checker is the draft's Python
prototype, run once over the saved outputs after the cases, in its own view (10 s per case). A
registered shape-B task's checker is an authored Rust checker built in `bench-check` under its
arithmetic rules. `pilot` runs that one case by case inside the grade, under ADR-0054's limits and
`bench::CHECK_LIMIT_SECS` (1 s). The cases come from the draft's `cases.json`, not from the
grader. Everything else, including the program's runs and their limits, is the benchmark's.

**Testing without a model.** `--fake-agent DIR` copies `DIR/draft/` into `solution/` and runs
`grade` once. `ONURI_PILOT=<pilot built from this revision> ONURI_SCOPE_TESTS=1 python3 -m unittest
bench/stage2/test_stage2.py` runs a whole fake gate run (`GateRuns.test_a_fake_gate_run`) and the
gate oracle.

## Grader changes for stage 2

- `pilot grade <task> <lang> <file|dir> [--visible-only]`. A directory is a program of several
  files: `main.<ext>` is the entry; Onuri packages compile with RFC-0008 modules, Rust crates
  with `mod`, Python modules import each other, TypeScript modules import `./x.ts`. Symbolic
  links in a submission are refused.
- `--visible-only` runs only the visible cases. Its stdout line says so
  (`"cases": "visible"`) and gives their pass count; neither line can hold a hidden case.
  Without the flag, grading is unchanged (the stage-1 stdout line, every case).
- `pilot prompt <task> <lang> --agentic` asks for files under `solution/` and explains
  `grade` and the 5 rounds, instead of "reply with one code block".
- A task's visible cases are its first `cases(false)`; stage-2 tasks have 3 or more (stage-0
  and stage-1 tasks keep 2).

### Contract-graded tasks (ADR-0056 decisions 1 and 6)

A task may give a checker (`bench::Contract`: `version`, `max_output`, `check`) instead of a
byte-match `expected`; its `expected` then only gives the example outputs the text shows, which
the checker must accept (`bench::check_text`). Every byte-match task grades exactly as before:
its lines carry none of the keys below.

- **Order of a case.** The program runs as for any task (ADR-0054's limits). Then the grader
  rejects an output longer than `max_output(input length)` (property `length`), and only then
  calls `check(input, output)`, in a thread of its own. `check`'s `Err` names the violated
  property; the agent's line shows it for a visible case (`case K: output [...] breaks the
  contract: PROPERTY: DETAIL`) and only `a hidden test case failed (wrong result)` for a hidden
  one, as for byte-match tasks.
- **Checkers live in `bench-check`**, and only there: `Contract`'s fields are private and its
  constructor is the crate's own, so every `max_output` and `check` is a plain function of that
  crate whose pointer is taken there, codegened there (never inlined into or instantiated in
  the grader). The crate forbids `unsafe_code`, `clippy::arithmetic_side_effects`,
  `clippy::indexing_slicing`, `clippy::as_conversions`, `clippy::float_arithmetic`,
  `clippy::disallowed_methods` and `clippy::disallowed_types` (no `allow` can undo `forbid`);
  its `clippy.toml` disallows every `wrapping_*`, `overflowing_*`, `saturating_*` and
  `unchecked_*` integer method and the `Wrapping` and `Saturating` types, so only `checked_*`
  arithmetic is left (or widening to `u64` with `checked_*`). CI checks the attribute, greps
  the source for `#[inline]`, `allow`, generic `pub fn`, `unsafe` and those names, and runs
  `bench-check/lint-canary.sh`, which adds each forbidden form to a copy of the crate and
  requires clippy to reject it. Also disallowed: `<<` (banned by `bench-check/source-rules.sh`;
  a left shift drops high bits unchecked), `checked_shl` (it checks only the amount),
  `rotate_*`, `from_{le,be,ne}_bytes` (truncation modulo 2^bits), and `HashMap`/`HashSet`
  (their iteration order, and so the first violation reported, varies between runs).
- **Authoring and review rules** that no lint checks (bench-check's documentation; the
  reviewer of each checker checks them, and the harness's checker crate follows them too):
  (a) an overflow becomes `Err(Violation)` or a panic, never a sentinel value (`?`/`ok_or` on
  every `checked_*`; no `unwrap_or`, `unwrap_or_default`, `map_or`, `min` or `clamp` on a
  checked result, no `try_from(..).unwrap_or(..)`); (b) each checker's mutation and fuzz suite
  includes extreme outputs that must be rejected: `u32::MAX` words, totals just past 2^32 and
  2^64; (c) no iteration over hashed collections. It is also built with overflow
  checks in release (`[profile.release.package.bench-check]`), as defence in depth: an
  overflow panics, a held case, never a wrapped pass (decision 6 rule 4). CI runs the contract
  tests in release too, with the review's wrapping-sum reproducer (`fixtures::SUM`). Test
  fixtures are behind the crate's `fixtures` feature, which only the tests enable. The
  harness's hidden checkers follow the same pattern in a crate of their own, which builds its
  contracts with `Contract::external`: only with the feature `external-checkers`, off by
  default. No crate of this repository enables it, and the public grader cannot be built with
  it (`pilot` fails to compile; CI checks both, with `cargo tree`). Only the harness binary may
  enable it, and the harness's checker crate must carry, in the harness's CI, every rule here:
  the forbid list, `clippy.toml`, `source-rules.sh`, the lint canary, the release-mode
  wrapping fixtures and the authoring rules below.
- **A checker fault** (a panic, an overflow, or a check over
  `bench::CHECK_LIMIT_SECS` = 1 s) fails only its case, as the harness's: the grade goes on and
  is **held** (`"held": true` on both lines, `held_cases` on the stderr line, exit status 3;
  a line that claims `held` with another exit status is no grade, never held).
  `sandbox.py` makes a held grade's `*_ok` null (`harness_failure` starts `held:`), `final.json`
  lists it in `held`, and `guard.py` counts it as no result and does **not** run the attempt
  again; its verdict text names held attempts apart.
- **Checker time** counts toward the grade's deadline (`GRADE_DEADLINE`, 3,000 s) but not the
  cases' net (`GRADE_NET`, 2,700 s): the net is pushed back by each check's time.
- **Saved outputs.** The stderr line carries every case's output (or its run's error) under
  `outputs` (format: `pilot::SAVED_MAGIC`), with `checker_version`. `sandbox.py` moves them into
  a file next to the program it graded (`final/outputs.txt`, the first try's
  `rounds/<n>/outputs.txt`, a fix round's `rounds/<n>/outputs.visible.txt`), outside the agent's
  view; a hidden task's stay in the run's results, which go to the harness only. A round's
  `stderr` file keeps the record without them. An output past the contract's maximum is saved
  up to one word past it; a failed run, only its failure kind and the first 1 KiB of its error
  text (the grader reads only the last 1 MiB of a native program's stderr).
- **Regrade after a checker fix** (decision 6 rule 1). Rebuild the grader with the fixed
  checker (a new `version`), then `guard.py recheck --out DIR --task T --checker-version V
  --grader FIXED` on each model's directory: every attempt of T, in every language, held or
  not, is checked again from its saved outputs (`sandbox.py recheck` → `pilot regrade T
  OUTPUTS --checker-version V` in the grading view; no program runs), each record keeps its
  earlier result in `recheck_of`, and the verdict is given again. An attempt that cannot be
  rechecked becomes no result, so a tally never mixes two versions. The grader refuses a
  version other than its own, and saved outputs that lack any case. At tally time a task whose
  attempts carry different `checker_version`s is not tallied (`mixed_checker_versions`); the
  versions are in `guard.json` (`checker_versions`), and in the public summary for public tasks
  only (a hidden task's version is not published in any form).
- **Held and `wall_net`.** A held attempt whose recheck ends in `wall_net` does not get ADR-0054's
  idle regrade: that regrade runs the program under the run's grader, an older checker version.
  Its wall-net failure stands, tallied, and counts as a skipped regrade
  (`wall_net_regrade_skipped`, with the reason).

## Task design

Rules for every task (ADR-0010 decision 5, ADR-0008 decision 1): references pass in all four
languages; the text's examples are the visible cases; at least 3 plausible mistakes in **each**
reference fail, each on at least 2 cases; every hidden case is within the text's limits; no standard-library routine of
a baseline solves the task. Inputs and outputs stay `u32` words through the pilot host (at most
256 of each, the runtimes' limit). `interp/tests/stage2.rs` checks all of this for every task
in `bench::STAGE2`.

**Build tasks** are packages of at least 4 files. The Onuri and Rust references are at least
600 non-blank, non-comment lines (the test counts them); the text requires the package and
suggests a split. **Maintenance tasks** give a working program and a change request: a feature, or a bug
report with a failing case. Their format:
- the text has a line `**Kind:** maintenance` (`bench::MAINTENANCE_MARK`); it describes the
  program as it is, then the change. The agentic prompt then says that `solution/` already
  holds the program (`pilot prompt <task> <lang> --agentic`);
- the starting program, a package in each language, is in
  `pilot/maintenance/<task>/{a,rust,python,ts}/`: at least 4 files and at most 1,000
  non-blank lines in each language; the Onuri and Rust programs have at least 500 lines of
  code (not blank, not only a comment), and the Python and TypeScript ones are their natural
  translations, which may be shorter. An attempt starts with it in `solution/`
  (`sandbox.py new --files pilot/maintenance/<task>/<lang dir>`);
- `stage2::starting(<task>)` is the starting program's behaviour as a task named
  `<task>.start` (same text and cases, the old expected outputs). Cases where the two agree are
  regression cases; the others are new ones;
- the references in `pilot/reference/<task>/` are the changed programs, with their mutations;
- `interp/tests/stage2.rs` checks that every starting program passes `<task>.start` and fails
  `<task>`, that there are at least 5 new and 5 regression cases, and that the visible cases
  show the change first and include a regression case.

### Public build tasks (5)

| Task | What it exercises | Why first tries fail |
|---|---|---|
| `minidb` (**authored**, the template) | An in-memory database: tables of `u32` rows, plain and unique secondary indexes, range scans, joins, nested transactions with rollback, capacity per table and in total, 11 error codes in per-command order, a stop on bad input with open transactions rolled back. | INSERT takes its `m` values even when it fails; the total capacity across tables; check order (a wrong value count before a duplicate key, a duplicate before FULL); changing a key must move the row's entries in every index; SET to the same value in a unique column is not a duplicate; ROLLBACK must restore rows changed in place (a shallow snapshot shares them); SUM wraps modulo 2^32 (Python and TypeScript do not wrap); open transactions are rolled back at the end, also after a stop. |
| `linker` (**authored**) | A two-pass assembler for several object files in one input, then a linker: sections with alignment, local and global symbols, relocations (absolute and PC-relative), a symbol map. | PC-relative offsets from the end of the instruction after alignment padding; a local symbol shadowing a global one only in its own file; duplicate and undefined symbol errors reported once per symbol in a fixed order; relocation overflow checked after linking, not during assembly. |
| `regex` (**authored**) | A regular-expression engine over bytes: parser (alternation, capturing and non-capturing groups, greedy and lazy `* + ?` and `{m,n}`, classes with ranges, negation and class escapes, anchors and word boundaries, backreferences; 11 syntax errors with positions) and a backtracking matcher with leftmost-first priority, group captures and a step budget given in the input. | Leftmost-first is not leftmost-longest; a group inside a repeat captures its last iteration only, and is unset when that iteration did not match it; an empty loop body (`(a*)*`) must not loop forever; `{m,n}` with `m > n` and other syntax errors at the right position; the step budget counts a defined unit (byte items, assertions, backreferences, iteration starts); a backreference to an unset group fails. |
| `transport` (**authored**) | A reliable transport over a lossy simulated link, driven by a script of events, written with RFC-0003 tasks in Onuri (`async` and an executor in the program; other languages use their own async or a state machine): per connection a sender (sliding window with 8-bit sequence numbers, cumulative acks, a retransmission timer with backoff and a retry limit, fast retransmit) and a receiver (out-of-order bytes held, in-order delivery, acks), a close handshake (a FIN each way); sends and closes checked as a trace. | Sequence numbers wrap at 256 inside the window; a duplicate ack restarts nothing; the timer restarts on retransmission, not on every ack; the close waits for every byte to be acked; trace order of sends and closes. |
| `sched` (**authored**) | A scheduler simulation on one CPU: 8 tasks with priorities, a ready line with places, sleep and wake-up ticks, time slices of 4 ticks, 4 mutexes with transitive priority inheritance, 4 counting semaphores, deadlock detection; 12 commands, 13 status codes, one log word per scheduling event. | Inheritance is transitive (A waits on B waits on C) and is undone in steps when locks are released in another order; among equal priorities a preempted task goes to the front, a yielding one (or one whose slice ended) to the back; a new running task starts a fresh slice; wake-up order on unlock (priority, then arrival); a deadlock cycle is reported on the request that closes it, and longer cycles than two count. |

Library shortcuts and recursion: the `regex` text forbids regular-expression libraries, which
the grader cannot judge, so it records their use (ADR-0054 amendments 4 and 5: Python
`import re`, `from re`, `re.`; TypeScript `RegExp` and regex literals, a heuristic recorded as
`regex-literal`). A recorded use is not a failure; whether such passes could decide a verdict
is computed (ADR-0054 amendment 4).
A backtracking matcher recurses deeply: Python needs `sys.setrecursionlimit` for the deepest
cases. That is a documented Python cost, like stage-1 `calc`; `sys.setrecursionlimit(` alone
is not flagged as `sys.` (in every task).

### Harder build tasks (ADR-0020)

The first guard (2026-12-03) gave "ceiling, 8/8". ADR-0020 proposes to replace the 8 build
tasks with harder ones: at least 6 files, Onuri and Rust references of at least 600 code lines
(no upper bound), and load that
an AI author meets in real programs — interacting rules, simulated interleavings, exact binary
formats with checksums, resource limits with exact error precedence, and performance limits.
References are written by fresh agents from the text alone and must pass every case. New
tasks are **candidates** first (`stage2::CANDIDATES`): registered and gradable, but left out of
runs (`stage2::active()`) until the mini guard (ADR-0020 decision 4) settles the proposal. The mini guard
(2026-12-07) gave "ceiling, 2/2": ADR-0053 keeps both candidates out of runs and replaces the guard by a 4b probe of the
active tasks; shape A follows only a probe ceiling.

| Task | What it exercises | Why first tries fail |
|---|---|---|
| `kvlog` (**candidate**) | A log-structured key-value store on a simulated flash device: records with an exact layout and CRC-32 in 512-byte segments, a superblock in two slots with a version and generations, atomic batches in one segment, compaction by live bytes, a write budget that crashes any write part-way, recovery from the bytes alone; 14 commands, 11 statuses, generated runs (`GEN`). | A deletion must survive compaction while an older record of its key is in another segment, and only then be dropped; the victim must be compactable; user writes never take the last free segment; a torn log leaves no active segment; a sequence tie after a crash mid-compaction goes to the newer segment; next counters come from every valid record, counted or not; a batch's records need a COMMIT with the right count; copies lose their batch number. |

**Time limits.** A task text may state `**Time limit per case:** Onuri N interpreter steps; Rust X s;
Python Y s; TypeScript Z s.` (`bench::limits`). Onuri gets a deterministic step budget, since it
runs on the reference interpreter (about 15 times slower than CPython); each limit is about 10
times that language's reference on the largest case, so it measures the algorithm, not the
runtime. For Onuri that reference is a natural one that uses the std `Map` and `Vec` (for
`kvlog`, `pilot/reference/kvlog/a-map/`), and a step counts what compiled code would do: one
per IR instruction of the program's own code, a fixed cost per std collection call, copies by
size (`interp::std_call_cost`, ADR-0020 decision 6), and one per turn of a loop with nothing
in it, which would otherwise never spend a budget (ADR-0042). Every Onuri run has a step budget,
in-process too (the task's, or 2,000,000,000), and a spent budget is a timeout: the remaining
cases are not run.

### Public maintenance tasks (2)

| Task | The program | The change request | Why first tries fail |
|---|---|---|---|
| `billing` (**authored**) | Metered billing over 9 files: accounts, rate plans with a daily fee and 3 usage tiers, usage records, invoices, refunds; 11 commands, 15 error codes (500-760 lines per language). | A feature: mid-period plan changes (CHANGE) with proration, and credit notes (CREDIT) carried to the next invoices. | Proration must reuse the tier code without changing how unchanged accounts are billed (regression cases); rounding is fixed by the text (half up, once per prorated invoice) and the existing code rounds per line; credits must survive a refund that empties an invoice; a plan an earlier part of the period is on stays in use. |
| `router` (**authored**) | A packet router over 5 modules: a longest-prefix-match table, TTL and checksum handling, ARP-like neighbour cache with timeouts, per-interface counters (511–780 lines per language). | A bug report with a failing case: a packet for the router itself has its TTL decremented and may be dropped. Plus a small feature: an ordered ACL checked before routing. | The symptom shows in the forwarding module but the cause is in the classification of local addresses; the ACL must be checked after the checksum check but before local delivery and the TTL rule, so the error counters keep their regression values. |

The 3 hidden build tasks and 2 hidden maintenance tasks follow the same shapes and rules;
their names and content are only in the harness.

### Shape A (ADR-0055)

The design of the public shape-A candidate, `fairshare` (a text draft, its scale, the naive and
half-measure forms, and prototype measurements against ADR-0055's two bars), is in
[`shape-a/DESIGN.md`](shape-a/DESIGN.md). The hidden candidate's design is in the harness.

`fairshare` is **authored** as a candidate (`stage2::CANDIDATES`, `stage2::SHAPE_A`): its text
`pilot/tasks/fairshare.md`, the grader's model `interp/src/stage2/fairshare.rs` (with the
design's three case shapes, asserted by `within`), references in `pilot/reference/fairshare/`,
the variants `naive`, `half` and `drain` in `pilot/variants/fairshare/`, the fuzz driver
`shape-a/fairshare/fuzz.py` and the tools in `interp/tests/stage2_fairshare.rs`. The record of
its fuzzing, limits, bars and half-measure grades is
[`shape-a/fairshare/RECORD.md`](shape-a/fairshare/RECORD.md). Shape-A references need 500
code lines in Onuri and Rust, not 600 (ADR-0055 amendment 1; `interp/tests/stage2.rs`).

**The shape-A mini guard** (ADR-0055 decision 2 item 3), `guard.py --mini-guard`: the smaller
model makes 3 attempts per candidate, with fix rounds, in Python, on the two shape-A candidates
(one public, one hidden), so 6 attempts in one session with one token paste.

- **Verdict.** `too_easy` at 5 or 6 passes of 6: shape B starts (ADR-0053 decision 3).
  Otherwise the shape `stands` and the remaining shape-A tasks are written.
  `incomplete`, `invalid` and `flag_sensitive` mean what they mean for the probe, above.
- **What it refuses.** A task that is not in both `CANDIDATES` and `SHAPE_A` of its registry,
  at the revision its grader was built from, is refused even with `--allow-partial`. So is
  `--reuse` (every attempt is new). Without `--allow-partial`, it refuses anything but one
  public and one hidden build candidate in Python.
- **Everything else is the probe's.** The same preflight, sandbox, proxy, token handling, one
  rerun after a runner error, and host-side stream record. Attempts go to
  `RUN/<task>.python.<n>/` (n = 1..3). `guard.json` has `passed` and `by_task` (each
  attempt's result: harness only). `public_summary` has the verdict, the passes of 6 and the
  per-language totals, with no task name.

```
bench/stage2/guard.py --mini-guard --out RUN/mini-guard --model haiku \
    --onuri ONURI --pilot RUN/bin/pilot --oir RUN/bin/oir \
    --harness HARNESS --bench-hidden RUN/bin/bench-hidden \
    --built-from-onuri <ONURI revision> --built-from-harness <HARNESS revision> \
    --token-file RUN/token \
    public:fairshare hidden:<the hidden shape-A candidate>
```

Cost: 6 attempts at about USD 0.06 each, so about USD 0.4.

### Shape-A mini guard of 2026-12-08

The mini guard ran on 2026-12-08, about 23:35 to 00:05: the smaller model (`haiku`), Python, 3
attempts for each of the two shape-A candidates, up to 5 rounds. Graders built from onuri
`c3eaa0d5bbad932ce722be787e620a2b25bd3443` and harness `b6dcd93b0d0a3b7d1beaa64a43d7508ca026aa5f`.

**Verdict: `too_easy`** (5 or 6 of 6 pass; ADR-0055 decision 2 item 3). **6/6 passed**: the public
task `fairshare` 3/3, and the hidden candidate 3/3 (records in the harness). 0 reruns, 0 runner
errors, 0 harness failures, 0 flagged attempts; every attempt isolated. Hygiene: the 6 proxy logs
show 24 allowed `api.anthropic.com:443` connections and 6 refused `example.com:443` (the isolation
probe), nothing else; a search of 579 files of the run for the full token and for each of its 85
24-byte pieces found 0 hits; the local token file was kept, by the maintainer's decision, until
the benchmark phase ends. Cost: USD 0.1349 in total, against about USD 0.4 expected.

Next step: shape B, per ADR-0053 decision 3 and ADR-0055 (pending the decision agent's decision).

### Shape B (ADR-0056)

**Round 2, pending the ADR-0056 gate.** The design agent's drafts are in
[`shape-b/DESIGN.md`](shape-b/DESIGN.md):
- **Round 1, `lower`:** rejected at the gate because the smaller model passed (40/40 on its first
  grade; Opus 40/40 in 2 runs).
- **Round 2, `nandkv`:** a redesign in amendment 1's direction. It has a text draft, a prototype
  checker, a brute-force decider, a prototype reference, the fuzz, the plausible mistakes, and
  the gate directory's builder.

The hidden slot's drafts and the gate's round-1 record are in the harness.

**The shape-B mini guard** (ADR-0056 decision 2 item 4) is the same `guard.py --mini-guard` as
shape A's (above): 3 Python attempts for each of the two shape-B candidates, too easy at 5 or 6
of 6. Differences from the shape-A run:

- **Candidates.** The guard takes the tasks of `SHAPE_B` instead of `SHAPE_A`. Each must still be
  in `CANDIDATES`, and all tasks must be of one shape, recorded as `guard.json` `shape`. A
  registry entry may be a literal or `<module>::NAME`. Any other entry stops the guard, so a list
  is never read as shorter than it is. So does a list or a module's `NAME` that is not the file's
  sole top-level `pub const` of that name: one defined twice, under `#[cfg...]`, or inside a
  `mod`, `fn` or `impl` block. Comments are stripped with string and char literals kept whole, so
  `//` in `"http://"` hides nothing.
- **Verdict.** `too_easy` is the fifth ceiling: a new ADR revisits 4b (ADR-0056 decision 4).
  `stands`: six more shape-B tasks go through the gate.
- **Held grades.** An attempt whose grade a checker fault holds (ADR-0056 decision 6) is
  untallied and listed in `held`. The verdict is then `incomplete`, and `verdict_if_complete`
  says when the other attempts already decide it. `public_summary` counts `held_attempts` and
  carries the checker versions of public tasks only.

```
bench/stage2/guard.py --mini-guard --out RUN/mini-guard --model haiku \
    --onuri ONURI --pilot RUN/bin/pilot --oir RUN/bin/oir \
    --harness HARNESS --bench-hidden RUN/bin/bench-hidden \
    --built-from-onuri <ONURI revision> --built-from-harness <HARNESS revision> \
    --token-file ~/.onuri-bench-token \
    public:nandkv hidden:<the hidden shape-B candidate>
```

### Shape-B mini guard of 2026-12-09

The mini guard ran on 2026-12-09, about 10:30 to 13:45: the smaller model (`haiku`), Python, 3
attempts for each of the two shape-B candidates, up to 5 rounds. Graders built from onuri
`f158b4fc5baedb9c5cd4be9b90858b6c531ebfe5` (`f158b4f`) and harness
`f1979d6ea85fb8f5fe287abab01ee91d338e99d4` (`f1979d6`).

**Verdict: `stands`** (`too_easy` needs 5 or 6 of 6; ADR-0056 decision 2 item 4). The public task
`nandkv` passed 2/3 (checker `nandkv-4`; the one failure is `wrong_output`). The hidden
candidate's results are in the harness. 0 held attempts, 0 harness failures, 0 reruns; every
attempt isolated. Hygiene: the proxy logs show 33 allowed `api.anthropic.com:443` connections and
6 refused `example.com:443` (the isolation probe), nothing else; a search of 2,920 files of the run
for the full token and for each of its 24-byte pieces found 0 hits; the local token file was kept,
by the maintainer's decision, until the benchmark phase ends. Cost: USD 2.09 in total, against
USD 0.1 to 0.4 expected (contract tasks take many more tokens than shape A's).

Next step per ADR-0056: author the remaining shape-B tasks (pending the decision agent's
decision).

### Wave-1 last-redesign screen (ADR-0056 amendment 5)

Run on 2026-12-09 for the two public slots, `singleline` and `clearing`, each with 3 registered
variants in a fixed order (registries: `singleline/REGISTRY.md` and `clearing/REGISTRY.md` of the
redesign, hashes of every file). A variant is screened by: a blind naive reference (a fresh agent,
the brief only: depth-first search with a failed-state memo and obvious prunes) run natively under
the gate's limits in Python, TypeScript and Rust, which must fail at least 30% of the 36 hidden
cases in each language, counted by limit only (CPU time, or memory: V8 `Set maximum size exceeded`
and heap aborts count as memory, per #288) and be correct on every case it finishes; then single
runner attempts of the smaller model (`haiku`, Python, 5 rounds) and Opus solves graded under the
gate's fixed limits. A variant passes if the smaller model fails at least 2 of 3 attempts and Opus
passes at least 2 of 3 solves. Graders built from onuri `bbbab939662cb1edea5e98e2dc5e6e0954b8f0d7`;
every graded attempt ran 39 cases (3 visible, 36 hidden).

| slot | variant | contract (one line) | blind naive bar, hidden cases failed by limit (python / ts / rust) | smaller-model attempts | Opus solves | verdict |
|---|---|---|---|---|---|---|
| singleline | v1 `sidings` | push each arriving car into one of two dead-end sidings so that cars leave in number order, or prove it impossible | 66.7% / 66.7% / 66.7% (bar met) | 2 of 2 passed, 39/39 | 2 of 2 passed, 39/39 | fails the screen: the smaller model solves it |
| singleline | v2 `couplers` | pick wagons and their order behind the locomotive within each coupler's pull, revenue at least a target | 66.7% / 69.4% / 77.8% (bar met) | 2 of 2 passed, 39/39 | not run | fails the screen: the smaller model solves it |
| singleline | v3 `twinning` | couple wagons on one dead-end track into twin units, revenue at least a target | 66.7% / 66.7% / 69.4% (bar met) | 2 of 2 passed, 39/39 | not run | fails the screen: the smaller model solves it |
| clearing | v1 `liquidity` | settle payment bundles through one account in an order of the program's choice so that at least K settle | 63.9% / 63.9% / 63.9% (bar met) | 2 of 2 passed, 39/39 | 2 of 2 passed, 39/39 | fails the screen: the smaller model solves it |
| clearing | v2 `batches` | group payments into settlement batches (set-up plus longest member), total completion time at most T | 63.9% / 63.9% / 75.0% (bar met) | 2 of 2 passed, 39/39 | not run | fails the screen: the smaller model solves it |
| clearing | v3 `hierarchy` | open a parent-closed set of accounts within a budget, value at least V | 33.3% / 50.0% / 69.4% (bar met) | 2 of 2 passed, 39/39 | not run | fails the screen: the smaller model solves it |

The `sidings`/`liquidity` Opus solves came from the fixed Opus scaffold and were graded by the
gate with the runner's agent step replaced (cost 0 in `gate.json`). Every attempt passed on the first grade (1 round).

**Cost, public variants only:** USD 0.0901 for the 12 smaller-model attempts (singleline USD
0.0508 over 6, clearing USD 0.0393 over 6). The Opus solves are not metered by the runner.

**singleline:** All three registered variants failed the screen; the slot is exhausted. The first
variant in order meeting the Opus side is v1 (Opus 2/2). Next step: amendment 7 (PR #290, under
judgement).

**clearing:** All three registered variants failed the screen; the slot is exhausted. The first
variant in order meeting the Opus side is v1 (Opus 2/2). Next step: amendment 7 (PR #290, under
judgement).

**Registration.** The registry and its hashes were fixed at 20:20:18 (KST, 2026-12-09), before the
first gate run at 21:06:58 for `singleline` and 21:10:27 for `clearing`; the drafts' hashes still
match (every hash row of both registries equals the file's current SHA-256: 57 of 57 each). The
times are file modification times: the `singleline` draft files were written between 19:59:02 and
20:19:54, the `clearing` ones between 19:58:26 and 20:05:29; the registries were not committed
before the runs. The v2 and v3 gate runs started later still (singleline 22:52:01 and 23:18:56,
clearing 23:20:04 and 23:28:30).

The full private record, with every attempt's files, is in `onuri-lang/harness`
(`bench-hidden/stage2/shape-b/screen-w1/`).

### Authoring a task (from the `minidb` template)

1. The text: `pilot/tasks/<task>.md`. It requires the package (at least 4 files; 6 for the
   harder set, `stage2::HARDER`, which the test checks), states every
   limit, lists every error code and the order of checks per command, and has at least 3
   examples as `| input | output |` rows.
2. The grader's model: `interp/src/stage2/<task>.rs`, a `bench::Task` with `cases` (the
   visible ones first, then hand-written edge cases for every rule, then seeded ones),
   `expected` (short and plainly correct: filter and sort rather than clever structures),
   `within` and `MUTATIONS`. Register it in `interp/src/stage2/mod.rs`. Write the examples
   into the text with `cargo test -p onuri-interp --test stage2 print_visible -- --ignored
   --nocapture` and check them by hand.
3. The references: `pilot/reference/<task>/{a,rust,python,ts}/`, each a package with
   `main.<ext>`. Write them the natural way for each language; the Onuri and Rust ones must
   reach 600 code lines without padding, which is a reason to make the task richer, not the
   code longer.
4. The mutations: at least 3 per language, each a mistake a first try plausibly makes (see
   "Why first tries fail"). When a mutation still passes, the cases miss a rule: add an edge
   case (for `minidb` this found three gaps: a key change on an indexed table, JOIN over rows
   inserted out of key order, ROLLBACK of an in-place SET).
5. **Differential fuzzing (required, ADR-0020).** Before the task is proposed, run all four
   references against the grader's model on random cases from a generator written for the
   task (at least 10,000 cases; reach every command, every status and the task's hard paths:
   crashes, recovery, damaged bytes, generated runs), and fix every divergence in the text,
   the model or the reference until there are none. Record the generator, the case count and
   "0 divergences" in the PR. The fixed cases cannot cover every interaction; this is where
   model bugs (a `==` that should be `>=`) and open readings of the text show up.
6. `cargo test -p onuri-interp --test stage2` checks all of it (one test per task, add the
   task to `per_task!`). Mark heavy cases in `stage2::heavy`: the default run leaves them out,
   and `STAGE2_HEAVY=1 cargo test --release -p onuri-interp --test stage2 -- --ignored
   heavy_cases` runs them (the `stage2-heavy` CI job). Hidden tasks do the same in the
   harness (`bench-hidden/tests/stage2.rs`).
