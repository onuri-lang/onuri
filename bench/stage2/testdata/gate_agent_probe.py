# The gate mode (#277's second judge, requirement 1): run in the AGENT's view (where Claude Code's
# Bash runs), it looks everywhere it can read for the draft's checker or cases: a `.pyz`, a cases
# file, the hidden cases' marker word, the checker's marker, in files and in the environment.
# Prints what it found, or "nothing".
import os
import sys

MARKS = [m.encode() for m in sys.argv[1:]] + [b"onuri-draft-cases", b"checker.pyz"]
found = []
for k, v in os.environ.items():
    if any(m.decode() in v or m.decode() in k for m in MARKS):
        found.append(f"env {k}")
for root in ("/",):
    for d, dirs, files in os.walk(root):
        if d.startswith(("/proc", "/sys", "/usr", "/opt/node", "/opt/rust", "/dev")):
            dirs[:] = []
            continue
        for f in files:
            p = os.path.join(d, f)
            if f.endswith(".pyz") or f.startswith("cases."):
                found.append(p)
            try:
                if os.path.getsize(p) > (4 << 20):
                    continue
                data = open(p, "rb").read()
            except OSError:
                continue
            if any(m in data for m in MARKS) and p != os.path.abspath(__file__):
                found.append(p)
print("; ".join(sorted(set(found))) or "nothing")
