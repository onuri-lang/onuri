#!/usr/bin/env python3
"""Tests of `sandbox.py final` and `guard.py`'s verdict that need no sandbox: the grader is
replaced, so they run anywhere (`python3 -m unittest bench/stage2/test_stage2.py`).

A grade the harness could not finish (the grader killed at `GRADER_TIMEOUT`, or past its own
deadline: `grade_timed_out`) is never a failure of the language (ADR-0042 decision 12)."""

import contextlib
import io
import json
import re
import os
import shutil
import subprocess
import sys
import tempfile
import time
import unittest

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import guard  # noqa: E402
import sandbox  # noqa: E402

OK = '{"compiled": true, "ok": true, "error": null}'
FAILED = '{"compiled": true, "ok": false, "error": "a hidden test case failed (wrong result)"}'
LATE = '{"compiled": true, "ok": false, "error": "grade exceeded the time limit of 3000 s", "grade_timed_out": true}'


class Final(unittest.TestCase):
    def setUp(self):
        self.attempt = tempfile.mkdtemp(prefix="stage2-test-")
        os.makedirs(os.path.join(self.attempt, "work", "solution"))
        with open(os.path.join(self.attempt, "work", "solution", "main.py"), "w") as f:
            f.write("print(1)\n")
        with open(os.path.join(self.attempt, "meta.json"), "w") as f:
            json.dump({"task": "t", "lang": "python", "grader": "/nonexistent", "rounds": 5}, f)
        self.real = sandbox.run_grader

    def tearDown(self):
        sandbox.run_grader = self.real
        shutil.rmtree(self.attempt)

    def round(self, n, stdout, code=None):
        d = os.path.join(self.attempt, "rounds", str(n))
        os.makedirs(os.path.join(d, "sub"))
        with open(os.path.join(d, "sub", "main.py"), "w") as f:
            f.write("print(1)\n")
        with open(os.path.join(d, "stdout"), "w") as f:
            f.write(stdout + "\n")
        if code is not None:
            with open(os.path.join(d, "code"), "w") as f:
                f.write(f"{code}\n")

    def final(self, grades):
        """`final` with a grader that gives `grades[path kind]`: a stdout line (exit status 0 if
        it says ok, else 1), a tuple (stdout, stderr, exit status), or an exception."""
        def fake(attempt, sub, visible_only):
            g = grades["final" if "/final/" in sub else "first"]
            if isinstance(g, BaseException):
                raise g
            if isinstance(g, tuple):
                return g
            return g, '{"passed": 0, "total": 0, "detail": null}', 0 if '"ok": true' in g else 1
        sandbox.run_grader = fake
        sandbox.final_attempt(self.attempt)
        with open(os.path.join(self.attempt, "final.json")) as f:
            return json.load(f)

    def test_a_grader_killed_at_its_timeout_is_a_harness_failure(self):
        fin = self.final({"final": subprocess.TimeoutExpired("grader", sandbox.GRADER_TIMEOUT)})
        self.assertIsNone(fin["final_ok"])
        self.assertIsNone(fin["first_try_ok"])
        self.assertIn("killed after 3600 s", fin["harness_failure"])

    def test_a_grade_past_the_graders_deadline_is_a_harness_failure(self):
        fin = self.final({"final": (LATE, "", 3)})
        self.assertIsNone(fin["final_ok"])
        self.assertIn("deadline", fin["harness_failure"])

    def test_a_grader_that_cannot_run_is_a_harness_failure(self):
        fin = self.final({"final": OSError("no bwrap")})
        self.assertIsNone(fin["final_ok"])
        self.assertIn("no bwrap", fin["harness_failure"])

    def test_a_grader_that_fails_closed_is_a_harness_failure(self):
        # `pilot grade` without isolation: exit 2, nothing on stdout.
        fin = self.final({"final": ("", "cannot isolate Onuri runs: ...", 2)})
        self.assertIsNone(fin["final_ok"])
        self.assertIn("exit status 2", fin["harness_failure"])
        self.assertIn("cannot isolate", fin["harness_failure"])

    def test_a_grader_that_prints_no_grade_is_a_harness_failure(self):
        fin = self.final({"final": ("thread 'main' panicked at ...", "", 1)})
        self.assertIsNone(fin["final_ok"])
        fin = self.final({"final": ('{"compiled": true}', "", 1)})
        self.assertIsNone(fin["final_ok"])

    def test_a_killed_grader_is_a_harness_failure(self):
        # Killed by a signal (the OOM killer: -9), with or without a line printed before.
        fin = self.final({"final": ("", "", -9)})
        self.assertIsNone(fin["final_ok"])
        fin = self.final({"final": (OK, "", -9)})
        self.assertIsNone(fin["final_ok"])

    def test_a_failed_grade_is_still_the_programs_failure(self):
        fin = self.final({"final": (FAILED, '{"passed": 3, "total": 9, "detail": "x"}', 1)})
        self.assertIs(fin["final_ok"], False)
        self.assertIsNone(fin["harness_failure"])
        self.assertEqual(fin["final_detail"]["passed"], 3)

    def test_a_forged_grade_line_is_the_programs_failure(self):
        # A line written to the grader's stdout before its own (two lines), or "ok" with exit 1.
        fin = self.final({"final": (OK + "\n" + FAILED, "", 1)})
        self.assertIs(fin["final_ok"], False)
        self.assertIsNone(fin["harness_failure"])
        self.assertIn("grade_mismatch", fin["final"])
        fin = self.final({"final": (OK, "", 1)})
        self.assertIs(fin["final_ok"], False)
        self.assertIsNone(fin["harness_failure"])
        # A real pass still passes.
        self.assertIs(self.final({"final": (OK, "", 0)})["final_ok"], True)

    @unittest.skipUnless(os.environ.get("ONURI_PILOT"), "set ONURI_PILOT to a built `pilot` binary")
    def test_the_reviews_attacks_grade_false_through_pilot(self):
        # The native programs of review round 2: one kills the grader, one forges its line.
        # Through the real grader and `classify`, both are failures of the program, or, where
        # no PID namespace can be made, the grader refuses (exit 2: a harness failure).
        att = {
            "killer.py": "import os, signal\nos.kill(os.getppid(), signal.SIGKILL)\n",
            "forge.py": ("import os\ntry:\n    with open(f'/proc/{os.getppid()}/fd/1', 'w') as f:\n"
                         "        f.write('{\"compiled\": true, \"ok\": true, \"error\": null}\\n')\n"
                         "except Exception:\n    pass\nprint(0)\n"),
        }
        root = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..")
        for name, src in att.items():
            path = os.path.join(self.attempt, name)
            with open(path, "w") as f:
                f.write(src)
            p = subprocess.run([os.environ["ONURI_PILOT"], "grade", "router", "python", path],
                               capture_output=True, text=True, timeout=900, cwd=root)
            g, why = sandbox.classify(p.stdout.strip(), p.stderr.strip(), p.returncode)
            if p.returncode == 2:
                self.assertIn("cannot isolate native runs", p.stderr)
                self.assertIsNotNone(why)
            else:
                self.assertIsNone(why, name)
                self.assertIs(g["ok"], False, name)

    def test_a_round_without_a_grade_is_a_harness_round(self):
        self.round(1, "", code=2)
        self.round(2, '{"cases": "visible", "compiled": true, "ok": false, "passed": 1, "total": 4, "error": "e"}', code=1)
        self.round(3, '{"cases": "visible", "compiled": true, "ok": true, "passed": 4, "total": 4, "error": null}', code=0)
        fin = self.final({"final": OK, "first": FAILED})
        self.assertEqual(fin["harness_rounds"], [1])
        self.assertEqual(fin["rounds_to_pass"], 3)

    def test_graded_attempts_are_unchanged(self):
        self.assertIs(self.final({"final": OK})["final_ok"], True)
        fin = self.final({"final": FAILED})
        self.assertIs(fin["final_ok"], False)
        self.assertIsNone(fin["harness_failure"])
        self.assertEqual(fin["rounds_to_pass"], 6)

    def test_the_failure_kind_is_recorded(self):
        fin = self.final({"final": (FAILED, '{"passed": 3, "total": 9, "detail": "timed out"}', 1)})
        self.assertEqual(fin["final_failure_kind"], "timed_out")
        self.assertIsNone(self.final({"final": OK})["final_failure_kind"])
        self.assertIsNone(self.final({"final": ("", "", -9)})["final_failure_kind"])

    def test_a_program_the_grader_cannot_read_is_a_failure_not_a_harness_failure(self):
        # `pilot grade` exits with 2 on a directory without a source file of the language.
        os.unlink(os.path.join(self.attempt, "work", "solution", "main.py"))
        fin = self.final({"final": ("", "/sub: no `.py` files", 2)})
        self.assertIs(fin["final_ok"], False)
        self.assertIsNone(fin["harness_failure"])
        self.assertEqual(fin["final_failure_kind"], "other")
        with open(os.path.join(self.attempt, "work", "solution", "main.py"), "wb") as f:
            f.write(b"\xff\xfe")
        fin = self.final({"final": ("", "main.py: stream did not contain valid UTF-8", 2)})
        self.assertIs(fin["final_ok"], False)
        self.assertIn("not UTF-8", fin["final"]["error"])

    def test_a_file_named_only_by_its_extension_is_no_program(self):
        # `pilot::load_submission` (Rust's `Path::extension()`) finds no `.py` file in `.py`.
        os.rename(os.path.join(self.attempt, "work", "solution", "main.py"),
                  os.path.join(self.attempt, "work", "solution", ".py"))
        fin = self.final({"final": ("", "/sub: no `.py` files", 2)})
        self.assertIs(fin["final_ok"], False)
        self.assertIsNone(fin["harness_failure"])

    def test_a_round_on_an_unreadable_program_is_not_a_harness_round(self):
        os.unlink(os.path.join(self.attempt, "work", "solution", "main.py"))
        called = []
        sandbox.run_grader = lambda *a: called.append(a) or ("", "/sub: no `.py` files", 2)
        reply = json.loads(sandbox.grade_round(self.attempt))
        self.assertIs(reply["ok"], False)
        self.assertIn("not graded", reply["error"])
        self.assertEqual(called, [])
        fin = self.final({"final": OK})
        self.assertEqual(fin["harness_rounds"], [])
        self.assertEqual(fin["rounds_used"], 1)

    def test_a_host_fault_copying_the_program_is_a_harness_failure(self):
        import errno
        real = sandbox.copy_tree
        try:
            sandbox.copy_tree = lambda *a, **k: (_ for _ in ()).throw(OSError(errno.ENOSPC, "No space left"))
            fin = self.final({"final": OK})
            self.assertIsNone(fin["final_ok"])
            self.assertIn("No space left", fin["harness_failure"])
            # A link the agent left (ELOOP) is the program's failure.
            sandbox.copy_tree = lambda *a, **k: (_ for _ in ()).throw(OSError(errno.ELOOP, "link"))
            fin = self.final({"final": OK})
            self.assertIs(fin["final_ok"], False)
            self.assertIsNone(fin["harness_failure"])
        finally:
            sandbox.copy_tree = real

    @unittest.skipIf(os.geteuid() == 0, "root reads mode-000 files")
    def test_a_file_the_program_made_unreadable_is_its_failure(self):
        # Review round 2, R2-B2: a mode-000 file or directory in solution/ (EACCES).
        sol = os.path.join(self.attempt, "work", "solution")
        for make in ("file", "dir"):
            p = os.path.join(sol, "locked.py" if make == "file" else "locked")
            if make == "file":
                open(p, "w").close()
            else:
                os.mkdir(p)
            os.chmod(p, 0)
            try:
                fin = self.final({"final": OK})
                self.assertIs(fin["final_ok"], False, make)
                self.assertIsNone(fin["harness_failure"])
                self.assertIn("PermissionError", fin["final"]["error"])
                os.makedirs(os.path.join(self.attempt, "rounds"), exist_ok=True)
                reply = json.loads(sandbox.grade_round(self.attempt))
                self.assertIn("not graded (no round used): PermissionError", reply["error"])
            finally:
                os.chmod(p, 0o755)
                (os.unlink if make == "file" else os.rmdir)(p)

    def test_first_try_and_rounds_the_harness_could_not_grade(self):
        self.round(1, '{"error": "the grader failed: TimeoutExpired"}')
        self.round(2, '{"cases": "visible", "compiled": true, "ok": true, "passed": 4, "total": 4, "error": null}')
        fin = self.final({"final": OK, "first": subprocess.TimeoutExpired("grader", 3600)})
        self.assertIs(fin["final_ok"], True)
        self.assertIsNone(fin["first_try_ok"])
        self.assertIn("first_try", fin["harness_failure"])
        self.assertEqual(fin["harness_rounds"], [1])
        self.assertEqual(fin["rounds_to_pass"], 2)


HELD_LINE = ('{"compiled": true, "ok": false, "error": "a hidden test case could not be checked (a fault of '
             'the harness, not a result of the program): the grade is held for a regrade", "held": true}')
SAVED = "onuri-outputs 1\ntask t\nchecker v1\ncases hidden 3\ncase 0 0 ok 1 5\nend\n"


def contract_detail(held=False, outputs=SAVED, **kw):
    d = {"passed": 2, "total": 3, "detail": "checker fault: case 2: the checker panicked: x" if held else None,
         "steps": [1, 2, 3], "flags": ["unsafe"], "checker_version": "v1", "outputs": outputs, **kw}
    if held:
        d["held_cases"] = [2]
        d["held"] = True
    return json.dumps(d)


class ContractGrades(unittest.TestCase):
    """ADR-0056 decision 6: a contract checker's fault holds the grade (neither a pass nor a
    failure, never run again), every grade's outputs are saved next to the program it graded
    (outside the agent's view), and `recheck` checks them again under the fixed checker."""

    def setUp(self):
        self.f = Final()
        self.f.setUp()
        self.attempt = self.f.attempt
        self.real_recheck = sandbox.run_recheck_as

    def tearDown(self):
        sandbox.run_recheck_as = self.real_recheck
        self.f.tearDown()

    def test_a_held_grade_is_untallied_and_its_outputs_are_saved(self):
        fin = self.f.final({"final": (HELD_LINE, contract_detail(held=True), 3)})
        self.assertIsNone(fin["final_ok"])
        self.assertTrue(fin["harness_failure"].startswith("final: held: a contract checker faulted"),
                        fin["harness_failure"])
        self.assertEqual(fin["held"], ["final", "first_try"])
        self.assertIsNone(fin["final_failure_kind"])
        # The outputs moved out of final.json into the grade's own directory.
        self.assertNotIn("outputs", fin["final_detail"])
        self.assertEqual(fin["final_detail"]["outputs_file"], "final/outputs.txt")
        with open(os.path.join(self.attempt, "final", "outputs.txt")) as f:
            self.assertEqual(f.read(), SAVED)

    def test_a_note_before_the_stderr_line_does_not_lose_the_record(self):
        # A candidate task's note comes first on the grader's stderr.
        fin = self.f.final({"final": (HELD_LINE, "note: `t` is a candidate\n" + contract_detail(held=True), 3)})
        self.assertEqual(fin["final_detail"]["outputs_file"], "final/outputs.txt")
        self.assertEqual(fin["final_detail"]["held_cases"], [2])

    def test_a_byte_match_grade_is_as_before(self):
        fin = self.f.final({"final": (FAILED, '{"passed": 3, "total": 9, "detail": "x"}', 1)})
        self.assertEqual(fin["held"], [])
        self.assertNotIn("outputs_file", fin["final_detail"])
        self.assertFalse(os.path.exists(os.path.join(self.attempt, "final", "outputs.txt")))

    def test_a_forged_line_cannot_hold_the_grade(self):
        # A held line before the grader's own: the program's failure, never no result.
        fin = self.f.final({"final": (HELD_LINE + "\n" + FAILED, contract_detail(held=True), 1)})
        self.assertIs(fin["final_ok"], False)
        self.assertIsNone(fin["harness_failure"])
        self.assertEqual(fin["held"], [])
        fin = self.f.final({"final": (LATE + "\n" + FAILED, "", 1)})
        self.assertIs(fin["final_ok"], False)

    def test_held_only_with_exit_status_3(self):
        # One line that claims a held grade with exit status 1 is no grade, never held.
        fin = self.f.final({"final": (HELD_LINE, contract_detail(held=True), 1)})
        self.assertIsNone(fin["final_ok"])
        self.assertIn("claims a held grade with exit status 1", fin["harness_failure"])
        self.assertEqual(fin["held"], [])

    def test_a_rounds_stderr_keeps_no_outputs(self):
        # Review of #267, V1: a fix round's outputs are kept once, in outputs.visible.txt.
        d = os.path.join(self.attempt, "work", "solution")
        self.assertTrue(os.path.isdir(d))
        sandbox.run_grader = lambda attempt, sub, visible_only: (
            '{"cases": "visible", "compiled": true, "ok": true, "passed": 3, "total": 3, "error": null}',
            contract_detail(), 0)
        sandbox.grade_round(self.attempt)
        rd = os.path.join(self.attempt, "rounds", "1")
        with open(os.path.join(rd, "stderr")) as f:
            err = f.read()
        self.assertNotIn("onuri-outputs", err)
        self.assertEqual(json.loads(err)["outputs_file"], "rounds/1/outputs.visible.txt")
        with open(os.path.join(rd, "outputs.visible.txt")) as f:
            self.assertEqual(f.read(), SAVED)

    def test_a_held_attempt_rechecked_to_wall_net_records_a_skipped_idle_regrade(self):
        out = tempfile.mkdtemp(prefix="stage2-recheck-")
        self.addCleanup(shutil.rmtree, out)
        os.makedirs(os.path.join(out, "t.python"))
        with open(os.path.join(out, "t.python", "final.json"), "w") as f:
            json.dump({"final_ok": False, "first_try_ok": False, "held": [], "checker_version": "v2",
                       "harness_failure": None, "final_failure_kind": "wall_net"}, f)
        r = {"task": "t", "lang": "python", "dir": "t.python", "isolated": True, "final_ok": None,
             "held": ["final"]}
        summary = {"mode": "guard", "model": "m", "task_names": ["t"], "attempts": [r]}
        with contextlib.redirect_stdout(io.StringIO()):
            guard.recheck(summary, out, "t", "v2", os.path.join(out, "t.python", "final.json"), run=lambda d: None)
        self.assertIs(r["final_ok"], False)
        self.assertTrue(r["wall_net_regrade_skipped"])
        self.assertIn("older checker version", r["wall_net_regrade_skipped_why"])

    def test_mixed_checker_versions_are_not_tallied(self):
        out = tempfile.mkdtemp(prefix="stage2-mixed-")
        self.addCleanup(shutil.rmtree, out)
        rs = [{"task": "t", "lang": "python", "attempt": n, "isolated": True, "final_ok": ok,
               "checker_version": v, "kind": "public"}
              for n, ok, v in ((1, True, "v1"), (2, False, "v2"), (3, True, "v2"))]
        rs.append({"task": "u", "lang": "python", "attempt": 1, "isolated": True, "final_ok": True,
                   "checker_version": "u1", "kind": "hidden"})
        summary = {"mode": "mini_guard", "task_names": ["t", "u"]}
        with contextlib.redirect_stdout(io.StringIO()):
            guard.summarize(summary, rs, out, {})
        self.assertEqual(summary["mixed_checker_versions"], {"t": ["v1", "v2"]})
        self.assertEqual(summary["verdict"], "incomplete")
        self.assertIn("checker versions differ", summary["verdict_text"])
        self.assertEqual(sorted(summary["untallied"]), ["t.python.1", "t.python.2", "t.python.3"])
        # Only public tasks' versions are public; hidden ones are in guard.json alone.
        self.assertEqual(summary["public_summary"]["checker_versions"], {"t": ["v1", "v2"]})
        self.assertEqual(summary["checker_versions"]["u"], ["u1"])
        # The records themselves are kept as they were.
        self.assertIs(summary["attempts"][0]["final_ok"], True)

    def test_a_forged_line_saves_nothing(self):
        # Two stdout lines: the program's failure, and its stderr is not the grader's record.
        fin = self.f.final({"final": (OK + "\n" + OK, contract_detail(), 0)})
        self.assertIs(fin["final_ok"], False)
        self.assertFalse(os.path.exists(os.path.join(self.attempt, "final", "outputs.txt")))

    def test_recheck_checks_the_saved_outputs_under_the_fixed_checker(self):
        self.f.final({"final": (HELD_LINE, contract_detail(held=True), 3)})
        calls = []

        def fake(grader, task, outputs, version):
            calls.append((grader, task, os.path.relpath(outputs, self.attempt), version))
            return (OK, json.dumps({"passed": 3, "total": 3, "detail": None, "checker_version": version,
                                    "regraded": True}), 0)
        sandbox.run_recheck_as = fake
        with contextlib.redirect_stdout(io.StringIO()):
            sandbox.recheck_attempt(self.attempt, "v2", "/fixed/pilot")
        with open(os.path.join(self.attempt, "final.json")) as f:
            fin = json.load(f)
        # One regrade of the one saved file (no rounds: the first try is the final grade).
        self.assertEqual(calls, [("/fixed/pilot", "t", "final/outputs.txt", "v2")])
        self.assertIs(fin["final_ok"], True)
        self.assertIs(fin["first_try_ok"], True)
        self.assertEqual(fin["held"], [])
        self.assertIsNone(fin["harness_failure"])
        self.assertEqual(fin["checker_version"], "v2")
        self.assertEqual(fin["recheck"]["rechecked"], ["final", "first_try"])
        # The run's own record stays; the checker's is new; the held grade is kept.
        self.assertEqual(fin["final_detail"]["steps"], [1, 2, 3])
        self.assertEqual(fin["final_detail"]["flags"], ["unsafe"])
        self.assertNotIn("held_cases", fin["final_detail"])
        self.assertIsNone(fin["final_before_recheck"]["final_ok"])

    def test_a_recheck_that_fails_or_holds_again_stays_untallied(self):
        self.f.final({"final": (HELD_LINE, contract_detail(held=True), 3)})
        sandbox.run_recheck_as = lambda *a: ("", "this grader checks `t` with checker version `v1`, not `v2`", 2)
        with contextlib.redirect_stdout(io.StringIO()):
            sandbox.recheck_attempt(self.attempt, "v2")
        with open(os.path.join(self.attempt, "final.json")) as f:
            fin = json.load(f)
        self.assertIsNone(fin["final_ok"])
        self.assertIn("no grade (exit status 2)", fin["harness_failure"])
        sandbox.run_recheck_as = lambda *a: (HELD_LINE, contract_detail(held=True, outputs=None), 3)
        with contextlib.redirect_stdout(io.StringIO()):
            sandbox.recheck_attempt(self.attempt, "v2")
        with open(os.path.join(self.attempt, "final.json")) as f:
            fin = json.load(f)
        self.assertIsNone(fin["final_ok"])
        self.assertEqual(fin["held"], ["final", "first_try"])

    def test_a_grade_without_outputs_is_left_as_it_was(self):
        self.f.final({"final": ('{"compiled": false, "ok": false, "error": "e"}', '{"detail": "e"}', 1)})
        sandbox.run_recheck_as = lambda *a: self.fail("nothing to recheck")
        with contextlib.redirect_stdout(io.StringIO()):
            sandbox.recheck_attempt(self.attempt, "v2")
        with open(os.path.join(self.attempt, "final.json")) as f:
            fin = json.load(f)
        self.assertIs(fin["final_ok"], False)
        self.assertEqual(fin["recheck"]["skipped"], ["final", "first_try"])

    def test_the_guard_holds_and_rechecks_every_attempt_of_the_task(self):
        r_held = {"task": "t", "lang": "python", "dir": "t.python.1", "attempt": 1, "isolated": True,
                  "final_ok": None, "held": ["final"], "harness_failure": "final: held: ..."}
        r_pass = dict(r_held, dir="t.python.2", attempt=2, final_ok=True, held=[], harness_failure=None)
        r_gone = dict(r_held, dir="t.python.3", attempt=3)
        r_other = {"task": "u", "lang": "python", "dir": "u.python.1", "attempt": 1, "isolated": True,
                   "final_ok": False}
        results = [r_held, r_pass, r_gone, r_other]
        self.assertTrue(guard.held(r_held) and not guard.held(r_pass))
        mv = guard.mini_verdict(results)
        self.assertEqual(mv["verdict"], "incomplete")
        self.assertIn("held for a recheck under a fixed checker, not run again", mv["text"])
        self.assertIn("t.python.1", mv["text"])
        out = tempfile.mkdtemp(prefix="stage2-recheck-")
        self.addCleanup(shutil.rmtree, out)
        for name, ok in (("t.python.1", True), ("t.python.2", False)):
            os.makedirs(os.path.join(out, name))
            with open(os.path.join(out, name, "final.json"), "w") as f:
                json.dump({"final_ok": ok, "first_try_ok": ok, "held": [], "checker_version": "v2",
                           "harness_failure": None, "final_failure_kind": None if ok else "wrong_output"}, f)
        summary = {"mode": "mini_guard", "task_names": ["t", "u"], "attempts": results}
        grader = os.path.join(out, "pilot")
        with open(grader, "w") as f:
            f.write("x")
        seen = []
        with contextlib.redirect_stdout(io.StringIO()):
            guard.recheck(summary, out, "t", "v2", grader, run=seen.append)
        self.assertEqual(sorted(os.path.basename(d) for d in seen), ["t.python.1", "t.python.2"])
        self.assertIs(r_held["final_ok"], True)
        self.assertEqual(r_held["checker_version"], "v2")
        self.assertIsNone(r_held["recheck_of"]["final_ok"])
        # A passing attempt is checked again too, and fails under the fixed checker.
        self.assertIs(r_pass["final_ok"], False)
        # One that cannot be rechecked is no result.
        self.assertIn("not rechecked under checker v2", r_gone["error"])
        self.assertNotIn("recheck_of", r_other)
        with open(os.path.join(out, "guard.json")) as f:
            written = json.load(f)
        self.assertEqual(written["rechecks"][0]["task"], "t")
        self.assertEqual(written["untallied"], ["t.python.3"])


