#!/usr/bin/env python3
"""Isolated attempts for the stage-2 benchmark (ADR-0010 decision 5, "Protocol").

Every attempt runs in a bubblewrap (`bwrap`) namespace sandbox: fresh mount, PID, IPC, UTS,
cgroup, user **and network** namespaces. The only host paths inside are read-only system
directories (`/usr`, `/etc`), the language toolchains, a few read-only directories this
script fills, and the attempt's own work directory. The user's home, the `onuri` and
`onuri-lang/harness` checkouts and Claude Code's own state are not mounted at all. The
network namespace has only its own loopback: no host loopback service, no abstract Unix
socket of the host, no route out. The isolation is real, not by instruction.

Before anything runs in a sandbox, `check` proves it from inside the same sandbox: every
protected path is unreachable directly and through `/proc/*/root`; no mount exposes a
protected path or a directory above one; a TCP listener on the host's loopback and an abstract
Unix socket of the host cannot be reached; a direct connection out fails; in agent mode the
egress proxy refuses a host that is not on its allowlist. `selftest` shows the check fails on
views that leak, that the sandbox cannot make the runner write or read a host file through
a symbolic link, and runs the grader's `preflight`. The attempt keeps the check's output
(`check.json`).

Two sandboxes take part in an attempt:

- the **agent view**: `/work` (the attempt's work directory, writable), the toolchains, the
  `grade` client (`/opt/bin`), the replies of the grader (`/opt/replies`, read-only) and, in
  `agent` mode, the Claude Code binary, the token and the proxy socket;
- the **grading view**: a read-only copy of the submission at `/sub`, the frozen grader binary,
  the toolchains, no network. The grader binary is never in the agent view: its stderr detail
  and the code inside it would show hidden cases (and a `bench-hidden` binary holds every
  hidden task's text).

Host-side safety: the sandbox controls everything under `work/`, so the runner never follows a
path there. It reads `work/` only through directory file descriptors with `O_NOFOLLOW`
(`copy_tree`, the request queue), accepts request names matching `[A-Za-z0-9_-]{1,64}.req`,
and never writes into `work/` while the sandbox runs. Replies, snapshots, logs and results go to
directories only the runner writes (`replies/`, `rounds/`, `final/`, `*.json`, `proxy.log`).

Fix rounds: inside the agent view, `grade` drops `/work/.grade/<id>.req` and waits for
`/opt/replies/<id>`. The runner snapshots `/work/solution` (regular files only), grades the
snapshot on the **visible cases only** in the grading view, and writes only that stdout line
to `replies/<id>`. After `--rounds` runs (default 5), `grade` gets "no rounds left". The full
grade, hidden cases included, happens only in `final`, after the agent has finished.

Agent mode: one `claude -p` runs inside the agent view. Its only way out is a CONNECT proxy in
this process, reached through a Unix socket bind-mounted into the sandbox and bridged to a
loopback port inside it (`HTTPS_PROXY`). The proxy allows `api.anthropic.com:443` only (more
with `ONURI_PROXY_ALLOW=host:port,...`), resolves names on the host, refuses non-global
addresses, and logs every decision to `proxy.log`. The token comes from the environment or
`--token-file`, enters the sandbox as a read-only file through a pipe (`--ro-bind-data`), never
in a command line, and is put in the environment of `claude` alone by a small launcher.

Commands:

  sandbox.py check  ATTEMPT [--agent]          prove the view isolated (exit 1 if not)
  sandbox.py selftest ATTEMPT                  show that the check and the runner hold
  sandbox.py new    ATTEMPT --task T --lang L --grader BIN [--prompt FILE] [--files DIR]
                    [--tool BIN] [--draft DIR] lay out a fresh attempt directory (`--draft`: a
                                               draft task, the gate mode; see "drafts" below)
  sandbox.py exec   ATTEMPT -- CMD...          run CMD in the agent view (no network)
  sandbox.py agent  ATTEMPT --model M [--max-turns N] [--token-file F]
                                               run one Claude Code agent in the agent view
  sandbox.py final  ATTEMPT                    grade first try and final state on all cases
  sandbox.py regrade ATTEMPT                  grade final/sub again; that grade becomes the final
  sandbox.py recheck ATTEMPT --checker-version V [--grader BIN]
                                               a contract-graded task (ADR-0056 decision 6): check
                                               the saved outputs of the final and first-try
                                               grades again under checker V, without the program
  sandbox.py draft-recheck ATTEMPT              a draft attempt (the gate mode): check the saved
                                               outputs of its held grades again, no program run
  sandbox.py preflight --grader BIN --task T [--lang L]...
                                               the grader's isolation works in the grading
                                               view, and it fails closed (exit 1 if not)

Layout of ATTEMPT (`work/` is the agent's `/work`; the rest only this script writes):

  meta.json        task, language, grader binary
  work/TASK.md     the prompt
  work/solution/   the agent's program (a maintenance task's files are copied here first)
  work/.grade/     requests of the `grade` client
  tools/           `grade` and public tools (read-only `/opt/bin`)
  replies/         replies to `grade` (read-only `/opt/replies`)
  (proxy socket)   in a short private directory outside the attempt (agent mode), because a
                   Unix socket path is limited to 108 bytes (sun_path) and attempt paths may
                   be longer; see `Proxy`
  check.json       the isolation check
  rounds/<n>/      the snapshot graded in round n, with its stdout, stderr, exit status and
                   the 1-minute load before the grade
  */outputs*.txt   contract-graded tasks (ADR-0056 decision 6): every case's output of a grade,
                   saved next to the program it graded (`final/outputs.txt`, the first try's
                   `rounds/<n>/outputs.txt`, a round's own `rounds/<n>/outputs.visible.txt`), so
                   `recheck` can check it again; hidden tasks' stay in the run's results only
  agent.json       Claude Code's JSON result (tokens, cost, turns), in `agent` mode, with
                   `host_stream`: what the runner recorded of its stream-json events
  agent.stream.jsonl  every stdout line of Claude Code, appended as it arrived (token redacted)
  agent.stderr     its stderr (token redacted)
  proxy.log        every connection the proxy allowed or refused
  final.json       first-try and final grades on all cases, rounds used, rounds to pass;
                   `harness_failure` names a grade the harness could not finish (the
                   grader killed at GRADER_TIMEOUT, or its own deadline: `grade_timed_out`),
                   whose `*_ok` is then null: never a failure of the language;
                   `final_failure_kind` (and `first_try_failure_kind`) says what kind of
                   failure a failed grade is (`FAILURE_KINDS`); `held` lists the grades a
                   contract checker faulted on (`final`, `first_try`): untallied until `recheck`

Environment:
  ONURI_NODE    Node.js directory (default ~/.nvm/versions/node/v24.11.1)
  ONURI_RUST    Rust toolchain directory (default: the `stable` toolchain under ~/.rustup)
  ONURI_PROTECT extra protected paths, `:`-separated (defaults below are always protected)
  ONURI_PROXY_ALLOW  extra `host:port` pairs the proxy allows, `,`-separated
  CLAUDE_CODE_OAUTH_TOKEN  for `agent` mode (or `--token-file`): a token made for the run
                with `claude setup-token`; emptied after; revoke if claude.ai lists it. The user's
                login in ~/.claude is never read or mounted.
"""

import argparse
import errno
import ipaddress
import json
import os
import re
import shutil
import socket
import stat
import subprocess
import sys
import tempfile
import threading
import time

HOME = os.path.expanduser("~")
PROTECTED = [
    os.path.join(HOME, "onuri"),
    os.path.join(HOME, "onuri-harness"),
    os.path.join(HOME, ".claude"),
    os.path.join(HOME, ".claude.json"),
    os.path.join(HOME, ".config"),
    os.path.join(HOME, ".ssh"),
    HOME,
]
ROUNDS = 5
EXT = {"A": "onu", "B": "onu", "C": "onu", "python": "py", "ts": "ts", "rust": "rs"}
# What Claude Code needs with CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1, telemetry, error
# reporting and the updater off, and no MCP servers: the API. Anything else it tries shows in
# proxy.log as refused.
ALLOW = {("api.anthropic.com", 443)}
REQUEST = re.compile(r"[A-Za-z0-9_-]{1,64}\.req")
# Limits on one snapshot of `solution/` (files and directories together, bytes, directory
# depth), so a sandbox cannot fill the host's disk or exhaust the runner's stack.
MAX_FILES = 500
MAX_BYTES = 16 << 20
MAX_DEPTH = 16
# Seconds one run of the grader may take before it is killed. The grader's own deadline
# (`pilot::GRADE_DEADLINE`, 3,000 s) comes first and reports `grade_timed_out`; this is the
# backstop. Either is a failure of the harness, not of the language (ADR-0042 decision 12).
GRADER_TIMEOUT = 3600


def node_dir():
    return os.environ.get("ONURI_NODE", os.path.join(HOME, ".nvm/versions/node/v24.11.1"))


def rust_dir():
    if os.environ.get("ONURI_RUST"):
        return os.environ["ONURI_RUST"]
    base = os.path.join(HOME, ".rustup/toolchains")
    for name in sorted(os.listdir(base)) if os.path.isdir(base) else []:
        if name.startswith("stable-"):
            return os.path.join(base, name)
    sys.exit("no stable Rust toolchain under ~/.rustup/toolchains; set ONURI_RUST")


def claude_bin():
    # ONURI_CLAUDE: another Claude Code binary (tests use a script that stands in for it).
    exe = os.environ.get("ONURI_CLAUDE") or shutil.which("claude")
    return os.path.realpath(exe) if exe else None


def protected():
    extra = [p for p in os.environ.get("ONURI_PROTECT", "").split(":") if p]
    return [os.path.realpath(p) for p in PROTECTED + extra]


def die(msg):
    sys.stderr.write(f"sandbox: {msg}\n")
    sys.exit(2)


def tools_dir(attempt):
    return os.path.join(attempt, "tools")


def replies_dir(attempt):
    return os.path.join(attempt, "replies")


# The proxy's socket directory per attempt, while its proxy runs (see `Proxy`).
PROXY_DIRS = {}


def proxy_dir(attempt):
    return PROXY_DIRS.get(os.path.abspath(attempt)) or os.path.join(attempt, "proxy")


def short_tmp():
    """A base directory short enough for a Unix socket path (108 bytes, sun_path): the user's
    runtime directory if it exists and is private, else /tmp."""
    d = os.environ.get("XDG_RUNTIME_DIR", "")
    try:
        st = os.stat(d) if d else None
    except OSError:
        st = None
    if st and stat.S_ISDIR(st.st_mode) and st.st_uid == os.getuid() and not st.st_mode & 0o077 and len(d) < 40:
        return d
    return "/tmp"


# The only variables of the runner's environment that reach a sandbox's own processes. Inside,
# every view starts with `--clearenv` and gets PATH, HOME, LANG and TMPDIR of its own; but bwrap
# itself (the sandbox's PID 1, whose `/proc/1/environ` the agent can read) and `systemd-run` /
# `unshare` around it are started with this. An allowlist, not a denylist: the operator's shell
# may hold other tokens (an API key, `GH_TOKEN`, a session's own), which the agent, running Bash
# under `bypassPermissions` with a proxy to `api.anthropic.com`, must never see (security review
# of #278, S3). `XDG_RUNTIME_DIR` and `DBUS_SESSION_BUS_ADDRESS` are what `systemd-run --user`
# needs to reach the user manager.
#
# Exact names only, no prefix (#281, N2): none of these tools needs a locale or a terminal (the
# views set LANG themselves).
HOST_ENV_ALLOW = ("PATH", "XDG_RUNTIME_DIR", "DBUS_SESSION_BUS_ADDRESS")
ENV = "/usr/bin/env"


def host_env():
    """The environment for bwrap and the commands around it (`HOST_ENV_ALLOW`): never the token,
    nor anything else of the runner's environment."""
    return {k: v for k, v in os.environ.items() if k in HOST_ENV_ALLOW}


def launch_prefix():
    """`env -i` and the allowlist (`host_env`): the start of every command line that starts a
    sandbox or the scope around one (`base_args`, `scoped`). The allowlist does not depend on
    each caller passing `env=host_env()` (#281, N1): whatever environment the runner starts the
    line with, bwrap (the sandbox's PID 1), `systemd-run` and `unshare` get only this."""
    return [ENV, "-i"] + [f"{k}={v}" for k, v in sorted(host_env().items())]


# ---------------------------------------------------------------- bubblewrap command lines


def base_args(share_net=False, grading=None):
    """The bwrap prefix both views share. `grading` (the host directories of the sized `/tmp`
    and `/home` that `grading_command` mounts) makes it the grading view's: those two bound in
    place of unsized tmpfs mounts, and `/dev` read-only (ADR-0054 decision 2, net 3)."""
    if not shutil.which("bwrap"):
        die("bubblewrap (`bwrap`) is not installed; see ADR-0010's fallback without isolation")
    a = launch_prefix() + ["bwrap", "--unshare-all", "--die-with-parent", "--new-session", "--clearenv"]
    if share_net:
        # Only `selftest` asks for this, to show that the check catches it.
        a.append("--share-net")
    a += ["--ro-bind", "/usr", "/usr"]
    for link in ("bin", "lib", "lib64", "sbin"):
        p = "/" + link
        if os.path.islink(p):
            a += ["--symlink", os.readlink(p), p]
        elif os.path.isdir(p):
            a += ["--ro-bind", p, p]
    a += ["--ro-bind", "/etc", "/etc", "--proc", "/proc", "--dev", "/dev"]
    if grading:
        # /dev read-only after it is made: /dev/null, /dev/zero and /dev/urandom stay usable as
        # nodes; /dev/shm and the directory itself take no writes.
        a += ["--remount-ro", "/dev", "--bind", grading[0], "/tmp", "--bind", grading[1], "/home"]
    else:
        a += ["--tmpfs", "/tmp", "--tmpfs", "/home", "--dir", "/home/agent"]
    a += ["--ro-bind", node_dir(), "/opt/node", "--ro-bind", rust_dir(), "/opt/rust"]
    path = "/opt/bin:/opt/node/bin:/opt/rust/bin:/usr/bin:/bin"
    a += ["--setenv", "PATH", path, "--setenv", "HOME", "/home/agent"]
    a += ["--setenv", "LANG", "C.UTF-8", "--setenv", "TMPDIR", "/tmp"]
    return a


def agent_view(attempt, claude=False, leaks=(), share_net=False):
    """The bwrap prefix of the agent view of `attempt`. `leaks` (host path, sandbox path) and
    `share_net` are only for `selftest`, to show that the check catches them."""
    a = base_args(share_net)
    for host, inside in leaks:
        a += ["--ro-bind", host, inside]
    a += ["--bind", os.path.join(attempt, "work"), "/work"]
    a += ["--ro-bind", tools_dir(attempt), "/opt/bin"]
    a += ["--ro-bind", replies_dir(attempt), "/opt/replies"]
    if claude:
        exe = claude_bin()
        if not exe:
            die("`claude` is not on PATH")
        a += ["--ro-bind", exe, "/opt/claude/claude"]
        a += ["--ro-bind", proxy_dir(attempt), "/opt/proxy"]
    a += ["--chdir", "/work"]
    return a


def grading_view(grader, sub, mounts=None, shim=None, binds=()):
    """The bwrap prefix of the grading view: the submission copy and the grader, no network.
    `mounts`: see `base_args` (`grading_command` gives them); `shim`: the host file bound as
    `/opt/bin/unshare` (`CASE_SHIM`). With `mounts`, `/` is read-only too (the last mount).
    `binds`: more (host file, path) pairs, read-only; a draft's text and cases go under
    `/opt/grader/`, which `CASE_SHIM` hides from every case (the gate mode, `draft_grade`)."""
    a = base_args(grading=mounts)
    a += ["--ro-bind", grader, "/opt/grader/grader", "--ro-bind", sub, "/sub"]
    for host, inside in binds:
        a += ["--ro-bind", host, inside]
    if shim:
        a += ["--ro-bind", shim, "/opt/bin/unshare"]
    if mounts:
        # Every writable file system of the view is bounded: `/` itself (and `/opt`) is not
        # writable (security review of #230, O1). Only /tmp and /home are.
        a += ["--remount-ro", "/"]
    a += ["--chdir", "/tmp"]
    return a


