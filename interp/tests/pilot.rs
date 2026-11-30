//! The pilot graders: reference solutions pass, documented examples match, wrong solutions fail.

use onuri_interp::front::Candidate;
use onuri_interp::pilot::{TASKS, cases, expected, grade};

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
    for task in TASKS {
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
