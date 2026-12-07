//! ADR-0042 decision 6: a submission that exhausts memory fails its case. Its own test binary:
//! the limits it sets are global to the process.

use std::time::Duration;

use onuri_interp::front::Candidate;
use onuri_interp::pilot::{
    ONURI_CHILD_MEM_BYTES, grade, isolate_onuri_runs, set_onuri_child_memory, set_onuri_run_timeout,
};

fn setup() {
    isolate_onuri_runs(env!("CARGO_BIN_EXE_pilot").into());
    set_onuri_run_timeout(Duration::from_secs(120));
}

/// A submission that asks for more memory than the child may have fails its case and nothing
/// else: the child's address-space limit ends the child, never the grader (ADR-0042 decision
/// 6). Under the default limit the interpreter's own limits come first, as errors of the run
/// (`interp/tests/meter.rs` has the memory limit itself: it takes a long run to reach).
#[test]
fn a_memory_bomb_fails_its_case_and_not_the_grader() {
    setup();
    // Six live buffers of 4,000,000 slots: 1.9 GB of interpreter memory.
    let src = "extern fn output(v: u32);\n\
               #[entry]\n\
               fn main() {\n    let a: Vec<u32> = Vec::with_capacity(4000000);\n    let b: Vec<u32> = Vec::with_capacity(4000000);\n    let c: Vec<u32> = Vec::with_capacity(4000000);\n    let d: Vec<u32> = Vec::with_capacity(4000000);\n    let e: Vec<u32> = Vec::with_capacity(4000000);\n    let f: Vec<u32> = Vec::with_capacity(4000000);\n    output(1);\n}\n";
    // The default limits: the heap limit of the interpreter comes first (a trap).
    let g = grade("conntrack", Candidate::A, src, true);
    assert!(g.compiled && !g.ok() && g.passed == 0, "{g:?}");
    let e = g.error.unwrap();
    assert!(!e.contains("crashed") && !e.contains("timed out"), "{e}");
    // An address-space limit below what the interpreter allows (1 GiB: the runner's stack is
    // half of it): the operating system refuses the memory, the child ends, and the case is
    // a failure that names the limit.
    set_onuri_child_memory(1 << 30);
    let g = grade("conntrack", Candidate::A, src, true);
    set_onuri_child_memory(ONURI_CHILD_MEM_BYTES);
    assert!(g.compiled && !g.ok() && g.passed == 0, "{g:?}");
    let e = g.error.unwrap();
    assert!(
        e.contains("crashed") && e.contains("memory limit of 1024 MiB"),
        "{e}"
    );
    // The grader goes on: a reference still passes.
    let src = std::fs::read_to_string(format!(
        "{}/../pilot/reference/conntrack.a.onu",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    assert!(grade("conntrack", Candidate::A, &src, true).ok());
}
