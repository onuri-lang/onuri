//! Stage-1 benchmark tasks (ADR-0004 criterion 4): every reference passes in every language,
//! the texts match the graders, the cases stay within the texts' limits, plausible mistakes
//! fail, and the references are at least 150 lines long.

use onuri_interp::bench::{STAGE1, check_text, find};
use onuri_interp::front::Candidate;
use onuri_interp::pilot::{Lang, cases, grade, grade_lang, is_task, prompt};
use onuri_interp::stage1;

fn reference(file: &str) -> String {
    std::fs::read_to_string(format!(
        "{}/../pilot/reference/{file}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap_or_else(|e| panic!("{file}: {e}"))
}

/// Lines that are neither blank nor only a comment.
fn code_lines(src: &str, comment: &str) -> usize {
    src.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with(comment))
        .count()
}

/// The size criterion of ADR-0004 criterion 4, applied to the Onuri and Rust references.
const MIN_LINES: usize = 150;

#[test]
fn references_pass_every_case_under_a_and_in_rust() {
    for task in STAGE1 {
        assert!(is_task(task), "{task}");
        let src = reference(&format!("{task}.a.onu"));
        let g = grade(task, Candidate::A, &src, true);
        assert!(g.ok(), "{task} A: {g:?}");
        assert!(g.total >= 12, "{task}: {} cases", g.total);
        let g = grade_lang(task, Lang::Rust, &reference(&format!("{task}.rs")));
        assert!(g.ok(), "{task} rust: {g:?}");
    }
}

#[test]
fn references_are_long_enough() {
    for task in STAGE1 {
        let onu = code_lines(&reference(&format!("{task}.a.onu")), "//");
        let rs = code_lines(&reference(&format!("{task}.rs")), "//");
        assert!(onu >= MIN_LINES, "{task}.a.onu: {onu} lines");
        assert!(rs >= MIN_LINES, "{task}.rs: {rs} lines");
    }
}

#[test]
fn task_texts_match_the_graders() {
    for task in STAGE1 {
        let t = find(task).unwrap();
        check_text(t).unwrap();
        let file = std::fs::read_to_string(format!(
            "{}/../pilot/tasks/{task}.md",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap();
        assert_eq!(t.text, file, "{task}");
        let root = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/.."));
        for lang in [
            Lang::Onuri(Candidate::A),
            Lang::Rust,
            Lang::Python,
            Lang::Ts,
        ] {
            let p = prompt(task, lang, root).unwrap();
            assert!(p.contains(&format!("# Task: {task}")), "{task}");
        }
    }
}

#[test]
fn every_case_is_within_the_limits_of_its_text() {
    for task in STAGE1 {
        for (k, c) in cases(task, true).iter().enumerate() {
            assert!(
                c.len() <= 256 && stage1::within(task, c),
                "{task} case {k} is out of bounds: {c:?}"
            );
            // The runtimes record at most 256 outputs, opens, sends and closes.
            let out = (find(task).unwrap().expected)(c);
            assert!(out.len() <= 200, "{task} case {k}: {} outputs", out.len());
        }
    }
}

#[test]
fn hidden_cases_are_not_all_alike() {
    // A grader whose cases all give the same answer would pass wrong programs.
    for task in STAGE1 {
        let t = find(task).unwrap();
        let mut outs: Vec<Vec<u32>> = cases(task, true).iter().map(|c| (t.expected)(c)).collect();
        outs.sort();
        outs.dedup();
        assert!(
            outs.len() >= 8,
            "{task}: only {} distinct outputs",
            outs.len()
        );
    }
}

#[test]
fn wrong_solutions_fail() {
    for task in STAGE1 {
        let src = reference(&format!("{task}.a.onu"));
        let muts = stage1::mutations(task);
        assert!(muts.len() >= 2, "{task}: give at least 2 mutations");
        for (from, to) in muts {
            assert!(src.contains(from), "{task}: `{from}` not in the reference");
            let g = grade(task, Candidate::A, &src.replacen(from, to, 1), true);
            assert!(!g.ok(), "{task}: `{from}` -> `{to}` still passes");
        }
    }
}

/// Whether `cmd` can be run; prints a note when the tests that need it are skipped.
fn have(cmd: &str) -> bool {
    let ok = std::process::Command::new(cmd)
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success());
    if !ok {
        eprintln!("note: `{cmd}` not found; skipping its stage-1 tests");
    }
    ok
}

#[test]
fn python_and_ts_references_pass_every_case() {
    for (ext, lang, cmd) in [("py", Lang::Python, "python3"), ("ts", Lang::Ts, "node")] {
        if !have(cmd) {
            continue;
        }
        for task in STAGE1 {
            let g = grade_lang(task, lang, &reference(&format!("{task}.{ext}")));
            assert!(g.ok(), "{task}.{ext}: {g:?}");
        }
    }
}
