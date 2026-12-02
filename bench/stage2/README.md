# Stage-2 benchmark: tasks, sandbox and guard (ADR-0010 decision 5)

This directory holds the tools of the stage-2 benchmark and the design of its public tasks.
The 5 hidden tasks (3 build, 2 maintenance) are specified only in `onuri-lang/harness`
(`bench-hidden/stage2/DESIGN.md`); this file names none of them.

| File | What it does |
|---|---|
| `sandbox.py` | Lays out an attempt, proves it isolated, runs commands or one Claude Code agent inside it, answers `grade` requests on the visible cases, grades first try and final state on all cases. |
| `guard.py` | The ceiling and floor guard: the smaller model writes Python for the 8 build tasks, then the verdict (ceiling, floor or proceed). |

## Isolation (ADR-0010 decision 5, "The isolation is real")

**Mechanism: bubblewrap (`bwrap` 0.6.1 on the agents' machine), no root needed.** The kernel
allows unprivileged user namespaces, so `bwrap --unshare-all` gives each attempt its own user,
mount, PID, IPC, UTS and cgroup namespaces (and network namespace, except for the agent's
API traffic). The sandbox's root is an empty tmpfs; only these host paths are mounted:

| Inside | From the host | |
|---|---|---|
| `/usr`, `/etc` (and the `/bin`, `/lib*` links) | the system | read-only |
| `/opt/node` | `~/.nvm/versions/node/v24.11.1` | read-only |
| `/opt/rust` | the `stable` toolchain under `~/.rustup/toolchains` | read-only |
| `/opt/bin` | the attempt's `tools/`: the `grade` client and public tools such as `oir` | read-only |
| `/work` | the attempt's `work/`: the task text and `solution/` | writable |
| `/home/agent` | a fresh tmpfs (`HOME`) | writable |
| `/opt/claude/claude` | the Claude Code binary, in `agent` mode only | read-only |

The user's home directory is not mounted, so `~/onuri`, `~/onuri-harness`, `~/.claude`
(sessions, transcripts, memory), `~/.config` (the `gh` login) and `~/.ssh` do not exist inside.
`/proc` is the sandbox's own PID namespace, so `/proc/<pid>/root` cannot reach the host.

**The check.** Before every `exec` and `agent`, `sandbox.py check` runs a probe inside the
same sandbox. For each protected path it tries `lstat` on the path itself and on
`/proc/*/root/<path>`, and it reads `/proc/self/mountinfo` to show that no mount is the
protected path, lies inside it, or is a directory above it. The result, with the mechanism and
every mount, is written to the attempt's `check.json`; an attempt whose check fails does not
start. `sandbox.py selftest` shows that the check catches leaking views: it mounts `~/onuri`
in place, `~/onuri` elsewhere, and the home directory elsewhere, and the check must fail each
time.

Result on the agents' machine (2026-12-02): `check` passes (every protected path gives
`FileNotFoundError`, no exposing mount); `selftest` catches all three leaks.

**Two views.** The grader binaries are *not* in the agent's view. A `pilot` or `bench-hidden`
binary prints hidden-case detail on stderr when run without `--visible-only`, and a
`bench-hidden` binary contains every hidden task's text. So the agent's `grade` is a client:
it drops a request in `/work/.grade/`, and `sandbox.py`, outside, snapshots `/work/solution`
(regular files only; a symbolic link fails the snapshot and uses no round, so a link cannot
pull an outside file into grading), grades the snapshot in a second sandbox (the frozen grader
binary, the toolchains, a read-only copy of the submission, no network) with `--visible-only`,
and writes back only that stdout line. After 5 rounds `grade` answers "no rounds left". Every
snapshot and its full output stay in `rounds/<n>/`, outside the agent's view.

