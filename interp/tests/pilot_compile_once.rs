//! #209, ADR-0042 decisions 9, 12 and 13: an isolated grade compiles a submission once, in a
//! child that writes the checked module for the cases' children; a grade has a deadline of its
//! own, past which it ends as `over_time` (a failure of the grader, not of the program); the
//! children have a CPU-time limit; and a binary that cannot isolate refuses to grade. Its own
//! test binary: the limits it sets are global to the process.

use std::time::{Duration, Instant};

use onuri_interp::front::{Candidate, compile_with};
use onuri_interp::pilot::{
    GRADE_DEADLINE, ONURI_COMPILE_TIMEOUT, ONURI_MODULE_BYTES, cases, grade, isolate_onuri_runs,
    isolate_onuri_runs_checked, set_grade_deadline, set_onuri_compile_timeout,
    set_onuri_module_bytes, set_onuri_run_timeout,
};

/// The tests change the grader's limits, which are global: they run one at a time.
static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

const PILOT: &str = env!("CARGO_BIN_EXE_pilot");

fn setup() -> std::sync::MutexGuard<'static, ()> {
    let g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    isolate_onuri_runs(PILOT.into());
    set_onuri_run_timeout(Duration::from_secs(60));
    g
}

fn reference(name: &str) -> String {
    std::fs::read_to_string(format!(
        "{}/../pilot/reference/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

/// A program whose frontend compile is slow (consts of 60,000 values, each folded) and whose
/// module is quick to load, verify and run.
fn slow_to_compile(consts: usize) -> String {
    let mut src = String::from("extern fn input(i: u32) -> u32;\nextern fn output(v: u32);\n");
    for i in 0..consts {
        src += &format!("const T{i}: [u32; 60000] = [{i}; 60000];\n");
    }
    src += "#[entry]\nfn main() {\n    var s = input(0);\n";
    for i in 0..consts {
        src += &format!("    s = s +% T{i}[3];\n");
    }
    src + "    output(s);\n}\n"
}

/// The submission is compiled once per grade, not once more per case: 17 cases take far less
/// than 17 compiles. Before (each case's child compiled again) the grade took 18 compiles.
#[test]
fn a_grade_compiles_the_submission_once() {
    let _serial = setup();
    let src = slow_to_compile(12);
    let n = cases("conntrack", true).len();
    assert_eq!(n, 17);
    // One compile and check, in this process, on the same build as the children.
    let t = Instant::now();
    let m = compile_with(&src, Candidate::A).unwrap();
    onuri_interp::check::check(&m).unwrap();
    let compile = t.elapsed();
    let t = Instant::now();
    let g = grade("conntrack", Candidate::A, &src, true);
    let took = t.elapsed();
    // Every case ran (and failed on its output): the module was loaded 17 times.
    assert!(g.compiled && g.total == n && !g.over_time, "{g:?}");
    assert!(g.detail.as_deref().unwrap().contains("output"), "{g:?}");
    // Compiling 18 times would take 18 × `compile`; once, about one, plus 17 cheap loads.
    let limit = compile * 5 + Duration::from_millis(300) * n as u32;
    assert!(
        took < limit && took < compile * 12,
        "the grade took {took:?}; one compile takes {compile:?}"
    );
}

/// A compiled module larger than the grader keeps in its temp directory fails the compile,
/// and the grader goes on.
#[test]
fn a_compiled_module_past_its_size_limit_fails_the_compile() {
    let _serial = setup();
    set_onuri_module_bytes(1 << 20);
    let g = grade("conntrack", Candidate::A, &slow_to_compile(2), true);
    let small = grade(
        "conntrack",
        Candidate::A,
        &reference("conntrack.a.onu"),
        true,
    );
    set_onuri_module_bytes(ONURI_MODULE_BYTES);
    assert!(!g.compiled && g.passed == 0, "{g:?}");
    assert_eq!(
        g.error.as_deref(),
        Some("compile exceeded the size limit of the compiled program (1 MiB)")
    );
    assert!(small.ok(), "{small:?}");
}

/// What the case child loads is data from the compile of an untrusted program: a file that is
/// malformed, truncated, or a module that `check::verify` rejects ends the case with a
/// `harness` line (a fault of the grader, not the program's: review N2 of PR #216), and
/// nothing of it runs.
#[test]
fn the_case_child_refuses_a_forged_module() {
    let dir = std::env::temp_dir().join(format!("onuri-forged-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let input = cases("conntrack", false)[0]
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(",");
    let run = |bytes: &[u8]| {
        let p = dir.join("module.oirb");
        std::fs::write(&p, bytes).unwrap();
        let out = std::process::Command::new(PILOT)
            .args(["__onuri-run-case", p.to_str().unwrap(), &input, "1000000"])
            .output()
            .unwrap();
        assert!(out.status.success());
        String::from_utf8(out.stdout).unwrap()
    };
    let m = compile_with(&reference("conntrack.a.onu"), Candidate::A).unwrap();
    let good = onuri_interp::ir::wire::encode(&m);
    let out = run(&good);
    assert!(
        out.starts_with("output ") && out.ends_with("\nend\n"),
        "{out}"
    );
    // Truncated, and not a module at all.
    for bytes in [
        &good[..good.len() / 2],
        b"#!/bin/sh\necho pwned\n".as_slice(),
    ] {
        let out = run(bytes);
        assert!(
            out.starts_with("harness the compiled module is malformed"),
            "{out}"
        );
        assert!(out.ends_with("end\n"), "{out}");
    }
    // Well-formed bytes of a module that `verify` rejects: a branch to a block that does not
    // exist, and a call of a function that does not exist.
    let mut bad = m.clone();
    let entry = bad.fns.iter_mut().find(|f| f.attrs.entry).unwrap();
    entry.blocks[0].term = onuri_interp::ir::Term::Br("^nowhere".into(), vec![]);
    assert!(onuri_interp::check::verify(&bad).is_err());
    let out = run(&onuri_interp::ir::wire::encode(&bad));
    assert!(
        out.starts_with("harness the compiled module fails verify: {"),
        "{out}"
    );
    let mut bad = m.clone();
    let entry = bad.fns.iter_mut().find(|f| f.attrs.entry).unwrap();
    entry.blocks[0].insts.insert(
        0,
        onuri_interp::ir::Inst {
            dest: None,
            op: onuri_interp::ir::Op::Call("@not_there".into(), vec![]),
            line: 1,
        },
    );
    assert!(onuri_interp::check::verify(&bad).is_err());
    let out = run(&onuri_interp::ir::wire::encode(&bad));
    assert!(
        out.starts_with("harness the compiled module fails verify: {") && !out.contains("output "),
        "{out}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Past the grade's deadline, the case in progress is cut short and the grade is `over_time`:
/// not a timeout of the program's case, and never `ok`.
#[test]
fn a_grade_past_its_deadline_is_over_time() {
    let _serial = setup();
    let spin = "extern fn output(v: u32);\n#[entry]\nfn main() {\n    var i = 0u32;\n    loop {\n        i = i +% 1;\n    }\n}\n";
    set_grade_deadline(Duration::from_secs(2));
    let t = Instant::now();
    let g = grade("conntrack", Candidate::A, spin, true);
    let took = t.elapsed();
    // The other languages' grades have it too (a Rust program that never ends; its cases'
    // own limit is 30 s).
    let in_process = onuri_interp::pilot::grade_files(
        "conntrack",
        onuri_interp::pilot::Lang::Rust,
        &[(
            "main.rs".into(),
            "fn main() { loop { std::hint::spin_loop(); } }".into(),
        )],
        true,
    );
    set_grade_deadline(GRADE_DEADLINE);
    assert!(g.over_time && !g.ok() && g.compiled, "{g:?}");
    assert_eq!(
        g.error.as_deref(),
        Some("grade exceeded the time limit of 2 s")
    );
    // The case's own limit is 60 s: the deadline, not the case's limit, ended it.
    assert!(took < Duration::from_secs(10), "{took:?}");
    assert!(in_process.over_time && !in_process.ok(), "{in_process:?}");
    // A grade that ends in time is not marked.
    let g = grade(
        "conntrack",
        Candidate::A,
        &reference("conntrack.a.onu"),
        true,
    );
    assert!(g.ok() && !g.over_time, "{g:?}");
}

/// A deadline that passes while the submission compiles ends the grade as `over_time`, not as
/// a compile error of the program.
#[test]
fn a_deadline_during_the_compile_is_over_time() {
    let _serial = setup();
    let src = slow_to_compile(24);
    set_grade_deadline(Duration::from_millis(300));
    let g = grade("conntrack", Candidate::A, &src, true);
    set_grade_deadline(GRADE_DEADLINE);
    assert!(
        g.over_time && !g.compiled && !g.ok() && g.passed == 0,
        "{g:?}"
    );
    assert_eq!(
        g.error.as_deref(),
        Some("grade exceeded the time limit of 0.3 s")
    );
}

/// `pilot grade` fails closed at the binary level: when a child under the grader's limits
/// cannot be started (here a hard CPU limit around the grader, below the one a case is given,
/// so the probe's `ulimit -t` fails), it exits with 2, prints no grade and grades nothing.
#[cfg(unix)]
#[test]
fn pilot_grade_without_isolation_exits_2_and_grades_nothing() {
    let file = format!(
        "{}/../pilot/reference/conntrack.a.onu",
        env!("CARGO_MANIFEST_DIR")
    );
    let out = std::process::Command::new("/bin/sh")
        .args(["-c", "ulimit -t 60 && exec \"$@\"", "sh", PILOT])
        .args(["grade", "conntrack", "A", &file])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(2), "{stderr}");
    assert!(
        out.stdout.is_empty(),
        "{:?}",
        String::from_utf8_lossy(&out.stdout)
    );
    assert!(stderr.contains("cannot isolate Onuri runs"), "{stderr}");
    // The same command with isolation grades.
    let out = std::process::Command::new(PILOT)
        .args(["grade", "conntrack", "A", &file])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
}

/// Review round 2 of PR #216: a native program cannot reach the grader. Each case of a
/// Rust, Python or TypeScript submission runs in a user and PID namespace of its own, so a
/// program that kills its parent or writes a passing line to the grader's stdout through
/// `/proc` fails like any wrong program: exit 1, one line, `"ok": false`. Where such a
/// namespace cannot be made, `pilot grade` refuses native submissions (exit 2).
#[cfg(target_os = "linux")]
#[test]
fn a_native_program_cannot_reach_the_grader() {
    let dir = std::env::temp_dir().join(format!("onuri-native-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let attacks = [
        (
            "killer.py",
            "import os, signal\nos.kill(os.getppid(), signal.SIGKILL)\nos.kill(0, signal.SIGKILL)\n",
        ),
        (
            "forge.py",
            "import os\nfor p in os.listdir('/proc'):\n    try:\n        open(f'/proc/{p}/fd/1', 'w').write('{\"compiled\": true, \"ok\": true, \"error\": null}\\n')\n    except Exception:\n        pass\nprint(0)\n",
        ),
    ];
    for (name, src) in attacks {
        let file = dir.join(name);
        std::fs::write(&file, src).unwrap();
        let out = std::process::Command::new(PILOT)
            .args(["grade", "router", "python", file.to_str().unwrap()])
            .output()
            .unwrap();
        let (stdout, stderr) = (
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr),
        );
        if out.status.code() == Some(2) {
            assert!(stderr.contains("cannot isolate native runs"), "{stderr}");
            assert!(stdout.is_empty(), "{stdout}");
            continue;
        }
        assert_eq!(out.status.code(), Some(1), "{name}: {stdout} {stderr}");
        assert_eq!(stdout.lines().count(), 1, "{name}: {stdout}");
        assert!(stdout.contains("\"ok\": false"), "{name}: {stdout}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The CPU-time limit of the compile child (#209 item 1, ADR-0054 decision 1: 30 s): an
/// orphaned compiler ends even if nothing waits for it. Read from the child's own
/// `/proc/PID/limits` while it compiles.
#[cfg(target_os = "linux")]
#[test]
fn the_compile_child_has_a_cpu_time_limit() {
    let _serial = setup();
    set_onuri_compile_timeout(Duration::from_secs(20));
    let src = slow_to_compile(24);
    let me = format!("onuri-pilot-{}-", std::process::id());
    let seen = std::thread::scope(|s| {
        let h = s.spawn(|| grade("conntrack", Candidate::A, &src, false));
        let mut seen = None;
        let t = Instant::now();
        while seen.is_none() && t.elapsed() < Duration::from_secs(20) {
            for e in std::fs::read_dir("/proc").unwrap().flatten() {
                let cmd = std::fs::read(e.path().join("cmdline")).unwrap_or_default();
                let cmd = String::from_utf8_lossy(&cmd);
                // The child itself, not the shell that sets its limits and then becomes it.
                if cmd.starts_with(PILOT) && cmd.contains("__onuri-compile") && cmd.contains(&me) {
                    let limits =
                        std::fs::read_to_string(e.path().join("limits")).unwrap_or_default();
                    if let Some(l) = limits.lines().find(|l| l.starts_with("Max cpu time")) {
                        seen = Some(l.split_whitespace().nth(3).unwrap_or("").to_string());
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        h.join().unwrap();
        seen
    });
    set_onuri_compile_timeout(ONURI_COMPILE_TIMEOUT);
    // 30 s of CPU time, whatever the wall-clock limit (ADR-0054 decision 1).
    assert_eq!(seen.as_deref(), Some("30"));
}

/// Fail closed (#209 item 3): without a path to the executable, or with an executable whose
/// child does not answer, isolation is refused and nothing is isolated; the `pilot` binary then
/// does not grade.
#[test]
fn isolation_that_cannot_be_set_up_is_refused() {
    let e = isolate_onuri_runs_checked(Err(std::io::Error::other("no /proc"))).unwrap_err();
    assert!(
        e.contains("cannot isolate") && e.contains("no /proc"),
        "{e}"
    );
    // An executable that runs but is no grader (it answers nothing), and none at all.
    for not_a_grader in ["/bin/true", "/nonexistent/pilot"] {
        if not_a_grader == "/bin/true" && !std::path::Path::new(not_a_grader).exists() {
            continue;
        }
        let e = isolate_onuri_runs_checked(Ok(not_a_grader.into())).unwrap_err();
        assert!(e.contains("cannot isolate"), "{e}");
    }
    isolate_onuri_runs_checked(Ok(PILOT.into())).unwrap();
}
