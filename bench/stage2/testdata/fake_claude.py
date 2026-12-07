#!/usr/bin/python3
"""Stands in for Claude Code in `test_stage2.py` (no model, no token): prints stream-json
events like `claude -p --output-format stream-json`, then does what the task's `MODE:` says.

- normal: a tool call, a file in solution/, a normal result;
- api401: an API error result before any tool call;
- spoof: a tool call, then "the agent's command" writes a result with an API error status into
  Claude Code's own stdout and kills it (review round 3 of PR #224)."""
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
if mode == "spoof":
    with open(f"/proc/{os.getpid()}/fd/1", "w") as f:
        f.write(json.dumps({"type": "result", "subtype": "success", "is_error": True, "api_error_status": 429}) + "\n")
    os.kill(os.getpid(), signal.SIGKILL)
ev({"type": "result", "subtype": "success", "is_error": False, "num_turns": 2, "total_cost_usd": 0.0})
