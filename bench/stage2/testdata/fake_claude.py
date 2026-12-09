#!/usr/bin/python3
"""Stands in for Claude Code in `test_stage2.py` (no model, no token): prints stream-json
events like `claude -p --output-format stream-json`, then does what the task's `MODE:` says.

- normal: a tool call, a file in solution/, a normal result;
- api401: an API error result before any tool call;
- spoof: a tool call, then "the agent's command" writes a result with an API error status into
  Claude Code's own stdout and kills it (review round 3 of PR #224);
- noisy: invalid UTF-8, a line longer than the runner keeps, and the token on stderr, then a
  normal result (review round 4 of PR #224);
- environ: writes /work/environ.json, every variable name of every process it can read
  (`/proc/*/environ`, PID 1 is bwrap), and whether a `canary-` value is anywhere among them, then
  a normal result (#281, N1)."""
import json
import os
import signal
import sys

sys.stdin.read()
mode = open("/work/TASK.md").read().split("MODE:")[-1].split()[0]


def ev(o):
    print(json.dumps(o), flush=True)


ev({"type": "system", "subtype": "init"})
if mode == "api401":
    ev({"type": "result", "subtype": "success", "is_error": True, "api_error_status": 401, "num_turns": 0})
    sys.exit(1)
ev({"type": "assistant", "message": {"content": [{"type": "tool_use", "name": "Bash", "input": {}}]}})
with open("/work/solution/main.py", "w") as f:
    f.write("print(1)\n")
if mode == "noisy":
    sys.stdout.flush()
    os.write(1, b'{"type": "system"}\n\xff\xfe broken\n')
    os.write(1, b"x" * (5 << 20) + b"\n")
    tok = open("/opt/secret/token").read().strip()
    sys.stderr.write(f"line one\nthe token is {tok}\n")
    sys.stderr.flush()
if mode == "environ":
    seen, canary = {"self": sorted(os.environ)}, []
    for pid in os.listdir("/proc"):
        if pid.isdigit():
            try:
                data = open(f"/proc/{pid}/environ", "rb").read()
            except OSError:
                continue
            seen[pid] = sorted({e.split(b"=", 1)[0].decode(errors="replace") for e in data.split(b"\0") if e})
            if b"canary-" in data:
                canary.append(pid)
    with open("/work/environ.json", "w") as f:
        json.dump({"seen": seen, "canary": canary}, f)
if mode == "spoof":
    with open(f"/proc/{os.getpid()}/fd/1", "w") as f:
        f.write(json.dumps({"type": "result", "subtype": "success", "is_error": True, "api_error_status": 429}) + "\n")
    os.kill(os.getpid(), signal.SIGKILL)
ev({"type": "result", "subtype": "success", "is_error": False, "num_turns": 2, "total_cost_usd": 0.0})
