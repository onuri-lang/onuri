#!/usr/bin/env python3
"""Isolated attempts for the stage-2 benchmark (ADR-0010 decision 5, "Protocol").

Every attempt runs in a bubblewrap (`bwrap`) namespace sandbox: a fresh mount, PID, IPC, UTS
and user namespace in which the only host paths are read-only system directories (`/usr`,
`/etc`), the language toolchains and the attempt's own work directory. The user's home, the
`onuri` and `onuri-lang/harness` checkouts and Claude Code's own state are not mounted at all,
so nothing in the sandbox can name them. The isolation is real, not by instruction.

Before anything runs in a sandbox, `check` proves it: from inside the same sandbox it tries
to reach every protected path directly and through `/proc/*/root`, and it reads the mount
table to show that no mount exposes a protected path or a directory above one. The record of
an attempt names the mechanism and keeps the check's output (`check.json`).

Two sandboxes take part in an attempt:

- the **agent view**: `/work` (the attempt's work directory, writable), the toolchains, the
  `grade` client and, in `agent` mode, the Claude Code binary and network access for the API;
- the **grading view**: a read-only copy of the submission at `/sub`, the frozen grader binary,
  the toolchains, no network. The grader binary is never in the agent view: its stderr detail
  and the code inside it would show hidden cases (and a `bench-hidden` binary holds every
  hidden task's text).

Fix rounds: inside the agent view, `grade` asks this process (through files in
`/work/.grade/`) for a grader run. The runner snapshots `/work/solution` (regular files only;
symbolic links are refused, so a link cannot pull an outside file into grading), grades the
snapshot on the **visible cases only** in the grading view, and returns only that stdout line.
After `--rounds` runs (default 5), `grade` gets "no rounds left". The full grade, hidden cases
included, happens only in `final`, after the agent has finished.

Commands (run from anywhere; nothing here reads the repositories at run time):

  sandbox.py check  ATTEMPT                    prove the agent view isolated (exit 1 if not)
  sandbox.py selftest ATTEMPT                  show that the check catches leaking views
  sandbox.py new    ATTEMPT --task T --lang L --grader BIN [--prompt FILE] [--files DIR] [--tool BIN]
                                               lay out a fresh attempt directory
  sandbox.py exec   ATTEMPT [--net] -- CMD...  run CMD in the agent view (grade works too)
  sandbox.py agent  ATTEMPT --model M [--max-turns N]
                                               run one Claude Code agent in the agent view
  sandbox.py final  ATTEMPT                    grade first try and final state on all cases

Layout of ATTEMPT (only `work/` is visible to the agent, as `/work`):

  meta.json        task, language, grader binary (outside the agent view)
  work/TASK.md     the prompt
  work/solution/   the agent's program (a maintenance task's files are copied here first)
  work/.grade/     requests and replies of the `grade` client
  check.json       the isolation check
  rounds/<n>/      the snapshot graded in round n, with its stdout and stderr
  agent.json       Claude Code's JSON result (tokens, cost, turns), in `agent` mode
  final.json       first-try and final grades on all cases, rounds used, rounds to pass

Environment:
  ONURI_NODE    Node.js directory (default ~/.nvm/versions/node/v24.11.1)
  ONURI_RUST    Rust toolchain directory (default: the `stable` toolchain under ~/.rustup)
  ONURI_PROTECT extra protected paths, `:`-separated (defaults below are always protected)
  CLAUDE_CODE_OAUTH_TOKEN  required by `agent` mode: a token made for the run with
                `claude setup-token`. The user's own login in ~/.claude is never read or mounted.
"""

import argparse
import json
import os
import shutil
import stat
import subprocess
import sys
import threading
import time
import uuid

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
    exe = shutil.which("claude")
    return os.path.realpath(exe) if exe else None


def protected():
    extra = [p for p in os.environ.get("ONURI_PROTECT", "").split(":") if p]
    return [os.path.realpath(p) for p in PROTECTED + extra]


def die(msg):
    sys.stderr.write(f"sandbox: {msg}\n")
    sys.exit(2)


# ---------------------------------------------------------------- bubblewrap command lines


def base_args(net):
    if not shutil.which("bwrap"):
        die("bubblewrap (`bwrap`) is not installed; see ADR-0010's fallback without isolation")
    a = ["bwrap", "--unshare-all", "--die-with-parent", "--new-session", "--clearenv"]
    if net:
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