**Claude Code agents.** Sub-agents of a running Claude Code session (the Agent tool, workflow
agents) share their parent's process and file access, so no OS mechanism can confine them;
"isolation: worktree" is a separate checkout, not a sandbox. An attempt therefore runs as its
own `claude -p` process *inside* the sandbox (`sandbox.py agent`), with a fresh `HOME`, the
built-in tools `Bash, Read, Write, Edit, Glob, Grep` only (no web tools, no MCP servers,
no sub-agents), and the network for the API. Authentication is a token made for the run with
`claude setup-token` and passed as `CLAUDE_CODE_OAUTH_TOKEN`; the user's own login in
`~/.claude` is never read or mounted. With network access, an agent could still download the
public `onuri` repository; it holds no hidden material, and the private harness needs a login
that is not in the sandbox.

**Not yet run with a model.** `agent` mode is implemented, but on 2026-12-02 no agent ran in
it: the run needs a `claude setup-token` token from a human. Everything else was run: `check`,
`selftest`, toolchains inside (`python3` 3.10, `node` v24.11.1, `rustc` compiling and running),
`grade` rounds, the round limit, the symbolic-link refusal and `final`.

**Fallback (ADR-0010 decision 5).** If `bwrap` is missing or user namespaces are disabled,
`sandbox.py` stops with an error and `check` fails. Hidden tasks then keep ADR-0008's
protocol (no file or shell tools, first try only, graded at the end), public tasks keep fix
rounds, and the two sets are reported apart.

## Running an attempt

```
cargo build --release --bin pilot --bin oir
cp target/release/{pilot,oir} RUN/bin/            # frozen graders and tools for the run
target/release/pilot prompt minidb python --agentic > RUN/minidb.python.md
bench/stage2/sandbox.py new RUN/minidb.python.1 --task minidb --lang python \
    --grader RUN/bin/pilot --prompt RUN/minidb.python.md [--tool RUN/bin/oir] [--files START]
CLAUDE_CODE_OAUTH_TOKEN=… bench/stage2/sandbox.py agent RUN/minidb.python.1 --model haiku
bench/stage2/sandbox.py final RUN/minidb.python.1
```

`final.json` gives `final_ok` (primary measure), `first_try_ok` (the first program sent to
`grade`, graded on every case), `rounds_used` and `rounds_to_pass` (6 if the visible cases
never passed). `agent.json` gives tokens, cost and turns as Claude Code reports them, and
`wall_s`. Attempts of hidden tasks are stored in the harness, as ADR-0008 decision 2 says.

## The ceiling and floor guard

```
bench/stage2/guard.py --out GUARD --model haiku --onuri . --pilot RUN/bin/pilot \
    --bench-hidden RUN/bin/bench-hidden public:minidb public:… hidden:… (8 build tasks)
```

`GUARD/guard.json` gives the verdict: **ceiling** (8/8: make the tasks harder, run again),
**floor** (0/8: make them easier, run again) or **proceed** (to the 16-attempt pilot). A guard
with hidden tasks writes its per-task results under the harness; the public record carries the
verdict and the count only. `--fake-agent DIR` replaces the model by copying `DIR/<task>/`
into `solution/` and running `grade` once, to test the pipeline without tokens (done with the
`minidb` Python reference: isolated, visible round 4/4, final 39/39).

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

## Task design