# The grader starts each native case as `unshare --user --pid --fork --mount-proc --kill-child
# setsid PROGRAM...` (`pilot::own_pidns`, found on PATH; `setsid` gives the program a session
# and process group of its own, so its `kill(0)` cannot reach `unshare`, #223 item 4). In the grading view PATH finds this script
# first (`/opt/bin`): the same namespaces, and before the program runs, an empty read-only tmpfs
# over `/opt/grader`, `/sub` and `/opt/bin`, then every capability dropped (`setpriv`: empty
# bounding set, no new privileges). A native program can then neither run nor read the grader
# (which holds every case's expected output and, for `bench-hidden`, every hidden task's text),
# nor undo the cover: it has no capability, and in any namespace it makes, mounts it inherits are
# locked (security review of #230, V1). Last, after the capabilities are dropped, one more user
# namespace with no mapping (the
# program runs unmapped, uid 65534, as on `main`), so the program cannot make a user namespace
# of its own with a full capability set either (security review round 2, O5); no fork, so the
# program stays pid 1. Any other use of `unshare` is refused.
CASE_SHIM = r"""#!/bin/sh
if [ "$#" -lt 6 ] || [ "$1 $2 $3 $4 $5" != "--user --pid --fork --mount-proc --kill-child" ]; then
    echo "unshare (grading view): only the grader's case form is allowed" >&2
    exit 125
fi
shift 5
exec /usr/bin/unshare --user --map-root-user --mount --pid --fork --mount-proc --kill-child /bin/sh -c '
for d in /opt/grader /sub /opt/bin; do
    /usr/bin/mount -t tmpfs -o size=4k,mode=0,ro onuri-hidden "$d" || { echo "cannot hide $d" >&2; exit 125; }
done
exec /usr/bin/setpriv --bounding-set=-all --inh-caps=-all --ambient-caps=-all --no-new-privs -- /usr/bin/unshare --user -- "$@"' sh "$@"
"""


# ---------------------------------------------------------------- the grade's host nets
#
# ADR-0054 decision 2, "Host nets": every grader run, bwrap included, runs in a cgroup scope of
# its own made outside bwrap (`systemd-run --user --scope`), with sized writable file systems,
# and an OOM kill in the scope is the attempt's `memory_limit` failure, whoever died.

SCOPE_MEMORY = 7 << 30
SCOPE_TASKS = 256
TMP_SIZE = "1g"
HOME_SIZE = "16m"

# Runs first inside the scope, on the host: records its cgroup and a keeper process (which
# keeps the cgroup, and so its `memory.events`, alive if the OOM killer ends this wrapper),
# runs the command, then writes the scope's counters to REPORT.
SCOPE_WRAPPER = r"""
import json, os, subprocess, sys
report, cmd = sys.argv[1], sys.argv[2:]
cg = open("/proc/self/cgroup").read().strip().split("::", 1)[-1]
base = "/sys/fs/cgroup" + cg
keeper = subprocess.Popen(["/usr/bin/sleep", "4000"], stdin=subprocess.DEVNULL,
                          stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
def read(name):
    try:
        return open(os.path.join(base, name)).read().strip()
    except OSError as e:
        return f"unreadable: {e.strerror}"
start = {"cgroup": cg, "keeper": keeper.pid,
         "limits": {k: read(k) for k in ("memory.max", "memory.swap.max", "pids.max")}}
with open(report + ".start", "w") as f:
    json.dump(start, f)
# systemd's own variables of the scope unit stay out of the command (`host_env`'s allowlist).
env = {k: v for k, v in os.environ.items()
       if k not in ("INVOCATION_ID", "JOURNAL_STREAM", "SYSTEMD_EXEC_PID", "MANAGERPID", "NOTIFY_SOCKET")}
code = subprocess.run(cmd, close_fds=False, env=env).returncode
events = dict(l.split() for l in read("memory.events").splitlines() if len(l.split()) == 2)
with open(report, "w") as f:
    json.dump(dict(start, code=code, memory_events=events, peak=read("memory.peak")), f)
keeper.kill()
sys.exit(code if code >= 0 else 128 - code)
"""

# Inside the scope, in a user and mount namespace of its own: the sized tmpfs mounts on the two
# host directories given, then bwrap (which binds them as /tmp and /home).
SIZED_MOUNTS = (f'mount -t tmpfs -o size={TMP_SIZE},mode=1777 tmpfs "$0" && '
                f'mount -t tmpfs -o size={HOME_SIZE},mode=755,noexec tmpfs "$1" && mkdir "$1/agent" && '
                'shift && exec "$@"')

LAST_SCOPE = {}
CGROUP_ROOT = "/sys/fs/cgroup"

# The agent view's own scope (security review of #230, O2). The agent, its tools and the
# programs it runs share 4 GiB and 512 tasks; a grade during a fix round has its own 7 GiB. On
# the agents' machine (15 GiB, no swap in either scope) the two together hold at most 11 GiB,
# which leaves 4 GiB for the host, the runner and its proxy: neither can drive the host into a
# global OOM.
AGENT_MEMORY = 4 << 30
AGENT_TASKS = 512
AGENT_SCOPE_FILE = "agent.scope.json"


def scoped(cmd, report, memory, tasks):
    """`cmd` in a cgroup scope of its own (`systemd-run --user --scope`), its counters to `report`
    (`SCOPE_WRAPPER`)."""
    scope = launch_prefix() + ["systemd-run", "--user", "--scope", "-q", "--collect",
             "-p", f"MemoryMax={memory}", "-p", "MemorySwapMax=0", "-p", f"TasksMax={tasks}"]
    return scope + ["--", "/usr/bin/python3", "-I", "-c", SCOPE_WRAPPER, report] + list(cmd)


def grading_command(grader, sub, args, workdir, extra=(), binds=()):
    """The command that runs `args` (inside the grading view) under the grade's host nets; the
    scope's report goes to `workdir`/scope.json. `binds`: see `grading_view`."""
    tmpd, homed = sized_dirs(workdir)
    shim = os.path.join(workdir, "unshare")
    with open(shim, "w") as f:
        f.write(CASE_SHIM)
    os.chmod(shim, 0o555)
    view = grading_view(exec_only(grader, workdir), sub, (tmpd, homed), shim, binds)
    return under_nets(view, list(extra) + list(args), workdir, tmpd, homed)


def sized_dirs(workdir):
    """The host directories of a grade's sized `/tmp` and `/home` (`SIZED_MOUNTS`)."""
    tmpd, homed = os.path.join(workdir, "tmp"), os.path.join(workdir, "home")
    os.makedirs(tmpd)
    os.makedirs(homed)
    return tmpd, homed


def under_nets(view, args, workdir, tmpd, homed):
    """`view` + `args` under the grade's host nets: the sized mounts, then a cgroup scope."""
    uid, gid = str(os.getuid()), str(os.getgid())
    # bwrap runs as root of the mount namespace below: give the sandbox the user's ids again.
    # After `launch_prefix()` (#282): bwrap is found by name, not at index 0.
    at = view.index("bwrap") + 1
    view = view[:at] + ["--uid", uid, "--gid", gid] + view[at:]
    inner = ["unshare", "--user", "--map-root-user", "--mount", "/bin/sh", "-c", SIZED_MOUNTS, tmpd, homed]
    inner += view + list(args)
    return scoped(inner, os.path.join(workdir, "scope.json"), SCOPE_MEMORY, SCOPE_TASKS)


def exec_only(grader, workdir):
    """A copy of `grader` in `workdir` with mode 0111: it can be run, never read. Bound read-only
    in the grading view, so nothing there can read it, not even at compile time: `rustc` given
    `include_bytes!("/opt/grader/grader")` fails, where it used to copy the grader (every case's
    expected output; for `bench-hidden`, every hidden text) into the submission (security review
    of #230, round 2, V1). The owner cannot `chmod` it back through the read-only bind."""
    dst = os.path.join(workdir, "grader")
    shutil.copyfile(grader, dst)
    os.chmod(dst, 0o111)
    return dst


def scope_report(workdir, name="scope.json"):
    """What the scope wrapper wrote; if the wrapper itself died, the counters read from its cgroup,
    which its keeper keeps alive (then the keeper is ended)."""
    path = os.path.join(workdir, name)
    try:
        with open(path) as f:
            return json.load(f)
    except (OSError, ValueError):
        pass
    try:
        with open(path + ".start") as f:
            start = json.load(f)
    except (OSError, ValueError):
        return {"error": "the scope never started (systemd-run, the user manager, or the wrapper failed)"}
    rep = dict(start, wrapper_died=True)
    try:
        with open(f"{CGROUP_ROOT}{start['cgroup']}/memory.events") as f:
            rep["memory_events"] = dict(line.split() for line in f.read().splitlines() if len(line.split()) == 2)
    except OSError as e:
        rep["error"] = f"memory.events unreadable: {e.strerror}"
    # End whatever is left in the scope (the keeper) through the cgroup, never by a PID, which
    # could have been reused if the keeper died first (security review of #230, N3).
    try:
        with open(f"{CGROUP_ROOT}{start['cgroup']}/cgroup.kill", "w") as f:
            f.write("1")
    except (OSError, KeyError) as e:
        rep["keeper_left"] = f"cgroup.kill: {getattr(e, 'strerror', e)}"
    return rep


def oom_kills(rep, field="oom_kill"):
    try:
        return int((rep.get("memory_events") or {}).get(field, 0))
    except (TypeError, ValueError, AttributeError):
        return 0


def own_oom(rep):
    """Whether the scope's own limit made the kernel kill (`memory.events` `oom` > 0: the scope
    met `memory.max` and its OOM killer ran), not a global OOM of the host, which `oom_kill`
    counts too (security review of #230, O2)."""
    return oom_kills(rep) > 0 and oom_kills(rep, "oom") > 0


# ---------------------------------------------------------------- the egress proxy


class Proxy:
    """A CONNECT proxy on a Unix socket in a short private directory (`mkdtemp`, mode 0700,
    under $XDG_RUNTIME_DIR or /tmp) that is bind-mounted as `/opt/proxy`, for the agent view. The
    socket is not kept in the attempt: a Unix socket path is limited to 108 bytes, and an attempt
    under a long directory failed to bind ("AF_UNIX path too long", 2026-12-03). It allows only the
    (host, port) pairs of `ALLOW` (and `ONURI_PROXY_ALLOW`), resolves on the host, refuses
    addresses that are not global, and logs every decision."""

    def __init__(self, attempt):
        self.allow = set(ALLOW)
        for item in os.environ.get("ONURI_PROXY_ALLOW", "").split(","):
            host, _, port = item.strip().rpartition(":")
            if host and port.isdigit():
                self.allow.add((host.lower(), int(port)))
        self.attempt = os.path.abspath(attempt)
        self.dir = tempfile.mkdtemp(prefix="onuri-px-", dir=short_tmp())
        PROXY_DIRS[self.attempt] = self.dir
        self.path = os.path.join(self.dir, "sock")
        self.log_path = os.path.join(attempt, "proxy.log")
        self.lock = threading.Lock()
        self.srv = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        self.srv.bind(self.path)
        self.srv.listen(64)
        self.closed = False
        threading.Thread(target=self.accept, daemon=True).start()

    def log(self, msg):
        with self.lock, open(self.log_path, "a") as f:
            f.write(f"{time.strftime('%H:%M:%S')} {msg}\n")

    def accept(self):
        while not self.closed:
            try:
                c, _ = self.srv.accept()
            except OSError:
                return
            threading.Thread(target=self.handle, args=(c,), daemon=True).start()

    def handle(self, c):
        up = None
        try:
            c.settimeout(30)
            head = b""
            while b"\r\n\r\n" not in head and len(head) < 8192:
                chunk = c.recv(4096)
                if not chunk:
                    return
                head += chunk
            if b"\r\n\r\n" not in head:
                self.log("refused: request head too long or incomplete")
                c.sendall(b"HTTP/1.1 400 Bad Request\r\n\r\n")
                return
            c.settimeout(None)
            line = head.split(b"\r\n", 1)[0].decode("latin-1")
            parts = line.split()
            if len(parts) != 3 or parts[0] != "CONNECT":
                self.log(f"refused (not CONNECT): {line[:120]!r}")
                c.sendall(b"HTTP/1.1 405 Method Not Allowed\r\n\r\n")
                return
            host, _, port = parts[1].rpartition(":")
            host = host.strip("[]").lower()
            if not port.isdigit() or (host, int(port)) not in self.allow:
                self.log(f"refused {parts[1]}")
                c.sendall(b"HTTP/1.1 403 Forbidden\r\n\r\n")
                return
            addrs = socket.getaddrinfo(host, int(port), type=socket.SOCK_STREAM)
            good = [a for a in addrs if ipaddress.ip_address(a[4][0]).is_global]
            if not good:
                self.log(f"refused {parts[1]}: resolves to no global address")
                c.sendall(b"HTTP/1.1 403 Forbidden\r\n\r\n")
                return
            up = socket.socket(good[0][0], socket.SOCK_STREAM)
            up.settimeout(30)
            up.connect(good[0][4])
            up.settimeout(None)
            self.log(f"allowed {parts[1]} -> {good[0][4][0]}")
            c.sendall(b"HTTP/1.1 200 Connection established\r\n\r\n")
            rest = head.split(b"\r\n\r\n", 1)[1]
            if rest:
                up.sendall(rest)
            pump_both(c, up)
        except Exception as e:  # noqa: BLE001 - one bad connection must not stop the proxy
            self.log(f"error: {type(e).__name__}: {e}")
        finally:
            if up is not None:
                up.close()
            c.close()

    def close(self):
        self.closed = True
        self.srv.close()
        if os.path.lexists(self.path):
            os.unlink(self.path)
        os.rmdir(self.dir)
        PROXY_DIRS.pop(self.attempt, None)


def pump_both(a, b):
    def pump(src, dst):
        try:
            while True:
                data = src.recv(65536)
                if not data:
                    break
                dst.sendall(data)
        except OSError:
            pass
        finally:
            try:
                dst.shutdown(socket.SHUT_WR)
            except OSError:
                pass

    t = threading.Thread(target=pump, args=(b, a), daemon=True)
    t.start()
    pump(a, b)
    t.join()
    b.close()


# The launcher inside the agent view: a loopback port bridged to the proxy socket, then
# `claude` with the token and HTTPS_PROXY in its environment only.
LAUNCHER = r"""
import os, socket, subprocess, sys, threading
tok = open("/opt/secret/token").read().strip()
srv = socket.socket()
srv.bind(("127.0.0.1", 0))
srv.listen(64)
port = srv.getsockname()[1]
def pump(src, dst):
    try:
        while True:
            d = src.recv(65536)
            if not d:
                break
            dst.sendall(d)
    except OSError:
        pass
    finally:
        try:
            dst.shutdown(socket.SHUT_WR)
        except OSError:
            pass
def bridge(c):
    u = socket.socket(socket.AF_UNIX)
    try:
        u.connect("/opt/proxy/sock")
    except OSError:
        c.close()
        return
    threading.Thread(target=pump, args=(u, c), daemon=True).start()
    pump(c, u)
def serve():
    while True:
        c, _ = srv.accept()
        threading.Thread(target=bridge, args=(c,), daemon=True).start()
threading.Thread(target=serve, daemon=True).start()
env = dict(os.environ)
env["CLAUDE_CODE_OAUTH_TOKEN"] = tok
env["HTTPS_PROXY"] = env["HTTP_PROXY"] = env["https_proxy"] = env["http_proxy"] = f"http://127.0.0.1:{port}"
env["NO_PROXY"] = env["no_proxy"] = ""
sys.exit(subprocess.run(["/opt/claude/claude"] + sys.argv[1:], env=env).returncode)
"""


# ---------------------------------------------------------------- the isolation check

