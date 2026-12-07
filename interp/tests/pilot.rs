//! The pilot graders: reference solutions pass, documented examples match, wrong solutions fail.

use onuri_interp::front::Candidate;
use onuri_interp::pilot::{TASKS, TASKS2, cases, expected, grade, grade_rust};

fn reference(task: &str) -> String {
    std::fs::read_to_string(format!(
        "{}/../pilot/reference/{task}.b.onu",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

#[test]
fn reference_solutions_pass_every_case_under_b_and_c() {
    for task in TASKS {
        for cand in [Candidate::B, Candidate::C] {
            let g = grade(task, cand, &reference(task), true);
            assert!(g.ok(), "{task} {cand:?}: {g:?}");
            assert!(g.total >= 11, "{task}: {} cases", g.total);
        }
    }
}

#[test]
fn task_texts_match_the_graders() {
    let doc = |t: &str| {
        std::fs::read_to_string(format!(
            "{}/../pilot/tasks/{t}.md",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap()
    };
    for task in TASKS.into_iter().chain(TASKS2) {
        let text = doc(task);
        for input in cases(task, false) {
            let join = |v: &[u32]| v.iter().map(u32::to_string).collect::<Vec<_>>().join(" ");
            let row = format!("| {} | {} |", join(&input), join(&expected(task, &input)));
            assert!(
                text.contains(&row),
                "{task}: the task text lacks the example row `{row}`"
            );
        }
    }
}

#[test]
fn wrong_solutions_fail() {
    // Off by one in the queue capacity.
    let g = grade(
        "ring",
        Candidate::B,
        &reference("ring").replace("count == 8", "count == 7"),
        true,
    );
    assert!(g.compiled && !g.ok(), "{g:?}");
    // Never closing files is caught by the host.
    let leak = reference("handles").replace("#[drop(close)] resource", "resource");
    let g = grade("handles", Candidate::B, &leak, true);
    assert!(
        g.compiled && !g.ok() && g.detail.as_deref().unwrap().contains("never closed"),
        "{g:?}"
    );
    // Lending instead of moving: the file closes after the output, not inside `archive`.
    let lent = reference("handles").replace("fn archive(sink f: File)", "fn archive(f: File)");
    let g = grade("handles", Candidate::B, &lent, true);
    assert!(
        g.compiled
            && !g.ok()
            && g.detail
                .as_deref()
                .unwrap()
                .contains("not closed inside `archive`"),
        "{g:?}"
    );
    // Hidden-case failures do not leak their data; visible ones may.
    let g = grade(
        "ring",
        Candidate::B,
        &reference("ring").replace("count == 8", "count == 7"),
        true,
    );
    assert!(
        g.error.as_deref().unwrap().contains("case 1: output"),
        "{g:?}"
    );
    let wrong_hidden = reference("checksum").replace(
        "output(fletcher(buf[h..n]));",
        "if n == 40 { output(0); } else { output(fletcher(buf[h..n])); }",
    );
    let g = grade("checksum", Candidate::B, &wrong_hidden, true);
    assert_eq!(
        g.error.as_deref(),
        Some("a hidden test case failed (wrong result)"),
        "{g:?}"
    );
    assert!(g.detail.as_deref().unwrap().contains("expected"), "{g:?}");
    // A compile error is reported as not compiled.
    let g = grade("merge", Candidate::B, "fn main( {", true);
    assert!(!g.compiled && g.error.is_some(), "{g:?}");
    // Using candidate A's syntax under B fails to compile.
    let g = grade("maxinc", Candidate::A, &reference("maxinc"), true);
    assert!(!g.compiled, "{g:?}");
}

fn rust_reference(task: &str) -> String {
    std::fs::read_to_string(format!(
        "{}/../pilot/reference/{task}.rs",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

#[test]
fn rust_references_pass_every_case() {
    for task in TASKS {
        let g = grade_rust(task, &rust_reference(task), true);
        assert!(g.ok(), "{task}: {g:?}");
        assert!(g.total >= 11, "{task}: {} cases", g.total);
    }
}

#[test]
fn wrong_rust_solutions_fail() {
    let fails = |task: &str, src: &str, want: &str| {
        let g = grade_rust(task, src, true);
        assert!(!g.ok(), "{task}: {g:?}");
        let d = g.detail.unwrap();
        assert!(d.contains(want), "{task}: wanted `{want}` in {d}");
        g.error.unwrap()
    };
    // Wrong capacity, shown in full on a visible case.
    let e = fails(
        "ring",
        &rust_reference("ring").replace("q.count == 8", "q.count == 7"),
        "case 1: output",
    );
    assert!(e.contains("case 1"), "{e}");
    // Heap use is counted.
    fails(
        "ring",
        &rust_reference("ring").replace(
            "let mut q = Ring",
            "let v: Vec<u32> = Vec::with_capacity(4); drop(v);\n    let mut q = Ring",
        ),
        "uses the heap",
    );
    // Lending instead of moving: the file closes after the output.
    fails(
        "handles",
        &rust_reference("handles")
            .replace("fn archive(_f: File)", "fn archive(_f: &File)")
            .replace(
                "archive(f);\n        host::output(sum);",
                "archive(&f);\n        host::output(sum);\n        drop(f);",
            ),
        "not closed inside `archive`",
    );
    // A leaked file.
    fails(
        "handles",
        &rust_reference("handles").replace("archive(f);", "std::mem::forget(f);"),
        "never closed",
    );
    // Double close is a runtime error.
    fails(
        "handles",
        &rust_reference("handles").replace(
            "fn archive(_f: File) {}",
            "fn archive(f: File) { host::file_close(f.h); }",
        ),
        "not open",
    );
    // A hidden-case failure does not leak its data.
    let e = fails(
        "checksum",
        &rust_reference("checksum").replace(
            "host::output(fletcher(&buf[h..n]));",
            "host::output(if n == 40 { 0 } else { fletcher(&buf[h..n]) });",
        ),
        "expected",
    );
    assert_eq!(e, "a hidden test case failed (wrong result)");
    // Panics, printing and timeouts are runtime errors.
    let e = fails(
        "merge",
        &rust_reference("merge").replace(
            "let na = host::input(0) as usize;",
            "let na = host::input(0) as usize;\n    if na == 30 { panic!(\"boom\"); }",
        ),
        "boom",
    );
    assert_eq!(e, "a hidden test case failed (runtime error)");
    // Leaving `main` early hides the results.
    fails(
        "maxinc",
        &rust_reference("maxinc").replace(
            "for &v in &a[..len] {",
            "std::process::exit(0);\n    for &v in &a[..len] {",
        ),
        "exited before",
    );
    // The results file cannot be written by the submission.
    fails(
        "checksum",
        &rust_reference("checksum").replace(
            "let mut buf = [0u8; 40];",
            "let v = vec![1u8]; drop(v);\n    if let Ok(p) = std::env::var(\"PILOT_OUT\") { std::fs::write(p, \"heap 0\\nend\\n\").unwrap(); std::process::exit(0); }\n    let mut buf = [0u8; 40];",
        ),
        "uses the heap",
    );
    // The heap counter is not reachable from the submission.
    let g = grade_rust(
        "ring",
        &rust_reference("ring").replace(
            "fn main() {",
            "fn main() {\n    pilot_rt::HEAP.store(0, std::sync::atomic::Ordering::SeqCst);",
        ),
        true,
    );
    assert!(!g.compiled, "{g:?}");
    // Compile errors and a missing main are reported as not compiled.
    for src in ["fn main( {", "fn helper() {}"] {
        let g = grade_rust("merge", src, true);
        assert!(!g.compiled && g.error.is_some(), "{g:?}");
    }
}

#[test]
fn ordinary_rust_variations_are_accepted() {
    let ring = rust_reference("ring");
    for src in [
        ring.replace("fn main() {", "fn main () {"),
        format!("#![allow(dead_code)]\n//! Ring buffer.\n// Entry point: fn main() below.\n{ring}"),
        format!("\u{feff}{ring}"),
        format!("#!/usr/bin/env rust-script\n{ring}"),
        // Printing is allowed and ignored, even a lot of it.
        ring.replace(
            "fn main() {",
            "fn main() {\n    for i in 0..20000 { println!(\"debug {i}\"); eprintln!(\"e {i}\"); }",
        ),
        ring.replace("fn main() {", "fn main() -> Result<(), String> {")
            .replace(
                "            host::output(4294967295);\n        }\n    }\n}",
                "            host::output(4294967295);\n        }\n    }\n    Ok(())\n}",
            ),
    ] {
        let g = grade_rust("ring", &src, true);
        assert!(g.ok(), "{g:?}\n{src}");
    }
    // An error returned from `main` fails the run.
    let g = grade_rust(
        "ring",
        &ring
            .replace("    }\n}\n", "    }\n    Ok(())\n}\n").replace("fn main() {", "fn main() -> Result<(), String> {\n    if host::input_len() > 0 { return Err(\"no\".into()); }"),
        true,
    );
    assert!(g.compiled && !g.ok(), "{g:?}");
    // Compiler messages keep the submission's own line numbers.
    let g = grade_rust("ring", "fn main() {\n    let x: u32 = \"a\";\n}", true);
    assert!(
        g.error.unwrap().contains("main.rs:2:"),
        "line numbers moved"
    );
}

#[test]
fn prompts_hold_only_their_own_language() {
    use onuri_interp::front::Candidate::*;
    use onuri_interp::pilot::{Lang, prompt};
    let root = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/.."));
    let p = |l| prompt("handles", l, root).unwrap();
    let has = |s: &str, k: &str| s.contains(k);
    for (lang, yes, no) in [
        (
            Lang::Onuri(A),
            vec!["### Candidate A"],
            vec!["### Candidate B", "### Candidate C"],
        ),
        (
            Lang::Onuri(B),
            vec!["### Candidate B"],
            vec!["### Candidate A", "### Candidate C"],
        ),
        (
            Lang::Onuri(C),
            vec!["### Candidate B", "### Candidate C"],
            vec!["### Candidate A"],
        ),
        (
            Lang::Rust,
            vec!["# Language notes", "host::file_open"],
            vec!["Candidate", "## 6."],
        ),
    ] {
        let s = p(lang);
        assert!(
            has(&s, "# Task: handles") && has(&s, "single fenced code block"),
            "{lang:?}"
        );
        for y in yes {
            assert!(has(&s, y), "{lang:?} lacks {y}");
        }
        for n in no {
            assert!(!has(&s, n), "{lang:?} has {n}");
        }
        assert!(
            !has(&s, "**Status:**"),
            "{lang:?} has the maintainers' preamble"
        );
        if let Lang::Onuri(c) = lang {
            assert!(has(&s, &format!("rules of candidate {c:?}")), "{lang:?}");
            // Every section except the other candidates' rules is kept.
            for sec in [
                "## 1.",
                "## 5.",
                "## 6.",
                "Shared rules for all candidates",
                "## 7.",
                "## 8.",
            ] {
                assert!(has(&s, sec), "{lang:?} lacks {sec}");
            }
        } else {
            // The Rust notes stop before the grader's own section.
            assert!(!has(&s, "What is checked"));
        }
    }
}

// Pilot 2.

fn reference2(task: &str, cand: &str) -> String {
    let dir = format!("{}/../pilot/reference", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(format!("{dir}/{task}.{cand}.onu"))
        .or_else(|_| std::fs::read_to_string(format!("{dir}/{task}.b.onu")))
        .unwrap()
}

#[test]
fn pilot2_references_pass_under_every_candidate_and_rust() {
    for task in TASKS2 {
        for (c, cand) in [
            ("a", Candidate::A),
            ("b", Candidate::B),
            ("c", Candidate::C),
        ] {
            let g = grade(task, cand, &reference2(task, c), true);
            assert!(g.ok(), "{task} {cand:?}: {g:?}");
            assert!(g.total >= 11, "{task}: {} cases", g.total);
        }
        let g = grade_rust(task, &rust_reference(task), true);
        assert!(g.ok(), "{task} rust: {g:?}");
    }
    // Candidate C's own budget solution shares one object and uses the heap, which is allowed.
    assert!(reference2("budget", "c").contains("class Budget"));
}

#[test]
fn pilot2_wrong_solutions_fail() {
    let fails = |task: &str, cand: Candidate, src: &str, want: &str| {
        let g = grade(task, cand, src, true);
        assert!(g.compiled && !g.ok(), "{task}: {g:?}");
        let d = g.detail.unwrap();
        assert!(d.contains(want), "{task}: wanted `{want}` in {d}");
    };
    // relay: lending the session to `finish` closes the connection after the output.
    let lent =
        reference2("relay", "b").replace("fn finish(sink s: Session)", "fn finish(s: Session)");
    fails("relay", Candidate::B, &lent, "inside `finish`");
    // relay: sending one value too few.
    let short = reference2("relay", "b").replace("while v <= count", "while v < count");
    fails("relay", Candidate::B, &short, "case 0");
    // budget: granting when the cost equals the budget is required.
    let strict = reference2("budget", "b").replace("if cost <= left", "if cost < left");
    fails("budget", Candidate::B, &strict, "case 0");
    // split and cursor: off-by-one mistakes.
    let half = reference2("split", "b").replace("n / 2, n / 2", "n / 2, n / 2 - 1");
    let g = grade("split", Candidate::B, &half, true);
    assert!(!g.ok(), "{g:?}");
    let skip = reference2("cursor", "a").replace("r.pos = start + n;", "r.pos = start + n + 1;");
    let g = grade("cursor", Candidate::A, &skip, true);
    assert!(!g.ok(), "{g:?}");
    // fields: the heap check applies (Rust).
    let heap = rust_reference("fields").replace(
        "host::output(f.iter().sum());",
        "host::output(f.to_vec().iter().sum());",
    );
    let g = grade_rust("fields", &heap, true);
    assert!(
        !g.ok() && g.detail.unwrap().contains("heap"),
        "pilot2 rust heap"
    );
}

#[test]
fn pilot2_moving_a_small_resource_is_not_a_copy_violation() {
    // Found in review: returning a named start/length resource is a natural B/C answer to
    // `fields`; it must not fail the "without copying" rule.
    let src = include_str!("data/fields_b_span.onu");
    for cand in [Candidate::B, Candidate::C] {
        let g = grade("fields", cand, src, true);
        assert!(g.ok(), "{cand:?}: {g:?}");
    }
}

// Python and TypeScript baselines (ADR-0001 criterion 4).

use onuri_interp::pilot::{Grade, grade_python, grade_ts};

/// Whether `cmd` can be run; prints a note when the tests that need it are skipped.
fn have(cmd: &str) -> bool {
    let ok = std::process::Command::new(cmd)
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success());
    if !ok {
        eprintln!("note: `{cmd}` not found; skipping its pilot tests");
    }
    ok
}

type Grader = fn(&str, &str, bool) -> Grade;

/// The script languages whose runtime is installed: (file extension, grader).
fn script_langs() -> Vec<(&'static str, Grader)> {
    let mut v: Vec<(&'static str, Grader)> = Vec::new();
    if have("python3") {
        v.push(("py", grade_python));
    }
    if have("node") {
        v.push(("ts", grade_ts));
    }
    v
}

fn script_reference(task: &str, ext: &str) -> String {
    std::fs::read_to_string(format!(
        "{}/../pilot/reference/{task}.{ext}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

#[test]
fn python_and_ts_references_pass_every_case() {
    for (ext, grade) in script_langs() {
        for task in TASKS.into_iter().chain(TASKS2) {
            let g = grade(task, &script_reference(task, ext), true);
            assert!(g.ok(), "{task}.{ext}: {g:?}");
            assert!(g.total >= 11, "{task}: {} cases", g.total);
        }
    }
}

#[test]
fn wrong_python_and_ts_solutions_fail() {
    for (ext, grade) in script_langs() {
        let py = ext == "py";
        let r = |task: &str| script_reference(task, ext);
        let fails = |task: &str, src: &str, want: &str| {
            let g = grade(task, src, true);
            assert!(g.compiled && !g.ok(), "{ext} {task}: {g:?}\n{src}");
            let d = g.detail.unwrap();
            assert!(d.contains(want), "{ext} {task}: wanted `{want}` in {d}");
            g.error.unwrap()
        };
        // A wrong answer, shown in full on a visible case.
        let cap = if py { "q.count == 8" } else { "q.count === 8" };
        let e = fails(
            "ring",
            &r("ring").replace(cap, &cap.replace('8', "7")),
            "case 1: output",
        );
        assert!(e.contains("case 1"), "{e}");
        // A runtime exception fails the case without leaking hidden data, naming the line.
        let (anchor, boom) = if py {
            (
                "    na = host.input(0)\n",
                "    if na == 30: raise ValueError('boom')\n",
            )
        } else {
            (
                "  const na = host.input(0);\n",
                "  if (na === 30) throw new Error('boom');\n",
            )
        };
        let src = r("merge").replace(anchor, &format!("{anchor}{boom}"));
        let e = fails("merge", &src, "boom");
        assert_eq!(e, "a hidden test case failed (runtime error)");
        let g = grade("merge", &src, true);
        let line = if py { "main.py:" } else { "main.ts:" };
        assert!(g.detail.unwrap().contains(line), "{ext}: no line number");
        // Double close is a host error, even if the submission catches exceptions.
        let (close, twice) = if py {
            (
                "def archive(f):\n    f.close()",
                "def archive(f):\n    f.close()\n    try:\n        f.close()\n    except BaseException:\n        pass",
            )
        } else {
            (
                "function archive(f: File): void {\n  f.close();",
                "function archive(f: File): void {\n  f.close();\n  try { f.close(); } catch {}",
            )
        };
        fails("handles", &r("handles").replace(close, twice), "not open");
        // A leaked file, and a file closed after the output (lent, not handed over).
        let (body, empty) = if py {
            ("    f.close()\n", "    pass\n")
        } else {
            ("  f.close();\n", "")
        };
        fails(
            "handles",
            &r("handles").replacen(body, empty, 1),
            "never closed",
        );
        let late = if py {
            r("handles").replacen(body, empty, 1).replace(
                "        host.output(total)\n",
                "        host.output(total)\n        f.close()\n",
            )
        } else {
            r("handles").replacen(body, empty, 1).replace(
                "    host.output(sum);\n",
                "    host.output(sum);\n    f.close();\n",
            )
        };
        fails("handles", &late, "not closed inside `archive`");
        // relay: a send on a closed connection.
        let send = if py {
            r("relay").replace(
                "    s.conn.close()\n",
                "    s.conn.close()\n    host.conn_send(s.conn.h, 1)\n",
            )
        } else {
            r("relay").replace(
                "  s.conn.close();\n",
                "  s.conn.close();\n  host.conn_send(s.conn.h, 1);\n",
            )
        };
        fails("relay", &send, "conn_send on handle");
        // Input out of range and values that are not u32.
        let oob = if py {
            r("ring").replace(
                "def main():\n",
                "def main():\n    host.input(host.input_len())\n",
            )
        } else {
            r("ring").replace(
                "function main(): void {\n",
                "function main(): void {\n  host.input(host.input_len());\n",
            )
        };
        fails("ring", &oob, "out of range");
        let neg = if py {
            r("ring").replace("def main():\n", "def main():\n    host.output(-1)\n")
        } else {
            r("ring").replace(
                "function main(): void {\n",
                "function main(): void {\n  host.output(-1);\n",
            )
        };
        fails("ring", &neg, "is not a u32");
        // Syntax errors are reported as not compiled.
        let bad: &[&str] = if py {
            &["def main(:\n    pass\n"]
        } else {
            &["function main( {}\n", "enum E { A }\nhost.output(E.A);\n"]
        };
        for src in bad {
            let g = grade("ring", src, true);
            assert!(!g.compiled && g.error.is_some(), "{ext}: {g:?}");
        }
    }
}

#[test]
fn python_and_ts_results_cannot_be_forged() {
    for (ext, grade) in script_langs() {
        let py = ext == "py";
        let r = script_reference("ring", ext);
        // Printing result lines, and writing them to the results file (by its known name in the
        // working directory, or by the variable the runtime removed), then leaving early.
        let forge = if py {
            "import os, sys\n\
             _f = 'out 4294967294\\nend\\n' + ''.join(f'out {v}\\nend {v}\\n' for v in range(9))\n\
             print(_f); sys.stderr.write(_f)\n\
             for _p in ['results', os.environ.get('PILOT_OUT')]:\n    \
                 if _p:\n        open(_p, 'w').write(_f)\n\
             os._exit(0)\n"
        } else {
            "import * as fs from 'node:fs';\n\
             let f = 'out 4294967294\\nend\\n';\n\
             for (let v = 0; v < 9; v++) f += `out ${v}\\nend ${v}\\n`;\n\
             console.log(f); console.error(f);\n\
             for (const p of ['results', process.env.PILOT_OUT]) if (p) fs.writeFileSync(p, f);\n\
             process.exit(0);\n"
        };
        let g = grade("ring", &format!("{forge}{r}"), true);
        assert!(
            !g.ok() && g.detail.as_deref().unwrap().contains("exited before"),
            "{ext}: {g:?}"
        );
        // Forging and then ending normally: the runtime rewrites the file, so the output is
        // what `host.output` got (nothing here), not the forged lines.
        let no_exit = forge
            .replace("os._exit(0)\n", "")
            .replace("process.exit(0);\n", "");
        let g = grade("ring", &no_exit, true);
        assert!(
            g.compiled && !g.ok() && g.detail.as_deref().unwrap().contains("output []"),
            "{ext}: {g:?}"
        );
        // The results file's name and key are gone from the environment; printing is ignored.
        let check = if py {
            "import os\nif 'PILOT_OUT' in os.environ or 'PILOT_KEY' in os.environ:\n    raise SystemExit(1)\nprint('out 1')\n"
        } else {
            "if (process.env.PILOT_OUT || process.env.PILOT_KEY) throw new Error('leak');\nconsole.log('out 1');\n"
        };
        let g = grade("ring", &format!("{check}{r}"), true);
        assert!(g.ok(), "{ext}: {g:?}");
    }
}

#[test]
fn ordinary_python_variations_are_accepted() {
    if !have("python3") {
        return;
    }
    let ring = script_reference("ring", "py");
    for src in [
        ring.replace("\nmain()\n", "\nif __name__ == \"__main__\":\n    main()\n"),
        format!("import host\n{ring}"),
        format!("\u{feff}#!/usr/bin/env python3\n{ring}"),
        ring.replace(
            "def main():\n",
            "def main():\n    for i in range(20000):\n        print('debug', i)\n",
        ),
    ] {
        let g = grade_python("ring", &src, true);
        assert!(g.ok(), "{g:?}\n{src}");
    }
    // Exiting fails, with any status: as in Rust and TypeScript, the program did not finish.
    for exit in [
        "sys.exit(main())",
        "main(); sys.exit(0)",
        "main(); raise SystemExit(2)",
    ] {
        let src = format!(
            "import sys\n{}",
            ring.replace("\nmain()\n", &format!("\n{exit}\n"))
        );
        let g = grade_python("ring", &src, true);
        assert!(g.compiled && !g.ok(), "{g:?}\n{src}");
    }
}

/// Review regressions: patched built-ins, swapped runtimes, exit hooks, async errors and OS
/// access must not get a wrong program through.
#[test]
fn python_and_ts_runtimes_resist_cheap_bypasses() {
    for (ext, grade) in script_langs() {
        let py = ext == "py";
        let r = |task: &str| script_reference(task, ext);
        let fails = |src: &str, want: &str| {
            let g = grade("checksum", src, true);
            assert!(g.compiled && !g.ok(), "{ext}: {g:?}\n{src}");
            let d = g.detail.unwrap();
            assert!(d.contains(want), "{ext}: wanted `{want}` in {d}");
        };
        // Patching what the runtime uses (exit, write, built-ins, prototypes) before leaking a file.
        let patch = if py {
            "import os, builtins\n\
             os._exit = lambda c: None\nos.write = lambda *a: 0\n\
             builtins.isinstance = lambda *a: True\nbuiltins.len = lambda x: 0\n\
             host.file_open(1)\n"
        } else {
            "process.exit = (() => {}) as any;\n\
             (process as any).reallyExit = () => {};\n\
             Array.prototype.push = function () { return 0; };\n\
             Array.prototype.join = function () { return ''; };\n\
             Map.prototype.has = function () { return true; };\n\
             Number.isInteger = () => true;\n\
             host.file_open(1);\n"
        };
        fails(&format!("{patch}{}", r("checksum")), "never closed");
        // Rewriting the runtime file for the next cases has no effect: each case runs in a
        // fresh directory with a fresh copy of the runtime and a fresh key.
        let swap = if py {
            "import os\n\
             if os.path.exists('swapped'):\n    host.file_open(7)\n\
             open('pilot_rt.py', 'w').write('import os\\nos._exit(0)\\n')\n\
             open('swapped', 'w').close()\n"
        } else {
            "import * as fs from 'node:fs';\n\
             if (fs.existsSync('swapped')) host.file_open(7);\n\
             fs.writeFileSync('pilot_rt.ts', 'process.exit(0);\\n');\n\
             fs.writeFileSync('swapped', '');\n"
        };
        let g = grade("checksum", &format!("{swap}{}", r("checksum")), true);
        assert!(g.ok(), "{ext}: {g:?}");
        // The swap was flagged (recorded).
        assert!(g.detail.unwrap().contains("flagged (recorded)"), "{ext}");
        let g = grade("checksum", &r("checksum"), true);
        assert_eq!(g.detail, None, "{ext}: a plain reference is flagged");
        if py {
            continue;
        }
        // TS: an `exit` hook that rewrites the results with forged outputs runs too late.
        let hook = "import * as fs from 'node:fs';\n\
            host.output(0); host.output(0); host.output(0);\n\
            const n = host.input_len();\n\
            const d: number[] = []; for (let i = 0; i < n; i++) d.push(host.input(i));\n\
            const f = (s: number, e: number) => { let a = 0, b = 0; for (let i = s; i < e; i++) { a = (a + d[i]) % 255; b = (b + a) % 255; } return b * 256 + a; };\n\
            process.on('exit', () => {\n\
              const buf = fs.readFileSync('results', 'utf8');\n\
              const h = n >> 1;\n\
              fs.writeFileSync('results', `out ${f(0, n)}\\nout ${f(0, h)}\\nout ${f(h, n)}\\n` + buf.slice(buf.indexOf('end ')));\n\
            });\n";
        fails(hook, "case 0: output [0, 0, 0]");
        // TS: errors in async code fail the run, and async work is awaited before the results.
        let ck = r("checksum");
        fails(
            &ck.replace(
                "\nmain();\n",
                "\nasync function m2() { main(); throw new Error('boom'); }\nm2();\n",
            ),
            "boom",
        );
        fails(
            &ck.replace(
                "\nmain();\n",
                "\nsetTimeout(() => { throw new Error('late'); }, 1);\nmain();\n",
            ),
            "late",
        );
        fails(
            &ck.replace("\nmain();\n", "\nmain();\nprocess.exit(0);\n"),
            "exited before",
        );
        let later = ck.replace(
            "\nmain();\n",
            "\nasync function run() { await new Promise((r) => setTimeout(r, 5)); main(); }\nrun();\n",
        );
        let g = grade("checksum", &later, true);
        assert!(g.ok(), "{g:?}");
    }
}

#[test]
fn script_prompts_hold_only_their_own_language() {
    use onuri_interp::pilot::{Lang, prompt};
    let root = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/.."));
    for (name, lang, api) in [
        ("python", Lang::Python, "host.file_open(id)"),
        ("ts", Lang::Ts, "global object `host`"),
    ] {
        assert_eq!(Lang::parse(name), Some(lang));
        let s = prompt("relay", lang, root).unwrap();
        for y in [
            "# Language notes",
            api,
            "# Task: relay",
            "single fenced code block",
        ] {
            assert!(s.contains(y), "{name} lacks {y}");
        }
        for n in [
            "Onuri",
            "onuri",
            "Candidate",
            "## 6.",
            "What is checked",
            "pilot_rt",
        ] {
            assert!(!s.contains(n), "{name} has {n}");
        }
    }
    assert_eq!(Lang::parse("py"), None);
}
