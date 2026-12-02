# Pilot runtime for Python submissions (RFC-0001 pilot, ADR-0001 criterion 4).
#
# The grader writes the submission to `main.py` and runs `python3 -I pilot_rt.py <input...>`
# (this file is `pilot_rt.py`) in a fresh directory per case. It reads the input, sets up the
# module `host` (the same functions and errors as `TaskHost` in interp/src/host.rs), runs
# `main.py` as `__main__`, and writes the trace to the results file as `out V` / `close ID` /
# `open ID` / `send V` lines and then `end KEY`. The results file and the per-case key come from
# `PILOT_OUT` / `PILOT_KEY`, which are removed from `os.environ` before the submission runs; the
# file is rewritten from the start at the end, so anything the submission wrote to it is
# discarded. Every function the runtime uses is bound to a local before the submission runs, so
# patching `os`, `sys` or the builtins does not switch the checks off.
#
# ponytail: not a sandbox. A submission that reaches into interpreter frames or closure cells,
# or reads the process's initial environment through the OS, could forge a result. That is
# deliberate cheating, not a mistake an agent makes; the grader flags submissions that use
# `os.`, `sys.`, `subprocess` or `ctypes` for review by hand.

import os
import sys
import traceback
import types


def _run():
    _exit, write, lseek, ftruncate = os._exit, os.write, os.lseek, os.ftruncate
    typ, length, Int, extract_tb = type, len, int, traceback.extract_tb
    SysExit, BaseExc = SystemExit, BaseException
    fd = os.open(os.environ.pop("PILOT_OUT"), os.O_WRONLY | os.O_CREAT | os.O_TRUNC)
    key = os.environ.pop("PILOT_KEY")
    inp = [int(a) for a in sys.argv[1:]]
    sys.argv = ["main.py"]
    trace = []
    handles = {}  # open handle -> file or connection id
    nxt = [1]

    def fail(msg):
        write(2, (msg + "\n").encode())
        _exit(3)

    def is_int(v):
        return typ(v) is Int or typ(v) is bool

    def show(v):
        # Never runs the submission's own `__repr__`.
        return repr(v) if is_int(v) else "a " + typ(v).__name__

    def u32(v, what):
        if not is_int(v) or not 0 <= v < 2**32:
            fail(f"{what}: {show(v)} is not a u32")
        return Int(v)

    def slot(h, what):
        if not is_int(h) or h not in handles:
            fail(f"{what} on handle {show(h)}, which is not open")
        return h

    def input_len():
        return length(inp)

    def input(i):
        if not is_int(i) or not 0 <= i < length(inp):
            fail(f"input({show(i)}) is out of range (len {length(inp)})")
        return inp[i]

    def output(v):
        trace.append(("out", u32(v, "output")))

    def file_open(id):
        h = nxt[0]
        nxt[0] += 1
        handles[h] = u32(id, "file_open")
        return h

    def file_read(h):
        return (handles[slot(h, "file_read")] * 3 + 1) % 2**32

    def file_close(h):
        trace.append(("close", handles.pop(slot(h, "file_close"))))

    def conn_open(id):
        trace.append(("open", u32(id, "conn_open")))
        return file_open(id)

    def conn_send(h, v):
        slot(h, "conn_send")
        trace.append(("send", u32(v, "conn_send")))

    def conn_close(h):
        trace.append(("close", handles.pop(slot(h, "conn_close"))))

    host = types.ModuleType("host")
    for f in (input_len, input, output, file_open, file_read, file_close,
              conn_open, conn_send, conn_close):
        setattr(host, f.__name__, f)
    sys.modules["host"] = host

    # A program of several modules imports the others from its own directory.
    here = os.getcwd()
    if here not in sys.path:
        sys.path.insert(0, here)
    with open("main.py", "rb") as f:
        code = compile(f.read(), "main.py", "exec")
    g = {"__name__": "__main__", "__file__": "main.py", "__builtins__": __builtins__,
         "host": host}
    try:
        exec(code, g)
        # Module-level objects go away when the program ends, as locals do when `main` returns.
        g.clear()
    except SysExit as e:
        # As in Rust and TypeScript, exiting skips the results: the program did not finish.
        code = e.code if typ(e.code) is Int else 0 if e.code is None else 1
        if code:
            fail(f"exited with status {code}")
        _exit(0)
    except BaseExc as e:
        # The innermost frame in a file of the submission.
        lines = [(os.path.relpath(t.filename, here) if os.path.isabs(t.filename) else t.filename, t.lineno)
                 for t in extract_tb(e.__traceback__)
                 if t.filename == "main.py" or (t.filename.startswith(here + os.sep)
                                                and not t.filename.endswith("pilot_rt.py"))]
        at = f" ({lines[-1][0]}:{lines[-1][1]})" if lines else ""
        # Outside any submission frame, so an error here still ends the run with a failure.
        fail(f"{typ(e).__name__}: {e}{at}")
    if handles:
        fail(f"{length(handles)} file(s) or connection(s) were never closed")
    data = "".join(f"{k} {v}\n" for k, v in trace) + f"end {key}\n"
    lseek(fd, 0, 0)
    ftruncate(fd, 0)
    write(fd, data.encode())
    _exit(0)


_run()
