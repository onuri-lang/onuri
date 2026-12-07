#!/usr/bin/env python3
"""Tests of `sandbox.py final` and `guard.py`'s verdict that need no sandbox: the grader is
replaced, so they run anywhere (`python3 -m unittest bench/stage2/test_stage2.py`).

A grade the harness could not finish (the grader killed at `GRADER_TIMEOUT`, or past its own
deadline: `grade_timed_out`) is never a failure of the language (ADR-0042 decision 12)."""

import json
import os
import shutil
import subprocess
import sys
import tempfile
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
        self.real = sandbox.run_grader

    def tearDown(self):
        sandbox.run_grader = self.real
        shutil.rmtree(self.attempt)

    def round(self, n, stdout, code=None):
        d = os.path.join(self.attempt, "rounds", str(n))
        os.makedirs(os.path.join(d, "sub"))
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

    def test_first_try_and_rounds_the_harness_could_not_grade(self):
        self.round(1, '{"error": "the grader failed: TimeoutExpired"}')
        self.round(2, '{"cases": "visible", "compiled": true, "ok": true, "passed": 4, "total": 4, "error": null}')
        fin = self.final({"final": OK, "first": subprocess.TimeoutExpired("grader", 3600)})
        self.assertIs(fin["final_ok"], True)
        self.assertIsNone(fin["first_try_ok"])
        self.assertIn("first_try", fin["harness_failure"])
        self.assertEqual(fin["harness_rounds"], [1])
        self.assertEqual(fin["rounds_to_pass"], 2)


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


if __name__ == "__main__":
    unittest.main()
