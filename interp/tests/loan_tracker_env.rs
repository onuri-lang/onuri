//! `ONURI_TEST_LOAN_TRACKER` (RFC-0013 §11.4, ADR-0035 decision 5; review of #182) turns the
//! loan tracker on for every `Machine`, so that the whole test suite can be run under it once.
//! Only a build with the cargo feature `test-loan-tracker` reads it. The `oir` binary as it is
//! built by default (what ships) must not: a valid program has to run the same whatever the
//! environment holds.

use std::process::Command;

/// Valid IR that the tracker faults on (two element pointers of one array, used in turn).
fn program() -> String {
    format!(
        "{}/tests/data/two_elem_pointers.oir",
        env!("CARGO_MANIFEST_DIR")
    )
}

fn oir(var: Option<&str>) -> (Option<i32>, String) {
    let mut c = Command::new(env!("CARGO_BIN_EXE_oir"));
    c.arg("run").arg(program());
    c.env_remove("ONURI_TEST_LOAN_TRACKER");
    if let Some(v) = var {
        c.env("ONURI_TEST_LOAN_TRACKER", v);
    }
    let out = c.output().expect("oir runs");
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr),
    )
}

/// The default build: the variable changes nothing.
#[cfg(not(feature = "test-loan-tracker"))]
#[test]
fn the_shipped_oir_does_not_read_the_loan_tracker_variable() {
    let plain = oir(None);
    assert_eq!(plain.0, Some(0), "{}", plain.1);
    assert!(plain.1.contains("Returned(Unit)"), "{}", plain.1);
    for v in ["1", "0", ""] {
        assert_eq!(oir(Some(v)), plain, "ONURI_TEST_LOAN_TRACKER={v:?}");
    }
}

/// The test build (`--features onuri-interp/test-loan-tracker`): the variable turns the
/// tracker on, and without it the run is the plain one.
#[cfg(feature = "test-loan-tracker")]
#[test]
fn the_test_build_reads_the_loan_tracker_variable() {
    let plain = oir(None);
    assert_eq!(plain.0, Some(0), "{}", plain.1);
    let tracked = oir(Some("1"));
    assert_eq!(tracked.0, Some(1), "{}", tracked.1);
    assert!(
        tracked.1.contains("dynamic loan violation"),
        "{}",
        tracked.1
    );
}