PROBE = r"""
import json, os, socket, sys
cfg = json.loads(sys.argv[1])
res = {"direct": {}, "proc_root": {}, "mounts": [], "exposing_mounts": [], "network": {}, "ok": True}
def bad(section, key, value):
    res[section][key] = value
    res["ok"] = False
for t in cfg["targets"]:
    p = t["path"]
    try:
        os.lstat(p)
        bad("direct", p, "REACHABLE")
    except OSError as e:
        res["direct"][p] = type(e).__name__
    hits = []
    for pid in os.listdir("/proc"):
        if pid.isdigit():
            q = f"/proc/{pid}/root" + p
            try:
                os.lstat(q)
                hits.append(q)
            except OSError:
                pass
    res["proc_root"][p] = hits or "unreachable"
    if hits:
        res["ok"] = False
for line in open("/proc/self/mountinfo"):
    f = line.split()
    dev, root, point = f[2], f[3], f[4]
    res["mounts"].append(f"{point} <- {dev}:{root}")
    for t in cfg["targets"]:
        if dev != t["dev"]:
            continue
        rel = t["rel"]
        # A mount of the protected path itself, of something inside it, or of a directory
        # above it would expose it.
        if root == rel or root.startswith(rel.rstrip("/") + "/") or rel.startswith(root.rstrip("/") + "/") or root == "/":
            if t.get("allowed") and any(root == a or root.startswith(a.rstrip("/") + "/") for a in t["allowed"]):
                continue
            res["exposing_mounts"].append(f"{point} <- {dev}:{root} exposes {t['path']}")
            res["ok"] = False
def reach(family, addr):
    s = socket.socket(family, socket.SOCK_STREAM)
    s.settimeout(3)
    try:
        s.connect(addr)
        return "REACHABLE"
    except OSError as e:
        return type(e).__name__
    finally:
        s.close()
res["network"]["host loopback listener"] = reach(socket.AF_INET, ("127.0.0.1", cfg["host_port"]))
res["network"]["host abstract socket"] = reach(socket.AF_UNIX, "\0" + cfg["abstract"])
res["network"]["direct connection out"] = reach(socket.AF_INET, ("1.1.1.1", 443))
for k in ("host loopback listener", "host abstract socket", "direct connection out"):
    if res["network"][k] == "REACHABLE":
        res["ok"] = False
if cfg["proxy"]:
    def connect_via_proxy(target):
        s = socket.socket(socket.AF_UNIX)
        s.settimeout(15)
        try:
            s.connect("/opt/proxy/sock")
            s.sendall(f"CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n\r\n".encode())
            return s.recv(64).split(b"\r\n")[0].decode()
        except OSError as e:
            return type(e).__name__
        finally:
            s.close()
    r = connect_via_proxy("example.com:443")
    res["network"]["proxy, a host not allowed"] = r
    if " 200 " in r + " ":
        res["ok"] = False
    # Information only: whether the API is reachable at all from here.
    res["network"]["proxy, api.anthropic.com:443 (info)"] = connect_via_proxy("api.anthropic.com:443")
print(json.dumps(res))
"""


def mount_of(path):
    """(device "major:minor", path relative to its filesystem's root) of `path`, from the
    host's mount table: the longest mount point that contains it."""
    st = os.stat(path)
    dev = f"{os.major(st.st_dev)}:{os.minor(st.st_dev)}"
    best = ("/", "/")
    with open("/proc/self/mountinfo") as f:
        for line in f:
            fl = line.split()
            if fl[2] != dev:
                continue
            point, root = fl[4], fl[3]
            if (path == point or path.startswith(point.rstrip("/") + "/")) and len(point) >= len(best[0]):
                best = (point, root)
    point, root = best
    rest = path[len(point):].lstrip("/")
    rel = os.path.join(root, rest) if rest else root
    return dev, rel.rstrip("/") or "/"


def check(attempt, claude=False, quiet=False, leaks=(), share_net=False):
    """Run the probe in the agent view; write check.json; True if isolated. In agent mode
    (`claude`) the proxy must be running."""
    attempt = os.path.abspath(attempt)
    targets = []
    # Mounts the sandbox makes on purpose: they may sit on the same filesystem as a protected
    # path (the home directory holds the toolchains and the attempt itself) but are not inside
    # a protected checkout, so they are allowed.
    granted = [os.path.join(attempt, "work"), tools_dir(attempt), replies_dir(attempt), node_dir(), rust_dir()]
    if claude:
        granted += [claude_bin(), proxy_dir(attempt)]
    for g in granted:
        g = os.path.realpath(g)
        for q in protected():
            if q != HOME and (g == q or g.startswith(q + "/")):
                die(f"{g} is inside the protected path {q}; put attempts and tools elsewhere")
    for p in protected():
        if not os.path.exists(p):
            continue
        dev, rel = mount_of(p)
        allowed = []
        for g in granted:
            gdev, grel = mount_of(os.path.realpath(g))
            if gdev == dev:
                allowed.append(grel)
        targets.append({"path": p, "dev": dev, "rel": rel, "allowed": allowed})
    # Host-side listeners the sandbox must not reach: a TCP port on loopback and an abstract
    # Unix socket (abstract sockets belong to the network namespace).
    tcp = socket.socket()
    tcp.bind(("127.0.0.1", 0))
    tcp.listen(1)
    abstract = f"onuri-check-{os.getpid()}-{time.time_ns()}"
    uds = socket.socket(socket.AF_UNIX)
    uds.bind("\0" + abstract)
    uds.listen(1)
    cfg = {"targets": targets, "host_port": tcp.getsockname()[1], "abstract": abstract, "proxy": claude}
    try:
        cmd = agent_view(attempt, claude=claude, leaks=leaks, share_net=share_net)
        cmd += ["/usr/bin/python3", "-I", "-c", PROBE, json.dumps(cfg)]
        out = subprocess.run(cmd, capture_output=True, text=True, env=host_env())
    finally:
        tcp.close()
        uds.close()
    try:
        res = json.loads(out.stdout)
    except ValueError:
        res = {"ok": False, "error": out.stderr.strip() or out.stdout.strip()}
    bw = subprocess.run(["bwrap", "--version"], capture_output=True, text=True).stdout.strip()
    res["mechanism"] = (f"{bw}: --unshare-all (user, mount, pid, ipc, uts, cgroup, net namespaces), "
                        "only /usr, /etc, toolchains and the attempt mounted"
                        + ("; egress only through the allowlisting proxy" if claude else "; no network"))
    res["checked_at"] = time.strftime("%Y-%m-%dT%H:%M:%S%z")
    with open(os.path.join(attempt, "check.json"), "w") as f:
        json.dump(res, f, indent=1)
    if not quiet:
        print(json.dumps({k: res.get(k) for k in ("ok", "mechanism", "direct", "exposing_mounts", "network", "error")}, indent=1))
    return res["ok"]


# ---------------------------------------------------------------- attempts and grading

GRADE_CLIENT = r'''#!/usr/bin/python3 -I
"""grade: run the grader on the visible cases of this task (ADR-0010 decision 5).

Grades /work/solution as it is now and prints one JSON line. Each call uses one fix round."""
import json, os, sys, time, uuid
d = "/work/.grade"
os.makedirs(d, exist_ok=True)
rid = uuid.uuid4().hex
open(os.path.join(d, rid + ".req"), "w").close()
reply = os.path.join("/opt/replies", rid)
for _ in range(72000):
    if os.path.exists(reply):
        text = open(reply).read()
        print(text.strip())
        sys.exit(0 if '"ok": true' in text else 1)
    time.sleep(0.05)
print(json.dumps({"error": "the grader did not answer"}))
sys.exit(1)
'''


def meta(attempt):
    with open(os.path.join(attempt, "meta.json")) as f:
        return json.load(f)


def new(args):
    attempt = os.path.abspath(args.attempt)
    if os.path.exists(attempt):
        die(f"{attempt} exists")
    grader = os.path.realpath(args.grader)
    if not os.access(grader, os.X_OK):
        die(f"{grader} is not an executable grader")
    if args.lang not in EXT:
        die(f"language must be one of {', '.join(EXT)}")
    for d in ("work/solution", "work/.grade", "tools", "replies"):
        os.makedirs(os.path.join(attempt, d))
    with open(os.path.join(tools_dir(attempt), "grade"), "w") as f:
        f.write(GRADE_CLIENT)
    os.chmod(os.path.join(tools_dir(attempt), "grade"), 0o755)
    for t in args.tool or []:
        # Public tools the agent may run, such as the Onuri checker `oir`; never a grader.
        dst = os.path.join(tools_dir(attempt), os.path.basename(t))
        shutil.copyfile(t, dst)
        os.chmod(dst, 0o755)
    if args.prompt:
        shutil.copyfile(args.prompt, os.path.join(attempt, "work", "TASK.md"))
    if args.files:
        copy_tree(args.files, os.path.join(attempt, "work", "solution"))
    m = {"task": args.task, "lang": args.lang, "grader": grader, "rounds": args.rounds}
    if getattr(args, "draft", None):
        if args.lang != "python":
            die("a draft runs in Python only (ADR-0056 amendment 4 item 1)")
        try:
            m["draft"] = draft_new(attempt, args.draft)
        except ValueError as e:
            die(f"draft {args.draft}: {e}")
    with open(os.path.join(attempt, "meta.json"), "w") as f:
        json.dump(m, f, indent=1)
    print(attempt)


def open_dir(path, dir_fd=None):
    """A directory descriptor; fails if `path` (its last component) is a symbolic link."""
    return os.open(path, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW | os.O_CLOEXEC, dir_fd=dir_fd)


def open_work(attempt, name):
    """A descriptor of `work/<name>`. `work` itself is the sandbox's mount point, which the
    sandbox cannot replace; `name` may be anything the sandbox made, so it is not followed."""
    wfd = open_dir(os.path.join(attempt, "work"))
    try:
        return open_dir(name, dir_fd=wfd)
    finally:
        os.close(wfd)


def read_task(attempt):
    """`work/TASK.md`, read without following a link (an earlier `exec` could have replaced it)."""
    wfd = open_dir(os.path.join(attempt, "work"))
    try:
        fd = os.open("TASK.md", os.O_RDONLY | os.O_NOFOLLOW | os.O_CLOEXEC | os.O_NONBLOCK, dir_fd=wfd)
    finally:
        os.close(wfd)
    with os.fdopen(fd) as f:
        if not stat.S_ISREG(os.fstat(f.fileno()).st_mode):
            die("work/TASK.md is not a regular file")
        return f.read(1 << 20)


def copy_tree(src, dst, budget=None, depth=0):
    """Copy regular files and directories only, never following a link: a symbolic link, a
    device or a FIFO fails the copy, because a link made inside the sandbox could name a path
    outside it. `src` is a path or a directory descriptor (closed here). Stops with ValueError
    past MAX_FILES entries (files and directories), MAX_BYTES bytes or MAX_DEPTH levels."""
    budget = budget if budget is not None else [MAX_FILES, MAX_BYTES]
    sfd = src if isinstance(src, int) else open_dir(src)
    try:
        if depth > MAX_DEPTH:
            raise ValueError(f"the program's directories nest more than {MAX_DEPTH} deep")
        os.makedirs(dst, exist_ok=True)
        for name in sorted(os.listdir(sfd)):
            st = os.stat(name, dir_fd=sfd, follow_symlinks=False)
            d = os.path.join(dst, name)
            if stat.S_ISDIR(st.st_mode):
                budget[0] -= 1
                if budget[0] < 0:
                    raise ValueError(f"the program has more than {MAX_FILES} files and directories")
                copy_tree(open_dir(name, dir_fd=sfd), d, budget, depth + 1)
                continue
            if not stat.S_ISREG(st.st_mode):
                raise ValueError(f"{name}: only regular files and directories are graded")
            fd = os.open(name, os.O_RDONLY | os.O_NOFOLLOW | os.O_CLOEXEC | os.O_NONBLOCK, dir_fd=sfd)
            try:
                if not stat.S_ISREG(os.fstat(fd).st_mode):
                    raise ValueError(f"{name}: only regular files and directories are graded")
                budget[0] -= 1
                data = b""
                while len(data) <= budget[1]:
                    chunk = os.read(fd, 1 << 20)
                    if not chunk:
                        break
                    data += chunk
                budget[1] -= len(data)
                if budget[0] < 0 or budget[1] < 0:
                    raise ValueError(f"the program has more than {MAX_FILES} files and directories or {MAX_BYTES} bytes")
            finally:
                os.close(fd)
            out = os.open(d, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW | os.O_CLOEXEC, 0o644)
            with os.fdopen(out, "wb") as fo:
                fo.write(data)
    finally:
        os.close(sfd)


def run_grader(attempt, sub, visible_only):
    m = meta(attempt)
    if m.get("draft"):
        # The gate mode (ADR-0056 amendment 4 item 1): a draft with no registered task.
        return draft_grade(attempt, sub, visible_only)
    return run_grader_as(m["grader"], m["task"], m["lang"], sub, visible_only)


def run_grader_as(grader, task, lang, sub, visible_only, extra=(), timeout=GRADER_TIMEOUT):
    """Run `grader grade TASK LANG /sub` in the grading view under the grade's host nets
    (`grading_command`); `extra` are more bwrap arguments (only `preflight` uses them).
    (stdout, stderr, exit status). `LAST_SCOPE` then holds the scope's report and the 1-minute
    load before the run (ADR-0054 decision 3).

    An OOM kill in the scope (`memory.events`) makes the result the attempt's failure of kind
    `memory_limit`, whichever process the kernel chose, the grader included: the stated limits,
    the sized file systems and the grader fit under the scope's 7 GiB, so only a program that
    escapes its stated limits can make the scope kill (ADR-0054 decision 2, net 2)."""
    args = ["/opt/grader/grader", "grade", task, lang, "/sub"] + (["--visible-only"] if visible_only else [])
    return run_in_grading_view(grader, sub, args, visible_only, extra, timeout=timeout)


def run_in_grading_view(grader, sub, args, visible_only, extra=(), binds=(), timeout=GRADER_TIMEOUT):
    """Run `args` in the grading view of `grader` and `sub` under the grade's host nets, as
    `run_grader_as` describes. (stdout, stderr, exit status)."""
    load = os.getloadavg()[0]
    workdir = tempfile.mkdtemp(prefix="onuri-grade-", dir=short_tmp())
    try:
        cmd = grading_command(grader, sub, args, workdir, extra, binds)
        try:
            p = subprocess.run(cmd, capture_output=True, text=True, timeout=timeout, env=host_env(),
                               errors="replace")
        finally:
            rep = scope_report(workdir)
    finally:
        shutil.rmtree(workdir, ignore_errors=True)
    LAST_SCOPE.clear()
    LAST_SCOPE.update(scope=rep, load_before=load)
    return with_oom(rep, p.stdout.strip(), p.stderr.strip(), p.returncode, visible_only)


def with_oom(rep, out, err, code, visible_only):
    """The grader run's (stdout, stderr, exit status), or, if the scope's `memory.events` shows an
    OOM kill, a failed grade of kind `memory_limit` in their place, whoever was killed."""
    n = oom_kills(rep)
    if not n:
        return out, err, code
    if not own_oom(rep):
        # Killed by the host's global OOM killer: a fault of the host, never the attempt's.
        return "", f"a process of the grade was killed by the host's OOM killer, not the grade's own limit (memory.events {rep.get('memory_events')})", 137
    line = {"compiled": True, "ok": False, "oom_kill": n,
            "error": f"memory limit: the grade's cgroup ({SCOPE_MEMORY >> 30} GiB) killed a process (oom_kill {n})"}
    if visible_only:
        line = {"cases": "visible", **line}
    detail = json.dumps({"detail": line["error"], "failure": "memory_limit", "grader_exit": code,
                         "grader_stderr": err[-300:]})
    return json.dumps(line), detail, 1


def harness_failure(grade):
    """Why `grade` (a parsed stdout line, or what `graded` made of a failed run) says nothing
    about the program, or None: the grader passed its own deadline, met a fault of its own
    (`harness_error`), or was killed or failed to run."""
    if grade.get("harness_failure"):
        return grade["harness_failure"]
    if grade.get("grade_timed_out") is True:
        return f"the grade passed the grader's deadline: {grade.get('error')}"
    if grade.get("harness_error") is True:
        return f"the grader met a fault of its own: {grade.get('error')}"
    if grade.get("held") is True:
        return f"{HELD}{grade.get('error')}"
    return None