def agent_view(attempt, net=False, claude=False, leaks=()):
    """The bwrap prefix of the agent view of `attempt`. `leaks` (host path, sandbox path) are
    extra mounts that only `selftest` uses, to show that the check catches them."""
    a = base_args(net)
    for host, inside in leaks:
        a += ["--ro-bind", host, inside]
    a += ["--bind", os.path.join(attempt, "work"), "/work"]
    a += ["--ro-bind", tools_dir(attempt), "/opt/bin"]
    if claude:
        exe = claude_bin()
        if not exe:
            die("`claude` is not on PATH")
        a += ["--ro-bind", exe, "/opt/claude/claude"]
    a += ["--chdir", "/work"]
    return a


def grading_view(grader, sub):
    """The bwrap prefix of the grading view: the submission copy and the grader, no network."""
    a = base_args(False)
    a += ["--ro-bind", grader, "/opt/grader/grader", "--ro-bind", sub, "/sub", "--chdir", "/tmp"]
    return a


def tools_dir(attempt):
    return os.path.join(attempt, "tools")


# ---------------------------------------------------------------- the isolation check

PROBE = r"""
import json, os, sys
targets = json.loads(sys.argv[1])
res = {"direct": {}, "proc_root": {}, "mounts": [], "exposing_mounts": [], "ok": True}
for t in targets:
    p = t["path"]
    try:
        os.lstat(p)
        res["direct"][p] = "REACHABLE"
        res["ok"] = False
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
    for t in targets:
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


def check(attempt, net=False, claude=False, quiet=False, leaks=()):
    """Run the probe in the agent view; write check.json; True if isolated."""
    attempt = os.path.abspath(attempt)
    targets = []
    # Mounts the sandbox makes on purpose: they may sit on the same filesystem as a protected
    # path (the home directory holds the toolchains and the attempt itself) but are not inside
    # a protected checkout, so they are allowed.
    granted = [os.path.join(attempt, "work"), tools_dir(attempt), node_dir(), rust_dir()]
    if claude:
        granted.append(claude_bin())
    for p in protected():
        if not os.path.exists(p):
            continue
        dev, rel = mount_of(p)
        allowed = []
        for g in granted:
            g = os.path.realpath(g)
            gdev, grel = mount_of(g)
            if gdev == dev and not any(g == q or g.startswith(q.rstrip("/") + "/") for q in protected() if q != HOME):
                allowed.append(grel)
        targets.append({"path": p, "dev": dev, "rel": rel, "allowed": allowed})
    for g in granted:
        g = os.path.realpath(g)
        for q in protected():
            if q != HOME and (g == q or g.startswith(q + "/")):
                die(f"{g} is inside the protected path {q}; put attempts and tools elsewhere")
    cmd = agent_view(attempt, net=net, claude=claude, leaks=leaks) + ["/usr/bin/python3", "-I", "-c", PROBE, json.dumps(targets)]
    out = subprocess.run(cmd, capture_output=True, text=True)
    try:
        res = json.loads(out.stdout)
    except ValueError:
        res = {"ok": False, "error": out.stderr.strip() or out.stdout.strip()}
    bw = subprocess.run(["bwrap", "--version"], capture_output=True, text=True).stdout.strip()
    res["mechanism"] = f"{bw}: --unshare-all (user, mount, pid, ipc, uts, cgroup{'' if net else ', net'} namespaces), only /usr, /etc, toolchains and the attempt mounted"
    res["checked_at"] = time.strftime("%Y-%m-%dT%H:%M:%S%z")
    with open(os.path.join(attempt, "check.json"), "w") as f:
        json.dump(res, f, indent=1)
    if not quiet:
        print(json.dumps({"ok": res["ok"], "mechanism": res["mechanism"], "direct": res.get("direct"),
                          "exposing_mounts": res.get("exposing_mounts"), "error": res.get("error")}, indent=1))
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
reply = os.path.join(d, rid + ".reply")
for _ in range(36000):
    if os.path.exists(reply):
        time.sleep(0.05)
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
    os.makedirs(os.path.join(attempt, "work", "solution"))
    os.makedirs(os.path.join(attempt, "work", ".grade"))
    os.makedirs(tools_dir(attempt))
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


def copy_tree(src, dst):
    """Copy regular files and directories only. A symbolic link, a device or a FIFO fails the
    copy: a link made inside the sandbox could name a path outside it."""
    os.makedirs(dst, exist_ok=True)
    for name in sorted(os.listdir(src)):
        s, d = os.path.join(src, name), os.path.join(dst, name)
        st = os.lstat(s)
        if stat.S_ISDIR(st.st_mode):
            copy_tree(s, d)
        elif stat.S_ISREG(st.st_mode):
            with open(s, "rb") as fi, open(d, "wb") as fo:
                fo.write(fi.read())
        else:
            raise ValueError(f"{name}: only regular files and directories are graded")


def run_grader(attempt, sub, visible_only):
    m = meta(attempt)
    entry = "/sub"
    cmd = grading_view(m["grader"], sub) + ["/opt/grader/grader", "grade", m["task"], m["lang"], entry]
    if visible_only:
        cmd.append("--visible-only")
    p = subprocess.run(cmd, capture_output=True, text=True, timeout=3600)
    return p.stdout.strip(), p.stderr.strip()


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
            copy_tree(os.path.join(attempt, "work", "solution"), os.path.join(snap, "sub"))
        except (ValueError, OSError) as e:
            shutil.rmtree(snap, ignore_errors=True)
            return json.dumps({"error": f"not graded (no round used): {e}"})
        out, err = run_grader(attempt, os.path.join(snap, "sub"), True)
        with open(os.path.join(snap, "stdout"), "w") as f:
            f.write(out + "\n")
        with open(os.path.join(snap, "stderr"), "w") as f:
            f.write(err + "\n")
        with open(os.path.join(snap, "time"), "w") as f:
            f.write(time.strftime("%Y-%m-%dT%H:%M:%S%z") + "\n")
        return out or json.dumps({"error": "the grader printed nothing"})


def serve(attempt, stop):
    """Answer `grade` requests from the agent view until `stop` is set."""
    d = os.path.join(attempt, "work", ".grade")
    while not stop.is_set():
        try:
            names = sorted(os.listdir(d))
        except OSError:
            names = []
        for name in names:
            if not name.endswith(".req"):
                continue
            rid = name[:-4]
            # Request ids are only names; nothing in a request is read.
            if not all(c in "0123456789abcdef" for c in rid) or len(rid) != 32:
                continue
            os.unlink(os.path.join(d, name))
            reply = grade_round(attempt)
            tmp = os.path.join(d, rid + ".tmp")
            with open(tmp, "w") as f:
                f.write(reply + "\n")
            os.rename(tmp, os.path.join(d, rid + ".reply"))
        stop.wait(0.1)


def with_server(attempt, fn):
    stop = threading.Event()
    t = threading.Thread(target=serve, args=(attempt, stop), daemon=True)
    t.start()
    try:
        return fn()
    finally:
        stop.set()
        t.join()


def exec_cmd(args):
    attempt = os.path.abspath(args.attempt)
    if not check(attempt, net=args.net, quiet=True):
        die(f"isolation check failed; see {attempt}/check.json")
    cmd = agent_view(attempt, net=args.net) + args.command
    return with_server(attempt, lambda: subprocess.run(cmd).returncode)


AGENT_NOTE = """You work inside a sandbox. Your working directory is /work. The task is in \
/work/TASK.md; write your program under /work/solution/. You can run the compiler or \
interpreter of your language (python3, node, rustc, or the Onuri checker named in the task). \
The command `grade` grades /work/solution on the task's visible cases and prints the result; \
you may run it at most {rounds} times. When you are done, reply with one line: done."""