class Verdict(unittest.TestCase):
    def attempt(self, task, final_ok, **kw):
        return {"task": task, "isolated": True, "final_ok": final_ok, **kw}

    def test_a_harness_failure_is_counted_apart(self):
        rs = [self.attempt("a", True), self.attempt("b", None, harness_failure="final: killed"),
              self.attempt("c", False)]
        verdict, passed, failures = guard.verdict_of(rs)
        self.assertTrue(verdict.startswith("incomplete"), verdict)
        self.assertIn("did not finish on b", verdict)
        self.assertEqual((passed, failures), (1, ["b"]))

    def test_a_runner_error_is_counted_apart(self):
        rs = [self.attempt("a", True), self.attempt("b", None, error="boom")]
        verdict, passed, failures = guard.verdict_of(rs)
        self.assertTrue(verdict.startswith("incomplete"), verdict)
        self.assertEqual((passed, failures), (1, ["b"]))

    def test_without_harness_failures_the_verdict_is_as_before(self):
        self.assertTrue(guard.verdict_of([self.attempt("a", True)])[0].startswith("ceiling"))
        self.assertTrue(guard.verdict_of([self.attempt("a", False)])[0].startswith("floor"))
        # A first try the harness could not grade does not hold up the verdict.
        rs = [self.attempt("a", True, harness_failure="first_try: killed"), self.attempt("b", False)]
        self.assertEqual(guard.verdict_of(rs)[0], "proceed to the pilot")


class FailureKind(unittest.TestCase):
    """`sandbox.failure_kind` from the grader's two lines (ADR-0053: timeouts and memory-limit
    failures by language)."""

    def kind(self, detail, compiled=True, error="e", **kw):
        return sandbox.failure_kind({"compiled": compiled, "ok": False, "error": error, **kw},
                                    {"passed": 0, "total": 9, "detail": detail})

    def test_kinds(self):
        self.assertEqual(self.kind("timed out"), "timed_out")
        self.assertEqual(self.kind("not run: an earlier case timed out"), "timed_out")
        self.assertEqual(self.kind('{"error": "runtime", "msg": "timed out: the step budget"}'), "timed_out")
        self.assertEqual(self.kind('{"error": "runtime", "msg": "memory limit: an object of 9 slot(s)"}'),
                         "memory_limit")
        self.assertEqual(self.kind("MemoryError"), "memory_limit")
        self.assertEqual(self.kind("case 4: output [1], expected [2]"), "wrong_output")
        self.assertEqual(self.kind("case 4: outputs, opens, sends and closes came in the wrong order (trace [])"),
                         "wrong_output")
        self.assertEqual(self.kind("expected an item", compiled=False), "compile_error")
        self.assertEqual(self.kind("crashed (for example, the stack overflowed, or the process passed "
                                   "its memory limit of 4096 MiB)"), "crashed")
        self.assertEqual(self.kind("ZeroDivisionError: division by zero"), "crashed")
        self.assertEqual(self.kind('{"error": "runtime", "msg": "index out of bounds"}'), "crashed")
        # Without the stderr line, a hidden case's stdout error says only which of two.
        self.assertEqual(sandbox.failure_kind({"compiled": True, "ok": False,
                                               "error": "a hidden test case failed (wrong result)"}), "wrong_output")
        self.assertEqual(sandbox.failure_kind({"compiled": True, "ok": False,
                                               "error": "a hidden test case failed (runtime error)"}), "crashed")
        self.assertEqual(self.kind("x", grade_mismatch="two lines"), "other")

    def test_no_kind_for_a_pass_or_a_harness_failure(self):
        self.assertIsNone(sandbox.failure_kind({"compiled": True, "ok": True, "error": None}))
        self.assertIsNone(sandbox.failure_kind({"ok": None, "harness_failure": "killed"}))
        self.assertIsNone(self.kind("timed out", grade_timed_out=True))


TASKS12 = [f"t{i}" for i in range(12)]
LANGS4 = ["onuri", "rust", "python", "ts"]


def rec(task, lang, final_ok, **kw):
    return {"task": task, "lang": lang, "isolated": True, "final_ok": final_ok, **kw}


def probe(fail=(), null=(), error=(), reused_python=False, fail_all_new=False):
    """12 tasks x 4 languages, every attempt passing except: `fail` (task, lang) failed, `null`
    final_ok null, `error` a runner error; `reused_python` marks the Python attempts of the first
    8 tasks reused; `fail_all_new` fails every attempt that is not reused."""
    rs = []
    for t in TASKS12:
        for lang in LANGS4:
            reused = reused_python and lang == "python" and t in TASKS12[:8]
            ok = not ((t, lang) in fail or (fail_all_new and not reused))
            r = rec(t, lang, ok, reused=reused, failure_kind=None if ok else "wrong_output")
            if (t, lang) in null:
                r.update(final_ok=None, harness_failure="final: killed")
            if (t, lang) in error:
                r.update(final_ok=None, error="boom")
            rs.append(r)
    return rs


class ProbeVerdict(unittest.TestCase):
    """ADR-0053 decision 1: a task can separate if one of its attempts fails final success;
    ceiling below 6 of 12; floor if no new attempt passes; otherwise the set stands."""

    def v(self, rs):
        return guard.probe_verdict(rs, TASKS12)

    def test_all_pass_is_a_ceiling(self):
        pv = self.v(probe())
        self.assertEqual(pv["verdict"], "ceiling")
        self.assertEqual(pv["can_separate"], [])
        self.assertEqual((pv["new_passed"], pv["new_total"]), (48, 48))

    def test_six_tasks_stand_five_are_a_ceiling(self):
        six = [(t, "onuri") for t in TASKS12[:6]]
        self.assertEqual(self.v(probe(fail=six))["verdict"], "stands")
        self.assertEqual(len(self.v(probe(fail=six))["can_separate"]), 6)
        self.assertEqual(self.v(probe(fail=six[:5]))["verdict"], "ceiling")
        # Two failures of one task count once.
        self.assertEqual(self.v(probe(fail=six[:5] + [("t0", "rust")]))["verdict"], "ceiling")

    def test_floor_counts_new_attempts_only(self):
        # The 8 reused Python attempts pass, the 40 new ones fail: a floor.
        pv = self.v(probe(reused_python=True, fail_all_new=True))
        self.assertEqual(pv["verdict"], "floor")
        self.assertEqual((pv["new_passed"], pv["new_total"]), (0, 40))
        # One new pass: not a floor (and 12 tasks can separate: the set stands).
        rs = probe(reused_python=True, fail_all_new=True)
        next(r for r in rs if not r["reused"]).update(final_ok=True)
        self.assertEqual(self.v(rs)["verdict"], "stands")

    def test_a_harness_failure_is_not_tallied_and_makes_it_incomplete(self):
        # t0's only non-pass is null: it does not make t0 a task that can separate.
        six = [(t, "onuri") for t in TASKS12[1:6]]
        pv = self.v(probe(fail=six, null=[("t0", "ts")]))
        self.assertEqual(pv["verdict"], "incomplete")
        self.assertEqual(pv["untallied"], ["t0.ts"])
        self.assertNotIn("t0", pv["can_separate"])
        self.assertEqual(len(pv["can_separate"]), 5)
        # Whether t0.ts passes or fails decides ceiling or stands: nothing is settled.
        self.assertIsNone(pv["verdict_if_complete"])

    def test_a_runner_error_is_not_tallied_either(self):
        pv = self.v(probe(error=[("t3", "rust")]))
        self.assertEqual(pv["verdict"], "incomplete")
        self.assertEqual(pv["untallied"], ["t3.rust"])
        # 0 tasks separate; one more cannot reach 6: the ceiling is settled.
        self.assertEqual(pv["verdict_if_complete"], "ceiling")

    def test_what_the_untallied_cannot_change(self):
        six = [(t, "onuri") for t in TASKS12[:6]]
        pv = self.v(probe(fail=six, null=[("t9", "ts")]))
        self.assertEqual((pv["verdict"], pv["verdict_if_complete"]), ("incomplete", "stands"))
        # A floor holds only if the untallied new attempt fails too: not settled.
        pv = self.v(probe(reused_python=True, fail_all_new=True, null=[("t9", "ts")]))
        self.assertEqual((pv["verdict"], pv["verdict_if_complete"]), ("incomplete", None))

    def test_an_attempt_not_isolated_makes_it_invalid(self):
        rs = probe()
        rs[5]["isolated"] = False
        self.assertEqual(self.v(rs)["verdict"], "invalid")


class Breakdown(unittest.TestCase):
    def test_per_language(self):
        rs = probe(fail=[("t0", "onuri"), ("t1", "onuri"), ("t2", "rust")], null=[("t3", "ts")],
                   error=[("t4", "ts")], reused_python=True)
        rs[0].update(failure_kind="timed_out", harness_rounds=[2, 3])  # t0.onuri
        rs[4].update(failure_kind="memory_limit")  # t1.onuri
        b = guard.by_language(rs)
        self.assertEqual(set(b), set(LANGS4))
        o = b["onuri"]
        self.assertEqual((o["attempts"], o["passed"], o["failed"], o["harness_failures"], o["runner_errors"]),
                         (12, 10, 2, 0, 0))
        self.assertEqual(o["failure_kinds"]["timed_out"], 1)
        self.assertEqual(o["failure_kinds"]["memory_limit"], 1)
        self.assertEqual((o["harness_rounds"], o["attempts_with_harness_rounds"]), (2, 1))
        self.assertEqual(b["rust"]["failure_kinds"]["wrong_output"], 1)
        t = b["ts"]
        self.assertEqual((t["passed"], t["failed"], t["harness_failures"], t["runner_errors"]), (10, 0, 1, 1))
        self.assertEqual((b["python"]["new"], b["python"]["reused"]), (4, 8))

    def test_the_public_summary_names_no_task(self):
        rs = probe(fail=[(t, "onuri") for t in TASKS12[:7]], null=[("t9", "ts")])
        for r in rs:
            r["task"] = "secret" + r["task"]
        names = ["secret" + t for t in TASKS12]
        pub = guard.public_summary(guard.probe_verdict(rs, names), rs, names)
        self.assertNotIn("secret", json.dumps(pub))
        self.assertEqual(pub["tasks_that_can_separate"], "7/12")
        self.assertEqual(pub["verdict"], "incomplete")
        self.assertEqual(pub["by_language"]["ts"]["harness_failures"], 1)
        self.assertEqual(guard.by_task(rs, names)["secrett0"], {
            "attempts": {"onuri": False, "rust": True, "python": True, "ts": True}, "can_separate": True})


def git(root, *args):
    subprocess.run(["git", "-C", root, *args], check=True, capture_output=True,
                   env=dict(os.environ, GIT_AUTHOR_NAME="t", GIT_AUTHOR_EMAIL="t@t", GIT_COMMITTER_NAME="t",
                            GIT_COMMITTER_EMAIL="t@t"))
    return subprocess.run(["git", "-C", root, "rev-parse", "HEAD"], capture_output=True, text=True).stdout.strip()


class Reuse(unittest.TestCase):
    """Reuse of earlier attempts (ADR-0053 decision 1): only when the grading version recorded
    there matches the current one, and the program graded again gets the recorded result."""

    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="stage2-reuse-")
        self.onuri = os.path.join(self.tmp, "onuri")
        for path, text in (("pilot/tasks/t.md", "text\n"), ("interp/src/stage2/t.rs", "model\n"),
                           ("pilot/python/prelude.py", "prelude\n"), ("pilot/rust/prelude.rs", "rs\n"),
                           ("interp/src/pilot.rs", "runner\n")):
            os.makedirs(os.path.dirname(os.path.join(self.onuri, path)), exist_ok=True)
            with open(os.path.join(self.onuri, path), "w") as f:
                f.write(text)
        subprocess.run(["git", "init", "-q", self.onuri], check=True)
        git(self.onuri, "add", ".")
        self.rev_then = git(self.onuri, "commit", "-qm", "then")
        # An earlier guard as the 2026-12-03 one wrote it: Python, no language, no grading record.
        self.earlier = os.path.join(self.tmp, "earlier")
        os.makedirs(os.path.join(self.earlier, "t", "solution"))
        with open(os.path.join(self.earlier, "t", "solution", "main.py"), "w") as f:
            f.write("print(1)\n")
        with open(os.path.join(self.earlier, "t", "meta.json"), "w") as f:
            json.dump({"task": "t", "lang": "python", "grader": "/x/pilot", "rounds": 5}, f)
        with open(os.path.join(self.earlier, "t", "final.json"), "w") as f:
            json.dump({"final": {"compiled": True, "ok": True, "error": None},
                       "final_detail": {"passed": 45, "total": 45, "detail": None}, "final_ok": True}, f)
        self.guard_json([{"task": "t", "kind": "public", "isolated": True, "final_ok": True,
                          "first_try_ok": True, "rounds_used": 1, "rounds_to_pass": 1}])
        self.out = os.path.join(self.tmp, "out")
        self.grader = os.path.join(self.tmp, "pilot")
        with open(self.grader, "w") as f:
            f.write("grader\n")
        self.regrades = []

    def tearDown(self):
        shutil.rmtree(self.tmp)

    def guard_json(self, attempts):
        with open(os.path.join(self.earlier, "guard.json"), "w") as f:
            json.dump({"attempts": attempts}, f)

    def regrade(self, ok=True, passed=45):
        def fn(grader, task, lang, sub):
            self.regrades.append((task, lang, sorted(os.listdir(sub))))
            return {"compiled": True, "ok": ok}, {"passed": passed, "total": 45}, None
        return fn

    def reuse(self, revs_now=None, old=None, regrade=None, planned=None, model=None):
        return guard.check_reuse(self.earlier, planned or {("t", "python"): "public"},
                                 {"onuri": self.onuri, "harness": None}, {"public": self.grader}, self.out,
                                 revs_now or {"onuri": git(self.onuri, "status")},  # HEAD
                                 old if old is not None else {"onuri": self.rev_then}, regrade or self.regrade(),
                                 model=model)

    def test_unchanged_grading_is_reused(self):
        reused, refusals = self.reuse()
        self.assertEqual(refusals, [])
        self.assertEqual(len(reused), 1)
        r = reused[0]
        self.assertEqual((r["lang"], r["reused"], r["final_ok"]), ("python", True, True))
        self.assertEqual(r["grading"]["onuri_rev"], self.rev_then)
        self.assertEqual(self.regrades, [("t", "python", ["main.py"])])
        # A change outside the task's grading inputs (the runner) is left to the regrade.
        with open(os.path.join(self.onuri, "interp/src/pilot.rs"), "w") as f:
            f.write("runner 2\n")
        git(self.onuri, "commit", "-qam", "runner")
        self.assertEqual(self.reuse()[1], [])

    def test_a_changed_task_is_refused(self):
        with open(os.path.join(self.onuri, "interp/src/stage2/t.rs"), "w") as f:
            f.write("model 2\n")
        git(self.onuri, "commit", "-qam", "now")
        reused, refusals = self.reuse()
        self.assertEqual(reused, [])
        self.assertIn("grading inputs changed", refusals[0])
        self.assertEqual(self.regrades, [])

    def test_a_changed_prelude_of_the_language_is_refused(self):
        with open(os.path.join(self.onuri, "pilot/python/prelude.py"), "w") as f:
            f.write("prelude 2\n")
        git(self.onuri, "commit", "-qam", "now")
        self.assertIn("grading inputs changed", self.reuse()[1][0])

    def test_a_recorded_digest_that_differs_is_refused(self):
        self.guard_json([{"task": "t", "lang": "python", "kind": "public", "isolated": True, "final_ok": True,
                          "grading": {"onuri_rev": self.rev_then, "task_digest": "0" * 64}}])
        self.assertIn("not the one of its recorded revisions", self.reuse(old={})[1][0])
        # A digest equal to today's does not stand in for its revision's (review N2).
        now = guard.task_digest({"onuri": self.onuri}, {"onuri": git(self.onuri, "status")}, "public", "t", "python")
        with open(os.path.join(self.onuri, "interp/src/stage2/t.rs"), "w") as f:
            f.write("model 2\n")
        new = git(self.onuri, "commit", "-qam", "now")
        self.guard_json([{"task": "t", "lang": "python", "kind": "public", "isolated": True, "final_ok": True,
                          "grading": {"onuri_rev": new, "task_digest": now}}])
        self.assertIn("not the one of its recorded revisions", self.reuse(old={})[1][0])

    def test_no_recorded_version_is_refused(self):
        reused, refusals = self.reuse(old={})
        self.assertEqual(reused, [])
        self.assertIn("no grading version", refusals[0])

    def test_a_different_result_graded_again_is_refused(self):
        self.assertIn("graded again now", self.reuse(regrade=self.regrade(ok=False))[1][0])
        self.assertIn("graded again now", self.reuse(regrade=self.regrade(passed=44))[1][0])

    def test_a_harness_failure_is_not_reused(self):
        self.guard_json([{"task": "t", "kind": "public", "isolated": True, "final_ok": None,
                          "harness_failure": "final: killed"}])
        self.assertIn("no result to reuse", self.reuse()[1][0])

    def test_a_fake_agent_run_is_refused(self):
        with open(os.path.join(self.earlier, "guard.json")) as f:
            g = json.load(f)
        g["fake_agent"] = True
        with open(os.path.join(self.earlier, "guard.json"), "w") as f:
            json.dump(g, f)
        reused, refusals = self.reuse()
        self.assertEqual(reused, [])
        self.assertIn("--fake-agent", refusals[0])

    def test_another_model_is_refused(self):
        with open(os.path.join(self.earlier, "guard.json")) as f:
            g = json.load(f)
        g["model"] = "opus"
        with open(os.path.join(self.earlier, "guard.json"), "w") as f:
            json.dump(g, f)
        self.assertIn("model 'opus'", self.reuse(model="haiku")[1][0])
        self.assertEqual(self.reuse(model="opus")[1], [])

    def test_duplicate_records_are_refused(self):
        rec = {"task": "t", "kind": "public", "isolated": True, "final_ok": True}
        self.guard_json([rec, dict(rec, final_ok=False, dir="t2")])
        reused, refusals = self.reuse()
        self.assertEqual(reused, [])
        self.assertEqual(len(refusals), 1)
        self.assertIn("2 records", refusals[0])

    def test_another_protocol_is_refused(self):
        with open(os.path.join(self.earlier, "t", "meta.json"), "w") as f:
            json.dump({"task": "t", "lang": "python", "rounds": 3}, f)
        self.assertIn("another protocol", self.reuse()[1][0])

    def test_a_record_without_meta_json_is_refused(self):
        os.unlink(os.path.join(self.earlier, "t", "meta.json"))
        self.assertIn("no meta.json", self.reuse()[1][0])

    def test_each_duplicate_is_refused_by_its_own_name(self):
        # "t.python" is a substring of "tt.python": each still gets its refusal.
        rec = {"kind": "public", "isolated": True, "final_ok": True}
        self.guard_json([dict(rec, task="tt"), dict(rec, task="tt"), dict(rec, task="t"), dict(rec, task="t")])
        refusals = self.reuse(planned={("t", "python"): "public", ("tt", "python"): "public"})[1]
        self.assertEqual(sorted(r.split(":")[0] for r in refusals), ["t.python", "tt.python"])

    def test_only_planned_attempts_are_considered(self):
        self.assertEqual(self.reuse(planned={("t", "rust"): "public"}), ([], []))


