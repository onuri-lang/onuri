"""Build a gate directory (TASK.md + grade) and its private bytecode bundle.

usage: build_gate.py NAME TEXT.md CHECKER.py CASES.json EXAMPLES.json GATEDIR PRIVDIR NOTES.md

- GATEDIR/NAME/TASK.md: the Python notes the benchmark gives (pilot/python/README.md, "Notes given
  to the agent"), the task text with its examples, and the agentic ending (as pilot.rs words it,
  with ./grade).
- GATEDIR/NAME/grade: a 3-line shell script that runs PRIVDIR/NAME.pyz.
- PRIVDIR/NAME.pyz: __main__.pyc (gaterun), checker.pyc, cases.z (zlib JSON). No source.
"""

import json
import os
import py_compile
import stat
import sys
import tempfile
import zipfile
import zlib

name, text, checker, cases, examples, gatedir, privdir, notes = sys.argv[1:9]
here = os.path.dirname(os.path.abspath(__file__))

ex = json.load(open(examples))  # list of [input words, output words, comment]
table = ["| input | output |", "|---|---|"]
for w, o, _ in ex:
    table.append(f"| `{' '.join(map(str, w))}` | `{' '.join(map(str, o))}` |")
comments = [f"- Example {i + 1}: {c}" for i, (_, _, c) in enumerate(ex) if c]
body = open(text).read()
i = body.index("## Examples")
body = body[:i] + "## Examples\n\nEach row gives one valid output; others may be valid too.\n\n" + "\n".join(table) + "\n\n" + "\n".join(comments) + "\n"
limits = open(os.path.join(here, "limits-para.md")).read().strip()
body = body.replace("**Limits per grade:** (the shared ADR-0054 paragraph, with this task's measured native limits.)", limits)

# The benchmark's agentic prompt for Python, as interp/src/pilot.rs (prompt_agentic, prompt_with)
# builds it: the language notes, the task text between rules, and the ending.
nt = open(notes).read()
a = nt.index("## Notes given to the agent")
e = nt.find("\n## ", a)
material = nt[a:e if e >= 0 else len(nt)].replace("## Notes given to the agent", "# Language notes", 1).strip()
modules = ("`main.py` imports the other modules of `solution/` by name (`import store`, "
           "`from store import Table`). In a module other than `main.py`, write `import host` "
           "to reach the host functions.")
start = ("Write the program as files in the directory `solution/`; the entry file is "
         "`solution/main.py`. Where the notes above say \"in one file\", this task asks for "
         "several: split the program into the files the task names, or into modules of your own "
         "choosing if it names none. " + modules)
ending = (start + "\n\n"
          "The command `grade` grades `solution/` as it is on the task's visible cases and shows "
          "only their results. You may run it at most 5 times. After you finish, the program is "
          "graded once on every case, hidden ones included. When you are done, reply with one "
          "line: done.\n")
prompt = ("You are writing one program for a programming task.\n\n" + material + "\n\n---\n\n"
          + body + "\n---\n\n" + ending)

os.makedirs(os.path.join(gatedir, name), exist_ok=True)
with open(os.path.join(gatedir, name, "TASK.md"), "w") as f:
    f.write(prompt)
os.makedirs(os.path.join(gatedir, name, "solution"), exist_ok=True)

os.makedirs(privdir, exist_ok=True)
pyz = os.path.join(privdir, name + ".pyz")
os.makedirs(os.path.join(privdir, "final"), exist_ok=True)
fpyz = os.path.join(privdir, "final", name + "-final.pyz")
allcases = json.load(open(cases))
with tempfile.TemporaryDirectory() as td:
    m = os.path.join(td, "__main__.pyc")
    c = os.path.join(td, "checker.pyc")
    py_compile.compile(os.path.join(here, "gaterun.py"), cfile=m, doraise=True)
    py_compile.compile(checker, cfile=c, doraise=True)
    # the rounds bundle holds the visible cases only; the final bundle (all cases) is not named
    # anywhere in the gate directory
    for path, data in ((pyz, {"visible": allcases["visible"], "hidden": []}), (fpyz, allcases)):
        with zipfile.ZipFile(path, "w") as z:
            z.write(m, "__main__.pyc")
            z.write(c, "checker.pyc")
            z.writestr("cases.z", zlib.compress(json.dumps(data).encode()))
g = os.path.join(gatedir, name, "grade")
with open(g, "w") as f:
    f.write("#!/bin/sh\n# Grades ./solution on the visible cases (5 rounds).\n"
            f"exec python3 -I {os.path.abspath(pyz)} rounds \"$(dirname \"$(readlink -f \"$0\")\")\"\n")
os.chmod(g, os.stat(g).st_mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)
print("built", os.path.join(gatedir, name), pyz)