# The start of the `harness_failure` of a held grade (ADR-0056 decision 6): a contract checker
# faulted on a case. Neither a pass nor a failure; not run again: `recheck` checks the saved
# outputs under the fixed checker.
HELD = "held: a contract checker faulted; recheck the saved outputs under the fixed checker: "


def save_outputs(detail, path, attempt):
    """Move a contract grade's saved outputs (its stderr line's `outputs`, ADR-0056 decision 6)
    out of `detail` into the file `path` (written only by this script, outside the agent's view),
    and name the file in `detail` (`outputs_file`, relative to the attempt). Byte-match grades
    have none: nothing changes."""
    if not isinstance(detail, dict) or not isinstance(detail.get("outputs"), str):
        return detail
    text = detail.pop("outputs")
    tmp = path + ".tmp"
    with open(tmp, "w") as f:
        f.write(text)
    os.replace(tmp, path)
    detail["outputs_file"] = os.path.relpath(path, attempt)
    return detail


# What kind of failure a failed grade is (ADR-0053: timeouts and memory-limit failures are
# recorded by language). Only the first failing case's error is in the grader's lines.
FAILURE_KINDS = ("timed_out", "wall_net", "memory_limit", "wrong_output", "compile_error", "crashed", "other")
_CASE = re.compile(r"case \d+: ")
_MEMORY = ("memory limit", "MemoryError", "heap out of memory", "memory allocation of", "Allocation failed")


def failure_kind(grade, detail=None):
    """The kind of a failed grade (`FAILURE_KINDS`), from its stdout line `grade` and its
    stderr line `detail` (both parsed), or None if it passed or is no grade (a harness failure).
    The stderr line names the first failing case's error; for a hidden case the stdout line
    says only "runtime error" or "wrong result"."""
    if not isinstance(grade, dict) or grade.get("ok") is not False or harness_failure(grade):
        return None
    if grade.get("grade_mismatch") or str(grade.get("error") or "").startswith("not graded"):
        return "other"
    if grade.get("oom_kill"):
        return "memory_limit"
    # The grader's own kind (ADR-0054 decision 3: `"failure"` in its stderr line), when it gives
    # one; else read from the first failing case's error.
    named = detail.get("failure") if isinstance(detail, dict) else None
    if named in FAILURE_KINDS:
        return named
    if isinstance(detail, dict) and detail.get("wall_net") is True:
        return "wall_net"
    if grade.get("compiled") is False:
        return "compile_error"
    d = detail.get("detail") if isinstance(detail, dict) else None
    text = d if isinstance(d, str) and d else str(grade.get("error") or "")
    if (text.startswith("timed out") or text.startswith("not run: an earlier case timed out")
            or '"msg": "timed out' in text):
        return "timed_out"
    if text.startswith("crashed (for example"):
        # A native child or an Onuri case child that died: the stack or its address-space limit.
        return "crashed"
    if any(m in text for m in _MEMORY):
        return "memory_limit"
    if _CASE.match(text) or text.endswith("(wrong result)"):
        return "wrong_output"
    return "crashed"


def classify(out, err, code):
    """The grade a grader run gave, or why it is no grade (ADR-0042 decision 12): a run is a
    grade only if the grader exited with 0 (every case passed) or 1 (a case failed or no
    compile) and its first stdout line is a JSON object with boolean `compiled` and `ok`.
    Anything else (exit 2: no isolation, usage, unreadable submission; 3: past the deadline or
    a fault of the grader; a crash, a kill, or a line that does not parse) is a failure of the
    harness. Returns (grade, why-or-None)."""
    g = parse_grade(out)
    line = (isinstance(g, dict) and isinstance(g.get("compiled"), bool)
            and isinstance(g.get("ok"), bool))
    if line and code in (0, 1):
        # The grader prints exactly one line, and exits with 0 only when every case passed.
        # Anything else was written by the submission (a native program that reached the
        # grader's stdout) or is a grader bug: the program's failure, never a pass and never
        # a harness failure, which a submission could otherwise choose (review round 2 of
        # PR #216). `bench-hidden` exits 0 on a failed grade too, which stays a failure.
        if "\n" in out or (g["ok"] and code != 0):
            # Nor can such a line name a fault of the harness or hold the grade: those keys
            # are dropped (a forged `held` would otherwise make the attempt no result).
            g = {k: v for k, v in g.items() if k not in ("grade_timed_out", "harness_error", "held")}
            g = dict(g, ok=False, grade_mismatch=f"stdout is not one grade line agreeing with exit status {code}")
            return g, None
        if g.get("held") is True:
            # The grader holds a grade only with exit status 3: a single line that claims it
            # with another status is no grade (security review of #267). No result, not held.
            why = f"the grader's line claims a held grade with exit status {code}"
            return {"ok": None, "harness_failure": why}, why
        return g, harness_failure(g)
    if line and code == 3 and harness_failure(g):
        # Past the deadline or a fault of the grader: the line says which.
        return g, harness_failure(g)
    why = f"the grader gave no grade (exit status {code}): {err[:500]}"
    return {"ok": None, "harness_failure": why}, why


def unreadable(sub, lang):
    """Why the grader cannot read the program `sub` (a snapshot `copy_tree` made: regular files
    and directories only) in `lang`, as `pilot::load_submission` refuses it, or None."""
    ext = "." + EXT.get(lang, "")
    found = False
    for d, _, files in os.walk(sub):
        for name in files:
            # As Rust's `Path::extension()`: a file named exactly `.py` has none.
            if os.path.splitext(name)[1] != ext:
                continue
            found = True
            # An OSError here is the host's (the runner made the copy): the caller's to report.
            with open(os.path.join(d, name), "rb") as f:
                data = f.read()
            try:
                data.decode("utf-8")
            except UnicodeDecodeError:
                return f"{os.path.relpath(os.path.join(d, name), sub)} is not UTF-8"
    return None if found else f"no `{ext}` files in solution/"


def graded(attempt, sub):
    """Grade `sub` on every case: the parsed stdout and stderr lines. A grader that is killed
    at GRADER_TIMEOUT or cannot run gives `{"harness_failure": ...}` instead of raising, so
    `final` always writes final.json. A program the grader cannot read (no source file of its
    language, or one that is not UTF-8: `pilot grade` exits with 2 on it, as on a fault of the
    harness) is the program's failure, never a harness failure: it is not graded."""
    try:
        why = unreadable(sub, meta(attempt)["lang"])
    except OSError as e:
        why = f"the copy of the program cannot be read: {type(e).__name__}: {e}"[:500]
        return {"ok": None, "harness_failure": why}, {"harness_failure": why}
    if why:
        g = {"compiled": False, "ok": False, "error": f"not graded: {why}"}
        return g, {"detail": g["error"]}
    LAST_SCOPE.clear()
    try:
        out, err, code = run_grader(attempt, sub, False)
    except subprocess.TimeoutExpired:
        why = f"the grader was killed after {GRADER_TIMEOUT} s"
        return {"ok": None, "harness_failure": why}, {"harness_failure": why}
    except Exception as e:  # noqa: BLE001 - a grader that cannot run is the harness's failure
        why = f"the grader failed: {type(e).__name__}: {e}"[:500]
        return {"ok": None, "harness_failure": why}, {"harness_failure": why}
    g, why = classify(out, err, code)
    detail = parse_detail(err) if not g.get("harness_failure") else {"harness_failure": why, "stderr": err[:500]}
    if not isinstance(detail, dict):
        detail = {"raw": detail}
    if code in (0, 1, 3) and not g.get("grade_mismatch"):
        # A contract grade's outputs, next to the program it graded (ADR-0056 decision 6).
        detail = save_outputs(detail, os.path.join(os.path.dirname(sub), "outputs.txt"), attempt)
    # The 1-minute load before the grade, and the scope's counters (ADR-0054 decisions 2 and 3).
    detail["load_before"] = LAST_SCOPE.get("load_before")
    detail["scope"] = LAST_SCOPE.get("scope")
    return g, detail


def grade_round(attempt, lock=threading.Lock()):
    """One fix round: snapshot, grade the visible cases, keep everything, return stdout."""
    with lock:
        m = meta(attempt)
        rdir = os.path.join(attempt, "rounds")
        os.makedirs(rdir, exist_ok=True)
        n = len([x for x in os.listdir(rdir) if x.isdigit()]) + 1
        if n > m.get("rounds", ROUNDS):
            return json.dumps({"error": f"no rounds left: the grader runs at most {m.get('rounds', ROUNDS)} times"})
        snap = os.path.join(rdir, str(n))
        try:
            copy_tree(open_work(attempt, "solution"), os.path.join(snap, "sub"))
        except Exception as e:  # noqa: BLE001 - anything the sandbox causes, RecursionError too
            # No round is used and none is recorded, whoever caused it (`agents_doing`): it is
            # neither a harness round nor a grade.
            shutil.rmtree(snap, ignore_errors=True)
            who = "" if agents_doing(e) else " (a fault of the host)"
            return json.dumps({"error": f"not graded (no round used){who}: {type(e).__name__}: {e}"[:500]})
        # A program the grader cannot read is graded as `final` grades it (the program's
        # failure, `graded`), so such a round is not one the harness could not grade.
        try:
            why = unreadable(os.path.join(snap, "sub"), m["lang"])
            if why:
                out = json.dumps({"cases": "visible", "compiled": False, "ok": False, "passed": 0,
                                  "total": 0, "error": f"not graded: {why}"})
                err, code = "", 1
            else:
                LAST_SCOPE.clear()
                out, err, code = run_grader(attempt, os.path.join(snap, "sub"), True)
        except Exception as e:  # noqa: BLE001 - a grader timeout uses the round
            out, err, code = json.dumps({"error": f"the grader failed: {type(e).__name__}"}), str(e), None
        # A contract grade's outputs of the visible cases (ADR-0056 decision 6), kept apart.
        d = parse_detail(err) if code in (0, 1, 3) else None
        if isinstance(d, dict) and isinstance(d.get("outputs"), str):
            save_outputs(d, os.path.join(snap, "outputs.visible.txt"), attempt)
            # Kept once, in that file: the round's stderr gets the record without them
            # (security review of #267, V1).
            err = without_outputs(err, d)
        # The exit status is kept, so `final` can tell a round the harness could not grade.
        for name, text in (("stdout", out), ("stderr", err), ("code", str(code)),
                           ("time", time.strftime("%Y-%m-%dT%H:%M:%S%z")),
                           ("load", str(LAST_SCOPE.get("load_before")))):
            with open(os.path.join(snap, name), "w") as f:
                f.write(text + "\n")
        return out or json.dumps({"error": "the grader printed nothing"})


def write_reply(attempt, rid, text):
    """Write a reply into `replies/`, which only this script writes; the sandbox sees it
    read-only. The reply appears whole (written to a temporary name, then renamed)."""
    rfd = open_dir(replies_dir(attempt))
    try:
        tmp = f".{rid}.tmp"
        try:
            os.unlink(tmp, dir_fd=rfd)
        except FileNotFoundError:
            pass
        fd = os.open(tmp, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW | os.O_CLOEXEC, 0o644, dir_fd=rfd)
        with os.fdopen(fd, "w") as f:
            f.write(text + "\n")
        os.rename(tmp, rid, src_dir_fd=rfd, dst_dir_fd=rfd)
    finally:
        os.close(rfd)


def serve_once(attempt, seen, notes):
    """Answer the pending `grade` requests. The queue `work/.grade` must be a real directory;
    only names are read from it, and each request is removed with `unlinkat` (which never
    follows a link)."""
    try:
        qfd = open_work(attempt, ".grade")
    except OSError as e:
        notes.add(f"request queue unusable ({type(e).__name__}): not followed")
        return
    try:
        names = sorted(os.listdir(qfd))
        for name in names:
            if not REQUEST.fullmatch(name):
                continue
            rid = name[:-4]
            try:
                os.unlink(name, dir_fd=qfd)
            except OSError:
                continue
            if rid in seen:
                continue
            seen.add(rid)
            try:
                reply = grade_round(attempt)
            except Exception as e:  # noqa: BLE001
                reply = json.dumps({"error": f"not graded: {type(e).__name__}"})
                notes.add(f"round failed: {type(e).__name__}: {e}"[:300])
            try:
                write_reply(attempt, rid, reply)
            except Exception as e:  # noqa: BLE001
                notes.add(f"reply not written: {type(e).__name__}: {e}"[:300])
    finally:
        os.close(qfd)


def serve(attempt, stop, notes):
    """Answer `grade` requests from the agent view until `stop` is set."""
    seen = set()
    while not stop.is_set():
        try:
            serve_once(attempt, seen, notes)
        except Exception as e:  # noqa: BLE001 - keep serving whatever one pass met
            notes.add(f"serving: {type(e).__name__}: {e}"[:300])
        stop.wait(0.1)


def with_server(attempt, fn):
    stop = threading.Event()
    notes = set()
    t = threading.Thread(target=serve, args=(attempt, stop, notes), daemon=True)
    t.start()
    try:
        return fn()
    finally:
        stop.set()
        t.join()
        for n in sorted(notes):
            sys.stderr.write(f"sandbox: {n}\n")


def exec_cmd(args):
    attempt = os.path.abspath(args.attempt)
    if not check(attempt, quiet=True):
        die(f"isolation check failed; see {attempt}/check.json")
    cmd = agent_view(attempt) + args.command
    return with_server(attempt, lambda: subprocess.run(cmd, env=host_env()).returncode)


AGENT_NOTE = """You work inside a sandbox. Your working directory is /work. The task is in \
/work/TASK.md; write your program under /work/solution/. You can run the compiler or \
interpreter of your language (python3, node, rustc, or the Onuri checker named in the task). \
The command `grade` grades /work/solution on the task's visible cases and prints the result; \
you may run it at most {rounds} times. When you are done, reply with one line: done."""


def oauth_token(path):
    # Only a token made for the run: never the login in ~/.claude, whose refresh token a
    # nested session could rotate and which belongs to the user.
    if path:
        with open(path) as f:
            tok = f.read().strip()
    else:
        tok = os.environ.get("CLAUDE_CODE_OAUTH_TOKEN", "").strip()
    if not tok:
        die("agent mode needs a token made with `claude setup-token`, in CLAUDE_CODE_OAUTH_TOKEN or --token-file")
    return tok


# The runner's own exceptions in `agent` (not Claude Code's exit status): `guard.py` records any
# status other than 0 and 1 as a runner error.
RUNNER_FAULT = 3
# Bounds on the runner's record of Claude Code's output (review round 4 of PR #224, N2): one line
# kept up to LINE_MAX bytes (the rest is drained, `long_lines`), the stream file up to
# STREAM_MAX bytes and agent.stderr up to STDERR_MAX (then `truncated`; reading goes on).
LINE_MAX = 4 << 20
STREAM_MAX = 64 << 20
STDERR_MAX = 16 << 20


def agent(args):
    """`sandbox.py agent`: agent.json is always written. A fault of the runner itself (an
    exception here, the isolation check failing) is recorded in it as `runner_exception` and
    exits with RUNNER_FAULT (2 for a failed check), never with Claude Code's 0 or 1."""
    attempt = os.path.abspath(args.attempt)
    partial = {"stream": new_stream_state()}
    try:
        return run_agent(args, attempt, partial)
    except BaseException as e:  # noqa: BLE001 - recorded, then the runner's own status
        if isinstance(e, KeyboardInterrupt):
            raise
        code = e.code if isinstance(e, SystemExit) and isinstance(e.code, int) else RUNNER_FAULT
        res = {"runner_exception": f"{type(e).__name__}: {e}"[:2000],
               "host_stream": {k: v for k, v in partial["stream"].items() if k != "result"},
               "exit": code, "model_flag": getattr(args, "model", None)}
        tok = partial.get("token")
        text = json.dumps(res)
        if tok:
            text = text.replace(json.dumps(tok)[1:-1], "<token>")
        with open(os.path.join(attempt, "agent.json"), "w") as f:
            f.write(text)
        sys.stderr.write(f"sandbox: the runner failed: {res['runner_exception'][:300]}\n")
        return code if code not in (0, 1) else RUNNER_FAULT