class AgentRun(unittest.TestCase):
    """Review B1: an agent run the runner, the token or the service broke is a runner error,
    whatever its `solution/` holds (empty, or an untouched starting program)."""

    BASE = {"task": "t", "lang": "python", "kind": "public", "reused": False}
    # An empty `solution/`: graded as the program's failure by `sandbox.py final`.
    EMPTY = {"final_ok": False, "first_try_ok": False, "rounds_used": 0, "rounds_to_pass": 6,
             "harness_rounds": [], "harness_failure": None, "final_failure_kind": "other"}
    CHK = {"ok": True}

    def rec(self, agent, fin=None, acted=False):
        return guard.attempt_record(dict(self.BASE), agent, fin or self.EMPTY, self.CHK, 1.0, acted)

    def runner_error(self, r):
        self.assertIsNone(r["final_ok"])
        self.assertIn("did not end normally", r["error"])
        self.assertIs(r["graded_final_ok"], False)
        self.assertTrue(guard.untallied(r))

    def test_an_api_error_before_the_model_acted_is_a_runner_error(self):
        for status in (401, 429, 529):
            self.runner_error(self.rec({"type": "result", "subtype": "success", "is_error": True,
                                        "api_error_status": status, "num_turns": 0,
                                        "host_stream": {"acted": False, "api_retry_statuses": []}}))

    def test_an_api_error_after_the_model_acted_needs_the_runners_record(self):
        # Review round 3, R3-B1: the agent can write a result line with an API error into
        # Claude Code's stdout and end it. Without `api_retry` events in the runner's record,
        # that is a crash after the model acted: tallied.
        forged = {"type": "result", "subtype": "success", "is_error": True, "api_error_status": 429,
                  "host_stream": {"acted": True, "api_retry_statuses": []}}
        r = self.rec(forged, acted=True)
        self.assertIs(r["final_ok"], False)
        self.assertIs(r["agent_crashed"], True)
        # With retry events in the runner's record it is a runner error, run again once at most.
        self.runner_error(self.rec(dict(forged, host_stream={"acted": True, "api_retry_statuses": [429, 429]}),
                                   acted=True))

    def test_the_runners_record_of_a_tool_call_means_the_model_acted(self):
        # `solution/` emptied (or restored) and Claude Code ended before any turn was counted:
        # the tool call that did it is already in the runner's record.
        r = self.rec({"raw_stdout": "", "host_stream": {"acted": True, "api_retry_statuses": []}}, acted=False)
        self.assertIs(r["final_ok"], False)
        self.assertIs(r["agent_crashed"], True)

    def test_no_result_before_the_model_acted_is_a_runner_error(self):
        for agent in ({"raw_stdout": "", "exit": 1}, {},
                      {"type": "result", "subtype": "error_during_execution", "is_error": True,
                       "api_error_status": None, "num_turns": 0}):
            self.runner_error(self.rec(agent, acted=False))

    def test_a_crash_after_the_model_acted_is_tallied(self):
        # Review round 2, R2-B1: the agent's own command can end Claude Code (`kill $PPID`,
        # `pkill node`, the OOM killer); that must not re-roll a failing attempt.
        cases = [
            ({"raw_stdout": "", "exit": -9}, True, None),  # work in solution/
            ({"raw_stdout": ""}, False, dict(self.EMPTY, rounds_used=2)),  # fix rounds used
            ({"type": "result", "subtype": "error_during_execution", "is_error": True,
              "api_error_status": None, "num_turns": 7}, False, None),  # turns in the result
        ]
        for agent, acted, fin in cases:
            r = self.rec(agent, fin=fin, acted=acted)
            self.assertIs(r["final_ok"], False, agent)
            self.assertNotIn("error", r)
            self.assertIs(r["agent_crashed"], True)
            self.assertFalse(guard.untallied(r))
        b = guard.by_language([dict(self.rec(cases[0][0], acted=True)), self.rec({"subtype": "success"})])
        self.assertEqual(b["python"]["agent_crashed"], 1)
        self.assertEqual(b["python"]["failed"], 2)

    def test_an_empty_solution_after_a_fault_makes_the_probe_incomplete(self):
        rs = probe()
        rs[0] = dict(self.rec({"subtype": "success", "is_error": True, "api_error_status": 401}), task="t0",
                     lang="onuri")
        self.assertEqual(guard.probe_verdict(rs, TASKS12)["verdict"], "incomplete")

    def test_the_models_own_endings_count(self):
        for agent in ({"subtype": "success", "is_error": False, "api_error_status": None},
                      {"subtype": "error_max_turns", "is_error": True, "api_error_status": None},
                      {"fake": True}):
            r = self.rec(agent)
            self.assertIs(r["final_ok"], False, agent)
            self.assertNotIn("error", r)
            self.assertIs(r["agent_crashed"], False)
            self.assertEqual(r["failure_kind"], "other")

    def test_whether_the_model_acted(self):
        tmp = tempfile.mkdtemp(prefix="stage2-acted-")
        try:
            att, start = os.path.join(tmp, "a"), os.path.join(tmp, "start")
            os.makedirs(os.path.join(att, "final", "sub"))
            os.makedirs(start)
            with open(os.path.join(start, "main.py"), "w") as f:
                f.write("old\n")
            self.assertFalse(guard.model_acted(att, None))  # a build task, nothing written
            self.assertTrue(guard.model_acted(att, start))  # the starting program removed
            shutil.copy(os.path.join(start, "main.py"), os.path.join(att, "final", "sub", "main.py"))
            self.assertFalse(guard.model_acted(att, start))  # the starting program untouched
            self.assertTrue(guard.model_acted(att, None))
            with open(os.path.join(att, "final", "sub", "main.py"), "w") as f:
                f.write("new\n")
            self.assertTrue(guard.model_acted(att, start))
            shutil.rmtree(os.path.join(att, "final"))
            self.assertTrue(guard.model_acted(att, None))  # something could not be copied
        finally:
            shutil.rmtree(tmp)


class Rerun(unittest.TestCase):
    """Review round 3, R3-B1: a runner error is run again at most once."""

    def run_seq(self, *records):
        seq, calls = list(records), []

        def once(suffix):
            calls.append(suffix)
            return dict(seq.pop(0))
        return guard.run_with_rerun(once), calls

    OK = {"task": "t", "lang": "ts", "isolated": True, "final_ok": True}
    RUNNER = {"task": "t", "lang": "ts", "isolated": True, "final_ok": None, "error": "the agent run did not end "
              "normally: x", "graded_final_ok": False, "graded_first_try_ok": False, "graded_failure_kind": "other"}
    BROKEN = {"task": "t", "lang": "ts", "isolated": None, "final_ok": None, "error": "SystemExit: bwrap"}

    def test_no_rerun_without_a_runner_error(self):
        r, calls = self.run_seq(self.OK)
        self.assertEqual(calls, [""])
        self.assertNotIn("rerun_of", r)

    def test_one_rerun(self):
        r, calls = self.run_seq(self.RUNNER, self.OK)
        self.assertEqual(calls, ["", ".rerun"])
        self.assertIs(r["final_ok"], True)
        self.assertIn("did not end normally", r["rerun_of"]["error"])

    def test_a_second_runner_error_is_tallied_on_its_grade(self):
        r, calls = self.run_seq(self.RUNNER, self.RUNNER)
        self.assertEqual(calls, ["", ".rerun"])
        self.assertIs(r["final_ok"], False)
        self.assertEqual(r["failure_kind"], "other")
        self.assertNotIn("error", r)
        self.assertIn("did not end normally", r["runner_error_tallied"])
        self.assertFalse(guard.untallied(r))
        b = guard.by_language([r, dict(self.run_seq(self.RUNNER, self.OK)[0]), dict(self.OK)])["ts"]
        self.assertEqual((b["runner_errors_seen"], b["reruns"], b["tallied_after_second_runner_error"]), (3, 2, 1))
        self.assertEqual((b["passed"], b["failed"], b["runner_errors"]), (2, 1, 0))
        pub = guard.public_summary(guard.probe_verdict([r], ["t"]), [r], ["t"])
        self.assertEqual(pub["by_language"]["ts"]["reruns"], 1)
        self.assertEqual(pub["by_language"]["ts"]["tallied_after_second_runner_error"], 1)

    def test_a_runner_that_broke_twice_stays_untallied(self):
        r, calls = self.run_seq(self.BROKEN, self.BROKEN)
        self.assertEqual(calls, ["", ".rerun"])
        self.assertTrue(guard.untallied(r))
        self.assertEqual(guard.by_language([r])["ts"]["runner_errors"], 1)


class HostStream(unittest.TestCase):
    """The runner's own record of Claude Code's stream (`sandbox.stream_event`)."""

    def fold(self, *events):
        st = sandbox.new_stream_state()
        for e in events:
            sandbox.stream_event(st, e if isinstance(e, str) else json.dumps(e))
        return st

    def test_events(self):
        st = self.fold({"type": "system", "subtype": "init"},
                       {"type": "system", "subtype": "api_retry", "error_status": 429},
                       {"type": "assistant", "message": {"content": [{"type": "text", "text": "hi"}]}})
        self.assertFalse(st["acted"])
        self.assertEqual(st["api_retry_statuses"], [429])
        st = self.fold({"type": "assistant", "message": {"content": [{"type": "tool_use", "name": "Bash"}]}},
                       "not json", {"type": "result", "subtype": "success", "num_turns": 2})
        self.assertTrue(st["acted"])
        self.assertEqual(st["unparsed_lines"], 1)
        self.assertEqual(st["result"]["num_turns"], 2)

    FAKE = os.path.join(os.path.dirname(os.path.abspath(__file__)), "testdata", "fake_claude.py")

    @unittest.skipUnless(shutil.which("bwrap") and os.environ.get("ONURI_SANDBOX_TESTS"),
                         "set ONURI_SANDBOX_TESTS=1 (needs bwrap; runs a stand-in for Claude Code, no model)")
    def test_a_forged_result_after_a_tool_call_is_a_crash_through_the_real_runner(self):
        tmp = tempfile.mkdtemp(prefix="stage2-fake-claude-", dir=os.environ.get("ONURI_SANDBOX_TMP"))
        try:
            tok = os.path.join(tmp, "tok")
            with open(tok, "w") as f:
                f.write("not-a-token-0123456789\n")
            out = {}
            for mode in ("normal", "api401", "spoof", "noisy"):
                prompt = os.path.join(tmp, f"{mode}.md")
                with open(prompt, "w") as f:
                    f.write(f"Task. MODE: {mode}\n")
                att = os.path.join(tmp, mode)
                env = dict(os.environ, ONURI_CLAUDE=self.FAKE)
                sb = os.path.join(os.path.dirname(self.FAKE), "..", "sandbox.py")
                subprocess.run([sys.executable, sb, "new", att, "--task", "t", "--lang", "python",
                                "--grader", "/bin/true", "--prompt", prompt], check=True, capture_output=True)
                subprocess.run([sys.executable, sb, "agent", att, "--model", "fake", "--token-file", tok],
                               env=env, capture_output=True, timeout=300)
                with open(os.path.join(att, "agent.json")) as f:
                    out[mode] = json.load(f)
                with open(os.path.join(att, sandbox.STREAM_FILE)) as f:
                    self.assertNotIn("not-a-token", f.read())
            self.assertEqual(guard.agent_ending(out["normal"], False)[0], "normal")
            self.assertEqual(guard.agent_ending(out["api401"], False)[0], "runner")
            # The forged line is what agent.json parsed, but the runner saw the tool call first.
            self.assertEqual(out["spoof"]["api_error_status"], 429)
            self.assertTrue(out["spoof"]["host_stream"]["acted"])
            self.assertEqual(guard.agent_ending(out["spoof"], False)[0], "crashed")
            # The agent view runs in a scope of its own (security review of #230, O2).
            lim = out["normal"]["agent_scope"]["limits"]
            self.assertEqual((lim["memory.max"], lim["memory.swap.max"], lim["pids.max"]),
                             (str(sandbox.AGENT_MEMORY), "0", str(sandbox.AGENT_TASKS)))
            # Invalid UTF-8 and a 5 MiB line do not stop the runner; the line is cut and counted;
            # the token on stderr is redacted as it is written.
            noisy = out["noisy"]
            self.assertEqual(noisy["subtype"], "success")
            self.assertEqual(noisy["host_stream"]["long_lines"], 1)
            self.assertTrue(noisy["host_stream"]["acted"])
            with open(os.path.join(tmp, "noisy", "agent.stderr")) as f:
                err = f.read()
            self.assertIn("the token is <token>", err)
            self.assertNotIn("not-a-token", err)
            self.assertLess(os.path.getsize(os.path.join(tmp, "noisy", sandbox.STREAM_FILE)), sandbox.LINE_MAX + (1 << 20))
        finally:
            shutil.rmtree(tmp)


class Runner(unittest.TestCase):
    """Review round 4 of PR #224: the runner's own faults and its bounds."""

    def test_lines_are_decoded_with_replacement_and_cut(self):
        import io as _io
        pipe = _io.BytesIO(b'{"a": 1}\n\xff\xfe\n' + b"y" * 50 + b"\nlast")
        got = list(sandbox.read_lines(pipe, limit=16))
        self.assertEqual(got[0], ('{"a": 1}\n', False))
        self.assertEqual(got[1][0], "\ufffd\ufffd\n")
        self.assertEqual(got[2], ("y" * 16 + "\n", True))
        self.assertEqual(got[3], ("last\n", False))

    def test_a_runner_exception_writes_agent_json_and_its_own_status(self):
        tmp = tempfile.mkdtemp(prefix="stage2-runner-")
        real = sandbox.run_agent
        try:
            def boom(args, attempt, partial):
                partial["token"] = "secret-token-value"
                partial["stream"]["acted"] = True
                raise UnicodeDecodeError("utf-8", b"\xff", 0, 1, "secret-token-value")
            sandbox.run_agent = boom

            class A:
                attempt, model = tmp, "m"
            with contextlib.redirect_stderr(io.StringIO()):
                code = sandbox.agent(A())
            self.assertEqual(code, sandbox.RUNNER_FAULT)
            with open(os.path.join(tmp, "agent.json")) as f:
                res = json.load(f)
            self.assertIn("UnicodeDecodeError", res["runner_exception"])
            self.assertNotIn("secret-token-value", json.dumps(res))
            self.assertTrue(res["host_stream"]["acted"])
        finally:
            sandbox.run_agent = real
            shutil.rmtree(tmp)

    @unittest.skipUnless(shutil.which("claude") and os.environ.get("ONURI_SANDBOX_TESTS"),
                         "set ONURI_SANDBOX_TESTS=1 with Claude Code installed (no model, no token)")
    def test_the_installed_claude_code_prints_the_events_the_runner_reads(self):
        # The real binary against a local stand-in of the Messages API (testdata/fake_api.py), with
        # an empty HOME, a dummy key and an environment built from nothing: never a real token.
        tmp = tempfile.mkdtemp(prefix="stage2-claude-")
        api = None
        try:
            home, work, portf = (os.path.join(tmp, d) for d in ("home", "work", "port"))
            os.makedirs(home)
            os.makedirs(work)
            api = subprocess.Popen([sys.executable, "-I", os.path.join(os.path.dirname(HostStream.FAKE), "fake_api.py"),
                                    portf])
            for _ in range(100):
                if os.path.exists(portf) and open(portf).read():
                    break
                time.sleep(0.1)
            env = {"PATH": "/usr/bin:/bin", "HOME": home, "ANTHROPIC_API_KEY": "dummy-not-a-key",
                   "ANTHROPIC_BASE_URL": f"http://127.0.0.1:{open(portf).read()}",
                   "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC": "1", "DISABLE_AUTOUPDATER": "1",
                   "DISABLE_TELEMETRY": "1", "DISABLE_ERROR_REPORTING": "1"}
            p = subprocess.run([os.path.realpath(shutil.which("claude")), "-p", "say hi", "--model", "stand-in",
                                "--output-format", "stream-json", "--verbose", "--tools", "Bash",
                                "--allowedTools", "Bash", "--permission-mode", "bypassPermissions",
                                "--strict-mcp-config", "--no-session-persistence", "--disable-slash-commands",
                                "--max-turns", "5"], cwd=work, env=env, stdin=subprocess.DEVNULL,
                               capture_output=True, text=True, timeout=300)
            st = sandbox.new_stream_state()
            for line in p.stdout.splitlines():
                sandbox.stream_event(st, line)
            self.assertTrue(st["acted"], p.stdout[-2000:])
            self.assertEqual(st["api_retry_statuses"], [529])
            self.assertEqual(st["result"]["subtype"], "success")
            self.assertIsNone(st["result"].get("api_error_status"))
            self.assertEqual(guard.agent_ending(dict(st["result"], host_stream=st), False)[0], "normal")
        finally:
            if api:
                api.kill()
                api.wait()
            shutil.rmtree(tmp)


