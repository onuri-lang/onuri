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
                    [--tool BIN]               lay out a fresh attempt directory
  sandbox.py exec   ATTEMPT -- CMD...          run CMD in the agent view (no network)
  sandbox.py agent  ATTEMPT --model M [--max-turns N] [--token-file F]
                                               run one Claude Code agent in the agent view
  sandbox.py final  ATTEMPT                    grade first try and final state on all cases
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
  rounds/<n>/      the snapshot graded in round n, with its stdout and stderr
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
                   failure a failed grade is (`FAILURE_KINDS`)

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


def host_env():
    """The environment for bwrap itself: without the token (the sandbox's PID 1 is a bwrap
    process, whose environment the sandbox could read)."""
    return {k: v for k, v in os.environ.items() if k != "CLAUDE_CODE_OAUTH_TOKEN"}


# ---------------------------------------------------------------- bubblewrap command lines


def base_args(share_net=False):
    if not shutil.which("bwrap"):
        die("bubblewrap (`bwrap`) is not installed; see ADR-0010's fallback without isolation")
    a = ["bwrap", "--unshare-all", "--die-with-parent", "--new-session", "--clearenv"]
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
    a += ["--ro-bind", "/etc", "/etc", "--proc", "/proc", "--dev", "/dev", "--tmpfs", "/tmp"]
    a += ["--tmpfs", "/home", "--dir", "/home/agent"]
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


def grading_view(grader, sub):
    """The bwrap prefix of the grading view: the submission copy and the grader, no network."""
    a = base_args()
    a += ["--ro-bind", grader, "/opt/grader/grader", "--ro-bind", sub, "/sub", "--chdir", "/tmp"]
    return a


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
    return run_grader_as(m["grader"], m["task"], m["lang"], sub, visible_only)


def run_grader_as(grader, task, lang, sub, visible_only, extra=(), timeout=GRADER_TIMEOUT):
    """Run `grader grade TASK LANG /sub` in the grading view; `extra` are more bwrap arguments
    (only `preflight` uses them). (stdout, stderr, exit status)."""
    cmd = grading_view(grader, sub) + list(extra) + ["/opt/grader/grader", "grade", task, lang, "/sub"]
    if visible_only:
        cmd.append("--visible-only")
    p = subprocess.run(cmd, capture_output=True, text=True, timeout=timeout, env=host_env())
    return p.stdout.strip(), p.stderr.strip(), p.returncode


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
    return None


# What kind of failure a failed grade is (ADR-0053: timeouts and memory-limit failures are
# recorded by language). Only the first failing case's error is in the grader's lines.
FAILURE_KINDS = ("timed_out", "memory_limit", "wrong_output", "compile_error", "crashed", "other")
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
            g = dict(g, ok=False, grade_mismatch=f"stdout is not one grade line agreeing with exit status {code}")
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
    try:
        out, err, code = run_grader(attempt, sub, False)
    except subprocess.TimeoutExpired:
        why = f"the grader was killed after {GRADER_TIMEOUT} s"
        return {"ok": None, "harness_failure": why}, {"harness_failure": why}
    except Exception as e:  # noqa: BLE001 - a grader that cannot run is the harness's failure
        why = f"the grader failed: {type(e).__name__}: {e}"[:500]
        return {"ok": None, "harness_failure": why}, {"harness_failure": why}
    g, why = classify(out, err, code)
    detail = parse_grade(err) if not g.get("harness_failure") else {"harness_failure": why, "stderr": err[:500]}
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
                out, err, code = run_grader(attempt, os.path.join(snap, "sub"), True)
        except Exception as e:  # noqa: BLE001 - a grader timeout uses the round
            out, err, code = json.dumps({"error": f"the grader failed: {type(e).__name__}"}), str(e), None
        # The exit status is kept, so `final` can tell a round the harness could not grade.
        for name, text in (("stdout", out), ("stderr", err), ("code", str(code)),
                           ("time", time.strftime("%Y-%m-%dT%H:%M:%S%z"))):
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


def agent(args):
    attempt = os.path.abspath(args.attempt)
    tok = oauth_token(args.token_file)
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
        start = time.time()
        p = with_server(attempt, lambda: run_streamed(attempt, cmd, task, rfd, tok))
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
            "api_retry_statuses": [], "results": 0, "result": None}


def run_streamed(attempt, cmd, task, rfd, tok):
    """Run the agent's bwrap command `cmd` with `task` on stdin and append every stdout line, as
    it arrives and with the token redacted, to `<attempt>/agent.stream.jsonl` (host side: not in
    the agent's view). Returns {"code", "stream", "stderr", "tail"}."""
    state = new_stream_state()
    secret = json.dumps(tok)[1:-1]
    err_path = os.path.join(attempt, "agent.stderr")
    tail = ""
    with open(err_path, "w") as err, open(os.path.join(attempt, STREAM_FILE), "a") as out:
        try:
            proc = subprocess.Popen(cmd, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=err,
                                    text=True, pass_fds=(rfd,), env=host_env())
        finally:
            os.close(rfd)

        def feed():
            try:
                proc.stdin.write(task)
                proc.stdin.close()
            except OSError:
                pass
        threading.Thread(target=feed, daemon=True).start()
        for line in proc.stdout:
            line = line.replace(tok, "<token>").replace(secret, "<token>")
            out.write(line if line.endswith("\n") else line + "\n")
            out.flush()
            tail = (tail + line)[-8000:]
            stream_event(state, line)
        code = proc.wait()
    with open(err_path) as f:
        stderr = f.read().replace(tok, "<token>").replace(secret, "<token>")
    with open(err_path, "w") as f:
        f.write(stderr)
    return {"code": code, "stream": state, "stderr": stderr[-8000:], "tail": tail}


def parse_grade(out):
    try:
        return json.loads(out.splitlines()[0]) if out else {}
    except (ValueError, IndexError):
        return {"raw": out}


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
    with open(os.path.join(attempt, "final.json"), "w") as f:
        json.dump(res, f, indent=1)
    print(json.dumps({k: res[k] for k in ("final_ok", "first_try_ok", "rounds_used", "rounds_to_pass",
                                           "harness_failure")}))
    return 0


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


def preflight(grader, task, langs=("A", "rust", "python", "ts"), run=None):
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
    `run` replaces `run_grader_as` (tests). Returns a dict; its `ok` is the verdict."""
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
    return preflight_summary(grader, task, checks)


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


if __name__ == "__main__":
    sys.exit(main() or 0)
