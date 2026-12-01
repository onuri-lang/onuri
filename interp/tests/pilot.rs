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
