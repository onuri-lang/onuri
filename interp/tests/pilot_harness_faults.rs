//! Review N2 and N3 of PR #216 (#209, ADR-0042 decision 12): a fault of the grader itself (a
//! child it cannot start, a compiled module it cannot read or that is malformed) ends the
//! grade marked `harness_error`, never as the program's failure; and the grade's temp
//! directory is one this grader made, never one that already existed. Its own test binary: the
//! case runner is a wrapper around `pilot` that injects the faults, set once per process.

#![cfg(unix)]

use onuri_interp::front::Candidate;
use onuri_interp::pilot::{grade, isolate_onuri_runs, set_onuri_run_timeout};

/// The tests share the wrapper's mode file: they run one at a time.
static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn work() -> std::path::PathBuf {
    std::env::temp_dir().join(format!("onuri-harness-faults-{}", std::process::id()))
}

/// The wrapper: `mode` empty runs `pilot`; `corrupt` overwrites the compiled module before
/// each case; `noexec-cases` starts a missing executable for each case; `noexec` for the
/// compile too.
fn setup(mode: &str) -> std::sync::MutexGuard<'static, ()> {
    let g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let w = work();
    std::fs::create_dir_all(&w).unwrap();
    let runner = w.join("runner.sh");
    if !runner.exists() {
        let script = format!(
            "#!/bin/sh\nmode=$(cat '{m}')\n\
             if [ \"$1\" = __onuri-run-case ]; then\n\
               [ \"$mode\" = corrupt ] && printf 'not a module' > \"$2\"\n\
               [ \"$mode\" = record ] && stat -c %a \"$(dirname \"$2\")\" > '{r}'\n\
               [ \"$mode\" = noexec-cases ] && exec /nonexistent/pilot \"$@\"\n\
             fi\n\
             [ \"$mode\" = noexec ] && exec /nonexistent/pilot \"$@\"\n\
             exec '{p}' \"$@\"\n",
            m = w.join("mode").display(),
            r = w.join("seen-mode").display(),
            p = env!("CARGO_BIN_EXE_pilot"),
        );
        let tmp = w.join("runner.tmp");
        std::fs::write(&tmp, script).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::rename(&tmp, &runner).unwrap();
    }
    std::fs::write(w.join("mode"), mode).unwrap();
    isolate_onuri_runs(runner);
    set_onuri_run_timeout(std::time::Duration::from_secs(60));
    g
}

fn set_mode(mode: &str) {
    std::fs::write(work().join("mode"), mode).unwrap();
}

fn conntrack() -> String {
    std::fs::read_to_string(format!(
        "{}/../pilot/reference/conntrack.a.onu",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

#[test]
fn a_malformed_module_is_a_fault_of_the_grader() {
    let _s = setup("corrupt");
    let g = grade("conntrack", Candidate::A, &conntrack(), true);
    assert!(
        g.harness_error && !g.over_time && g.compiled && !g.ok(),
        "{g:?}"
    );
    let e = g.error.unwrap();
    assert!(
        e.starts_with("the grader failed: the compiled module is malformed"),
        "{e}"
    );
}

#[test]
fn a_child_that_cannot_be_started_is_a_fault_of_the_grader() {
    let _s = setup("noexec-cases");
    let g = grade("conntrack", Candidate::A, &conntrack(), true);
    assert!(g.harness_error && g.compiled && !g.ok(), "{g:?}");
    assert!(
        g.error
            .as_deref()
            .unwrap()
            .contains("the case runner could not be started"),
        "{g:?}"
    );
    set_mode("noexec");
    let g = grade("conntrack", Candidate::A, &conntrack(), true);
    assert!(g.harness_error && !g.compiled && !g.ok(), "{g:?}");
    assert!(
        g.error
            .as_deref()
            .unwrap()
            .contains("the compiler process could not be started"),
        "{g:?}"
    );
    // Without a fault the wrapper grades as `pilot` does.
    set_mode("");
    let g = grade("conntrack", Candidate::A, &conntrack(), true);
    assert!(g.ok() && !g.harness_error, "{g:?}");
}

/// Names the grader would use, made beforehand by someone else with a module in each, are
/// skipped: the grade uses a directory of its own (mode 0700) and leaves theirs untouched.
#[test]
fn a_temp_dir_that_already_exists_is_never_used() {
    let _s = setup("record");
    let planted: Vec<_> = (0..200)
        .map(|n| std::env::temp_dir().join(format!("onuri-pilot-{}-{n}", std::process::id())))
        .filter(|d| std::fs::create_dir(d).is_ok())
        .collect();
    assert!(!planted.is_empty());
    for d in &planted {
        std::fs::write(d.join("module.oirb"), b"planted").unwrap();
    }
    let g = grade("conntrack", Candidate::A, &conntrack(), true);
    assert!(g.ok(), "{g:?}");
    // The grade's own directory (the module's) is this user's only.
    let seen = std::fs::read_to_string(work().join("seen-mode")).unwrap();
    assert_eq!(seen.trim(), "700");
    for d in &planted {
        assert_eq!(std::fs::read(d.join("module.oirb")).unwrap(), b"planted");
        std::fs::remove_dir_all(d).unwrap();
    }
}