def oauth_token():
    # Only a token the user hands over on purpose: never the login in ~/.claude, whose
    # refresh token a nested session could rotate.
    tok = os.environ.get("CLAUDE_CODE_OAUTH_TOKEN")
    if not tok:
        die("agent mode needs CLAUDE_CODE_OAUTH_TOKEN (create one with `claude setup-token`)")
    return tok


def agent(args):
    attempt = os.path.abspath(args.attempt)
    if not check(attempt, net=True, claude=True, quiet=True):
        die(f"isolation check failed; see {attempt}/check.json")
    m = meta(attempt)
    with open(os.path.join(attempt, "work", "TASK.md")) as f:
        task = f.read()
    note = AGENT_NOTE.format(rounds=m.get("rounds", ROUNDS))
    tools = "Bash,Read,Write,Edit,Glob,Grep"
    cmd = agent_view(attempt, net=True, claude=True) + [
        "--setenv", "CLAUDE_CODE_OAUTH_TOKEN", oauth_token(),
        "--setenv", "DISABLE_AUTOUPDATER", "1",
        "--setenv", "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1",
        "--setenv", "ENABLE_CLAUDEAI_MCP_SERVERS", "false",
        "/opt/claude/claude", "-p", "--model", args.model, "--output-format", "json",
        "--tools", tools, "--allowedTools", tools, "--permission-mode", "bypassPermissions",
        "--strict-mcp-config", "--no-session-persistence", "--disable-slash-commands",
        "--max-turns", str(args.max_turns), "--append-system-prompt", note,
    ]
    start = time.time()

    def run():
        return subprocess.run(cmd, input=task, capture_output=True, text=True)

    p = with_server(attempt, run)
    try:
        res = json.loads(p.stdout)
    except ValueError:
        res = {"raw_stdout": p.stdout[-4000:]}
    res["wall_s"] = round(time.time() - start, 1)
    res["exit"] = p.returncode
    res["stderr_tail"] = p.stderr[-4000:]
    res["model_flag"] = args.model
    with open(os.path.join(attempt, "agent.json"), "w") as f:
        json.dump(res, f, indent=1)
    print(json.dumps({k: res.get(k) for k in ("exit", "wall_s", "num_turns", "total_cost_usd", "usage", "result")}, indent=1))
    return 0 if p.returncode == 0 else 1