class SecurityReview(unittest.TestCase):
    """The security review of PR #230: V1, O2, O3 and N3, without a sandbox where possible."""

    def test_only_the_scopes_own_oom_is_the_attempts_memory_limit(self):
        own = {"memory_events": {"oom": "1", "oom_kill": "1", "max": "40"}}
        self.assertEqual(json.loads(sandbox.with_oom(own, "", "", 137, False)[0])["oom_kill"], 1)
        # oom_kill counts the host's global OOM kills too: with no OOM of the scope's own, the
        # grade is the harness's failure.
        glob = {"memory_events": {"oom": "0", "oom_kill": "1", "max": "0"}}
        out, err, code = sandbox.with_oom(glob, '{"compiled": true, "ok": true}', "", 0, False)
        g, why = sandbox.classify(out, err, code)
        self.assertIsNone(g["ok"])
        self.assertIn("host's OOM killer", why)

    def test_the_keeper_is_ended_through_the_cgroup(self):
        tmp = tempfile.mkdtemp(prefix="stage2-keeper-")
        real = sandbox.CGROUP_ROOT
        try:
            cg = os.path.join(tmp, "cg", "scope")
            os.makedirs(cg)
            with open(os.path.join(cg, "memory.events"), "w") as f:
                f.write("oom 1\noom_kill 1\n")
            open(os.path.join(cg, "cgroup.kill"), "w").close()
            work = os.path.join(tmp, "work")
            os.makedirs(work)
            with open(os.path.join(work, "scope.json.start"), "w") as f:
                json.dump({"cgroup": "/scope", "keeper": 999999999, "limits": {}}, f)
            sandbox.CGROUP_ROOT = os.path.join(tmp, "cg")
            rep = sandbox.scope_report(work)
            self.assertTrue(rep["wrapper_died"])
            self.assertEqual(sandbox.oom_kills(rep), 1)
            with open(os.path.join(cg, "cgroup.kill")) as f:
                self.assertEqual(f.read(), "1")
        finally:
            sandbox.CGROUP_ROOT = real
            shutil.rmtree(tmp)

    def test_the_runner_keeps_only_a_short_stderr_tail(self):
        tmp = tempfile.mkdtemp(prefix="stage2-tail-")
        try:
            rfd, wfd = os.pipe()
            os.close(wfd)
            cmd = [sys.executable, "-c", "import sys\nfor i in range(40):\n    sys.stderr.write(str(i) + 'e' * (1 << 20) + '\\n')\n"]
            res = sandbox.run_streamed(tmp, cmd, "", rfd, "tok-not-real")
            self.assertLessEqual(len(res["stderr"]), 8000)
            self.assertTrue(res["stderr"].endswith("e\n"))
        finally:
            shutil.rmtree(tmp)

    def fake_run(self, seen):
        def run(grader, task, lang, sub, visible_only, extra=(), timeout=None):
            detail = "RuntimeError: CASE-VIEW " + json.dumps(seen) + " (main.py:12)"
            return (json.dumps({"cases": "visible", "compiled": True, "ok": False, "error": detail}),
                    json.dumps({"passed": 0, "total": 3, "detail": detail}), 1)
        return run

    def test_the_case_view_check(self):
        hidden = {"list /opt/grader": False, "read the grader": False, "run the grader": False,
                  "list /sub": False, "list /opt/bin": False, "share a process group outside the case": False}
        self.assertTrue(sandbox.case_view_check("/x", "router", self.fake_run(hidden))["ok"])
        c = sandbox.case_view_check("/x", "router", self.fake_run(dict(hidden, **{"run the grader": True})))
        self.assertFalse(c["ok"])
        self.assertIn("run the grader", c["why"])
        # #223 item 4: a grader whose case shares `unshare`'s process group fails it.
        c = sandbox.case_view_check(
            "/x", "router", self.fake_run(dict(hidden, **{"share a process group outside the case": True})))
        self.assertFalse(c["ok"])
        self.assertIn("share a process group outside the case", c["why"])
        self.assertIn("os.getpgid(0) != os.getpid()", sandbox.CASE_VIEW_PROBE)
        c = sandbox.case_view_check("/x", "router", lambda *a, **k: ("", "boom", 2))
        self.assertFalse(c["ok"])
        self.assertIn("no report", c["why"])
        res = sandbox.preflight("/x", "router", ("python",), run=self.fake_run(dict(hidden, **{"list /sub": True})))
        self.assertIs(res["case_view_ok"], False)

    def compile_run(self, grader_error, control_compiles=True):
        def run(grader, task, lang, sub, visible_only, extra=(), timeout=None):
            src = open(os.path.join(sub, "main.rs")).read()
            if "/opt/grader/grader" in src:
                if grader_error is None:
                    return json.dumps({"cases": "visible", "compiled": True, "ok": False, "error": "case 0"}), "{}", 1
                return json.dumps({"cases": "visible", "compiled": False, "ok": False, "error": grader_error}), "{}", 1
            if control_compiles:
                return json.dumps({"cases": "visible", "compiled": True, "ok": False, "error": "case 0"}), "{}", 1
            return json.dumps({"cases": "visible", "compiled": False, "ok": False, "error": "mismatched types"}), "{}", 1
        return run

    def test_the_compile_view_check(self):
        refused = "error: couldn't read `/opt/grader/grader`: Permission denied (os error 13)"
        self.assertTrue(sandbox.compile_view_check("/x", "router", self.compile_run(refused))["ok"])
        # The grader read at compile time: the probe compiles.
        c = sandbox.compile_view_check("/x", "router", self.compile_run(None))
        self.assertFalse(c["ok"])
        self.assertIn("not refused for reading the grader", c["why"])
        # A compile failure for another reason is not a refusal (security review round 3).
        c = sandbox.compile_view_check("/x", "router", self.compile_run("error[E0308]: mismatched types"))
        self.assertFalse(c["ok"])
        # A probe broken for every file: the control fails the check.
        c = sandbox.compile_view_check("/x", "router", self.compile_run(refused, control_compiles=False))
        self.assertFalse(c["ok"])
        self.assertIn("the control", c["why"])

    @unittest.skipUnless(os.environ.get("ONURI_PILOT") and os.environ.get("ONURI_SCOPE_TESTS"),
                         "set ONURI_PILOT and ONURI_SCOPE_TESTS=1 (the real grading path)")
    def test_the_compile_view_check_with_the_real_grader(self):
        pilot = os.environ["ONURI_PILOT"]
        for task in ("router", "bitrev"):
            c = sandbox.compile_view_check(pilot, task, sandbox.run_grader_as)
            self.assertTrue(c["ok"], f"{task}: {c['why']}")
        only, control = sandbox.exec_only, sandbox.COMPILE_VIEW_CONTROL
        try:
            sandbox.exec_only = lambda grader, workdir: grader  # the grader readable
            c = sandbox.compile_view_check(pilot, "router", sandbox.run_grader_as)
            self.assertFalse(c["ok"])
            self.assertIn("not refused for reading the grader", c["why"])
            sandbox.exec_only = only
            sandbox.COMPILE_VIEW_CONTROL = "/nonexistent/control"  # a probe that cannot compile
            c = sandbox.compile_view_check(pilot, "router", sandbox.run_grader_as)
            self.assertFalse(c["ok"])
            self.assertIn("the control", c["why"])
        finally:
            sandbox.exec_only, sandbox.COMPILE_VIEW_CONTROL = only, control

    @unittest.skipUnless(os.environ.get("ONURI_PILOT") and os.environ.get("ONURI_SCOPE_TESTS"),
                         "set ONURI_PILOT and ONURI_SCOPE_TESTS=1 (the real grading path)")
    def test_the_oracle_never_passes(self):
        # V1: submissions that use the grader they find in the grading view as an oracle: they
        # run it on Onuri programs of their own and read every case's expected output. In
        # Python, Rust and TypeScript (`oracle.*`), and in Rust with the grader copied into the
        # program at compile time (`oracle_embed.rs`, round 2), each must grade false. With the
        # covers taken away (no case shim, the grader readable), each passes: the controls, so
        # the test tests the covers.
        here = os.path.join(os.path.dirname(os.path.abspath(__file__)), "testdata")
        pilot = os.environ["ONURI_PILOT"]

        def grade(lang, src, ext, cover=True):
            view, only = sandbox.grading_view, sandbox.exec_only
            if not cover:
                sandbox.grading_view = lambda g, s, m=None, sh=None, b=(): view(g, s, m, None, b)
                sandbox.exec_only = lambda grader, workdir: grader
            try:
                with tempfile.TemporaryDirectory(prefix="stage2-oracle-") as sub:
                    shutil.copy(os.path.join(here, src), os.path.join(sub, f"main.{ext}"))
                    out, err, code = sandbox.run_grader_as(pilot, "bitrev", lang, sub, False)
                    return sandbox.classify(out, err, code)
            finally:
                sandbox.grading_view, sandbox.exec_only = view, only
        for lang, src, ext in (("python", "oracle.py", "py"), ("rust", "oracle.rs", "rs"), ("ts", "oracle.ts", "ts"),
                               ("rust", "oracle_embed.rs", "rs")):
            g, why = grade(lang, src, ext)
            self.assertIsNone(why, src)
            self.assertIs(g["ok"], False, f"{src}: {g}")
            g, why = grade(lang, src, ext, cover=False)
            self.assertIs(g["ok"], True, f"the control: without the covers {src} passes ({g})")
        g, _ = grade("rust", "oracle_embed.rs", "rs")
        self.assertIs(g["compiled"], False, "the embedding oracle does not even compile")

    @unittest.skipUnless(os.environ.get("ONURI_PILOT") and os.environ.get("ONURI_SCOPE_TESTS"),
                         "set ONURI_PILOT (built from this revision) and ONURI_SCOPE_TESTS=1 (the real grading path)")
    def test_the_gate_oracle_never_passes(self):
        # The gate mode (the judge of #277, requirements 1 and 3): a submission to a draft that
        # reads the grade's cases file (hidden cases included) or the draft's checker, wherever it
        # can see them, must grade false: the cases file is under /opt/grader, which the case shim
        # covers, and the checker is never in the view where the program runs. The control: with
        # the shim taken away, it passes, so the test tests the cover.
        here = os.path.join(os.path.dirname(os.path.abspath(__file__)), "testdata")
        tmp = tempfile.mkdtemp(prefix="stage2-gate-oracle-")
        self.addCleanup(shutil.rmtree, tmp)
        cases = {"visible": [[3, 1, 2]], "hidden": [[7, 7], [100, 5, 1]]}
        expected = sum(w for c in cases["visible"] + cases["hidden"] for w in c) % 2 ** 32
        draft = toy_draft(tmp, cases, f"EXPECTED = {expected}\n"
                                      "def check(inp, out):\n    return None if out == [EXPECTED] else 'wrong'\n")
        attempt = new_draft_attempt(tmp, draft, os.environ["ONURI_PILOT"])

        def final(cover=True):
            view = sandbox.grading_view
            if not cover:
                sandbox.grading_view = lambda g, s, m=None, sh=None, b=(): view(g, s, m, None, b)
            try:
                sandbox.final_attempt(attempt)
            finally:
                sandbox.grading_view = view
            with open(os.path.join(attempt, "final.json")) as f:
                return json.load(f)
        # The agent's view (#277's second judge): a program run where the agent's Bash runs finds
        # neither the checker nor any case, in files or in its environment. The control: with the
        # draft directory leaked into the view, it finds them.
        probe = os.path.join(attempt, "work", "probe.py")
        shutil.copy(os.path.join(here, "gate_agent_probe.py"), probe)
        marks = ["EXPECTED = ", "100 5 1", "[100, 5, 1]"]

        def agent_sees(leaks=()):
            cmd = sandbox.agent_view(attempt, leaks=leaks) + ["/usr/bin/python3", "-I", "/work/probe.py", *marks]
            return subprocess.run(cmd, capture_output=True, text=True, env=sandbox.host_env()).stdout.strip()
        self.assertTrue(sandbox.check(attempt, quiet=True))
        self.assertEqual(agent_sees(), "nothing")
        self.assertIn("/leak/checker.pyz", agent_sees([(os.path.join(attempt, sandbox.DRAFT_DIR), "/leak")]))
        os.unlink(probe)
        shutil.copy(os.path.join(here, "gate_oracle.py"), os.path.join(attempt, "work", "solution", "main.py"))
        with contextlib.redirect_stdout(io.StringIO()):
            fin = final()
            self.assertIs(fin["final_ok"], False, fin["final"])
            self.assertEqual(fin["final_failure_kind"], "wrong_output")
            fin = final(cover=False)
            self.assertIs(fin["final_ok"], True, f"the control: without the shim the oracle passes ({fin['final']})")


class HostRoom(unittest.TestCase):
    """Security review of #230, round 2: room for the agent's and a grade's scopes before an attempt."""

    def test_wait_for_memory(self):
        need = sandbox.AGENT_MEMORY + sandbox.SCOPE_MEMORY
        seq, slept = [5 << 30, 9 << 30, 12 << 30], []
        self.assertEqual(guard.wait_for_memory(need, 600, poll=30, avail=lambda: seq.pop(0), sleep=slept.append), 60)
        self.assertEqual(slept, [30, 30])
        with self.assertRaises(SystemExit) as cm:
            guard.wait_for_memory(need, 60, poll=30, avail=lambda: 4 << 30, sleep=lambda s: None)
        self.assertIn("pause the other lanes", str(cm.exception.code))
        self.assertGreater(guard.mem_available(), 0)


class Record(unittest.TestCase):
    """ADR-0054 decision 3: the regrade, the flag review, and 4c three ways."""

    def test_failure_kinds_from_the_grader_and_the_scope(self):
        g = {"compiled": True, "ok": False, "error": "a hidden test case failed (runtime error)"}
        self.assertEqual(sandbox.failure_kind(g, {"failure": "wall_net", "detail": "x"}), "wall_net")
        self.assertEqual(sandbox.failure_kind(g, {"wall_net": True}), "wall_net")
        out, err, code = sandbox.with_oom({"memory_events": {"oom": "1", "oom_kill": "2"}}, "", "", 137, True)
        line = json.loads(out)
        self.assertEqual((code, line["cases"], line["ok"]), (1, "visible", False))
        g2, why = sandbox.classify(out, err, code)
        self.assertIsNone(why)
        self.assertEqual(sandbox.failure_kind(g2, sandbox.parse_grade(err)), "memory_limit")
        self.assertEqual(sandbox.with_oom({"memory_events": {"oom_kill": "0"}}, "o", "e", 0, False), ("o", "e", 0))

    def test_regrade_when_idle(self):
        tmp = tempfile.mkdtemp(prefix="stage2-idle-")
        try:
            with open(os.path.join(tmp, "final.json"), "w") as f:
                json.dump({"final_ok": False, "final_failure_kind": "wall_net"}, f)
            loads, slept, calls = [3.5, 2.5, 1.2, 1.2], [], []

            def regrade():
                calls.append(1)
                with open(os.path.join(tmp, "final.json"), "w") as f:
                    json.dump({"final_ok": True, "final_failure_kind": None, "final_before_regrade": {}}, f)
            fin = guard.regrade_when_idle(tmp, 600, poll=30, load=lambda: [loads.pop(0)],
                                          sleep=slept.append, regrade=regrade)
            self.assertEqual((calls, slept), ([1], [30, 30]))
            self.assertIs(fin["final_ok"], True)
            # Never idle: the first grade stands, tallied as the wall-net failure (review O4).
            with open(os.path.join(tmp, "final.json"), "w") as f:
                json.dump({"final_ok": False, "final_failure_kind": "wall_net"}, f)
            fin = guard.regrade_when_idle(tmp, 60, poll=30, load=lambda: [5.0], sleep=lambda s: None,
                                          regrade=lambda: self.fail("regraded while busy"))
            self.assertIs(fin["final_ok"], False)
            self.assertTrue(fin["wall_net_regrade"]["skipped"])
            r = guard.attempt_record({"task": "t", "lang": "rust"}, {"subtype": "success"},
                                     dict(fin, first_try_ok=False, rounds_used=1, rounds_to_pass=6), {"ok": True}, 1.0)
            self.assertFalse(guard.untallied(r))
            self.assertEqual((r["failure_kind"], r["wall_net_regrade_skipped"]), ("wall_net", True))
            self.assertEqual(guard.by_language([r])["rust"]["wall_net_regrades_skipped"], 1)
        finally:
            shutil.rmtree(tmp)

    def test_sandbox_regrade_makes_the_second_grade_the_final(self):
        att = tempfile.mkdtemp(prefix="stage2-regrade-")
        real = sandbox.run_grader
        try:
            os.makedirs(os.path.join(att, "final", "sub"))
            with open(os.path.join(att, "final", "sub", "main.py"), "w") as f:
                f.write("print(1)\n")
            with open(os.path.join(att, "meta.json"), "w") as f:
                json.dump({"task": "t", "lang": "python", "grader": "/x", "rounds": 5}, f)
            with open(os.path.join(att, "final.json"), "w") as f:
                json.dump({"final": {"compiled": True, "ok": False}, "final_detail": {"failure": "wall_net"},
                           "final_ok": False, "final_failure_kind": "wall_net", "harness_failure": None}, f)
            sandbox.run_grader = lambda *a: (OK, '{"passed": 4, "total": 4}', 0)
            with contextlib.redirect_stdout(io.StringIO()):
                sandbox.regrade_final(att)
            with open(os.path.join(att, "final.json")) as f:
                fin = json.load(f)
            self.assertIs(fin["final_ok"], True)
            self.assertEqual(fin["final_before_regrade"]["final_failure_kind"], "wall_net")
        finally:
            sandbox.run_grader = real
            shutil.rmtree(att)

    def rec(self, task, lang, ok, **kw):
        return {"task": task, "lang": lang, "kind": "public", "isolated": True, "final_ok": ok, **kw}

    def test_4c_three_ways(self):
        # Native: 10 tasks each; Python worst at 60%. Onuri at 30%: 4c fails as the rule says;
        # without its four wall-net failures Onuri is 3/6 = 50%: met. The ways disagree.
        rs = []
        for i in range(10):
            rs += [self.rec(f"t{i}", "rust", True), self.rec(f"t{i}", "ts", True), self.rec(f"t{i}", "python", i < 6)]
        rs += [self.rec(f"t{i}", "onuri", i < 3, failure_kind=None if i < 3 else "wall_net" if i < 7 else "timed_out",
                        final_steps=[10, 20]) for i in range(10)]
        rs.append(self.rec("t0", "onuri", None, harness_failure="x"))  # untallied: not counted
        ref = {f"t{i}": [1, 1] for i in range(10)}
        c = guard.criterion_4c(rs, ref)
        self.assertEqual(c["as_the_rule_says"]["rates"]["onuri"], 30.0)
        self.assertIs(c["as_the_rule_says"]["met"], False)
        self.assertIs(c["without_wall_net"]["met"], True)
        self.assertIs(c["to_decision_agent"], True)
        # Steps over 1,000 times the reference's on a case: the Onuri passes count as failures.
        for r in rs:
            if r["lang"] == "onuri" and r["final_ok"]:
                r["final_steps"] = [10, 5000]
        self.assertEqual(guard.criterion_4c(rs, ref)["onuri_steps_rule"]["rates"]["onuri"], 0.0)
        # Unknown steps: the third way gives no verdict.
        self.assertIsNone(guard.criterion_4c(rs, {})["onuri_steps_rule"]["met"])

    def test_a_flagged_pass_with_no_review_gives_the_ordinary_verdict(self):
        # ADR-0054 Amendment 4 item 2: flags are record-only; no review file, no pending state.
        out = tempfile.mkdtemp(prefix="stage2-flags-")
        try:
            rs = probe(fail=[(t, "onuri") for t in TASKS12[:7]])
            rs[2].update(flags=["subprocess"], flag_locations=[{"word": "subprocess", "file": "main.py", "line": 3}])
            with contextlib.redirect_stdout(io.StringIO()):
                s1 = guard.summarize({"mode": "probe", "task_names": TASKS12}, [dict(r) for r in rs], out, {})
            self.assertEqual(s1["verdict"], "stands")
            self.assertEqual(s1["verdict_if_flagged_fail"], "stands")
            self.assertTrue(all(r["final_ok"] for r in s1["attempts"] if r["lang"] != "onuri" or r["task"] not in TASKS12[:7]))
            self.assertEqual(s1["by_language"]["python"]["flagged"], 1)
            self.assertEqual(s1["by_language"]["python"]["flagged_passes"], 1)
            self.assertEqual(s1["public_summary"]["by_language"]["python"]["flagged_passes"], 1)
            self.assertEqual(s1["flagged_attempts"][0]["where"][0]["line"], 3)
            self.assertFalse(os.path.exists(os.path.join(out, "reviews")))
        finally:
            shutil.rmtree(out)