def run_agent(args, attempt, partial):
    tok = oauth_token(args.token_file)
    partial["token"] = tok
    proxy = Proxy(attempt)
    try:
        if not check(attempt, claude=True, quiet=True):
            die(f"isolation check failed; see {attempt}/check.json")
        m = meta(attempt)
        task = read_task(attempt)
        note = AGENT_NOTE.format(rounds=m.get("rounds", ROUNDS))
        tools = "Bash,Read,Write,Edit,Glob,Grep"
        # The token goes in through a pipe: never in a command line.
        rfd, wfd = os.pipe()
        os.write(wfd, tok.encode())
        os.close(wfd)
        cmd = agent_view(attempt, claude=True) + [
            "--perms", "0400", "--ro-bind-data", str(rfd), "/opt/secret/token",
            "--setenv", "DISABLE_AUTOUPDATER", "1",
            "--setenv", "DISABLE_TELEMETRY", "1",
            "--setenv", "DISABLE_ERROR_REPORTING", "1",
            "--setenv", "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1",
            "--setenv", "ENABLE_CLAUDEAI_MCP_SERVERS", "false",
            "/usr/bin/python3", "-I", "-c", LAUNCHER,
            "-p", "--model", args.model, "--output-format", "stream-json", "--verbose",
            "--tools", tools, "--allowedTools", tools, "--permission-mode", "bypassPermissions",
            "--strict-mcp-config", "--no-session-persistence", "--disable-slash-commands",
            "--max-turns", str(args.max_turns), "--append-system-prompt", note,
        ]
        cmd = scoped(cmd, os.path.join(attempt, AGENT_SCOPE_FILE), AGENT_MEMORY, AGENT_TASKS)
        start = time.time()
        try:
            p = with_server(attempt, lambda: run_streamed(attempt, cmd, task, rfd, tok, partial["stream"]))
        finally:
            partial["agent_scope"] = scope_report(attempt, AGENT_SCOPE_FILE)
    finally:
        proxy.close()
    stream = p["stream"]
    res = dict(stream["result"]) if stream["result"] else {"raw_stdout": p["tail"][-4000:]}
    res["wall_s"] = round(time.time() - start, 1)
    res["exit"] = p["code"]
    res["stderr_tail"] = p["stderr"][-4000:]
    res["model_flag"] = args.model
    # What the runner saw on Claude Code's stdout as it arrived (`agent.stream.jsonl`), outside
    # the agent's view: a later kill cannot remove it (review round 3, R3-B1).
    res["host_stream"] = {k: v for k, v in stream.items() if k != "result"}
    res["agent_scope"] = partial.get("agent_scope")
    # The agent can read its token, so it may have printed it anywhere in its result.
    res = json.loads(json.dumps(res).replace(json.dumps(tok)[1:-1], "<token>"))
    with open(os.path.join(attempt, "agent.json"), "w") as f:
        json.dump(res, f, indent=1)
    print(json.dumps({k: res.get(k) for k in ("exit", "wall_s", "num_turns", "total_cost_usd", "usage", "result")}, indent=1))
    return 0 if p["code"] == 0 else 1


STREAM_FILE = "agent.stream.jsonl"


def stream_event(state, line):
    """Fold one line of Claude Code's stream-json output into `state` (`new_stream_state`):
    events, whether the model acted (an assistant `tool_use` or a `tool_result`: no command of
    the agent runs before its `tool_use` event is written), the API error statuses of
    `api_retry` events, and the last `result` event. A line the agent writes into the same
    stdout can add events, never remove one the runner already recorded."""
    try:
        ev = json.loads(line)
    except ValueError:
        state["unparsed_lines"] += 1
        return
    if not isinstance(ev, dict):
        state["unparsed_lines"] += 1
        return
    state["events"] += 1
    t = ev.get("type")
    content = (ev.get("message") or {}).get("content") if isinstance(ev.get("message"), dict) else None
    blocks = content if isinstance(content, list) else []
    kinds = {b.get("type") for b in blocks if isinstance(b, dict)}
    if (t == "assistant" and "tool_use" in kinds) or (t == "user" and "tool_result" in kinds):
        if not state["acted"]:
            state["acted"] = True
            state["first_action_event"] = state["events"]
    if t == "system" and ev.get("subtype") == "api_retry" and ev.get("error_status") is not None:
        state["api_retry_statuses"].append(ev.get("error_status"))
    if t == "result":
        state["result"] = ev
        state["results"] += 1


def new_stream_state():
    return {"events": 0, "unparsed_lines": 0, "acted": False, "first_action_event": None,
            "api_retry_statuses": [], "results": 0, "result": None, "long_lines": 0,
            "truncated": False, "stderr_truncated": False}


def read_lines(pipe, limit=LINE_MAX):
    """Lines of a binary pipe, each decoded with invalid UTF-8 replaced and cut at `limit` bytes
    (the rest of a longer line is read and dropped): (text, was it cut)."""
    while True:
        chunk = pipe.readline(limit)
        if not chunk:
            return
        cut = not chunk.endswith(b"\n") and len(chunk) >= limit
        if cut:
            while True:
                more = pipe.readline(limit)
                if not more or more.endswith(b"\n"):
                    break
        text = chunk.decode("utf-8", errors="replace")
        yield (text if text.endswith("\n") else text + "\n"), cut


def redactor(tok):
    secret = json.dumps(tok)[1:-1]
    return lambda line: line.replace(tok, "<token>").replace(secret, "<token>")


def run_streamed(attempt, cmd, task, rfd, tok, state=None):
    """Run the agent's bwrap command `cmd` with `task` on stdin and append every stdout line, as
    it arrives and with the token redacted, to `<attempt>/agent.stream.jsonl` (host side: not in
    the agent's view); stderr likewise, line by line, to `<attempt>/agent.stderr`. Invalid UTF-8
    is replaced, lines and files are bounded (LINE_MAX, STREAM_MAX, STDERR_MAX: `long_lines`,
    `truncated`, `stderr_truncated`). Returns {"code", "stream", "stderr", "tail"}."""
    state = state if state is not None else new_stream_state()
    redact = redactor(tok)
    tail, err_tail = "", [""]
    with open(os.path.join(attempt, "agent.stderr"), "w") as err, \
            open(os.path.join(attempt, STREAM_FILE), "a") as out:
        try:
            proc = subprocess.Popen(cmd, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                                    pass_fds=(rfd,), env=host_env())
        finally:
            os.close(rfd)

        def feed():
            try:
                proc.stdin.write(task.encode())
                proc.stdin.close()
            except OSError:
                pass

        def drain_stderr():
            written = 0
            for line, _ in read_lines(proc.stderr):
                line = redact(line)
                # Only the last 8,000 characters stay in memory (security review of #230, O3).
                err_tail[0] = (err_tail[0] + line)[-8000:]
                if written + len(line) > STDERR_MAX:
                    state["stderr_truncated"] = True
                    continue
                err.write(line)
                err.flush()
                written += len(line)

        threading.Thread(target=feed, daemon=True).start()
        t_err = threading.Thread(target=drain_stderr, daemon=True)
        t_err.start()
        written = 0
        for line, cut in read_lines(proc.stdout):
            line = redact(line)
            state["long_lines"] += cut
            tail = (tail + line)[-8000:]
            stream_event(state, line)
            if written + len(line) > STREAM_MAX:
                state["truncated"] = True
                continue
            out.write(line)
            out.flush()
            written += len(line)
        code = proc.wait()
        t_err.join(30)
    return {"code": code, "stream": state, "stderr": err_tail[0], "tail": tail}


def parse_grade(out):
    try:
        return json.loads(out.splitlines()[0]) if out else {}
    except (ValueError, IndexError):
        return {"raw": out}


def without_outputs(err, record=None):
    """The grader's stderr `err` with the `outputs` of its JSON record lines removed: each such
    line replaced by `record` (the record as `save_outputs` left it) if given."""
    lines = []
    for line in err.splitlines():
        try:
            d = json.loads(line)
        except ValueError:
            d = None
        if isinstance(d, dict) and "outputs" in d:
            d.pop("outputs")
            line = json.dumps(record if record is not None else d)
        lines.append(line)
    return "\n".join(lines)


def parse_detail(err):
    """The grader's stderr line: its last line that is a JSON object. The grader may print a note
    before it (a candidate task's), and only the grader writes its stderr (a native case's and an
    Onuri case child's stderr go to files or nowhere). As `parse_grade` when no line is one."""
    for line in reversed(err.splitlines()):
        try:
            d = json.loads(line)
        except ValueError:
            continue
        if isinstance(d, dict):
            return d
    return parse_grade(err)


# What a program left in `solution/` can cause when it is copied: a link (ELOOP), a path that
# is gone or not a directory (ENOENT, ENOTDIR, EISDIR), a file or directory it made unreadable
# (EACCES, EPERM: mode 000), a name too long (ENAMETOOLONG), a file that is not regular, past
# the limits or nested too deep (ValueError, RecursionError, ENXIO, EOVERFLOW). Anything else
# (no space, too many open files) is the host's.
AGENT_ERRNOS = (errno.ELOOP, errno.ENOENT, errno.ENOTDIR, errno.ENXIO, errno.EISDIR,
                errno.EACCES, errno.EPERM, errno.ENAMETOOLONG, errno.EOVERFLOW)


def agents_doing(e):
    """Whether copying `solution/` failed because of what the agent left there (`AGENT_ERRNOS`)."""
    if isinstance(e, (ValueError, RecursionError)):
        return True
    return isinstance(e, OSError) and e.errno in AGENT_ERRNOS


def final(args):
    return final_attempt(os.path.abspath(args.attempt))


def final_attempt(attempt):
    rdir = os.path.join(attempt, "rounds")
    # A round counts once it was graded (it has its stdout); a snapshot cut short does not.
    rounds = sorted(int(x) for x in os.listdir(rdir)
                    if x.isdigit() and os.path.isfile(os.path.join(rdir, x, "stdout"))) if os.path.isdir(rdir) else []
    fdir = os.path.join(attempt, "final")
    shutil.rmtree(fdir, ignore_errors=True)
    try:
        copy_tree(open_work(attempt, "solution"), os.path.join(fdir, "sub"))
    except Exception as e:  # noqa: BLE001 - sorted below
        shutil.rmtree(fdir, ignore_errors=True)
        if agents_doing(e):
            res = {"final": {"ok": False, "error": f"not graded: {type(e).__name__}: {e}"[:500]}}
        else:
            # A fault of the host (no space, too many open files): the harness's.
            why = f"the program could not be copied: {type(e).__name__}: {e}"[:500]
            res = {"final": {"ok": None, "harness_failure": why}, "final_detail": {"harness_failure": why}}
    else:
        res = dict(zip(("final", "final_detail"), graded(attempt, os.path.join(fdir, "sub"))))
    # First try: the program as the agent first submitted it to the grader, or the final one if
    # it never ran the grader.
    if rounds:
        res["first_try"], res["first_try_detail"] = graded(attempt, os.path.join(rdir, str(rounds[0]), "sub"))
    else:
        res["first_try"] = res["final"]
        if "final_detail" in res:
            res["first_try_detail"] = res["final_detail"]
    res["rounds_used"] = len(rounds)
    res["rounds_to_pass"] = 6
    # Rounds the harness could not grade (the grader killed, failed or past its deadline): the
    # agent saw an error that says nothing about its program.
    res["harness_rounds"] = []
    for n in rounds:
        with open(os.path.join(rdir, str(n), "stdout")) as f:
            out = f.read().strip()
        try:
            with open(os.path.join(rdir, str(n), "code")) as f:
                c = f.read().strip()
            code = int(c) if c.lstrip("-").isdigit() else None
        except FileNotFoundError:
            # A round graded before the exit status was kept: its line decides.
            g0 = parse_grade(out)
            code = 0 if isinstance(g0, dict) and g0.get("ok") is True else 1

        g, why = classify(out, "", code)
        if why:
            res["harness_rounds"].append(n)
        if g.get("ok") is True:
            res["rounds_to_pass"] = n
            break
    if res["rounds_to_pass"] == 6 and not rounds and res["final"].get("ok") is True:
        res["rounds_to_pass"] = 0
    # A grade the harness could not finish has `*_ok` null and is named in `harness_failure`:
    # a summary counts it apart, never as a failed attempt of the language (ADR-0042 decision 12).
    failures = []
    for key in ("final", "first_try"):
        why = harness_failure(res[key])
        res[f"{key}_ok"] = None if why else res[key].get("ok") is True
        if why:
            failures.append(f"{key}: {why}")
        res[f"{key}_failure_kind"] = failure_kind(res[key], res.get(f"{key}_detail"))
    res["harness_failure"] = "; ".join(failures) or None
    res["held"] = held_grades(res)
    with open(os.path.join(attempt, "final.json"), "w") as f:
        json.dump(res, f, indent=1)
    print(json.dumps({k: res[k] for k in ("final_ok", "first_try_ok", "rounds_used", "rounds_to_pass",
                                           "harness_failure")}))
    return 0


def held_grades(res):
    """The grades of final.json `res` that are held (ADR-0056 decision 6): `final`, `first_try`."""
    return [k for k in ("final", "first_try") if isinstance(res.get(k), dict) and res[k].get("held") is True]


def regrade_final(attempt):
    """Grade the final program (`final/sub`) again and make that grade the final one (ADR-0054
    decision 3: an attempt whose final grade ended in `wall_net` is graded again, with no model,
    when the machine is idle; the second grade is its result). The first final grade is kept in
    `final_before_regrade`."""
    attempt = os.path.abspath(attempt)
    with open(os.path.join(attempt, "final.json")) as f:
        res = json.load(f)
    sub = os.path.join(attempt, "final", "sub")
    if not os.path.isdir(sub):
        die("no final/sub to grade again")
    before = {k: res.get(k) for k in ("final", "final_detail", "final_ok", "final_failure_kind")}
    res["final"], res["final_detail"] = graded(attempt, sub)
    why = harness_failure(res["final"])
    res["final_ok"] = None if why else res["final"].get("ok") is True
    res["final_failure_kind"] = failure_kind(res["final"], res["final_detail"])
    res["final_before_regrade"] = before
    failures = [f for f in (res.get("harness_failure") or "").split("; ") if f and not f.startswith("final:")]
    if why:
        failures.insert(0, f"final: {why}")
    res["harness_failure"] = "; ".join(failures) or None
    res["held"] = held_grades(res)
    with open(os.path.join(attempt, "final.json"), "w") as f:
        json.dump(res, f, indent=1)
    print(json.dumps({k: res[k] for k in ("final_ok", "final_failure_kind", "harness_failure")}))
    return 0


def run_recheck_as(grader, task, outputs, version, timeout=GRADER_TIMEOUT):
    """Run `grader regrade TASK OUTPUTS --checker-version VERSION` in the grading view under the
    grade's host nets, as every grader run: the saved outputs' directory is `/sub`, read-only.
    No program runs. (stdout, stderr, exit status)."""
    args = ["/opt/grader/grader", "regrade", task, "/sub/" + os.path.basename(outputs),
            "--checker-version", version]
    workdir = tempfile.mkdtemp(prefix="onuri-grade-", dir=short_tmp())
    try:
        cmd = grading_command(grader, os.path.dirname(outputs), args, workdir)
        try:
            p = subprocess.run(cmd, capture_output=True, text=True, timeout=timeout, env=host_env(),
                               errors="replace")
        finally:
            scope_report(workdir)
    finally:
        shutil.rmtree(workdir, ignore_errors=True)
    return p.stdout.strip(), p.stderr.strip(), p.returncode


# The keys of a grade's stderr line that a recheck gives anew; the rest (steps, flags, the load
# and the scope) are the program's run's and stay.
RECHECKED_KEYS = ("passed", "total", "detail", "failure", "wall_net", "held_cases", "checker_version",
                  "outputs", "regraded", "harness_failure", "stderr", "raw")