Rules for every task (ADR-0010 decision 5, ADR-0008 decision 1): references pass in all four
languages; the text's examples are the visible cases; at least 3 plausible mistakes in **each**
reference fail; every hidden case is within the text's limits; no standard-library routine of
a baseline solves the task. Inputs and outputs stay `u32` words through the pilot host (at most
256 of each, the runtimes' limit). `interp/tests/stage2.rs` checks all of this for every task
in `bench::STAGE2`.

**Build tasks** are packages of at least 4 files. The Onuri and Rust references are at least
600 non-blank, non-comment lines (the test counts them); the text requires the package and
suggests a split. **Maintenance tasks** give a working program of 500–1,000 lines in each
language (the starting files are copied into `solution/` with `sandbox.py new --files`) and a
change request: a feature, or a bug report with a failing case. Their cases are the new cases
plus regression cases; a maintenance task adds a test that the starting program fails the new
cases and passes the regression ones.

### Public build tasks (5)

| Task | What it exercises | Why first tries fail |
|---|---|---|
| `minidb` (**authored**, the template) | An in-memory database: tables of `u32` rows, plain and unique secondary indexes, range scans, joins, nested transactions with rollback, capacity per table and in total, 11 error codes in per-command order, a stop on bad input with open transactions rolled back. | INSERT takes its `m` values even when it fails; the total capacity across tables; check order (a wrong value count before a duplicate key, a duplicate before FULL); changing a key must move the row's entries in every index; SET to the same value in a unique column is not a duplicate; ROLLBACK must restore rows changed in place (a shallow snapshot shares them); SUM wraps modulo 2^32 (Python and TypeScript do not wrap); open transactions are rolled back at the end, also after a stop. |
| `linker` | A two-pass assembler for several object files in one input, then a linker: sections with alignment, local and global symbols, relocations (absolute and PC-relative), a symbol map. | PC-relative offsets from the end of the instruction after alignment padding; a local symbol shadowing a global one only in its own file; duplicate and undefined symbol errors reported once per symbol in a fixed order; relocation overflow checked after linking, not during assembly. |
| `regex` | A regular-expression engine over bytes: parser (alternation, groups, `* + ?`, `{m,n}`, classes with ranges and negation, anchors) and a backtracking matcher with leftmost-first priority, group captures and a step budget. | Leftmost-first is not leftmost-longest; a group inside a repeat captures its last iteration only, and is unset when that iteration did not match it; an empty loop body (`(a*)*`) must not loop forever; `{m,n}` with `m > n` and other syntax errors at the right position; the step budget counts a defined unit. |
| `transport` | A reliable transport over a lossy simulated link, written with RFC-0003 tasks in Onuri (`async` and an executor in the program; other languages use their own async or a state machine): a sliding window with 8-bit sequence numbers, cumulative acks, a retransmission timer, a close handshake; sends and closes checked as a trace. | Sequence numbers wrap at 256 inside the window; a duplicate ack restarts nothing; the timer restarts on retransmission, not on every ack; the close waits for every byte to be acked; trace order of sends and closes. |
| `sched` | A cooperative scheduler simulation: tasks with priorities, sleep and wake-up ticks, mutexes with priority inheritance, counting semaphores, deadlock detection; one log word per event. | Inheritance is transitive (A waits on B waits on C) and is undone in steps when locks are released in another order; among equal priorities a preempted task goes to the front, a yielding one to the back; wake-up order on unlock; a deadlock cycle is reported on the request that closes it. |

### Public maintenance tasks (2)

| Task | The program | The change request | Why first tries fail |
|---|---|---|---|
| `billing` | Metered billing over 5 modules: accounts, rate plans with tiers, usage records, invoices, refunds (≈600 lines in Onuri and Rust). | A feature: mid-period plan changes with proration, and credits carried to the next invoice. | Proration must reuse the tier code without changing how unchanged accounts are billed (regression cases); rounding is fixed by the text (half up, at invoice level only) and the existing code rounds per line; credits must survive a refund that empties an invoice. |
| `router` | A packet router over 5 modules: a longest-prefix-match table, TTL and checksum handling, ARP-like neighbour cache with timeouts, per-interface counters (≈700 lines). | A bug report with a failing case: a packet for the router itself has its TTL decremented and may be dropped. Plus a small feature: an ordered ACL checked before routing. | The symptom shows in the forwarding module but the cause is in the classification of local addresses; the ACL must be checked before the TTL rule but after the checksum check, so the error counters keep their regression values. |

The 3 hidden build tasks and 2 hidden maintenance tasks follow the same shapes and rules;
their names and content are only in the harness.

### Authoring a task (from the `minidb` template)

1. The text: `pilot/tasks/<task>.md`. It requires the package (at least 4 files), states every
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
5. `cargo test -p onuri-interp --test stage2` checks all of it. Hidden tasks do the same in the
   harness (`bench-hidden/tests/stage2.rs`).