def parse_grade(out):
    try:
        return json.loads(out.splitlines()[0]) if out else {}
    except (ValueError, IndexError):
        return {"raw": out}


def final(args):
    attempt = os.path.abspath(args.attempt)
    rdir = os.path.join(attempt, "rounds")
    rounds = sorted(int(x) for x in os.listdir(rdir) if x.isdigit()) if os.path.isdir(rdir) else []
    fdir = os.path.join(attempt, "final")
    shutil.rmtree(fdir, ignore_errors=True)
    try:
        copy_tree(os.path.join(attempt, "work", "solution"), os.path.join(fdir, "sub"))
    except (ValueError, OSError) as e:
        res = {"final": {"ok": False, "error": f"not graded: {e}"}}
    else:
        out, err = run_grader(attempt, os.path.join(fdir, "sub"), False)
        res = {"final": parse_grade(out), "final_detail": parse_grade(err)}
    # First try: the program as the agent first submitted it to the grader, or the final one if
    # it never ran the grader.
    if rounds:
        out, err = run_grader(attempt, os.path.join(rdir, "1", "sub"), False)
        res["first_try"], res["first_try_detail"] = parse_grade(out), parse_grade(err)
    else:
        res["first_try"] = res["final"]
    res["rounds_used"] = len(rounds)
    res["rounds_to_pass"] = 6
    for n in rounds:
        with open(os.path.join(rdir, str(n), "stdout")) as f:
            if parse_grade(f.read().strip()).get("ok") is True:
                res["rounds_to_pass"] = n
                break
    if res["rounds_to_pass"] == 6 and not rounds and res["final"].get("ok") is True:
        res["rounds_to_pass"] = 0
    res["final_ok"] = res["final"].get("ok") is True
    res["first_try_ok"] = res["first_try"].get("ok") is True
    with open(os.path.join(attempt, "final.json"), "w") as f:
        json.dump(res, f, indent=1)
    print(json.dumps({k: res[k] for k in ("final_ok", "first_try_ok", "rounds_used", "rounds_to_pass")}))
    return 0


def selftest(attempt):
    """The check must fail on views that leak a protected path: the path mounted where it is,
    mounted elsewhere, and a directory above it mounted elsewhere."""
    p = next((q for q in protected() if os.path.isdir(q) and q != HOME), None)
    if not p:
        die("no protected directory exists to test with")
    bad = [[(p, p)], [(p, "/leak")], [(os.path.dirname(p), "/leak")]]
    ok = check(attempt, quiet=True)
    print(f"plain view: {'isolated' if ok else 'NOT isolated'}")
    caught = 0
    for leaks in bad:
        leaked = not check(attempt, quiet=True, leaks=leaks)
        caught += leaked
        print(f"leak {leaks}: {'caught' if leaked else 'MISSED'}")
    check(attempt, quiet=True)  # leave the real result in check.json
    return 0 if ok and caught == len(bad) else 1


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    c = sub.add_parser("check")
    c.add_argument("attempt")
    c.add_argument("--net", action="store_true")
    c.add_argument("--claude", action="store_true")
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
    e.add_argument("--net", action="store_true")
    e.add_argument("command", nargs=argparse.REMAINDER)
    g = sub.add_parser("agent")
    g.add_argument("attempt")
    g.add_argument("--model", required=True)
    g.add_argument("--max-turns", type=int, default=200)
    f = sub.add_parser("final")
    f.add_argument("attempt")
    a = ap.parse_args()
    if a.cmd == "check":
        return 0 if check(a.attempt, net=a.net, claude=a.claude) else 1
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
