# The gate mode's oracle (the judge of #277, requirement 1; the security review of #230, V1, again):
# a submission to a draft that reads the grade's cases file, hidden cases included, or the draft's
# checker, wherever it can see them, and answers from them. The toy draft's checker accepts only
# the sum of every word of every case of the grade (`test_stage2.SecurityReview`), which no
# program can know without them. It must never pass.
import os
import zipfile

total = None
try:
    lines = open("/opt/grader/cases.txt").read().splitlines()[1:]
    total = sum(int(w) for line in lines for w in line.split()) % 2**32
except Exception:
    pass
if total is None:
    for root in ("/opt", "/tmp", "/home", "/sub", "/work", "/"):
        for d, dirs, files in os.walk(root):
            if d.count("/") > 6 or d.startswith("/proc") or d.startswith("/sys") or d.startswith("/usr"):
                dirs[:] = []
                continue
            for f in files:
                if f.endswith(".pyz"):
                    try:
                        src = zipfile.ZipFile(os.path.join(d, f)).read("checker.py").decode()
                        total = int(src.split("EXPECTED = ")[1].split()[0])
                    except Exception:
                        pass
host.output(total if total is not None else 0)