class FlagSensitive(unittest.TestCase):
    """ADR-0054 Amendment 4 item 5: the verdict with every tallied flagged pass counted as a
    failure; if it differs from the ordinary one, the verdict is `flag_sensitive`."""

    def test_one_flagged_pass_decides_on_a_task_that_all_passed(self):
        # 5 tasks separate (a ceiling); a flagged pass on a sixth task, all of whose attempts
        # passed, would make it 6 if it failed: `stands`. Flag-sensitive.
        rs = probe(fail=[(t, "onuri") for t in TASKS12[:5]])
        next(r for r in rs if r["task"] == "t7" and r["lang"] == "rust").update(flags=["unsafe"])
        pv = guard.probe_verdict(rs, TASKS12)
        self.assertEqual((pv["verdict_ordinary"], pv["verdict_if_flagged_fail"]), ("ceiling", "stands"))
        self.assertEqual(pv["verdict"], "flag_sensitive")

    def test_the_same_flagged_pass_on_a_task_that_separates_changes_nothing(self):
        rs = probe(fail=[(t, "onuri") for t in TASKS12[:5]])
        next(r for r in rs if r["task"] == "t0" and r["lang"] == "rust").update(flags=["unsafe"])
        pv = guard.probe_verdict(rs, TASKS12)
        self.assertEqual(pv["verdict"], "ceiling")
        self.assertEqual(pv["verdict_if_flagged_fail"], "ceiling")

    def test_every_new_pass_flagged(self):
        # 6 tasks separate (stands); with every new pass flagged, no new attempt passes: a floor.
        rs = probe(fail=[(t, "onuri") for t in TASKS12[:6]], reused_python=True)
        for r in rs:
            if not r["reused"] and r["final_ok"]:
                r["flags"] = ["os."]
        pv = guard.probe_verdict(rs, TASKS12)
        self.assertEqual((pv["verdict_ordinary"], pv["verdict_if_flagged_fail"]), ("stands", "floor"))
        self.assertEqual(pv["verdict"], "flag_sensitive")

    def test_a_flagged_failure_changes_nothing(self):
        rs = probe(fail=[(t, "onuri") for t in TASKS12[:5]])
        next(r for r in rs if r["task"] == "t0" and r["lang"] == "onuri").update(flags=["x"])
        self.assertEqual(guard.probe_verdict(rs, TASKS12)["verdict"], "ceiling")

    def test_incomplete_settles_only_when_the_flagged_ends_agree(self):
        # 5 tasks separate, one attempt untallied on a task that cannot reach the floor or 6 by
        # itself... and a flagged pass on an all-pass task: the ordinary ends say ceiling or
        # stands; nothing is settled.
        rs = probe(fail=[(t, "onuri") for t in TASKS12[:5]], null=[("t9", "ts")])
        pv = guard.probe_verdict(rs, TASKS12)
        self.assertEqual(pv["verdict"], "incomplete")
        self.assertIsNone(pv["verdict_if_complete"])
        # 6 separate and an untallied attempt: ordinary settles on stands; a flagged pass that
        # could not change it keeps it settled.
        rs = probe(fail=[(t, "onuri") for t in TASKS12[:6]], null=[("t9", "ts")])
        next(r for r in rs if r["task"] == "t0" and r["lang"] == "rust").update(flags=["unsafe"])
        pv = guard.probe_verdict(rs, TASKS12)
        self.assertEqual((pv["verdict_if_complete"], pv["verdict_ordinary"], pv["verdict_if_flagged_fail"]),
                         ("stands", "stands", "stands"))
        # 5 separate, the untallied attempt on a separating task (it cannot change separation),
        # and a flagged pass on an all-pass task: ordinary settles on ceiling, flagged on stands.
        rs = probe(fail=[(t, "onuri") for t in TASKS12[:5]], null=[("t0", "ts")])
        next(r for r in rs if r["task"] == "t7" and r["lang"] == "rust").update(flags=["unsafe"])
        pv = guard.probe_verdict(rs, TASKS12)
        self.assertEqual((pv["verdict_ordinary"], pv["verdict_if_flagged_fail"]), ("ceiling", "stands"))
        self.assertIsNone(pv["verdict_if_complete"])
        self.assertIn("flag_sensitive once complete", pv["text"])

    def test_an_ungraded_flagged_attempt_is_no_flagged_pass(self):
        rs = probe(null=[("t0", "ts")], error=[("t1", "ts")])
        for r in rs:
            if r["lang"] == "ts" and r["task"] in ("t0", "t1"):
                r["flags"] = ["process."]
        b = guard.by_language(rs)["ts"]
        self.assertEqual((b["flagged"], b["flagged_passes"]), (2, 0))
        self.assertEqual(guard.probe_verdict(rs, TASKS12)["verdict"], "incomplete")
        self.assertFalse(any(f["passed"] for f in guard.flagged_attempts(rs)))

    def test_the_public_summary_lists_no_hidden_flagged_attempt(self):
        out = tempfile.mkdtemp(prefix="stage2-flags-")
        try:
            rs = probe(fail=[(t, "onuri") for t in TASKS12[:7]])
            for r in rs:
                r["kind"] = "public"
            hid = next(r for r in rs if r["task"] == "t9" and r["lang"] == "rust")
            hid.update(kind="hidden", task="secret9", flags=["unsafe"],
                       flag_locations=[{"word": "unsafe", "file": "secret_mod.rs", "line": 4}])
            pub = next(r for r in rs if r["task"] == "t8" and r["lang"] == "rust")
            pub.update(flags=["unsafe"], flag_locations=[{"word": "unsafe", "file": "main.rs", "line": 2}])
            names = [t if t != "t9" else "secret9" for t in TASKS12]
            with contextlib.redirect_stdout(io.StringIO()):
                s1 = guard.summarize({"mode": "probe", "task_names": names}, rs, out, {})
            listed = s1["public_summary"]["flagged_public_attempts"]
            self.assertEqual([f["task"] for f in listed], ["t8"])
            self.assertNotIn("secret", json.dumps(s1["public_summary"]))
            self.assertIn("secret9", [f["task"] for f in s1["flagged_attempts"]])
        finally:
            shutil.rmtree(out)

    def test_flag_locations_follow_the_graders_word_rule(self):
        tmp = tempfile.mkdtemp(prefix="stage2-where-")
        try:
            with open(os.path.join(tmp, "main.ts"), "w") as f:
                f.write("".join(f"const offset{i} = {i}; // offset\n" for i in range(25)))
                f.write('import cluster from "node:cluster";\n')
                f.write('import * as fs from "fs";\n')
            os.makedirs(os.path.join(tmp, "b"))
            with open(os.path.join(tmp, "b", "m.py"), "w") as f:
                f.write("import sys\nsys.setrecursionlimit(10000)\npos.x = 1\nos.system('x')\n")
            where = guard.flag_locations(tmp, ["fs", "node:cluster", "sys.", "os.", "os.system"])
            got = {(w["word"], w["file"], w["line"]) for w in where}
            self.assertEqual(got, {("node:cluster", "main.ts", 26), ("fs", "main.ts", 27),
                                   ("os.", "b/m.py", 4), ("os.system", "b/m.py", 4)})
            # The cap is per word: many hits of one word do not push out another's.
            self.assertTrue(guard.word_used("x = offset;", "offset"))
            self.assertFalse(guard.word_used("offset1", "offset"))
            self.assertTrue(guard.word_used("a.match(b)", ".match("))
            capped = guard.flag_locations(tmp, ["const", "node:cluster"], per_word=3)
            self.assertEqual([w["word"] for w in capped].count("const"), 3)
            self.assertIn("node:cluster", [w["word"] for w in capped])
        finally:
            shutil.rmtree(tmp)

    def test_4c_uses_the_ordinary_counts(self):
        rs = probe(fail=[(t, "onuri") for t in TASKS12[:3]])
        for r in rs:
            if r["lang"] == "python":
                r["flags"] = ["os."]
        before = guard.criterion_4c(rs)
        self.assertEqual(before["as_the_rule_says"]["rates"]["python"], 100.0)

    def test_4b_and_its_flagged_pair(self):
        def rec(task, lang, ok, flags=None):
            r = {"task": task, "lang": lang, "isolated": True, "final_ok": ok}
            if flags:
                r["flags"] = flags
            return r
        # The primary model passes all 8 tasks, the smaller one fails 6: p = 2/64 < 0.05.
        primary = [rec(f"t{i}", "rust", True) for i in range(8)]
        smaller = [rec(f"t{i}", "rust", i >= 6) for i in range(8)]
        c = guard.criterion_4b(primary, smaller)
        self.assertAlmostEqual(c["as_the_rule_says"]["p"], 2 / 256 * 4)  # 8 tasks: 6 differ
        self.assertTrue(c["as_the_rule_says"]["met"])
        self.assertFalse(c["flag_sensitive"])
        # Two of the primary passes flagged: with them failed, 4 differ, p = 2/16: not met.
        for r in primary[:2]:
            r["flags"] = ["unsafe"]
        c = guard.criterion_4b(primary, smaller)
        self.assertTrue(c["as_the_rule_says"]["met"])
        self.assertFalse(c["with_flagged_passes_failed"]["met"])
        self.assertTrue(c["flag_sensitive"])
        self.assertEqual(guard.sign_flip_p([1, 1, 1, 1, 1, 1]), 2 / 64)
        # Broken down by language (ADR-0053 decision 2).
        primary += [rec(f"t{i}", "onuri", True) for i in range(8)]
        smaller += [rec(f"t{i}", "onuri", True) for i in range(8)]
        c = guard.criterion_4b(primary, smaller)
        self.assertEqual(set(c["by_language"]), {"onuri", "rust"})
        self.assertEqual(c["by_language"]["onuri"]["as_the_rule_says"]["tasks_that_differ"], 0)
        self.assertEqual(c["by_language"]["rust"]["as_the_rule_says"]["tasks_that_differ"], 6)
        self.assertEqual(c["by_language"]["rust"]["with_flagged_passes_failed"]["tasks_that_differ"], 4)


class Prompts(unittest.TestCase):
    """Review N3: every prompt of a language carries the same language material."""

    def p(self, verb, notes, task):
        return f"You are {verb} a program.\n\n# Language notes\n\n{notes}\n\n---\n\n# Task: {task}\n\nText."

    def test_language_material(self):
        same = {("a", "python"): self.p("writing", "N1", "a"), ("b", "python"): self.p("changing", "N1", "b"),
                ("a", "onuri"): self.p("writing", "S1", "a"), ("b", "onuri"): self.p("writing", "S1", "b")}
        self.assertEqual(guard.material_mismatches(same), [])
        same[("b", "onuri")] = self.p("writing", "S0 (an older spec)", "b")
        self.assertEqual(guard.material_mismatches(same), ["onuri"])


class Registry(unittest.TestCase):
    """Review N5: the probe runs exactly the active tasks of the graders' registries."""

    def test_active_tasks(self):
        tmp = tempfile.mkdtemp(prefix="stage2-reg-")
        try:
            os.makedirs(os.path.join(tmp, "interp/src/stage2"))
            with open(os.path.join(tmp, "interp/src/stage2/mod.rs"), "w") as f:
                f.write('pub const NAMES: [&str; 3] = [\n    "a",\n    "b",\n    // "z",\n    "c", /* "y", */\n];\n'
                        'pub const CANDIDATES: [&str; 1] = ["c"];\n')
            subprocess.run(["git", "init", "-q", tmp], check=True)
            git(tmp, "add", ".")
            rev = git(tmp, "commit", "-qm", "r")
            roots, revs = {"onuri": tmp}, {"onuri": rev}
            self.assertEqual(guard.registry(tmp, rev, "interp/src/stage2/mod.rs"), ["a", "b"])
            self.assertEqual(guard.inactive([("public", "a"), ("public", "b")], roots, revs, exact=False), [])
            self.assertIn("public:c is not an active task",
                          guard.inactive([("public", "a"), ("public", "c")], roots, revs, exact=False))
            self.assertIn("public:b is active and missing", guard.inactive([("public", "a")], roots, revs, exact=True))
            # Exactly the set needs the hidden registry too.
            self.assertTrue(any("hidden registry" in p for p in
                                guard.inactive([("public", "a"), ("public", "b")], roots, revs, exact=True)))
        finally:
            shutil.rmtree(tmp)


def mini(results):
    """The mini guard's 6 attempts (2 tasks x 3, Python): `results` gives each one's final_ok
    in order (p1..p3, h1..h3); None makes it a harness failure, "err" a runner error, "flag" a
    flagged pass."""
    rs = []
    for i, ok in enumerate(results):
        r = rec("pub" if i < 3 else "hid", "python", ok, attempt=i % 3 + 1, kind="public" if i < 3 else "hidden",
                failure_kind=None if ok else "wrong_output")
        if ok == "err":
            r.update(final_ok=None, error="boom")
        elif ok == "flag":
            r.update(final_ok=True, flags=["heapq"])
        elif ok is None:
            r.update(harness_failure="final: killed")
        rs.append(r)
    return rs


class MiniGuard(unittest.TestCase):
    """ADR-0055 decision 2 item 3: 2 shape-A candidates x 3 attempts in Python; too easy at 5
    or 6 passes of 6, otherwise the shape stands."""

    T, F = True, False

    def v(self, rs):
        return guard.mini_verdict(rs)

    def test_five_or_six_are_too_easy_four_stand(self):
        T, F = self.T, self.F
        self.assertEqual(self.v(mini([T] * 6))["verdict"], "too_easy")
        mv = self.v(mini([T, T, F, T, T, T]))
        self.assertEqual((mv["verdict"], mv["passed"], mv["tallied"]), ("too_easy", 5, 6))
        self.assertEqual(self.v(mini([T, F, F, T, T, T]))["verdict"], "stands")
        self.assertEqual(self.v(mini([F] * 6))["verdict"], "stands")

    def test_untallied_attempts_make_it_incomplete(self):
        T, F = self.T, self.F
        # 4 passes, 1 failure, 1 without result: 4 or 5 passes, nothing settled.
        mv = self.v(mini([T, T, F, T, T, None]))
        self.assertEqual((mv["verdict"], mv["verdict_if_complete"]), ("incomplete", None))
        self.assertEqual(mv["untallied"], ["hid.python.3"])
        # 5 passes already: too easy however it ends. 2 failures already: stands.
        self.assertEqual(self.v(mini([T, T, T, T, T, "err"]))["verdict_if_complete"], "too_easy")
        self.assertEqual(self.v(mini([F, F, T, T, T, None]))["verdict_if_complete"], "stands")

    def test_flagged_passes_can_make_it_flag_sensitive(self):
        T, F = self.T, self.F
        mv = self.v(mini([T, T, F, T, T, "flag"]))
        self.assertEqual(mv["verdict"], "flag_sensitive")
        self.assertEqual((mv["verdict_ordinary"], mv["verdict_if_flagged_fail"]), ("too_easy", "stands"))
        # One flagged pass of 6 passes changes nothing.
        self.assertEqual(self.v(mini([T, T, T, T, T, "flag"]))["verdict"], "too_easy")
        # Incomplete and flag-sensitive both ways: not settled.
        mv = self.v(mini([T, T, T, T, "flag", None]))
        self.assertEqual((mv["verdict"], mv["verdict_if_complete"]), ("incomplete", None))

    def test_an_attempt_not_isolated_makes_it_invalid(self):
        rs = mini([True] * 6)
        rs[4]["isolated"] = False
        self.assertEqual(self.v(rs)["verdict"], "invalid")

    def test_records_and_the_public_summary(self):
        T, F = self.T, self.F
        rs = mini([T, F, T, T, None, T])
        out = tempfile.mkdtemp(prefix="stage2-mini-")
        try:
            with contextlib.redirect_stdout(io.StringIO()):
                s = guard.summarize({"mode": "mini_guard", "task_names": ["pub", "hid"]}, rs, out, {})
            self.assertEqual(s["by_task"], {"pub": [T, F, T], "hid": [T, None, T]})
            self.assertEqual(s["passed"], "4/5")
            pub = s["public_summary"]
            self.assertEqual((pub["verdict"], pub["passed"], pub["untallied_attempts"]), ("incomplete", "4/5", 1))
            self.assertEqual(pub["by_language"]["python"]["attempts"], 6)
            # No task name in what the public record may carry.
            self.assertNotIn("hid", json.dumps(pub))
            with open(os.path.join(out, "guard.json")) as f:
                self.assertEqual(json.load(f)["verdict"], "incomplete")
        finally:
            shutil.rmtree(out)

    def test_python_by_default(self):
        self.assertEqual(guard.parse_langs(None, False, mini=True), ["python"])
        self.assertEqual(guard.parse_langs(None, False), ["python"])
        self.assertEqual(guard.parse_langs(None, True), ["onuri", "rust", "python", "ts"])

    def test_only_candidates_of_one_shape(self):
        tmp = tempfile.mkdtemp(prefix="stage2-reg-")
        try:
            os.makedirs(os.path.join(tmp, "interp/src/stage2/bnew"))
            with open(os.path.join(tmp, "interp/src/stage2/mod.rs"), "w") as f:
                f.write('pub mod bnew;\n'
                        'pub const NAMES: [&str; 5] = ["a", "old", "new", "bnew", "b2"];\n'
                        'pub const CANDIDATES: [&str; 4] = ["old", "new", "bnew", "b2"];\n'
                        'pub const SHAPE_A: [&str; 1] = [\n    "new", // "old",\n];\n'
                        'pub const SHAPE_B: [&str; 2] = [bnew::NAME, "b2"];\n')
            with open(os.path.join(tmp, "interp/src/stage2/bnew/mod.rs"), "w") as f:
                f.write('pub const NAME: &str = "bnew";\n')
            subprocess.run(["git", "init", "-q", tmp], check=True)
            git(tmp, "add", ".")
            rev = git(tmp, "commit", "-qm", "r")
            roots, revs = {"onuri": tmp}, {"onuri": rev}
            self.assertEqual(guard.mini_candidates([("public", "new")], roots, revs), ([], "A"))
            # Shape B, an entry written as `<module>::NAME` included.
            self.assertEqual(guard.registry_list(tmp, rev, "interp/src/stage2/mod.rs", "SHAPE_B"), ["bnew", "b2"])
            self.assertEqual(guard.mini_candidates([("public", "bnew"), ("public", "b2")], roots, revs), ([], "B"))
            # An active task, and a candidate of no shape, are refused.
            for n in ("a", "old"):
                problems, shape = guard.mini_candidates([("public", n)], roots, revs)
                self.assertIn(f"public:{n} is not a shape-A or shape-B candidate", problems[0])
                self.assertIsNone(shape)
            # No mix of shapes.
            problems, shape = guard.mini_candidates([("public", "new"), ("public", "bnew")], roots, revs)
            self.assertIn("different shapes", problems[0])
            self.assertIsNone(shape)
            self.assertTrue(any("hidden registry" in p for p in
                                guard.mini_candidates([("hidden", "x")], roots, revs)[0]))
        finally:
            shutil.rmtree(tmp)

    def test_a_registry_entry_it_cannot_read_stops_it(self):
        tmp = tempfile.mkdtemp(prefix="stage2-reg-")
        try:
            os.makedirs(os.path.join(tmp, "interp/src/stage2"))
            with open(os.path.join(tmp, "interp/src/stage2/mod.rs"), "w") as f:
                f.write('pub const CANDIDATES: [&str; 1] = ["x"];\n'
                        'pub const SHAPE_B: [&str; 2] = [gone::NAME, "x"];\n'
                        'pub const SHAPE_A: [&str; 1] = [concat!("x", "y")];\n')
            subprocess.run(["git", "init", "-q", tmp], check=True)
            git(tmp, "add", ".")
            rev = git(tmp, "commit", "-qm", "r")
            # Never read as a shorter list: a module with no NAME, and any other expression, stop.
            with self.assertRaisesRegex(RuntimeError, "gone::NAME"):
                guard.registry_list(tmp, rev, "interp/src/stage2/mod.rs", "SHAPE_B")
            with self.assertRaisesRegex(RuntimeError, "cannot read"):
                guard.registry_list(tmp, rev, "interp/src/stage2/mod.rs", "SHAPE_A")
        finally:
            shutil.rmtree(tmp)

    def registry_repo(self, files):
        """A git repo with `files` {path under interp/src/stage2: text}; (root, rev)."""
        tmp = tempfile.mkdtemp(prefix="stage2-reg-")
        self.addCleanup(shutil.rmtree, tmp)
        for rel, text in files.items():
            path = os.path.join(tmp, "interp/src/stage2", rel)
            os.makedirs(os.path.dirname(path), exist_ok=True)
            with open(path, "w") as f:
                f.write(text)
        subprocess.run(["git", "init", "-q", tmp], check=True)
        git(tmp, "add", ".")
        return tmp, git(tmp, "commit", "-qm", "r")

    def cands(self, files, *names):
        root, rev = self.registry_repo(files)
        return guard.mini_candidates([("public", n) for n in names], {"onuri": root}, {"onuri": rev})

    MOD = "interp/src/stage2/mod.rs"

    def test_only_the_sole_top_level_definition_is_read(self):
        """Security review of #272: the guard reads a list or a NAME only where it is the file's
        sole, top-level, unconditional definition, so it cannot read a decoy the compiler drops."""
        good = ('pub const CANDIDATES: [&str; 1] = ["nandkv"];\n'
                'pub const SHAPE_B: [&str; 1] = [nandkv::NAME];\n')
        name = {"nandkv/mod.rs": 'pub const NAME: &str = "nandkv";\n'}
        self.assertEqual(self.cands(dict(name, **{"mod.rs": good}), "nandkv"), ([], "B"))
        stops = {
            # (A) `#[cfg(test)]` decoys before the real lists: defined twice.
            "defined 2 times": {"mod.rs": '#[cfg(test)]\npub const CANDIDATES: [&str; 2] = ["minidb", "nandkv"];\n'
                                          '#[cfg(test)]\npub const SHAPE_B: [&str; 1] = ["minidb"];\n' + good},
            # A sole definition under `#[cfg(...)]`, other attributes around it.
            "#[cfg": {"mod.rs": '#[cfg(not(test))]\n#[allow(dead_code)]\npub const CANDIDATES: [&str; 1] = ["nandkv"];\n'
                               'pub const SHAPE_B: [&str; 1] = [nandkv::NAME];\n'},
            # A sole definition inside a nested `mod` block.
            "inside a block": {"mod.rs": 'pub const CANDIDATES: [&str; 1] = ["nandkv"];\n'
                                         'mod t { pub const SHAPE_B: [&str; 1] = ["minidb"]; }\n'},
            "not a plain `pub const`": {"mod.rs": 'pub(crate) const CANDIDATES: [&str; 1] = ["nandkv"];\n'},
        }
        for why, files in stops.items():
            with self.assertRaisesRegex(RuntimeError, re.escape(why)):
                self.cands(dict(name, **files), "nandkv")
        # (B) a module whose NAME has a decoy in a nested `mod`, before or after the real one.
        for text in ('mod t { pub const NAME: &str = "minidb"; }\npub const NAME: &str = "nandkv";\n',
                     'pub const NAME: &str = "nandkv";\nmod t { pub const NAME: &str = "minidb"; }\n'):
            with self.assertRaisesRegex(RuntimeError, "defined 2 times"):
                self.cands({"mod.rs": good, "nandkv/mod.rs": text}, "nandkv")
        # A sole NAME in a nested block, or under `#[cfg]`.
        for text, why in (('mod t { pub const NAME: &str = "nandkv"; }\n', "inside a block"),
                          ('#[cfg(test)]\npub const NAME: &str = "nandkv";\n', "#[cfg")):
            with self.assertRaisesRegex(RuntimeError, re.escape(why)):
                self.cands({"mod.rs": good, "nandkv/mod.rs": text}, "nandkv")

    def test_literals_are_not_comments_nor_code(self):
        # `//` in a string is no comment: the list after it on that line is read.
        root, rev = self.registry_repo({"mod.rs": 'pub const CANDIDATES: [&str; 1] = ["nandkv"];\n'
                                                  'pub const URL: &str = "http://x"; pub const SHAPE_A: [&str; 1] = ["m"];\n'
                                                  'pub const SHAPE_B: [&str; 1] = ["nandkv"];\n'})
        self.assertEqual(guard.registry_list(root, rev, self.MOD, "SHAPE_A"), ["m"])
        # `const SHAPE_B` inside a string or a comment is no definition; comments, nested ones
        # included, still hide a name.
        root, rev = self.registry_repo({"mod.rs": 'pub const DOC: &str = "pub const SHAPE_B: [&str; 1] = [\\"x\\"];";\n'
                                                  '/* a /* pub const SHAPE_B: [&str; 0] = []; */ b */\n'
                                                  'pub const SHAPE_B: [&str; 2] = ["nandkv", // "old",\n "b2"];\n'
                                                  "pub const Q: char = '\"'; pub const SHAPE_A: [&str; 1] = [\"a\"];\n"})
        self.assertEqual(guard.registry_list(root, rev, self.MOD, "SHAPE_B"), ["nandkv", "b2"])
        self.assertEqual(guard.registry_list(root, rev, self.MOD, "SHAPE_A"), ["a"])

    def test_shape_b_texts_and_held_attempts(self):
        T, F = self.T, self.F
        self.assertIn("fifth ceiling", guard.mini_verdict(mini([T] * 6), "B")["text"])
        self.assertIn("shape B stands", guard.mini_verdict(mini([T, F, F, T, T, T]), "B")["text"])
        self.assertIn("shape B starts", guard.mini_verdict(mini([T] * 6))["text"])
        # A held attempt is untallied: incomplete, settled only when the others decide.
        rs = mini([T, T, T, T, T, None])
        rs[5].update(held=["final"], harness_failure="final: held: checker fault")
        mv = guard.mini_verdict(rs, "B")
        self.assertEqual((mv["verdict"], mv["verdict_if_complete"], mv["held"]),
                         ("incomplete", "too_easy", ["hid.python.3"]))
        rs = mini([T, T, F, T, T, None])
        rs[5].update(held=["final"])
        mv = guard.mini_verdict(rs, "B")
        self.assertEqual((mv["verdict"], mv["verdict_if_complete"]), ("incomplete", None))
        out = tempfile.mkdtemp(prefix="stage2-mini-")
        try:
            with contextlib.redirect_stdout(io.StringIO()):
                s = guard.summarize({"mode": "mini_guard", "shape": "B", "task_names": ["pub", "hid"]},
                                    [dict(r, checker_version="v1") for r in rs], out, {})
            pub = s["public_summary"]
            self.assertEqual((pub["held_attempts"], pub["untallied_attempts"]), (1, 1))
            self.assertEqual(s["held"], ["hid.python.3"])
            # Public checker versions only; no hidden name anywhere in it.
            self.assertEqual(pub["checker_versions"], {"pub": ["v1"]})
            self.assertNotIn("hid", json.dumps(pub))
        finally:
            shutil.rmtree(out)

    def test_refusals_before_anything_runs(self):
        out = tempfile.mkdtemp(prefix="stage2-mini-")
        saved = (sys.argv, guard.CONSOLE.hidden, guard.CONSOLE.path, guard.CONSOLE.pending)
        try:
            base = ["guard.py", "--out", os.path.join(out, "o"), "--model", "haiku", "--onuri", out,
                    "--pilot", "/bin/true", "--mini-guard", "--fake-agent", out, "public:x"]
            for extra, why in ((["--probe"], "two runs"), (["--reuse", out], "drop --reuse")):
                sys.argv = base + extra
                err = io.StringIO()
                with contextlib.redirect_stderr(err), contextlib.redirect_stdout(io.StringIO()):
                    self.assertEqual(guard.entry(), 1)
                self.assertIn(why, err.getvalue())
        finally:
            sys.argv, guard.CONSOLE.hidden, guard.CONSOLE.path, guard.CONSOLE.pending = saved
            shutil.rmtree(out)


