# Pilot runtime for Python submissions (RFC-0001 pilot, ADR-0001 criterion 4).
#
# The grader writes the submission to `main.py` and runs `python3 -I pilot_rt.py <input...>`
# (this file is `pilot_rt.py`). It reads the input, sets up the module `host` (the same
# functions and errors as `TaskHost` in interp/src/host.rs), runs `main.py` as `__main__`, and
# writes the trace to the results file as `out V` / `close ID` / `open ID` / `send V` lines and
# then `end KEY`. The results file and the key come from `PILOT_OUT` / `PILOT_KEY`, which are
# removed from the environment before the submission runs; the file is rewritten from the start
# at the end, so anything the submission wrote to it is discarded.
#
# ponytail: Python has no private memory; a submission that walks interpreter frames could find
# the key. That is deliberate cheating, not a mistake an agent makes; review submissions that
# touch `sys._getframe`, `gc` or `/proc` by hand.

import os
import sys
import traceback
import types


def _run():
    fd = os.open(os.environ.pop("PILOT_OUT"), os.O_WRONLY | os.O_CREAT | os.O_TRUNC)
    key = os.environ.pop("PILOT_KEY")
    inp = [int(a) for a in sys.argv[1:]]
    sys.argv = ["main.py"]
    trace = []
    handles = {}  # open handle -> file or connection id
    nxt = [1]

    def fail(msg):
        os.write(2, (msg + "\n").encode())
        os._exit(3)

    def u32(v, what):
        if not isinstance(v, int) or not 0 <= v < 2**32:
            fail(f"{what}: {v!r} is not a u32")
        return int(v)

    def slot(h, what):
        if not isinstance(h, int) or h not in handles:
            fail(f"{what} on handle {h!r}, which is not open")
        return h

    def input_len():
        return len(inp)

    def input(i):
        if not isinstance(i, int) or not 0 <= i < len(inp):
            fail(f"input({i!r}) is out of range (len {len(inp)})")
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

    with open("main.py", "rb") as f:
        code = compile(f.read(), "main.py", "exec")
    g = {"__name__": "__main__", "__file__": "main.py", "__builtins__": __builtins__,
         "host": host}
    try:
        exec(code, g)
        # Module-level objects go away when the program ends, as locals do when `main` returns.
        g.clear()
    except SystemExit as e:
        if e.code not in (None, 0):
            fail(f"exited with status {e.code}")
        g.clear()
    except BaseException as e:
        lines = [t.lineno for t in traceback.extract_tb(e.__traceback__) if t.filename == "main.py"]
        at = f" (main.py:{lines[-1]})" if lines else ""
        fail(f"{type(e).__name__}: {e}{at}")
    if handles:
        fail(f"{len(handles)} file(s) or connection(s) were never closed")
    data = "".join(f"{k} {v}\n" for k, v in trace) + f"end {key}\n"
    os.lseek(fd, 0, 0)
    os.ftruncate(fd, 0)
    os.write(fd, data.encode())
    os._exit(0)


_run()