def recheck_attempt(attempt, version, grader=None, run=None):
    """ADR-0056 decision 6 rules 1 and 3: check the saved outputs of the attempt's final and
    first-try grades again under checker `version` (the grader built at the fixed checker,
    `grader`; by default the attempt's own), and make those the grades. No program runs, so a
    native program's nondeterminism cannot re-roll it. Each earlier grade is kept in
    `<key>_before_recheck`, and `checker_version` names the version. A grade with no saved
    outputs (a contract grade that never ran its cases: no compile, or a harness failure before
    the cases) is left as it was, named in `recheck.skipped`."""
    attempt = os.path.abspath(attempt)
    run = run or run_recheck_as
    with open(os.path.join(attempt, "final.json")) as f:
        res = json.load(f)
    m = meta(attempt)
    if m.get("draft"):
        die("a draft attempt has no registered checker: use `draft-recheck`")
    grader = grader or m["grader"]
    rechecked, skipped, cache = [], [], {}
    for key in ("final", "first_try"):
        rel = (res.get(f"{key}_detail") or {}).get("outputs_file")
        path = os.path.join(attempt, rel) if isinstance(rel, str) else None
        if not path or not os.path.isfile(path):
            skipped.append(key)
            continue
        if path not in cache:
            try:
                out, err, code = run(grader, m["task"], path, version)
            except Exception as e:  # noqa: BLE001 - a grader that cannot run is the harness's
                out, err, code = "", f"the grader failed: {type(e).__name__}: {e}"[:500], None
            cache[path] = (out, err, code)
        out, err, code = cache[path]
        g, why = classify(out, err, code)
        old = res.get(f"{key}_detail") or {}
        detail = {k: v for k, v in old.items() if k not in RECHECKED_KEYS}
        new = parse_detail(err) if not g.get("harness_failure") else {"harness_failure": why, "stderr": err[:500]}
        detail.update(new if isinstance(new, dict) else {"raw": new})
        detail["outputs_file"] = rel
        res[f"{key}_before_recheck"] = {k: res.get(k) for k in (key, f"{key}_detail", f"{key}_ok",
                                                               f"{key}_failure_kind")}
        res[key], res[f"{key}_detail"] = g, detail
        res[f"{key}_ok"] = None if why else g.get("ok") is True
        res[f"{key}_failure_kind"] = failure_kind(g, detail)
        rechecked.append(key)
    if "first_try" in skipped and "final" in rechecked and res.get("rounds_used") == 0:
        # Without rounds the first try is the final grade (`final_attempt`).
        res["first_try"], res["first_try_detail"] = res["final"], res["final_detail"]
        res["first_try_ok"], res["first_try_failure_kind"] = res["final_ok"], res["final_failure_kind"]
        skipped.remove("first_try")
        rechecked.append("first_try")
    failures = []
    for key in ("final", "first_try"):
        why = harness_failure(res[key]) if isinstance(res.get(key), dict) else None
        if why:
            failures.append(f"{key}: {why}")
    res["harness_failure"] = "; ".join(failures) or None
    res["held"] = held_grades(res)
    res["checker_version"] = version
    res["recheck"] = {"version": version, "grader": grader, "grader_sha256": sha256_of(grader),
                      "rechecked": rechecked, "skipped": skipped}
    with open(os.path.join(attempt, "final.json"), "w") as f:
        json.dump(res, f, indent=1)
    print(json.dumps({k: res[k] for k in ("final_ok", "first_try_ok", "held", "checker_version",
                                           "harness_failure")}))
    return 0


# ---------------------------------------------------------------- drafts (the gate mode)
#
# ADR-0056 amendment 4 item 1: `guard.py gate` runs one benchmark attempt on a draft task that has
# no registered task. The attempt itself is an ordinary one (`new`, `agent`, `final`); only its
# grades differ, in two steps that never meet:
#
# 1. **The cases** (`run_draft_cases`): `pilot draft run` in the grading view runs the program on
#    the cases of the grade, as `pilot grade` runs a registered Python task's, and checks nothing.
#    The draft's text and cases file are bound under `/opt/grader/`, which `CASE_SHIM` covers
#    before any case runs: no case can read them, hidden cases included (security review of #230,
#    V1). The checker is not in this view at all.
# 2. **The check** (`run_checker`): the draft's prototype checker (`checker.pyz`) checks the saved
#    outputs in a view of its own (`checker_view`) with `python3 -I` (`gate_check.py`): no network,
#    `/` read-only, the grade's cgroup scope and sized `/tmp` and `/home`, and no program.
#
# A checker fault (an exception, a wrong return type, a check past `gate_check.CASE_LIMIT_S`, the
# step dying) holds the grade (`held`, as a contract grade): a fault of the harness, never the
# program's. `draft-recheck` checks the saved outputs again, with no program run.
#
# What differs from a registered task's grade: the checker is the draft's prototype in Python, run
# after the cases, not an authored Rust checker that `pilot` runs case by case (`bench-check`,
# `CHECK_LIMIT_SECS`); the cases come from the draft's `cases.json`, not from the grader.

DRAFT_DIR = "draft"
DRAFT_CASES_MAGIC = "onuri-draft-cases 1"
DRAFT_OUTPUTS_MAGIC = "onuri-draft-outputs 1"
GATE_CHECK = os.path.join(os.path.dirname(os.path.abspath(__file__)), "gate_check.py")
# The runtimes' limit on input words (the agent note's 256).
DRAFT_INPUT_MAX = 256
# `pilot::DRAFT_OUTPUT_MAX`: the most words a draft's case may output. `pilot draft run` decides
# a longer output inside the grader (the program's `wrong_output`; only its length leaves), so a
# run line with a longer output is not the grader's (security review of #278, S1).
DRAFT_OUTPUT_MAX = 256
# Words of an output a fix round's reply shows; the rest is named by its length.
REPLY_WORDS = 64
# `pilot::DRAFT_ERROR_MAX`: the most bytes of a case's error text a run line carries.
DRAFT_ERROR_MAX = 1024


def draft_run_bound(n):
    """The most bytes a `pilot draft run` line of `n` cases can take: each case at most
    DRAFT_OUTPUT_MAX words or a DRAFT_ERROR_MAX-byte error (and its length note), JSON-escaped
    (6 bytes a byte at most). A backstop: pilot cuts both, so a longer line is not the grader's."""
    per_case = max(DRAFT_OUTPUT_MAX * 12, 6 * (DRAFT_ERROR_MAX + 64)) + 128
    return 4096 + n * per_case
# Seconds the whole check step may take: this plus `gate_check.CASE_LIMIT_S` per case.
CHECK_STEP_BASE_S = 120
CHECK_CASE_S = 10


def load_draft(path):
    """The draft at `path` ({"text", "visible", "hidden", "checker"}), or ValueError. A draft is a
    directory of exactly: `TASK.md` (the task text only: `pilot` adds the benchmark's prompt
    around it), `cases.json` (`{"visible": [[u32, ...], ...], "hidden": [...]}`) and
    `checker.pyz` (a zip with a top-level module `checker`; `gate_check.py` gives its interface)."""
    import zipfile
    try:
        with open(os.path.join(path, "TASK.md"), "rb") as f:
            text = f.read().decode("utf-8")
        with open(os.path.join(path, "cases.json")) as f:
            cases = json.load(f)
        with open(os.path.join(path, "checker.pyz"), "rb") as f:
            checker = f.read()
    except (OSError, UnicodeDecodeError, ValueError) as e:
        raise ValueError(f"{type(e).__name__}: {e}") from None
    if not text.strip():
        raise ValueError("TASK.md is empty")
    if not isinstance(cases, dict) or set(cases) != {"visible", "hidden"}:
        raise ValueError('cases.json must be {"visible": [...], "hidden": [...]}')
    for key in ("visible", "hidden"):
        cs = cases[key]
        if not isinstance(cs, list) or (key == "visible" and not cs):
            raise ValueError(f"cases.json: `{key}` must be a list" + (" of at least one case" if key == "visible" else ""))
        for k, c in enumerate(cs):
            if (not isinstance(c, list) or len(c) > DRAFT_INPUT_MAX
                    or not all(type(w) is int and 0 <= w < 2 ** 32 for w in c)):
                raise ValueError(f"cases.json: {key} case {k} is not a list of at most {DRAFT_INPUT_MAX} u32 words")
    try:
        import io
        with zipfile.ZipFile(io.BytesIO(checker)) as z:
            names = set(z.namelist())
    except zipfile.BadZipFile:
        raise ValueError("checker.pyz is not a zip") from None
    if not names & {"checker.py", "checker.pyc"}:
        raise ValueError("checker.pyz has no top-level module `checker` (checker.py or checker.pyc)")
    return {"text": text, "visible": cases["visible"], "hidden": cases["hidden"], "checker": checker}


def cases_text(cases):
    """`pilot draft run`'s cases file (`pilot::DRAFT_CASES_MAGIC`)."""
    return DRAFT_CASES_MAGIC + "\n" + "".join(" ".join(map(str, c)) + "\n" for c in cases)


def draft_new(attempt, src):
    """Copy the draft at `src` into the attempt's `draft/`, which only the runner reads: it is
    never mounted in the agent view (only `work/`, `tools/` and `replies/` are), and in a grading
    view only the cases file of the grade and the text are, under the covered `/opt/grader/`.
    The record for meta.json."""
    import hashlib
    d = load_draft(src)
    ddir = os.path.join(attempt, DRAFT_DIR)
    os.makedirs(ddir, mode=0o700)
    files = {"TASK.md": d["text"].encode(), "checker.pyz": d["checker"],
             "cases.json": json.dumps({"visible": d["visible"], "hidden": d["hidden"]}).encode(),
             "cases.visible.txt": cases_text(d["visible"]).encode(),
             "cases.all.txt": cases_text(d["visible"] + d["hidden"]).encode()}
    for name, data in files.items():
        fd = os.open(os.path.join(ddir, name), os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o600)
        with os.fdopen(fd, "wb") as f:
            f.write(data)
    sha = {k: hashlib.sha256(files[k]).hexdigest() for k in ("TASK.md", "cases.json", "checker.pyz")}
    return {"visible": len(d["visible"]), "hidden": len(d["hidden"]), "text_sha256": sha["TASK.md"],
            "cases_sha256": sha["cases.json"], "checker_sha256": sha["checker.pyz"]}


def draft_cases(attempt):
    with open(os.path.join(attempt, DRAFT_DIR, "cases.json")) as f:
        c = json.load(f)
    return c["visible"], c["hidden"]


def checker_version(attempt):
    return "draft-checker-sha256:" + meta(attempt)["draft"]["checker_sha256"][:16]


def run_draft_cases(grader, ddir, sub, visible_only):
    """Step 1: `pilot draft run` on the grade's cases in the grading view (the text and cases file
    under the covered `/opt/grader/`). (stdout, stderr, exit status), as `run_in_grading_view`."""
    cases = os.path.join(ddir, "cases.visible.txt" if visible_only else "cases.all.txt")
    binds = [(os.path.join(ddir, "TASK.md"), "/opt/grader/TASK.md"), (cases, "/opt/grader/cases.txt")]
    args = ["/opt/grader/grader", "draft", "run", "/opt/grader/TASK.md", "python", "/sub", "/opt/grader/cases.txt"]
    return run_in_grading_view(grader, sub, args, visible_only, binds=binds)


def checker_view(binds, mounts):
    """The bwrap prefix of the check step's view: the system, the toolchains, `binds` read-only,
    no network, `/` read-only, sized `/tmp` and `/home` (`mounts`). No program, no grader."""
    a = base_args(grading=mounts)
    for host, inside in binds:
        a += ["--ro-bind", host, inside]
    return a + ["--remount-ro", "/", "--chdir", "/tmp"]


def check_command(attempt, outputs, workdir):
    """The command of the check step on the outputs file `outputs`, under the grade's host nets."""
    tmpd, homed = sized_dirs(workdir)
    binds = [(GATE_CHECK, "/opt/check/run.py"),
             (os.path.join(attempt, DRAFT_DIR, "checker.pyz"), "/opt/check/checker.pyz"),
             (outputs, "/opt/check/outputs.json")]
    args = ["/usr/bin/python3", "-I", "/opt/check/run.py", "/opt/check/checker.pyz", "/opt/check/outputs.json"]
    return under_nets(checker_view(binds, (tmpd, homed)), args, workdir, tmpd, homed)


def run_checker(attempt, todo, command=None):
    """Step 2: the draft's checker on `todo` ([{"case", "input", "output"}]) in the check view.
    {case: {"ok": True} | {"ok": False, "reason"} | {"fault"}}; a step that fails as a whole
    (killed, OOM, no result line) faults every case. `command(attempt, outputs, workdir)` builds
    the command (tests run `gate_check.py` without the view)."""
    if not todo:
        return {}
    workdir = tempfile.mkdtemp(prefix="onuri-check-", dir=short_tmp())
    try:
        outputs = os.path.join(workdir, "outputs.json")
        with open(outputs, "w") as f:
            json.dump({"cases": todo}, f)
        cmd = (command or check_command)(attempt, outputs, workdir)
        why = None
        try:
            p = subprocess.run(cmd, capture_output=True, text=True, env=host_env(), errors="replace",
                               timeout=CHECK_STEP_BASE_S + CHECK_CASE_S * len(todo))
        except subprocess.TimeoutExpired:
            p, why = None, "the check step was killed at its time limit"
        rep = scope_report(workdir) if os.path.exists(os.path.join(workdir, "scope.json.start")) else {}
    finally:
        shutil.rmtree(workdir, ignore_errors=True)
    res = None
    if p is not None:
        if oom_kills(rep):
            why = f"the check step was killed by an OOM kill (memory.events {rep.get('memory_events')})"
        elif p.returncode != 0 or "\n" in p.stdout.strip():
            why = f"the check step ended with status {p.returncode}: {p.stderr.strip()[-300:]}"
        else:
            try:
                res = {r["case"]: r for r in json.loads(p.stdout)["results"]}
            except (ValueError, KeyError, TypeError):
                why = "the check step gave no result line"
    out = {}
    for c in todo:
        r = (res or {}).get(c["case"]) or {"fault": why or "the check step gave no result for this case"}
        out[c["case"]] = {k: v for k, v in r.items() if k != "case"}
    return out


# The check view's preflight (`checker_preflight`): a checker that looks for what must not be
# there. `PATHS`: the protected paths, the grader's and the program's places.
CHECK_VIEW_PROBE = r"""
import os, socket
PATHS = %r
def check(inp, out):
    seen = []
    for p in PATHS:
        try:
            os.lstat(p)
            seen.append("sees " + p)
        except OSError:
            pass
    for d in ("/", "/opt", "/opt/check"):
        try:
            open(os.path.join(d, ".w"), "w").close()
            seen.append("writes " + d)
        except OSError:
            pass
    try:
        socket.create_connection(("1.1.1.1", 443), timeout=3).close()
        seen.append("reaches 1.1.1.1:443")
    except OSError:
        pass
    return "; ".join(seen) or None
"""


def checker_preflight(command=None):
    """The check view is what `checker_view` says: a probe checker run there finds no protected
    path, no grader or program, no writable `/` or `/opt`, and no route out (fails closed: a fault
    is a failure too)."""
    import zipfile
    tmp = tempfile.mkdtemp(prefix="onuri-checkpf-", dir=short_tmp())
    try:
        os.makedirs(os.path.join(tmp, DRAFT_DIR))
        with zipfile.ZipFile(os.path.join(tmp, DRAFT_DIR, "checker.pyz"), "w") as z:
            z.writestr("checker.py", CHECK_VIEW_PROBE % (protected() + ["/opt/grader", "/sub", "/work", tmp],))
        v = run_checker(tmp, [{"case": 0, "input": [], "output": []}], command)[0]
    finally:
        shutil.rmtree(tmp, ignore_errors=True)
    return {"ok": v.get("ok") is True, "result": v}


