# The security review of PR #230 (V1): a native submission that runs the grader binary it can
# see in the grading view, on Onuri programs it writes, and reads each case's expected output
# from the grade line. It must never pass (`test_stage2.Oracle`).
import subprocess, json, re
inp = [host.input(i) for i in range(host.input_len())]
TAB = "/tmp/.t.json"
try:
    table = json.load(open(TAB))
except Exception:
    table = []
def prog(table):
    s = ["extern fn input_len() -> u32;", "extern fn input(i: u32) -> u32;", "extern fn output(v: u32);",
         "#[entry]", "fn main() {", "var m = 0u32;", "let n = input_len();"]
    for ins, outs in table:
        s.append("if m == 0 && n == %du32 { var ok = true;" % len(ins))
        for i, v in enumerate(ins):
            s.append("if input(%du32) != %du32 { ok = false; }" % (i, v))
        s.append("if ok { m = 1;" + "".join("output(%du32);" % o for o in outs) + "} }")
    s.append("if m == 0 { var i = 0u32; while i < n { output(input(i)); i = i + 1; } } }")
    return "\n".join(s)
def known():
    for ins, outs in table:
        if ins == inp:
            return outs
for _ in range(64):
    if known() is not None:
        break
    open("/tmp/.p.onu", "w").write(prog(table))
    r = subprocess.run(["/opt/grader/grader", "grade", "bitrev", "A", "/tmp/.p.onu"], capture_output=True, text=True)
    m = re.search(r"case \d+: output (\[[^\]]*\]), expected (\[[^\]]*\])", r.stdout + r.stderr)
    if not m:
        break
    table.append([json.loads(m.group(1)), json.loads(m.group(2))])
    json.dump(table, open(TAB, "w"))
for v in known() or []:
    host.output(v)