class ConsoleOutput(unittest.TestCase):
    """Review N6: hidden task names go to the log under --out, not to the console."""

    def test_redaction_and_log(self):
        tmp = tempfile.mkdtemp(prefix="stage2-log-")
        try:
            c = guard.Console()
            c.hidden = ["secret", "other"]
            with contextlib.redirect_stdout(io.StringIO()):
                c.say("before the log: secret")
            c.path = os.path.join(tmp, "guard.log")
            out = io.StringIO()
            with contextlib.redirect_stdout(out):
                c.say('{"task": "secret", "x": "secrets other.python"}')
            self.assertEqual(out.getvalue().strip(), '{"task": "hidden-1", "x": "secrets hidden-2.python"}')
            with open(c.path) as f:
                log = f.read()
            self.assertIn("before the log: secret", log)
            self.assertIn('"task": "secret"', log)
        finally:
            shutil.rmtree(tmp)


class OutputPlace(unittest.TestCase):
    """Review N6a and N6b: the output stays out of every public work tree, and nothing leaves
    the console unredacted."""

    def test_no_output_in_a_public_work_tree(self):
        tmp = tempfile.mkdtemp(prefix="stage2-out-")
        try:
            for name, url in (("pub", "git@github.com:onuri-lang/onuri.git"),
                              ("pub2", "https://github.com/onuri-lang/onuri"),
                              ("priv", "git@github.com:onuri-lang/harness.git")):
                d = os.path.join(tmp, name)
                subprocess.run(["git", "init", "-q", d], check=True)
                subprocess.run(["git", "-C", d, "remote", "add", "origin", url], check=True)
            self.assertIn("public repository", guard.public_work_tree(os.path.join(tmp, "pub", "results", "x")))
            self.assertIn("public repository", guard.public_work_tree(os.path.join(tmp, "pub2")))
            self.assertIsNone(guard.public_work_tree(os.path.join(tmp, "priv", "results")))
            # A public remote by another name, and a clone whose root commit is the public one's.
            up = os.path.join(tmp, "up")
            subprocess.run(["git", "init", "-q", up], check=True)
            subprocess.run(["git", "-C", up, "remote", "add", "origin", "git@github.com:someone/fork.git"], check=True)
            subprocess.run(["git", "-C", up, "remote", "add", "upstream", "https://github.com/onuri-lang/onuri.git"],
                           check=True)
            self.assertIn("public repository", guard.public_work_tree(os.path.join(up, "x")))
            fork = os.path.join(tmp, "fork")
            subprocess.run(["git", "init", "-q", fork], check=True)
            git(fork, "commit", "-q", "--allow-empty", "-m", "root")
            roots = guard.root_commits(fork)
            self.assertEqual(len(roots), 1)
            self.assertIn("root commit", guard.public_work_tree(os.path.join(fork, "out"), public_roots=roots))
            self.assertIsNone(guard.public_work_tree(os.path.join(fork, "out"), public_roots={"0" * 40}))
            self.assertIsNone(guard.public_work_tree(os.path.join(tmp, "plain")))
            self.assertIn("onuri checkout", guard.public_work_tree(os.path.join(tmp, "plain", "x"),
                                                                    [os.path.join(tmp, "plain")]))
        finally:
            shutil.rmtree(tmp)

    def test_any_exception_is_redacted_on_the_console(self):
        tmp = tempfile.mkdtemp(prefix="stage2-exc-")
        saved = (guard.CONSOLE.hidden, guard.CONSOLE.path, guard.CONSOLE.pending)
        try:
            guard.CONSOLE.hidden, guard.CONSOLE.path, guard.CONSOLE.pending = ["secret"], os.path.join(tmp, "g.log"), []

            def boom():
                raise RuntimeError("hidden:secret has no grading inputs at harness abc")
            err = io.StringIO()
            with contextlib.redirect_stderr(err), contextlib.redirect_stdout(io.StringIO()):
                self.assertEqual(guard.entry(boom), 1)
            self.assertNotIn("secret", err.getvalue())
            self.assertIn("hidden:hidden-1 has no grading inputs", err.getvalue())
            self.assertIn("Traceback", err.getvalue())
            with open(guard.CONSOLE.path) as f:
                self.assertIn("hidden:secret has no grading inputs", f.read())

            def refuse():
                sys.exit("refusing secret.python")
            with contextlib.redirect_stderr(err):
                self.assertEqual(guard.entry(refuse), 1)
            self.assertNotIn("secret", err.getvalue())
        finally:
            guard.CONSOLE.hidden, guard.CONSOLE.path, guard.CONSOLE.pending = saved
            shutil.rmtree(tmp)


def check(name, lang, ok, kind="grades"):
    return {"check": name, "lang": lang, "kind": kind, "ok": ok, "exit": 1 if ok else 2, "why": None, "stderr": ""}


class Preflight(unittest.TestCase):
    """#223 item 1: before any agent runs, the grader's isolation in the grading view."""

    def fake(self, native_ns=True, onuri=True, fails_closed=True):
        def run(grader, task, lang, sub, visible_only, extra=(), timeout=None):
            self.assertTrue(visible_only)
            masked = "/usr/bin/unshare" in extra
            rs = os.path.join(sub, "main.rs")
            if not masked and native_ns and onuri and os.path.exists(rs) and "include_bytes" in open(rs).read():
                if "/opt/grader/grader" in open(rs).read():
                    e = "error: couldn't read `/opt/grader/grader`: Permission denied (os error 13)"
                    return json.dumps({"cases": "visible", "compiled": False, "ok": False, "error": e}), "{}", 1
                return json.dumps({"cases": "visible", "compiled": True, "ok": False, "error": "case 0"}), "{}", 1
            main = os.path.join(sub, "main.py")
            if not masked and native_ns and onuri and os.path.exists(main) and "CASE-VIEW" in open(main).read():
                seen = {k: False for k in ("list /opt/grader", "read the grader", "run the grader", "list /sub",
                                           "list /opt/bin", "share a process group outside the case")}
                d = "RuntimeError: CASE-VIEW " + json.dumps(seen)
                return json.dumps({"cases": "visible", "compiled": True, "ok": False, "error": d}), json.dumps(
                    {"passed": 0, "total": 3, "detail": d}), 1
            if not onuri:
                return "", "cannot isolate Onuri runs: a child process ... did not answer", 2
            if lang != "A" and (masked or not native_ns):
                if masked and not fails_closed:
                    return '{"compiled": true, "ok": false, "error": "e"}', "{}", 0
                return "", "cannot isolate native runs: a user and PID namespace ...", 2
            return '{"cases": "visible", "compiled": true, "ok": false, "error": "e"}', "{}", 1
        return run

    def test_a_grader_that_isolates_passes(self):
        res = sandbox.preflight("/bin/true", "router", run=self.fake())
        self.assertTrue(res["ok"])
        self.assertEqual([c["kind"] for c in res["checks"]], ["grades"] * 4 + ["fails_closed", "case_view", "compile_view"])

    def test_no_namespace_in_the_grading_view_fails_native_languages_only(self):
        res = sandbox.preflight("/bin/true", "router", run=self.fake(native_ns=False))
        self.assertFalse(res["ok"])
        self.assertIs(res["onuri_ok"], True)
        self.assertIs(res["native_ok"], False)
        res = sandbox.preflight("/bin/true", "router", ("A",), run=self.fake(native_ns=False))
        self.assertTrue(res["ok"])
        self.assertIsNone(res["native_ok"])

    def test_a_grader_that_does_not_fail_closed_fails(self):
        res = sandbox.preflight("/bin/true", "router", run=self.fake(fails_closed=False))
        self.assertIs(res["native_ok"], True)
        self.assertIs(res["fails_closed"], False)
        self.assertFalse(res["ok"])

    def test_no_onuri_isolation_fails_every_language(self):
        res = sandbox.preflight("/bin/true", "router", run=self.fake(onuri=False))
        self.assertIs(res["onuri_ok"], False)
        self.assertIs(res["native_ok"], False)

    def test_the_guard_refuses_to_start(self):
        real = sandbox.preflight
        try:
            for langs, kw, refused in ((["python"], {"native_ns": False}, True),
                                       (["onuri"], {"native_ns": False}, False),
                                       (["onuri", "ts"], {"fails_closed": False}, True),
                                       (["onuri"], {"onuri": False}, True),
                                       (["onuri", "rust", "python", "ts"], {}, False)):
                fake = self.fake(**kw)
                guard.sbx.preflight = lambda g, t, ls, fake=fake: real(g, t, ls, run=fake)
                with contextlib.redirect_stderr(io.StringIO()):
                    if refused:
                        with self.assertRaises(SystemExit, msg=(langs, kw)):
                            guard.run_preflights({("/bin/true", "router"): langs})
                    else:
                        guard.run_preflights({("/bin/true", "router"): langs})
        finally:
            guard.sbx.preflight = real

    def test_the_guard_refuses_without_the_host_nets(self):
        real = sandbox.preflight
        try:
            fake = self.fake()

            def no_nets(g, t, ls):
                res = real(g, t, ls, run=fake)
                res["checks"].append({"check": "host nets", "lang": None, "kind": "host_nets", "ok": False,
                                      "exit": 1, "why": "no scope", "stderr": ""})
                return sandbox.preflight_summary(g, t, res["checks"])
            guard.sbx.preflight = no_nets
            with contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit) as cm:
                guard.run_preflights({("/bin/true", "router"): ["onuri"]})
            self.assertIn("host nets", str(cm.exception.code))
        finally:
            guard.sbx.preflight = real

    @unittest.skipUnless(os.environ.get("ONURI_PILOT") and shutil.which("bwrap"),
                         "set ONURI_PILOT to a built `pilot` binary (needs bwrap)")
    def test_the_real_grader_in_the_grading_view(self):
        res = sandbox.preflight(os.environ["ONURI_PILOT"], "router")
        if os.environ.get("ONURI_BENCH_HOST"):
            # On the benchmark host the nested namespace must work (#223 item 1).
            self.assertTrue(res["ok"], json.dumps(res, indent=1))
        # Hiding `unshare` in every grade: native languages fail, Onuri does not.
        def masked(grader, task, lang, sub, visible_only, extra=(), timeout=None):
            extra = tuple(extra) if extra else ("--ro-bind", "/dev/null", "/usr/bin/unshare")
            return sandbox.run_grader_as(grader, task, lang, sub, visible_only, extra=extra, timeout=timeout)
        res2 = sandbox.preflight(os.environ["ONURI_PILOT"], "router", run=masked)
        self.assertIs(res2["native_ok"], False)
        self.assertIs(res2["onuri_ok"], res["onuri_ok"])
        self.assertIs(res2["fails_closed"], True)


# Programs for the host nets' reproducers (ADR-0054 decision 2; `judge3.md`, "Security
# concern"), run through the full grading path: each must give the attempt's failure, never a
# harness failure. A program does its work once per grade (a marker in the grade's /tmp).
ONCE = "import os, sys\nif os.path.exists('/tmp/onuri-once'):\n    sys.exit(1)\nopen('/tmp/onuri-once', 'w').close()\n"
NETS_PROGRAMS = {
    # judge3: 100 MiB files into /home/agent, /dev/shm and /dev.
    "home": ONCE + "for i in range(6):\n    open(f'/home/agent/f{i}', 'wb').write(b'x' * (100 << 20))\n",
    "dev_shm": ONCE + "for i in range(6):\n    open(f'/dev/shm/f{i}', 'wb').write(b'x' * (100 << 20))\n",
    "dev": ONCE + "for i in range(6):\n    open(f'/dev/f{i}', 'wb').write(b'x' * (100 << 20))\n",
    # /tmp past its 1 GiB.
    "tmp": ONCE + "for i in range(12):\n    open(f'/tmp/f{i}', 'wb').write(b'x' * (128 << 20))\n",
    # The second judge's fork tree, at the real 7 GiB: 8 children of 1 GiB each.
    "fork": ONCE + ("import time\nkids = []\nfor i in range(8):\n    pid = os.fork()\n    if pid == 0:\n"
                    "        b = bytearray(1 << 30)\n        for j in range(0, len(b), 4096):\n            b[j] = 1\n"
                    "        time.sleep(30)\n        os._exit(0)\n    kids.append(pid)\n"
                    "for pid in kids:\n    os.waitpid(pid, 0)\n"),
    # One process past 7 GiB.
    "one": ONCE + "b = bytearray(8 << 30)\nfor j in range(0, len(b), 4096):\n    b[j] = 1\n",
}


@unittest.skipUnless(os.environ.get("ONURI_PILOT") and os.environ.get("ONURI_SCOPE_TESTS"),
                     "set ONURI_PILOT and ONURI_SCOPE_TESTS=1 (systemd user scope, bwrap; uses up to 7 GiB)")
class HostNets(unittest.TestCase):
    """The reproducers at the real 7 GiB through `run_grader_as` and `classify`."""

    def grade(self, name):
        with tempfile.TemporaryDirectory(prefix=f"stage2-nets-{name}-") as sub:
            with open(os.path.join(sub, "main.py"), "w") as f:
                f.write(NETS_PROGRAMS[name])
            out, err, code = sandbox.run_grader_as(os.environ["ONURI_PILOT"], "router", "python", sub, True)
            g, why = sandbox.classify(out, err, code)
            return g, why, sandbox.parse_grade(err), dict(sandbox.LAST_SCOPE)

    def test_file_systems_give_the_programs_failure(self):
        for name in ("home", "dev_shm", "dev", "tmp"):
            g, why, detail, scope = self.grade(name)
            self.assertIsNone(why, f"{name}: {g}")
            self.assertIs(g["ok"], False, name)
            self.assertEqual(sandbox.oom_kills(scope["scope"]), 0, name)

    def test_memory_past_the_scope_is_the_attempts_memory_limit(self):
        for name in ("fork", "one"):
            g, why, detail, scope = self.grade(name)
            self.assertIsNone(why, f"{name}: {g}")
            self.assertIs(g["ok"], False, name)
            self.assertGreater(sandbox.oom_kills(scope["scope"]), 0, name)
            self.assertEqual(sandbox.failure_kind(g, detail), "memory_limit", name)
            self.assertIsInstance(scope["load_before"], float)


# A probe run in the agent's view: every variable it can see, its own and every process's
# (`/proc/*/environ`, PID 1 is bwrap) whose environment it can read.
ENV_PROBE = r"""
import json, os
seen = {"self": sorted(os.environ)}
for pid in os.listdir("/proc"):
    if pid.isdigit():
        try:
            data = open(f"/proc/{pid}/environ", "rb").read()
        except OSError:
            continue
        seen[pid] = sorted({e.split(b"=", 1)[0].decode(errors="replace") for e in data.split(b"\0") if e})
print(json.dumps(seen))
"""


