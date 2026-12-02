//! ADR-0008 decision 4: Onuri submissions are graded one case per child process, with a
//! wall-clock limit, so a program that never ends or overflows the stack fails instead of
//! hanging or aborting the grader.

use std::time::{Duration, Instant};

use onuri_interp::front::Candidate;
use onuri_interp::pilot::{grade, isolate_onuri_runs, set_onuri_run_timeout};

fn setup() {
    isolate_onuri_runs(env!("CARGO_BIN_EXE_pilot").into());
    set_onuri_run_timeout(Duration::from_secs(3));
}

#[test]
fn an_endless_loop_fails_within_the_limit() {
    setup();
    let src = "extern fn output(v: u32);\n\
               #[entry]\n\
               fn main() {\n    var i = 0u32;\n    loop {\n        i = i +% 1;\n    }\n}\n";
    let start = Instant::now();
    let g = grade("conntrack", Candidate::A, src, true);
    assert!(g.compiled && !g.ok() && g.passed == 0, "{g:?}");
    assert!(g.error.as_deref().unwrap().contains("timed out"), "{g:?}");
    // One case times out; the later ones are not run.
    assert!(
        start.elapsed() < Duration::from_secs(20),
        "{:?}",
        start.elapsed()
    );
}

#[test]
fn unbounded_recursion_fails_instead_of_aborting() {
    setup();
    let src = "extern fn output(v: u32);\n\
               fn f(x: u32) -> u32 {\n    return f(x +% 1) +% 1;\n}\n\
               #[entry]\n\
               fn main() {\n    output(f(0));\n}\n";
    let g = grade("conntrack", Candidate::A, src, true);
    assert!(g.compiled && !g.ok() && g.passed == 0, "{g:?}");
    // The interpreter's call-depth limit ends it in a trap, not a crash or a timeout.
    let e = g.error.unwrap();
    assert!(
        e.contains("stack overflow") && !e.contains("crashed"),
        "{e}"
    );
}

#[test]
fn references_still_pass_with_outputs_and_traces() {
    setup();
    // conntrack checks the order of opens, sends, closes and outputs; slru forbids the heap.
    for task in ["conntrack", "slru"] {
        let src = std::fs::read_to_string(format!(
            "{}/../pilot/reference/{task}.a.onu",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap();
        let g = grade(task, Candidate::A, &src, true);
        assert!(g.ok(), "{task}: {g:?}");
    }
    // A runtime error in a child is reported as one.
    let src = "extern fn input(i: u32) -> u32;\nextern fn output(v: u32);\n\
               #[entry]\nfn main() {\n    output(input(100000));\n}\n";
    let g = grade("conntrack", Candidate::A, src, false);
    assert!(
        !g.ok() && !g.error.as_deref().unwrap().contains("crashed"),
        "{g:?}"
    );
}