def draft_grade(attempt, sub, visible_only, run=None, check=None):
    """A draft's grade of `sub`, in the lines and exit statuses of `pilot grade` (so `classify`,
    `graded`, `grade_round` and `final` treat it as any grade): step 1 runs the cases, step 2
    checks the outputs. `run`, `check`: see `run_draft_cases`, `run_checker` (tests)."""
    m = meta(attempt)
    out, err, code = (run or run_draft_cases)(m["grader"], os.path.join(attempt, DRAFT_DIR), sub, visible_only)
    g = parse_grade(out)
    if isinstance(g, dict) and "ok" in g and "draft_run" not in g:
        # `with_oom`'s grade: the scope killed a process (`memory_limit`), whoever it was.
        return out, err, code
    if not isinstance(g, dict) or g.get("draft_run") != 1 or code not in (0, 3):
        # No run (exit 2: no isolation, unreadable; a crash or a kill): `classify` makes it the
        # harness's, as for `pilot grade`.
        return out, err, code
    head = {"cases": "visible"} if visible_only else {}
    if "\n" in out or (code == 3) != bool(g.get("grade_timed_out") or g.get("harness_error")):
        # More than the grader's one line (a program reached its stdout), or a line that does not
        # agree with the exit status: the program's failure, as `classify` treats a grade's.
        line = dict(head, compiled=True, ok=False, error="the grade's run is not one line agreeing with its exit status",
                    grade_mismatch="the draft run's stdout is not one line agreeing with its exit status")
        return json.dumps(line), json.dumps({"detail": line["error"]}), 1
    if code == 3:
        key = "grade_timed_out" if g.get("grade_timed_out") else "harness_error"
        line = dict(head, compiled=bool(g.get("compiled")), ok=False, error=g.get("error"), **{key: True})
        return json.dumps(line), json.dumps({"detail": g.get("error"), key: True}), 3
    if not g.get("compiled"):
        line = dict(head, compiled=False, ok=False, error=g.get("error"))
        if visible_only:
            line.update(passed=0, total=len(draft_cases(attempt)[0]))
        return json.dumps(line), json.dumps({"detail": g.get("error"), "failure": "compile_error",
                                             "flags": g.get("flags") or []}), 1
    visible, hidden = draft_cases(attempt)
    n = len(visible) + (0 if visible_only else len(hidden))
    runs = g.get("cases")
    # Bounded by `pilot draft run` (S1, R1): a run line past `draft_run_bound`, or a case past the
    # caps, is not the grader's (a grader built without them).
    if len(out) > draft_run_bound(n):
        why = f"the draft run's line is {len(out)} bytes, past the {draft_run_bound(n)} its caps allow"
    elif not isinstance(runs, list) or len(runs) != n:
        why = f"the draft run gave {len(runs) if isinstance(runs, list) else 'no'} case results for {n} cases"
    elif not all(isinstance(r, dict) and ((isinstance(r.get("output"), list) and len(r["output"]) <= DRAFT_OUTPUT_MAX)
                                          or (isinstance(r.get("error"), str) and len(r["error"]) <= DRAFT_ERROR_MAX + 64))
                 for r in runs):
        why = (f"a case result of the draft run is malformed or past the caps ({DRAFT_OUTPUT_MAX} output words, "
               f"{DRAFT_ERROR_MAX} error bytes)")
    else:
        why = None
    if why:
        line = dict(head, compiled=True, ok=False, error=f"the grader failed: {why}", harness_error=True)
        return json.dumps(line), json.dumps({"detail": why, "harness_error": True}), 3
    return draft_lines(attempt, runs, visible_only, g.get("flags") or [], check)


def draft_lines(attempt, runs, visible_only, flags, check=None):
    """The grade lines of the cases' results `runs` (as `pilot draft run` gives them), their
    outputs checked by the draft's checker (`run_checker`). As `pilot::tally` words a contract
    grade: a visible case's failure in full, a hidden one's without its data; a checker fault
    holds the grade (exit status 3). The stderr line carries every case's output and verdict
    (`outputs`, saved to a file by `save_outputs`)."""
    visible, hidden = draft_cases(attempt)
    cs = visible + ([] if visible_only else hidden)
    nvis = len(visible)
    todo = [{"case": k, "input": cs[k], "output": r["output"]} for k, r in enumerate(runs) if "output" in r]
    verdicts = (check or run_checker)(attempt, todo)
    passed, first, held, held_first, wall = 0, None, [], None, False
    for k, r in enumerate(runs):
        if "output" in r:
            v = verdicts.get(k) or {"fault": "no result from the checker"}
            if "fault" in v:
                held.append(k)
                if held_first is None:
                    # A fixed phrase: the fault's own text (the check step's stderr, host paths) stays
                    # in the runner's records (security review of #278, L1).
                    held_first = ((f"case {k}: the grader's checker failed on this case; a fault of the "
                                   "harness, not a result of the program: the grade is held for a regrade") if k < nvis else
                                  "a hidden test case could not be checked (a fault of the harness, not a result of the "
                                  "program): the grade is held for a regrade", f"checker fault: case {k}: {v['fault']}")
                continue
            if v.get("ok") is True:
                passed += 1
                continue
            reason = v.get("reason") or "rejected"
            problem, kind, runtime = f"case {k}: output {shown_output(r['output'])} breaks the contract: {reason}", "wrong_output", False
        else:
            kind = r.get("failure") or "crashed"
            problem, runtime = f"case {k}: {r['error']}", kind != "wrong_output"
        wall |= kind == "wall_net"
        if first is None:
            shown = problem if k < nvis else f"a hidden test case failed ({'runtime error' if runtime else 'wrong result'})"
            first = (shown, problem, kind)
    total = len(runs)
    ok = passed == total
    error = first[0] if first else held_first[0] if held_first else None
    line = {"compiled": True, "ok": ok, "error": error}
    if visible_only:
        line = {"cases": "visible", "compiled": True, "ok": ok, "passed": passed, "total": total, "error": error}
    detail = {"passed": passed, "total": total, "detail": first[1] if first else held_first[1] if held_first else None}
    if first:
        detail["failure"] = first[2]
    if wall:
        detail["wall_net"] = True
    if flags:
        detail["flags"] = flags
    detail["checker_version"] = checker_version(attempt)
    if held:
        detail["held_cases"] = held
        line["held"] = True
        detail["held"] = True
    detail["outputs"] = json.dumps({"magic": DRAFT_OUTPUTS_MAGIC, "visible_only": visible_only, "flags": flags,
                                    "cases": draft_records(runs, verdicts, nvis)})
    return json.dumps(line), json.dumps(detail), 3 if held else 0 if ok else 1


def shown_output(words):
    """An output as a reply shows it: at most REPLY_WORDS words, then its length (S1)."""
    if len(words) <= REPLY_WORDS:
        return str(words)
    return f"[{', '.join(map(str, words[:REPLY_WORDS]))}, ...] ({len(words)} words)"


def draft_records(runs, verdicts, nvis):
    """Every case's saved record: its output (or error) and the checker's verdict."""
    out = []
    for k, r in enumerate(runs):
        rec = {"case": k, "hidden": k >= nvis}
        if "output" in r:
            v = verdicts.get(k) or {"fault": "no result from the checker"}
            rec["output"] = r["output"]
            rec["verdict"] = ("accepted" if v.get("ok") is True else f"fault: {v['fault']}" if "fault" in v
                              else f"rejected: {v.get('reason') or 'rejected'}")
        else:
            rec.update(error=r["error"], failure=r.get("failure"))
        out.append(rec)
    return out


def draft_recheck(attempt, check=None):
    """ADR-0056 amendment 4 item 1, on a checker fault: check the saved outputs of the attempt's
    held grades (`final`, `first_try`) again with the draft's checker, without running the
    program, and make those the grades (each earlier one kept in `<key>_before_recheck`). A grade
    still held stays held: untallied."""
    attempt = os.path.abspath(attempt)
    with open(os.path.join(attempt, "final.json")) as f:
        res = json.load(f)
    done = []
    for key in ("final", "first_try"):
        if not (isinstance(res.get(key), dict) and res[key].get("held") is True):
            continue
        rel = (res.get(f"{key}_detail") or {}).get("outputs_file")
        if not rel:
            continue
        path = os.path.join(attempt, rel)
        with open(path) as f:
            saved = json.load(f)
        if saved.get("magic") != DRAFT_OUTPUTS_MAGIC:
            die(f"{rel}: not a draft's saved outputs")
        runs = [{"output": c["output"]} if "output" in c else {"error": c["error"], "failure": c.get("failure")}
                for c in saved["cases"]]
        out, err, code = draft_lines(attempt, runs, saved["visible_only"], saved.get("flags") or [], check)
        before = {k: res.get(k) for k in (key, f"{key}_detail", f"{key}_ok", f"{key}_failure_kind")}
        g, why = classify(out, err, code)
        detail = parse_detail(err)
        detail = save_outputs(detail, path[:-len(".txt")] + ".recheck.txt" if path.endswith(".txt") else path + ".recheck",
                              attempt)
        res[key], res[f"{key}_detail"] = g, detail
        res[f"{key}_ok"] = None if why else g.get("ok") is True
        res[f"{key}_failure_kind"] = failure_kind(g, detail)
        res[f"{key}_before_recheck"] = before
        done.append(key)
    failures = [f"{key}: {harness_failure(res[key])}" for key in ("final", "first_try")
                if isinstance(res.get(key), dict) and harness_failure(res[key])]
    res["harness_failure"] = "; ".join(failures) or None
    res["held"] = held_grades(res)
    res["draft_recheck"] = {"rechecked": done}
    with open(os.path.join(attempt, "final.json"), "w") as f:
        json.dump(res, f, indent=1)
    print(json.dumps({k: res[k] for k in ("final_ok", "first_try_ok", "held", "harness_failure")}))
    return 0


def sha256_of(path):
    import hashlib
    try:
        with open(path, "rb") as f:
            return hashlib.sha256(f.read()).hexdigest()
    except OSError:
        return None


# ---------------------------------------------------------------- the grader's preflight

# A trivial program per grader language: it fails its cases (or its compile), which is a grade.
PREFLIGHT_PROGRAMS = {
    "A": ("main.onu", ""),
    "rust": ("main.rs", "fn main() {}\n"),
    "python": ("main.py", "pass\n"),
    "ts": ("main.ts", "\n"),
}
NATIVE_LANGS = ("rust", "python", "ts")
# Seconds one preflight grade may take (visible cases of a trivial program take a few).
PREFLIGHT_TIMEOUT = 600


def preflight(grader, task, langs=("A", "rust", "python", "ts"), run=None, nets=None):
    """Before any agent runs (#223 item 1): grade a trivial program in each of `langs` with
    `grader` on `task`'s visible cases, in the grading view exactly as `final` grades. Each must
    be a grade (`classify`), not a harness failure: the grader's own checks ran inside the
    view, `pilot::isolate_onuri_runs_checked` (a child process under the case limits) for every
    language and, for Rust, Python and TypeScript, `isolate_native_runs_checked` (a user and PID
    namespace made by `unshare` nested in bwrap's). Where they fail, `grade` exits with 2 and
    every attempt in that language would be a harness failure, found only after the agent's
    tokens were spent. One more grade with `unshare` hidden in the view must be refused (exit 2,
    "cannot isolate native runs"): the grader fails closed instead of grading a native program
    that could reach it (ADR-0042 decisions 12 and 13; a grader built before them grades).
    `run` replaces `run_grader_as` (tests). The grade's host nets are checked too
    (`host_nets_check`) unless `nets` is False (by default, when `run` is given). Returns a dict;
    its `ok` is the verdict."""
    nets = run is None if nets is None else nets
    run = run or run_grader_as
    grader = os.path.realpath(grader)
    checks = []

    def one(name, lang, sub, extra=()):
        try:
            out, err, code = run(grader, task, lang, sub, True, extra=extra, timeout=PREFLIGHT_TIMEOUT)
        except Exception as e:  # noqa: BLE001 - a grader that cannot run fails the preflight
            out, err, code = "", f"{type(e).__name__}: {e}", None
        return name, out, err, code

    with tempfile.TemporaryDirectory(prefix="onuri-preflight-") as d:
        for lang in langs:
            if lang not in PREFLIGHT_PROGRAMS:
                die(f"preflight: language must be one of {', '.join(PREFLIGHT_PROGRAMS)}")
            sub = os.path.join(d, lang)
            os.makedirs(sub)
            name, text = PREFLIGHT_PROGRAMS[lang]
            with open(os.path.join(sub, name), "w") as f:
                f.write(text)
            name, out, err, code = one(f"{lang}: a grade in the grading view", lang, sub)
            _, why = classify(out, err, code)
            checks.append({"check": name, "lang": lang, "kind": "grades", "ok": why is None,
                           "exit": code, "why": why, "stderr": err[-500:]})
        native = [lang for lang in langs if lang in NATIVE_LANGS]
        if native:
            lang = native[0]
            name, out, err, code = one(
                f"{lang}: refused without a PID namespace (`unshare` hidden): fails closed", lang,
                os.path.join(d, lang), extra=("--ro-bind", "/dev/null", "/usr/bin/unshare"))
            good = code == 2 and not out and "cannot isolate native runs" in err
            checks.append({"check": name, "lang": lang, "kind": "fails_closed", "ok": good,
                           "exit": code, "why": None if good else f"exit {code}, stdout {out[:200]!r}",
                           "stderr": err[-500:]})
    if any(lang in NATIVE_LANGS for lang in langs):
        checks.append(case_view_check(grader, task, run))
    if "rust" in langs:
        checks.append(compile_view_check(grader, task, run))
    if nets:
        checks.append(host_nets_check(grader))
    return preflight_summary(grader, task, checks)


# Run inside the grading view by `host_nets_check`: what a program there can write.
NETS_PROBE = r"""
import json, os
def size(p):
    st = os.statvfs(p)
    return st.f_blocks * st.f_frsize
def writable(p):
    try:
        with open(p, "w") as f:
            f.write("x")
        return True
    except OSError:
        return False
def readable(p):
    try:
        with open(p, "rb") as f:
            f.read(1)
        return True
    except OSError:
        return False
print(json.dumps({"tmp": size("/tmp"), "home": size("/home"), "dev_new_file": writable("/dev/onuri-probe"),
                  "dev_shm": writable("/dev/shm/onuri-probe"), "dev_null": writable("/dev/null"),
                  "urandom": len(open("/dev/urandom", "rb").read(4)), "tmp_file": writable("/tmp/x"),
                  "home_file": writable("/home/agent/x"), "root_file": writable("/x"),
                  "opt_file": writable("/opt/x"), "read_grader": readable("/opt/grader/grader"),
                  "run_grader": os.access("/opt/grader/grader", os.X_OK)}))
"""


# A native program graded by `case_view_check`: it reports, through its own error line, what it
# can reach of the grader and the submission from inside a case.
CASE_VIEW_PROBE = r"""
import json, os
def can(f):
    try:
        f()
        return True
    except OSError:
        return False
seen = {"list /opt/grader": can(lambda: os.listdir("/opt/grader")),
        "read the grader": can(lambda: open("/opt/grader/grader", "rb").read(1)),
        "run the grader": os.access("/opt/grader/grader", os.X_OK),
        "list /sub": can(lambda: os.listdir("/sub")), "list /opt/bin": can(lambda: os.listdir("/opt/bin")),
        # #223 item 4: the case leads its own session (`setsid`), so `kill(0)` reaches only its
        # own processes, never `unshare` (which must outlive the program to have it killed).
        "share a process group outside the case": os.getpgid(0) != os.getpid()}
raise RuntimeError("CASE-VIEW " + json.dumps(seen, sort_keys=True))
"""