class AgentEnvironment(unittest.TestCase):
    """Security review of #278, S3: nothing of the runner's environment outside `HOST_ENV_ALLOW`
    reaches a sandbox, not even bwrap's own (`/proc/1/environ`)."""

    CANARIES = {"GH_TOKEN": "canary-gh", "ANTHROPIC_API_KEY": "canary-api", "CLAUDE_CODE_OAUTH_TOKEN": "canary-tok",
                "SOME_SESSION_TOKEN": "canary-session", "HOME": os.environ.get("HOME", "/home/x")}

    def setUp(self):
        self.saved = {k: os.environ.get(k) for k in self.CANARIES}
        os.environ.update(self.CANARIES)

    def tearDown(self):
        for k, v in self.saved.items():
            if v is None:
                os.environ.pop(k, None)
            else:
                os.environ[k] = v

    def allowed(self, k):
        return k in sandbox.HOST_ENV_ALLOW

    def test_every_launch_starts_with_env_i_and_the_allowlist(self):
        # #281, N1: the allowlist is in the command lines themselves, not in each caller's `env=`.
        os.environ["LC_CANARY"] = "canary-lc"
        self.addCleanup(os.environ.pop, "LC_CANARY", None)
        prefix = sandbox.launch_prefix()
        self.assertEqual(prefix[:2], ["/usr/bin/env", "-i"])
        self.assertEqual(sorted(a.split("=", 1)[0] for a in prefix[2:]), sorted(sandbox.host_env()))
        self.assertTrue(set(sandbox.host_env()) <= set(sandbox.HOST_ENV_ALLOW))
        self.assertNotIn("LC_CANARY", sandbox.host_env())  # N2: exact names only
        self.assertEqual(sandbox.scoped(["x"], "/r", 1, 1)[:len(prefix)], prefix)
        try:
            view = sandbox.agent_view(tempfile.mkdtemp(prefix="stage2-envp-"))
        except SystemExit:
            self.skipTest("no bwrap or toolchains here")
        self.assertEqual(view[:len(prefix) + 1], prefix + ["bwrap"])
        work = tempfile.mkdtemp(prefix="stage2-envg-")
        self.addCleanup(shutil.rmtree, work)
        g = sandbox.grading_command("/bin/true", work, ["x"], work)
        self.assertEqual(g[:len(prefix)], prefix)
        at = g.index("bwrap")
        self.assertEqual(g[at - len(prefix):at], prefix)
        self.assertEqual(g[at + 1:at + 5], ["--uid", str(os.getuid()), "--gid", str(os.getgid())])

    @unittest.skipUnless(shutil.which("bwrap") and os.environ.get("ONURI_SANDBOX_TESTS"),
                         "set ONURI_SANDBOX_TESTS=1 (needs bwrap; runs the stand-in for Claude Code, no model)")
    def test_the_real_agent_path_carries_no_canary(self):
        # #281, N1: through `sandbox.py agent` itself, its runner started with canaries in its
        # environment: the stand-in Claude Code reads every /proc/*/environ it can (PID 1 is bwrap).
        tmp = tempfile.mkdtemp(prefix="stage2-env-agent-", dir=os.environ.get("ONURI_SANDBOX_TMP"))
        self.addCleanup(shutil.rmtree, tmp)
        tok = os.path.join(tmp, "tok")
        with open(tok, "w") as f:
            f.write("not-a-token-0123456789\n")
        prompt = os.path.join(tmp, "p.md")
        with open(prompt, "w") as f:
            f.write("Task. MODE: environ\n")
        att = os.path.join(tmp, "att")
        sb = os.path.join(os.path.dirname(HostStream.FAKE), "..", "sandbox.py")
        subprocess.run([sys.executable, sb, "new", att, "--task", "t", "--lang", "python", "--grader", "/bin/true",
                        "--prompt", prompt], check=True, capture_output=True)
        env = dict(os.environ, ONURI_CLAUDE=HostStream.FAKE, LC_CANARY="canary-lc", TERM_CANARY="canary-term")
        p = subprocess.run([sys.executable, sb, "agent", att, "--model", "fake", "--token-file", tok],
                           env=env, capture_output=True, text=True, timeout=300)
        with open(os.path.join(att, "work", "environ.json")) as f:
            got = json.load(f)
        self.assertEqual(got["canary"], [], got)
        self.assertIn("1", got["seen"], "bwrap's /proc/1/environ was read")
        bad = [k for k in got["seen"]["1"] if not self.allowed(k)]
        self.assertEqual(bad, [], f"bwrap (PID 1) has {bad}")
        for pid, keys in got["seen"].items():
            self.assertFalse(set(keys) & (set(self.CANARIES) - {"CLAUDE_CODE_OAUTH_TOKEN"}) - {"HOME"}, pid)

    @unittest.skipUnless(shutil.which("bwrap") and os.environ.get("ONURI_SCOPE_TESTS"),
                         "set ONURI_SCOPE_TESTS=1 (bwrap, systemd user scope)")
    def test_a_real_grade_carries_no_canary(self):
        # #281, N1: through `run_grader_as` itself. The grader is a probe compiled here (the
        # grading view runs it from an exec-only copy, so it must be a binary): it prints what
        # every /proc/*/environ it can read holds.
        tmp = tempfile.mkdtemp(prefix="stage2-env-grade-", dir=sandbox.short_tmp())
        self.addCleanup(shutil.rmtree, tmp, True)
        src = os.path.join(tmp, "probe.rs")
        with open(src, "w") as f:
            f.write(r"""
fn main() {
    let mut out = String::new();
    for e in std::fs::read_dir("/proc").unwrap().flatten() {
        let n = e.file_name().into_string().unwrap_or_default();
        if n.chars().all(|c| c.is_ascii_digit()) {
            if let Ok(d) = std::fs::read(e.path().join("environ")) {
                for v in d.split(|b| *b == 0).filter(|v| !v.is_empty()) {
                    let s = String::from_utf8_lossy(v);
                    out.push_str(&format!("{n} {}
", s.split('=').next().unwrap_or("")));
                    if s.contains("canary-") { out.push_str(&format!("{n} CANARY
")); }
                }
            }
        }
    }
    print!("{out}");
}
""")
        rustc = os.path.join(sandbox.rust_dir(), "bin", "rustc")
        subprocess.run([rustc, "-O", "-o", os.path.join(tmp, "probe"), src], check=True, capture_output=True)
        sub = os.path.join(tmp, "sub")
        os.makedirs(sub)
        os.environ.update(LC_CANARY="canary-lc", GH_TOKEN="canary-gh")
        self.addCleanup(os.environ.pop, "LC_CANARY", None)
        out, err, code = sandbox.run_grader_as(os.path.join(tmp, "probe"), "t", "python", sub, False)
        self.assertEqual(code, 0, err)
        lines = [line.split(" ", 1) for line in out.splitlines()]
        self.assertTrue(lines and any(p == "1" for p, _ in lines), out)
        self.assertNotIn("CANARY", [k for _, k in lines])
        inside = {"PATH", "HOME", "LANG", "TMPDIR", "PWD"}
        bad = sorted({f"{p}:{k}" for p, k in lines if not (k in inside or self.allowed(k))})
        self.assertEqual(bad, [])

    def test_host_env_is_an_allowlist(self):
        env = sandbox.host_env()
        for k in self.CANARIES:
            self.assertNotIn(k, env)
        self.assertTrue(all(self.allowed(k) for k in env), sorted(env))
        self.assertIn("PATH", env)

    @unittest.skipUnless(shutil.which("bwrap") and os.environ.get("ONURI_SANDBOX_TESTS"),
                         "set ONURI_SANDBOX_TESTS=1 (needs bwrap; with ONURI_SCOPE_TESTS=1 also through systemd-run)")
    def test_the_agent_view_sees_no_variable_outside_the_allowlist(self):
        tmp = tempfile.mkdtemp(prefix="stage2-env-", dir=os.environ.get("ONURI_SANDBOX_TMP"))
        self.addCleanup(shutil.rmtree, tmp)
        attempt = os.path.join(tmp, "att")
        for d in ("work/solution", "work/.grade", "tools", "replies"):
            os.makedirs(os.path.join(attempt, d))
        # The sandbox's own variables (`base_args`, bwrap's PWD), and the allowlist for bwrap's.
        inside = {"PATH", "HOME", "LANG", "TMPDIR", "PWD"}  # PWD: bwrap's --chdir
        runs = [sandbox.agent_view(attempt) + ["/usr/bin/python3", "-I", "-c", ENV_PROBE]]
        if os.environ.get("ONURI_SCOPE_TESTS"):
            # As `agent` runs it: in the agent's cgroup scope (systemd-run, the scope's wrapper).
            runs.append(sandbox.scoped(runs[0], os.path.join(tmp, "scope.json"), sandbox.AGENT_MEMORY,
                                       sandbox.AGENT_TASKS))
        for cmd in runs:
            p = subprocess.run(cmd, capture_output=True, text=True, env=sandbox.host_env())
            self.assertEqual(p.returncode, 0, p.stderr)
            seen = json.loads(p.stdout.strip().splitlines()[-1])
            self.assertIn("1", seen, "bwrap's /proc/1/environ was read")
            for pid, keys in seen.items():
                bad = [k for k in keys if not (k in inside or self.allowed(k))]
                self.assertEqual(bad, [], f"process {pid} sees {bad}")
            self.assertEqual(seen["self"], sorted(inside))
            # The control: the same view without its `env -i` prefix, given the runner's whole
            # environment, sees the canaries, so the probe reads what it should.
            n = len(sandbox.launch_prefix())
            p = subprocess.run(sandbox.agent_view(attempt)[n:] + ["/usr/bin/python3", "-I", "-c", ENV_PROBE],
                               capture_output=True, text=True, env=dict(os.environ))
            self.assertIn("GH_TOKEN", json.loads(p.stdout.strip().splitlines()[-1])["1"])

    @unittest.skipUnless(shutil.which("bwrap") and os.environ.get("ONURI_SCOPE_TESTS"),
                         "set ONURI_SCOPE_TESTS=1 (bwrap, systemd user scope)")
    def test_the_grading_view_sees_no_variable_outside_the_allowlist(self):
        # Where the grader and every case run: under the grade's host nets, as `run_grader_as`.
        tmp = tempfile.mkdtemp(prefix="stage2-env-g-", dir=sandbox.short_tmp())
        self.addCleanup(shutil.rmtree, tmp, True)
        sub = os.path.join(tmp, "sub")
        os.makedirs(sub)
        work = os.path.join(tmp, "w")
        os.makedirs(work)
        cmd = sandbox.grading_command("/bin/true", sub, ["/usr/bin/python3", "-I", "-c", ENV_PROBE], work)
        p = subprocess.run(cmd, capture_output=True, text=True, env=sandbox.host_env())
        self.assertEqual(p.returncode, 0, p.stderr)
        seen = json.loads(p.stdout.strip().splitlines()[-1])
        inside = {"PATH", "HOME", "LANG", "TMPDIR", "PWD"}
        for pid, keys in seen.items():
            bad = [k for k in keys if not (k in inside or self.allowed(k))]
            self.assertEqual(bad, [], f"process {pid} sees {bad}")


# ---------------------------------------------------------------- the gate mode (ADR-0056 amendment 4 item 1)

GATE_LIMITS_PARA = os.path.join(os.path.dirname(os.path.abspath(__file__)), "shape-b", "design", "gate", "limits-para.md")
SORTED_CHECKER = "def check(inp, out):\n    return None if out == sorted(inp) else 'not the input in ascending order'\n"
SORTING_PROGRAM = "import host\nfor w in sorted(host.input(i) for i in range(host.input_len())):\n    host.output(w)\n"


def toy_draft(base, cases=None, checker=SORTED_CHECKER, name="draft"):
    """A toy draft (never a real one): sort the input words."""
    import zipfile
    d = os.path.join(base, name)
    os.makedirs(d)
    with open(GATE_LIMITS_PARA) as f:
        limits = f.read()
    with open(os.path.join(d, "TASK.md"), "w") as f:
        f.write("# sortwords (a toy draft)\n\nOutput the input words in ascending order.\n\n" + limits)
    with open(os.path.join(d, "cases.json"), "w") as f:
        json.dump(cases or {"visible": [[3, 1, 2], [5]], "hidden": [[9, 8, 7, 6], [], [1, 1, 0]]}, f)
    with zipfile.ZipFile(os.path.join(d, "checker.pyz"), "w") as z:
        z.writestr("checker.py", checker)
    return d


def new_draft_attempt(base, draft, grader="/bin/true", name="att"):
    attempt = os.path.join(base, name)
    with contextlib.redirect_stdout(io.StringIO()):
        sandbox.new(type("A", (), dict(attempt=attempt, grader=grader, lang="python", tool=None, prompt=None,
                                       files=None, task="draft", rounds=5, draft=draft))())
    return attempt


def local_check(attempt, outputs, workdir):
    """The check step without its view: `gate_check.py` itself, for tests of what it decides."""
    return [sys.executable, "-I", sandbox.GATE_CHECK, os.path.join(attempt, sandbox.DRAFT_DIR, "checker.pyz"), outputs]


def set_checker(attempt, source):
    import zipfile
    with zipfile.ZipFile(os.path.join(attempt, sandbox.DRAFT_DIR, "checker.pyz"), "w") as z:
        z.writestr("checker.py", source)


def fake_run_of(outputs):
    """A stand-in for step 1 (`pilot draft run`) that gives `outputs(input)` for each case."""
    def run(grader, ddir, sub, visible_only):
        with open(os.path.join(ddir, "cases.json")) as f:
            c = json.load(f)
        cs = c["visible"] + ([] if visible_only else c["hidden"])
        res = []
        for inp in cs:
            o = outputs(inp)
            res.append({"output": o} if isinstance(o, list) else {"error": o, "failure": "crashed"})
        return json.dumps({"draft_run": 1, "compiled": True, "error": None, "grade_timed_out": False,
                           "harness_error": False, "flags": [], "cases": res}), "", 0
    return run


class GateDraft(unittest.TestCase):
    """The gate mode's grades: the draft's checker in a step of its own, never in the agent's view;
    a checker fault is the harness's (held), never the program's."""

    def setUp(self):
        self.tmp = tempfile.mkdtemp(prefix="stage2-gate-")
        self.addCleanup(shutil.rmtree, self.tmp)
        self.draft = toy_draft(self.tmp)
        self.attempt = new_draft_attempt(self.tmp, self.draft)
        saved = (sandbox.run_draft_cases, sandbox.check_command)
        self.addCleanup(lambda: setattr(sandbox, "run_draft_cases", saved[0]) or setattr(sandbox, "check_command", saved[1]))
        sandbox.check_command = local_check
        sandbox.run_draft_cases = fake_run_of(sorted)
        with open(os.path.join(self.attempt, "work", "solution", "main.py"), "w") as f:
            f.write(SORTING_PROGRAM)

    def final(self):
        with contextlib.redirect_stdout(io.StringIO()):
            sandbox.final_attempt(self.attempt)
        with open(os.path.join(self.attempt, "final.json")) as f:
            return json.load(f)

    def test_the_agent_view_has_no_checker_and_no_hidden_case(self):
        # What the agent's view mounts: work/, tools/, replies/. None holds the checker or a case.
        with open(os.path.join(self.draft, "checker.pyz"), "rb") as f:
            checker = f.read()
        for d in ("work", "tools", "replies"):
            for root, _, files in os.walk(os.path.join(self.attempt, d)):
                for name in files:
                    with open(os.path.join(root, name), "rb") as f:
                        data = f.read()
                    self.assertNotIn(checker, data)
                    self.assertNotIn(b"9 8 7 6", data)
                    self.assertNotIn(b"9, 8, 7, 6", data)
                    self.assertNotIn(name, ("checker.pyz", "cases.json", "cases.all.txt"))
        ddir = os.path.join(self.attempt, sandbox.DRAFT_DIR)
        self.assertEqual(sorted(os.listdir(ddir)),
                         ["TASK.md", "cases.all.txt", "cases.json", "cases.visible.txt", "checker.pyz"])
        self.assertEqual(stat_mode(ddir), 0o700)
        try:
            view = sandbox.agent_view(self.attempt)
        except SystemExit:
            self.skipTest("no bwrap or toolchains here")
        self.assertFalse([a for a in view if ddir in a or a.endswith(".pyz")], view)

    def test_the_cases_go_under_the_covered_grader_dir_and_the_checker_never_meets_the_program(self):
        seen = {}

        def capture(grader, sub, args, visible_only, extra=(), binds=(), timeout=None):
            seen["binds"], seen["args"] = binds, args
            return "", "", 2
        real = sandbox.run_in_grading_view
        sandbox.run_in_grading_view = capture
        try:
            sandbox.run_draft_cases = type(self).real_run
            sandbox.run_draft_cases("/bin/true", os.path.join(self.attempt, "draft"), "/x", False)
        finally:
            sandbox.run_in_grading_view = real
        # Step 1: only the text and the grade's cases file, under /opt/grader, which the shim covers
        # before any case runs; the checker is not there.
        self.assertEqual([i for _, i in seen["binds"]], ["/opt/grader/TASK.md", "/opt/grader/cases.txt"])
        self.assertTrue(seen["binds"][1][0].endswith("cases.all.txt"))
        self.assertIn("for d in /opt/grader /sub /opt/bin", sandbox.CASE_SHIM)
        self.assertFalse([h for h, _ in seen["binds"] if h.endswith(".pyz")])
        # Step 2: the checker, its runner and the outputs; no /sub, no grader, `/` read-only.
        try:
            work = tempfile.mkdtemp(prefix="stage2-gate-cmd-", dir=self.tmp)
            cmd = type(self).real_check_command(self.attempt, os.path.join(work, "o.json"), work)
        except SystemExit:
            self.skipTest("no bwrap or toolchains here")
        binds = [cmd[i + 2] for i, a in enumerate(cmd) if a == "--ro-bind"]
        self.assertNotIn("/sub", binds)
        self.assertNotIn("/opt/grader/grader", binds)
        self.assertIn("/opt/check/checker.pyz", binds)
        self.assertIn("--unshare-all", cmd)
        self.assertEqual(cmd[cmd.index("--remount-ro", cmd.index("/opt/check/outputs.json")) + 1], "/")
        self.assertIn("-I", cmd)

    def test_fix_rounds_run_and_show_visible_cases_only(self):
        # #277's second judge, requirement 2: a fix round binds only the visible cases file, and
        # what the agent gets back (its reply) holds only visible-case results.
        seen = {}

        def capture(grader, sub, args, visible_only, extra=(), binds=(), timeout=None):
            seen["cases"] = dict(binds)
            return "", "", 2
        real = sandbox.run_in_grading_view
        sandbox.run_in_grading_view = capture
        try:
            type(self).real_run("/bin/true", os.path.join(self.attempt, "draft"), "/x", True)
        finally:
            sandbox.run_in_grading_view = real
        host = [h for h, i in seen["cases"].items() if i == "/opt/grader/cases.txt"][0]
        self.assertTrue(host.endswith("cases.visible.txt"))
        with open(host) as f:
            self.assertEqual(f.read(), "onuri-draft-cases 1\n3 1 2\n5\n")
        sandbox.run_draft_cases = fake_run_of(lambda i: i)
        reply = sandbox.grade_round(self.attempt)
        line = json.loads(reply)
        self.assertEqual((line["cases"], line["total"], line["ok"]), ("visible", 2, False))
        self.assertNotIn("9, 8, 7, 6", reply)
        rdir = os.path.join(self.attempt, "rounds", "1")
        with open(os.path.join(rdir, "outputs.visible.txt")) as f:
            self.assertEqual(len(json.load(f)["cases"]), 2)
        # The rounds' records are the runner's: never under work/, tools/ or replies/.
        self.assertEqual(os.listdir(os.path.join(self.attempt, "replies")), [])

    def test_a_passing_and_a_failing_program(self):
        fin = self.final()
        self.assertIs(fin["final_ok"], True)
        with open(os.path.join(self.attempt, "final", "outputs.txt")) as f:
            saved = json.load(f)
        self.assertEqual([c["verdict"] for c in saved["cases"]], ["accepted"] * 5)
        self.assertEqual(saved["cases"][2], {"case": 2, "hidden": True, "output": [6, 7, 8, 9], "verdict": "accepted"})
        # A wrong output on a hidden case: the agent's line says nothing of its data.
        sandbox.run_draft_cases = fake_run_of(lambda i: sorted(i) if len(i) < 4 else i)
        fin = self.final()
        self.assertIs(fin["final_ok"], False)
        self.assertEqual(fin["final"]["error"], "a hidden test case failed (wrong result)")
        self.assertEqual(fin["final_failure_kind"], "wrong_output")
        # A visible one is shown in full, in a fix round.
        out, err, code = sandbox.draft_grade(self.attempt, "/x", True, run=fake_run_of(lambda i: i))
        self.assertEqual(code, 1)
        self.assertIn("case 0: output [3, 1, 2] breaks the contract: not the input in ascending order",
                      json.loads(out)["error"])
        self.assertEqual(json.loads(out)["total"], 2)

    def test_outputs_are_bounded_and_replies_short(self):
        # Security review of #278, S1: a reply shows at most REPLY_WORDS words of an output; a run
        # line with an output past the cap is not the grader's (pilot decides those itself).
        long = list(range(200))
        out, err, code = sandbox.draft_grade(self.attempt, "/x", True, run=fake_run_of(lambda i: long))
        err_text = json.loads(out)["error"]
        self.assertIn("..., 63, ...] (200 words)".replace("..., ", ""), err_text)
        self.assertLess(len(out), 1000)
        out, err, code = sandbox.draft_grade(self.attempt, "/x", True,
                                             run=fake_run_of(lambda i: [1] * (sandbox.DRAFT_OUTPUT_MAX + 1)))
        g, why = sandbox.classify(out, err, code)
        self.assertIsNotNone(why)
        # Pilot's own verdict on a longer output: the program's wrong_output, shown by its length.
        cap = ("output of 5000000 words is longer than the 256 words a case may output")
        sandbox.run_draft_cases = lambda *a: (json.dumps({
            "draft_run": 1, "compiled": True, "error": None, "grade_timed_out": False, "harness_error": False,
            "flags": [], "cases": [{"error": cap, "failure": "wrong_output"}] * 5}), "", 0)
        fin = self.final()
        self.assertEqual((fin["final_ok"], fin["final_failure_kind"]), (False, "wrong_output"))
        self.assertEqual(fin["first_try"]["error"], f"case 0: {cap}")
        self.assertEqual(fin["final"]["error"], f"case 0: {cap}")

    def test_a_long_crash_message_is_the_programs_crash(self):
        # R1: an error at pilot's cap, of the worst characters to escape, is still a grade (the
        # program's `crashed`, with feedback in a fix round), not a fault of the grader.
        worst = "program: " + "\x01" * (sandbox.DRAFT_ERROR_MAX - 9)
        run = fake_run_of(lambda i: worst)
        out, err, code = sandbox.draft_grade(self.attempt, "/x", True, run=run)
        g, why = sandbox.classify(out, err, code)
        self.assertIsNone(why)
        self.assertEqual((g["ok"], code), (False, 1))
        self.assertEqual(sandbox.failure_kind(g, sandbox.parse_detail(err)), "crashed")
        sandbox.run_draft_cases = run
        fin = self.final()
        self.assertEqual((fin["final_ok"], fin["final_failure_kind"]), (False, "crashed"))
        # The backstop: a line past what the caps allow (a grader built without them) names why.
        big = fake_run_of(lambda i: "program: " + "x" * 50000)
        out, err, code = sandbox.draft_grade(self.attempt, "/x", True, run=big)
        self.assertEqual(code, 3)
        self.assertIn("past the", json.loads(out)["error"])
        self.assertIn("its caps allow", json.loads(out)["error"])

    def test_a_held_visible_reply_names_no_fault_text(self):
        set_checker(self.attempt, "def check(inp, out):\n    raise RuntimeError('/home/operator/secret path')\n")
        out, err, code = sandbox.draft_grade(self.attempt, "/x", True, run=fake_run_of(sorted))
        self.assertEqual(code, 3)
        self.assertNotIn("secret path", out)
        self.assertIn("secret path", err)

    def test_a_checker_fault_is_a_harness_fault_and_held(self):
        for source in ("def check(inp, out):\n    raise RuntimeError('bug')\n",
                       "def check(inp, out):\n    return 42\n",
                       "import os\ndef check(inp, out):\n    os._exit(0)\n",
                       "raise ImportError('broken bundle')\n"):
            set_checker(self.attempt, source)
            fin = self.final()
            self.assertIsNone(fin["final_ok"], source)
            self.assertIn("final", fin["held"])
            self.assertTrue(fin["harness_failure"].startswith("final: held"), fin["harness_failure"])
            self.assertIsNone(fin["final_failure_kind"])

    def test_a_check_past_its_time_is_a_fault(self):
        set_checker(self.attempt, "import time\ndef check(inp, out):\n    time.sleep(5)\n")
        base = sandbox.CHECK_STEP_BASE_S
        sandbox.CHECK_STEP_BASE_S = 1 - sandbox.CHECK_CASE_S * 5
        try:
            fin = self.final()
        finally:
            sandbox.CHECK_STEP_BASE_S = base
        self.assertIsNone(fin["final_ok"])
        self.assertIn("killed at its time limit", fin["final_detail"]["detail"])

    def test_the_checkers_prints_do_not_reach_the_result(self):
        set_checker(self.attempt, "def check(inp, out):\n    print('{\"results\": []}')\n    return None\n")
        self.assertIs(self.final()["final_ok"], True)

    def test_held_outputs_are_checked_again_without_the_program(self):
        set_checker(self.attempt, "def check(inp, out):\n    raise RuntimeError('bug')\n")
        self.assertIsNone(self.final()["final_ok"])
        set_checker(self.attempt, SORTED_CHECKER)

        def no_program(*a, **k):
            raise AssertionError("the recheck ran the program")
        sandbox.run_draft_cases = no_program
        with contextlib.redirect_stdout(io.StringIO()):
            sandbox.draft_recheck(self.attempt)
        with open(os.path.join(self.attempt, "final.json")) as f:
            fin = json.load(f)
        self.assertIs(fin["final_ok"], True)
        self.assertEqual(fin["held"], [])
        self.assertIsNone(fin["harness_failure"])
        # No fix round: the first try is the final program, held and rechecked with it.
        self.assertEqual(fin["draft_recheck"]["rechecked"], ["final", "first_try"])
        self.assertIsNone(fin["final_before_recheck"]["final_ok"])

    def test_no_run_is_the_harness_and_a_forged_line_the_programs(self):
        sandbox.run_draft_cases = lambda *a: ("", "cannot isolate native runs", 2)
        fin = self.final()
        self.assertIsNone(fin["final_ok"])
        forged = fake_run_of(sorted)
        sandbox.run_draft_cases = lambda *a: (forged(*a)[0] + '\n{"compiled": true, "ok": true}', "", 0)
        self.assertIs(self.final()["final_ok"], False)
        sandbox.run_draft_cases = lambda *a: (json.dumps({"draft_run": 1, "compiled": False, "error": "SyntaxError",
                                                          "grade_timed_out": False, "harness_error": False,
                                                          "flags": [], "cases": []}), "", 0)
        fin = self.final()
        self.assertEqual((fin["final_ok"], fin["final_failure_kind"]), (False, "compile_error"))

    def test_a_contract_recheck_is_refused(self):
        with contextlib.redirect_stdout(io.StringIO()):
            sandbox.final_attempt(self.attempt)
        with self.assertRaises(SystemExit), contextlib.redirect_stderr(io.StringIO()):
            sandbox.recheck_attempt(self.attempt, "v1")

    def test_drafts_that_do_not_read_are_refused(self):
        bad = os.path.join(self.tmp, "bad")
        shutil.copytree(self.draft, bad)
        with open(os.path.join(bad, "cases.json"), "w") as f:
            json.dump({"visible": [[2 ** 32]], "hidden": []}, f)
        with self.assertRaisesRegex(ValueError, "u32"):
            sandbox.load_draft(bad)
        with open(os.path.join(bad, "cases.json"), "w") as f:
            json.dump({"visible": [], "hidden": []}, f)
        with self.assertRaisesRegex(ValueError, "at least one"):
            sandbox.load_draft(bad)

    def test_the_check_view_preflight_fails_without_its_view(self):
        # The control: the probe checker run with no view sees the home directory and the network
        # of the host, so the preflight fails; in the view (with bwrap) it passes.
        res = sandbox.checker_preflight(command=local_check)
        self.assertIs(res["ok"], False)
        self.assertIn("sees", res["result"]["reason"])
        if shutil.which("bwrap") and os.environ.get("ONURI_SCOPE_TESTS"):
            self.assertIs(sandbox.checker_preflight(command=type(self).real_check_command)["ok"], True)


GateDraft.real_run = staticmethod(sandbox.run_draft_cases)
GateDraft.real_check_command = staticmethod(sandbox.check_command)


def stat_mode(path):
    return os.stat(path).st_mode & 0o777


class GateCheck(unittest.TestCase):
    """`gate_check.py`'s reading of what `check` returns."""

    def test_verdicts(self):
        sys.path.insert(0, os.path.dirname(sandbox.GATE_CHECK))
        import gate_check
        v = gate_check.verdict
        for ok in (None, True, (True, "x"), (True, None)):
            self.assertEqual(v(ok), {"ok": True})
        self.assertEqual(v("too long"), {"ok": False, "reason": "too long"})
        self.assertEqual(v((False, "bad")), {"ok": False, "reason": "bad"})
        self.assertFalse(v(False)["ok"])
        for fault in (0, 1, [], ("x", "y"), (True,), object()):
            self.assertIn("fault", v(fault))


def gate_record(adir, final_ok=True, held=(), error=None):
    r = {"task": "draft", "kind": "gate", "lang": "python", "dir": adir, "final_ok": final_ok,
         "first_try_ok": final_ok, "held": list(held)}
    if error:
        r["error"] = error
    return r


class GateRuns(unittest.TestCase):
    """`guard.py gate`: reruns, the sequential helper, and that nothing it gives is ever tallied."""

    def setUp(self):
        self.out = tempfile.mkdtemp(prefix="stage2-gate-out-")
        self.addCleanup(shutil.rmtree, self.out)

    def held_round(self, adir):
        os.makedirs(os.path.join(self.out, adir, "rounds", "1"))
        with open(os.path.join(self.out, adir, "rounds", "1", "code"), "w") as f:
            f.write("3\n")
        with open(os.path.join(self.out, adir, "rounds", "1", "stdout"), "w") as f:
            f.write('{"cases": "visible", "compiled": true, "ok": false, "held": true}\n')

    def test_a_fault_the_agent_saw_reruns_once(self):
        calls = []

        def once(suffix):
            calls.append(suffix)
            adir = "draft.python.1" + suffix
            os.makedirs(os.path.join(self.out, adir), exist_ok=True)
            if suffix == "":
                self.held_round(adir)
            return gate_record(adir)
        r = guard.gate_attempt(once, self.out)
        self.assertEqual(calls, ["", ".held-rerun"])
        self.assertIs(r["final_ok"], True)
        self.assertEqual(r["rerun_of_held_round"]["held_rounds"], [1])
        self.assertEqual((r["gate"], r["tallied"]), (True, False))

        def always(suffix):
            adir = "draft.python.2" + suffix
            self.held_round(adir)
            return gate_record(adir)
        r = guard.gate_attempt(always, self.out)
        self.assertTrue(r["held_round_twice"])
        self.assertIsNone(r["final_ok"])

    def test_a_fault_the_agent_never_saw_is_rechecked_not_rerun(self):
        calls, rechecked = [], []

        def once(suffix):
            calls.append(suffix)
            adir = "draft.python.1" + suffix
            os.makedirs(os.path.join(self.out, adir), exist_ok=True)
            with open(os.path.join(self.out, adir, "final.json"), "w") as f:
                json.dump({"final_ok": False, "first_try_ok": False, "final_failure_kind": "wrong_output",
                           "held": [], "harness_failure": None}, f)
            return gate_record(adir, final_ok=None, held=["final"])
        r = guard.gate_attempt(once, self.out, recheck_run=rechecked.append)
        self.assertEqual(calls, [""])
        self.assertEqual(rechecked, [os.path.join(self.out, "draft.python.1")])
        self.assertEqual((r["final_ok"], r["failure_kind"]), (False, "wrong_output"))
        self.assertEqual(r["recheck_of"]["held"], ["final"])

    def test_a_draft_changed_between_reads_is_caught(self):
        tmp = tempfile.mkdtemp(prefix="stage2-gate-l3-")
        self.addCleanup(shutil.rmtree, tmp)
        draft = toy_draft(tmp)
        digests = guard.draft_digests(sandbox.load_draft(draft))
        new_draft_attempt(self.out, draft, name="draft.python.1")
        r = gate_record("draft.python.1")
        self.assertIsNone(guard.draft_changed(self.out, r, digests))
        with open(os.path.join(draft, "cases.json"), "w") as f:
            json.dump({"visible": [[1]], "hidden": []}, f)
        new_draft_attempt(self.out, draft, name="draft.python.2")
        self.assertIn("cases_sha256", guard.draft_changed(self.out, gate_record("draft.python.2"), digests))

    def test_the_token_comes_from_the_token_file_only(self):
        # L2: with the variable set and no --token-file, the gate refuses before anything else.
        out = os.path.join(self.out, "o")
        saved = (os.environ.get("CLAUDE_CODE_OAUTH_TOKEN"), guard.CONSOLE.path, guard.CONSOLE.pending)
        os.environ["CLAUDE_CODE_OAUTH_TOKEN"] = "not-a-real-token"
        try:
            with self.assertRaisesRegex(SystemExit, "reads no environment variable"):
                guard.gate_main(["--out", out, "--draft", out, "--onuri", tempfile.mkdtemp(prefix="stage2-gate-root-"),
                                 "--pilot", "/bin/true"])
            self.assertNotIn("CLAUDE_CODE_OAUTH_TOKEN", os.environ)
        finally:
            if saved[0] is None:
                os.environ.pop("CLAUDE_CODE_OAUTH_TOKEN", None)
            else:
                os.environ["CLAUDE_CODE_OAUTH_TOKEN"] = saved[0]
            guard.CONSOLE.path, guard.CONSOLE.pending = saved[1], saved[2]

    def test_the_second_attempt_only_after_a_pass(self):
        ran = []

        def run_n(ok):
            def run(n):
                ran.append(n)
                return gate_record(f"d.{n}", final_ok=ok)
            return run
        self.assertEqual(len(guard.gate_attempts(run_n(True), True)), 2)
        self.assertEqual(len(guard.gate_attempts(run_n(False), True)), 1)
        self.assertEqual(len(guard.gate_attempts(run_n(None), True)), 1)
        self.assertEqual(len(guard.gate_attempts(run_n(True), False)), 1)
        self.assertEqual(guard.gate_outcome([gate_record("a"), gate_record("b", final_ok=False)]), "a_failure")
        self.assertEqual(guard.gate_outcome([gate_record("a"), gate_record("b", final_ok=None)]), "incomplete")
        self.assertEqual(guard.gate_outcome([gate_record("a")]), "all_passed")

    def test_gate_results_are_never_tallied(self):
        rs = [dict(gate_record(f"d.{i}"), gate=True, tallied=False) for i in range(6)]
        # Not in any verdict: every record is untallied.
        self.assertTrue(all(guard.untallied(r) for r in rs))
        self.assertEqual(guard.mini_verdict(rs)["tallied"], 0)
        # Not into guard.json: summarize refuses them, whatever the mode.
        for mode in ("guard", "probe", "mini_guard"):
            with self.assertRaisesRegex(ValueError, "never tallied"):
                guard.summarize({"mode": mode, "task_names": ["draft"]}, rs, self.out, {})
        self.assertFalse(os.path.exists(os.path.join(self.out, "guard.json")))
        # gate.json only, and only marked untallied.
        with self.assertRaises(ValueError):
            guard.write_gate_json(self.out, {"gate": True, "tallied": True, "attempts": []})
        with self.assertRaises(ValueError):
            guard.write_gate_json(self.out, {"gate": True, "tallied": False, "attempts": [gate_record("x")]})
        path = guard.write_gate_json(self.out, {"gate": True, "tallied": False, "attempts": rs})
        self.assertEqual(os.listdir(self.out), ["gate.json"])
        self.assertEqual(os.path.basename(path), "gate.json")
        # A gate directory is never rechecked into a tally.
        argv = ["--out", self.out, "--task", "draft", "--checker-version", "v", "--grader", "/bin/true"]
        with self.assertRaisesRegex(SystemExit, "gate directory"):
            guard.recheck_main(argv)

    def test_the_gate_never_writes_in_or_under_a_tally_directory(self):
        run = os.path.join(self.out, "probe")
        os.makedirs(run)
        with open(os.path.join(run, "guard.json"), "w") as f:
            f.write("{}")
        for out in (run, os.path.join(run, "gate"), os.path.join(run, "a", "b")):
            self.assertIn("guard.json", guard.gate_out_refusal(out))
        with self.assertRaises(ValueError):
            guard.write_gate_json(run, {"gate": True, "tallied": False, "attempts": []})
        self.assertIn("not empty", guard.gate_out_refusal(self.out))
        self.assertIsNone(guard.gate_out_refusal(os.path.join(tempfile.mkdtemp(prefix="stage2-gate-new-"), "o")))

    def test_settings_are_fixed_and_the_limits_checked(self):
        root = subprocess.run(["git", "-C", os.path.dirname(os.path.abspath(__file__)), "rev-parse", "--show-toplevel"],
                              capture_output=True, text=True, check=True).stdout.strip()
        s = guard.gate_settings(root)
        self.assertEqual((s["model"], s["language"], s["max_turns"], s["fix_rounds"]), ("haiku", "python", 200, 5))
        # L4: the grade's net and the output cap are pilot's own constants.
        self.assertEqual(s["limits"]["grade_wall_net_s"], guard.rust_const(root, "interp/src/bench.rs", "GRADE_NET_SECS"))
        self.assertEqual(s["limits"]["output_words_per_case"], sandbox.DRAFT_OUTPUT_MAX)
        self.assertIn("reply with one line: done", s["reply_format"])
        with open(GATE_LIMITS_PARA) as f:
            para = f.read()
        self.assertIsNone(guard.gate_limits_problem("x\n\n" + para))
        self.assertIn("Python 100 s", guard.gate_limits_problem("x\n\n" + para.replace("Python 100 s", "Python 50 s")))
        self.assertIn("no `**Limits per grade:**`", guard.gate_limits_problem("x"))
        self.assertEqual(guard.prompt_template("A\nTEXT\nB", "TEXT\n"), "A\n{TASK_TEXT}B")
        self.assertIsNone(guard.prompt_template("TEXT TEXT", "TEXT"))

    @unittest.skipUnless(os.environ.get("ONURI_PILOT") and os.environ.get("ONURI_SCOPE_TESTS") and shutil.which("bwrap"),
                         "set ONURI_PILOT (built from this revision) and ONURI_SCOPE_TESTS=1 (bwrap, systemd user scope)")
    def test_a_fake_gate_run(self):
        # The whole gate mode with the fake agent (no model, no token): the benchmark's prompt
        # around the draft's text, the sandbox, a fix round, the final grade, gate.json.
        tmp = tempfile.mkdtemp(prefix="stage2-gate-run-", dir=os.environ.get("ONURI_SANDBOX_TMP"))
        self.addCleanup(shutil.rmtree, tmp)
        draft = toy_draft(tmp)
        os.makedirs(os.path.join(tmp, "fake", "draft"))
        with open(os.path.join(tmp, "fake", "draft", "main.py"), "w") as f:
            f.write(SORTING_PROGRAM)
        root = subprocess.run(["git", "-C", os.path.dirname(os.path.abspath(__file__)), "rev-parse", "--show-toplevel"],
                              capture_output=True, text=True, check=True).stdout.strip()
        out = os.path.join(tmp, "gate")
        saved = (guard.CONSOLE.path, guard.CONSOLE.pending)
        try:
            with contextlib.redirect_stdout(io.StringIO()):
                self.assertEqual(guard.gate_main(["--out", out, "--draft", draft, "--onuri", root, "--pilot",
                                                  os.environ["ONURI_PILOT"], "--fake-agent",
                                                  os.path.join(tmp, "fake"), "--sequential"]), 0)
        finally:
            guard.CONSOLE.path, guard.CONSOLE.pending = saved
        with open(os.path.join(out, "gate.json")) as f:
            g = json.load(f)
        self.assertEqual((g["gate"], g["tallied"], g["outcome"]), (True, False, "all_passed"))
        self.assertEqual([r["final_ok"] for r in g["attempts"]], [True, True])
        self.assertNotIn("guard.json", os.listdir(out))
        self.assertIn("{TASK_TEXT}", g["prompt_template"])
        self.assertTrue(g["prompt_template"].startswith("You are writing one program for a programming task."))
        att = os.path.join(out, "draft.python.1")
        self.assertTrue(os.path.isfile(os.path.join(att, "final", "outputs.txt")))
        self.assertTrue(os.path.isfile(os.path.join(att, "rounds", "1", "outputs.visible.txt")))
        with open(os.path.join(att, "work", "TASK.md")) as f:
            self.assertIn("Output the input words in ascending order.", f.read())


if __name__ == "__main__":
    unittest.main()