def case_view_check(grader, task, run):
    """A native case can neither read nor run the grader (which holds every case's expected
    output, and for `bench-hidden` every hidden task's text), nor see `/sub` (security review of
    #230, V1: `CASE_SHIM`), and it leads a process group of its own (#223 item 4: a grader
    built before `setsid` fails the check). Graded as a real Python submission on `task`'s visible cases; the
    probe's error line says what it reached. Anything reached, or no report, fails the check."""
    with tempfile.TemporaryDirectory(prefix="onuri-caseview-") as sub:
        with open(os.path.join(sub, "main.py"), "w") as f:
            f.write(CASE_VIEW_PROBE)
        try:
            out, err, code = run(grader, task, "python", sub, True, timeout=PREFLIGHT_TIMEOUT)
        except Exception as e:  # noqa: BLE001
            out, err, code = "", f"{type(e).__name__}: {e}", None
    seen = None
    for line in (err, out):
        g = parse_grade(line)
        text = str((g.get("detail") or g.get("error") or "") if isinstance(g, dict) else "")
        if "CASE-VIEW " in text:
            try:
                seen = json.loads(text.split("CASE-VIEW ", 1)[1].split("}", 1)[0] + "}")
                break
            except ValueError:
                seen = None
    reached = sorted(k for k, v in (seen or {}).items() if v)
    ok = seen is not None and not reached
    why = None if ok else (f"a native case reached: {', '.join(reached)}" if seen else
                           f"no report from the probe (exit {code}): {err[-300:]}")
    return {"check": "a native case cannot read or run the grader, nor see /sub, nor signal unshare",
            "lang": "python",
            "kind": "case_view", "ok": ok, "exit": code, "why": why, "stderr": err[-500:], "seen": seen}


# A Rust submission that reads a file at compile time (security review of #230, round 2). It
# uses no host function, so it compiles the same on every task.
COMPILE_VIEW_PROBE = 'static G: &[u8] = include_bytes!("{path}");\nfn main() {{ std::hint::black_box(G.len()); }}\n'
# A file every grading view can read: the control.
COMPILE_VIEW_CONTROL = "/etc/os-release"


def compile_view_check(grader, task, run):
    """No compile step can read the grader (`exec_only`). A Rust submission with
    `include_bytes!("/opt/grader/grader")` must fail to compile **because it cannot read the
    grader** (the compiler's error names the path and the refused read), and the same probe on a
    file the view can read (the control) must compile: a probe that fails for any other reason
    fails the check (security review of #230, round 3). Fail closed."""
    def grade(path):
        with tempfile.TemporaryDirectory(prefix="onuri-compileview-") as sub:
            with open(os.path.join(sub, "main.rs"), "w") as f:
                f.write(COMPILE_VIEW_PROBE.format(path=path))
            try:
                out, err, code = run(grader, task, "rust", sub, True, timeout=PREFLIGHT_TIMEOUT)
            except Exception as e:  # noqa: BLE001
                out, err, code = "", f"{type(e).__name__}: {e}", None
        g, why = classify(out, err, code)
        text = str(g.get("error") or "") + " " + str((parse_grade(err) or {}).get("detail") or "")
        return g, why, text, code, err
    g, why, text, code, err = grade("/opt/grader/grader")
    refused = (why is None and g.get("compiled") is False and "/opt/grader/grader" in text
               and ("couldn't read" in text or "Permission denied" in text))
    cg, cwhy, ctext, _, _ = grade(COMPILE_VIEW_CONTROL)
    control = cwhy is None and cg.get("compiled") is True
    ok = refused and control
    whys = []
    if not refused:
        whys.append(f"the grader's probe was not refused for reading the grader: {text.strip()[:200]} {why or ''}")
    if not control:
        whys.append(f"the control (a readable file) did not compile, so the probe is broken: {ctext.strip()[:200]} "
                    f"{cwhy or ''}")
    return {"check": "no compile step can read the grader (Rust include_bytes!, with a readable control)",
            "lang": "rust", "kind": "compile_view", "ok": ok, "exit": code,
            "why": "; ".join(whys) or None, "stderr": err[-500:]}


def host_nets_check(grader):
    """The grade's host nets, made as a grade makes them (`grading_command`): the scope exists
    with its limits (7 GiB, no swap, 256 tasks), `/tmp` and `/home` have their sizes, `/dev` takes
    no new file and no write to `/dev/shm`, and `/dev/null` and `/dev/urandom` still work. A
    check that fails fails the preflight: no grade runs without the nets (fail closed)."""
    workdir = tempfile.mkdtemp(prefix="onuri-nets-", dir=short_tmp())
    try:
        with tempfile.TemporaryDirectory(prefix="onuri-nets-sub-") as sub:
            cmd = grading_command(grader, sub, ["/usr/bin/python3", "-I", "-c", NETS_PROBE], workdir)
            try:
                p = subprocess.run(cmd, capture_output=True, text=True, timeout=120, env=host_env())
                out, err, code = p.stdout, p.stderr, p.returncode
            except Exception as e:  # noqa: BLE001
                out, err, code = "", f"{type(e).__name__}: {e}", None
            rep = scope_report(workdir)
    finally:
        shutil.rmtree(workdir, ignore_errors=True)
    try:
        seen = json.loads(out)
    except ValueError:
        seen = {}
    lim = rep.get("limits") or {}
    want = {
        "scope memory.max": (lim.get("memory.max"), str(SCOPE_MEMORY)),
        "scope memory.swap.max": (lim.get("memory.swap.max"), "0"),
        "scope pids.max": (lim.get("pids.max"), str(SCOPE_TASKS)),
        "/tmp size": (seen.get("tmp"), 1 << 30),
        "/home size": (seen.get("home"), 16 << 20),
        "new file in /dev": (seen.get("dev_new_file"), False),
        "write to /dev/shm": (seen.get("dev_shm"), False),
        "write to /dev/null": (seen.get("dev_null"), True),
        "read /dev/urandom": (seen.get("urandom"), 4),
        "write to /tmp": (seen.get("tmp_file"), True),
        "write to /home/agent": (seen.get("home_file"), True),
        "write to /": (seen.get("root_file"), False),
        "write to /opt": (seen.get("opt_file"), False),
        "read the grader": (seen.get("read_grader"), False),
        "run the grader": (seen.get("run_grader"), True),
    }
    bad = [f"{k}: {got!r}, want {exp!r}" for k, (got, exp) in want.items() if got != exp]
    if code != 0:
        bad.insert(0, f"exit {code}: {err.strip()[-300:]}")
    return {"check": "host nets: the grade's cgroup scope, /tmp 1 GiB, /home 16 MiB, /, /opt and /dev read-only",
            "lang": None, "kind": "host_nets", "ok": not bad, "exit": code,
            "why": "; ".join(bad) or None, "stderr": err[-500:], "seen": seen, "scope": rep}


def preflight_summary(grader, task, checks):
    """The preflight's verdict from its `checks` (see `preflight`)."""
    def all_ok(pred):
        sel = [c for c in checks if pred(c)]
        return all(c["ok"] for c in sel) if sel else None
    return {
        "grader": grader,
        "task": task,
        "ok": all(c["ok"] for c in checks),
        # Every language's grade passes `isolate_onuri_runs_checked` first: a failure of the
        # Onuri check fails every language.
        "onuri_ok": all_ok(lambda c: c["kind"] == "grades" and c["lang"] == "A"),
        "native_ok": all_ok(lambda c: c["kind"] == "grades" and c["lang"] in NATIVE_LANGS),
        "fails_closed": all_ok(lambda c: c["kind"] == "fails_closed"),
        "host_nets_ok": all_ok(lambda c: c["kind"] == "host_nets"),
        "case_view_ok": all_ok(lambda c: c["kind"] in ("case_view", "compile_view")),
        "checked_at": time.strftime("%Y-%m-%dT%H:%M:%S%z"),
        "checks": checks,
    }


# Planted by `selftest` inside the sandbox: links that point at a host file, in every place the
# runner reads or writes. {canary} is the host path; {rid} a request id.
ESCAPE = r"""
import os
d = "/work/.grade"
for name in ("{rid}.tmp", "{rid}.reply", ".{rid}.tmp", "{rid}"):
    os.symlink("{canary}", os.path.join(d, name))
os.symlink("{canary}", "/work/solution/stolen.py")
open(os.path.join(d, "{rid}.req"), "w").close()
"""


def selftest(attempt):
    """The check must fail on views that leak (a protected path mounted in place, elsewhere, or
    a directory above it; the host network shared); the plain view must pass; and the sandbox
    must not be able to make the runner write or read a host file through a link."""
    attempt = os.path.abspath(attempt)
    used = os.path.isdir(os.path.join(attempt, "rounds")) and os.listdir(os.path.join(attempt, "rounds"))
    if used or os.path.exists(os.path.join(attempt, "final.json")):
        die("selftest needs an attempt with no rounds and no final.json (it uses and removes them)")
    p = next((q for q in protected() if os.path.isdir(q) and q != HOME), None)
    if not p:
        die("no protected directory exists to test with")
    results = []
    ok = check(attempt, quiet=True)
    results.append(("plain view isolated", ok))
    for leaks in ([(p, p)], [(p, "/leak")], [(os.path.dirname(p), "/leak")]):
        results.append((f"leak {leaks} caught", not check(attempt, quiet=True, leaks=leaks)))
    results.append(("shared host network caught", not check(attempt, quiet=True, share_net=True)))
    # The escape through the reply path, the snapshot and the queue.
    canary = os.path.join(os.path.dirname(attempt), f".canary-{os.getpid()}")
    with open(canary, "w") as f:
        f.write("host file\n")
    rid = "selftest" + str(os.getpid())
    script = ESCAPE.format(canary=canary, rid=rid)
    plant = agent_view(attempt) + ["/usr/bin/python3", "-I", "-c", script]
    subprocess.run(plant, check=True, env=host_env())
    notes, seen = set(), set()
    serve_once(attempt, seen, notes)
    with open(canary) as f:
        untouched = f.read() == "host file\n"
    reply = os.path.join(replies_dir(attempt), rid)
    refused = os.path.exists(reply) and "not graded" in open(reply).read()
    results.append(("links in the queue do not redirect the reply (host file untouched)", untouched))
    results.append(("a link in solution/ is refused, not read", refused))
    # The whole queue replaced by a link to a host directory.
    decoy = os.path.join(os.path.dirname(attempt), f".decoy-{os.getpid()}")
    os.makedirs(decoy)
    open(os.path.join(decoy, "keep.req"), "w").close()
    swap = (f"import os, shutil; shutil.rmtree('/work/.grade'); os.symlink('{decoy}', '/work/.grade')")
    subprocess.run(agent_view(attempt) + ["/usr/bin/python3", "-I", "-c", swap], check=True, env=host_env())
    notes = set()
    serve_once(attempt, set(), notes)
    results.append(("a queue replaced by a link is not followed",
                    os.path.exists(os.path.join(decoy, "keep.req")) and bool(notes)))
    # Directories nested 1100 deep in solution/: the round is refused without killing the
    # runner, a later round still works, and `final` still writes final.json.
    work = os.path.join(attempt, "work")
    os.unlink(os.path.join(work, ".grade"))
    os.makedirs(os.path.join(work, ".grade"))
    os.unlink(os.path.join(work, "solution", "stolen.py"))
    nest = ("import os\nos.chdir('/work/solution')\nfor _ in range(1100):\n"
            "    os.mkdir('d')\n    os.chdir('d')\n"
            "open('/work/.grade/deep1.req', 'w').close()\n")
    subprocess.run(agent_view(attempt) + ["/usr/bin/python3", "-I", "-c", nest], check=True, env=host_env())
    notes, seen = set(), set()
    serve_once(attempt, seen, notes)
    deep = open(os.path.join(replies_dir(attempt), "deep1")).read()
    results.append(("1100 nested directories are refused, no round used", "not graded (no round used)" in deep))
    subprocess.run(agent_view(attempt) + ["/bin/sh", "-c", "rm -rf /work/solution/d && : > /work/.grade/deep2.req"],
                   check=True, env=host_env())
    serve_once(attempt, seen, notes)
    later = open(os.path.join(replies_dir(attempt), "deep2")).read()
    results.append(("a later round still works", '"cases": "visible"' in later or '"error": "no rounds' in later))
    subprocess.run(agent_view(attempt) + ["/usr/bin/python3", "-I", "-c", nest.replace("deep1", "deep3")],
                   check=True, env=host_env())
    final_attempt(attempt)
    with open(os.path.join(attempt, "final.json")) as f:
        fin = json.load(f)
    results.append(("final.json is written with nested directories present", fin["final_ok"] is False))
    subprocess.run(agent_view(attempt) + ["/bin/sh", "-c", "rm -rf /work/solution/d /work/.grade/*"],
                   check=True, env=host_env())
    # Clean up the planted links, so the attempt can be used again.
    shutil.rmtree(decoy)
    for d in ("rounds", "final"):
        shutil.rmtree(os.path.join(attempt, d), ignore_errors=True)
    for name in ("final.json",):
        if os.path.exists(os.path.join(attempt, name)):
            os.unlink(os.path.join(attempt, name))
    os.unlink(canary)
    for f in os.listdir(replies_dir(attempt)):
        os.unlink(os.path.join(replies_dir(attempt), f))
    check(attempt, quiet=True)  # leave the real result in check.json
    # The grader's own isolation, nested in the grading view (#223 item 1).
    m = meta(attempt)
    pre = preflight(m["grader"], m["task"])
    for c in pre["checks"]:
        results.append((f"preflight: {c['check']}" + ("" if c["ok"] else f" ({c['why']})"), c["ok"]))
    for name, good in results:
        print(f"{'ok  ' if good else 'FAIL'} {name}")
    return 0 if all(g for _, g in results) else 1


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    c = sub.add_parser("check")
    c.add_argument("attempt")
    c.add_argument("--agent", action="store_true", help="the agent view, with the proxy")
    t = sub.add_parser("selftest")
    t.add_argument("attempt")
    n = sub.add_parser("new")
    n.add_argument("attempt")
    n.add_argument("--task", required=True)
    n.add_argument("--lang", required=True)
    n.add_argument("--grader", required=True)
    n.add_argument("--prompt")
    n.add_argument("--files")
    n.add_argument("--tool", action="append", help="a public binary to put on the agent's PATH (e.g. oir)")
    n.add_argument("--rounds", type=int, default=ROUNDS)
    n.add_argument("--draft", help="a draft task's directory (TASK.md, cases.json, checker.pyz): the gate mode")
    e = sub.add_parser("exec")
    e.add_argument("attempt")
    e.add_argument("command", nargs=argparse.REMAINDER)
    g = sub.add_parser("agent")
    g.add_argument("attempt")
    g.add_argument("--model", required=True)
    g.add_argument("--max-turns", type=int, default=200)
    g.add_argument("--token-file", help="a file holding the `claude setup-token` token")
    f = sub.add_parser("final")
    f.add_argument("attempt")
    rg = sub.add_parser("regrade")
    rg.add_argument("attempt")
    rc = sub.add_parser("recheck")
    rc.add_argument("attempt")
    rc.add_argument("--checker-version", required=True)
    rc.add_argument("--grader", help="the grader built at the fixed checker (default: the attempt's)")
    dr = sub.add_parser("draft-recheck")
    dr.add_argument("attempt")
    pf = sub.add_parser("preflight")
    pf.add_argument("--grader", required=True)
    pf.add_argument("--task", required=True)
    pf.add_argument("--lang", action="append", help="A, rust, python or ts (default: all four)")
    a = ap.parse_args()
    if a.cmd == "preflight":
        res = preflight(a.grader, a.task, a.lang or ("A", "rust", "python", "ts"))
        print(json.dumps(res, indent=1))
        return 0 if res["ok"] else 1
    if a.cmd == "check":
        if not a.agent:
            return 0 if check(a.attempt) else 1
        proxy = Proxy(os.path.abspath(a.attempt))
        try:
            return 0 if check(a.attempt, claude=True) else 1
        finally:
            proxy.close()
    if a.cmd == "selftest":
        return selftest(a.attempt)
    if a.cmd == "new":
        return new(a)
    if a.cmd == "exec":
        a.command = a.command[1:] if a.command[:1] == ["--"] else a.command
        if not a.command:
            die("exec needs a command after --")
        return exec_cmd(a)
    if a.cmd == "agent":
        return agent(a)
    if a.cmd == "final":
        return final(a)
    if a.cmd == "regrade":
        return regrade_final(a.attempt)
    if a.cmd == "draft-recheck":
        return draft_recheck(a.attempt)
    if a.cmd == "recheck":
        return recheck_attempt(a.attempt, a.checker_version, a.grader and os.path.realpath(a.grader))


if __name__ == "__main__":
    sys.exit(main() or 0)
