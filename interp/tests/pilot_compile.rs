//! ADR-0042 decision 9: when grading is isolated, the grader's process never parses, compiles
//! or checks a submission. A child process does, under the address-space limit of a case and
//! a wall-clock limit, and sends the first error back as data: the grade is the one an
//! in-process compile gives, and a compile that passes a limit fails the grade, not the
//! grader. Its own test binary: the limits it sets are global to the process.

use std::time::{Duration, Instant};

use onuri_interp::front::{Candidate, compile_with};
use onuri_interp::pilot::{
    ONURI_CHILD_MEM_BYTES, ONURI_COMPILE_TIMEOUT, grade, grade_onuri, isolate_onuri_runs,
    set_onuri_child_memory, set_onuri_compile_timeout, set_onuri_run_timeout,
};

/// The tests change the grader's limits, which are global: they run one at a time.
static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn setup() -> std::sync::MutexGuard<'static, ()> {
    let g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    isolate_onuri_runs(env!("CARGO_BIN_EXE_pilot").into());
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

/// A compile error and an error of the IR checks come back from the child as the text an
/// in-process compile gives, and so does a package's error, which names its file.
#[test]
fn a_compile_error_from_the_child_is_the_in_process_error() {
    let _serial = setup();
    let good = reference("conntrack.a.onu");
    for src in [
        // A type error.
        good.replacen("fn ", "fn bad() -> u32 { return true; }\nfn ", 1),
        // A syntax error.
        format!("{good}\nfn ("),
        // An error of `check::check`: a `no_heap` function that allocates.
        format!(
            "{good}\n#[cap(no_heap)]\nfn nh() -> u32 {{\n    let v: Vec<u32> = Vec::new();\n    return v.len();\n}}\n"
        ),
    ] {
        let want = match compile_with(&src, Candidate::A) {
            Err(d) => d.to_json(),
            Ok(m) => onuri_interp::check::check(&m).unwrap_err()[0].to_json(),
        };
        let g = grade("conntrack", Candidate::A, &src, true);
        assert!(!g.compiled && g.passed == 0, "{g:?}");
        assert_eq!(g.error.as_deref(), Some(want.as_str()));
    }
    // A package whose module does not type-check: the error names the file.
    let files = vec![
        ("main.onu".to_string(), "mod m;\n".to_string() + &good),
        (
            "m.onu".to_string(),
            "pub fn f() -> u32 { return true; }\n".to_string(),
        ),
    ];
    let want = onuri_interp::front::modules::compile_package(&files, Candidate::A)
        .err()
        .unwrap()
        .to_json();
    let g = grade_onuri("conntrack", Candidate::A, &files, true);
    assert!(!g.compiled, "{g:?}");
    assert_eq!(g.error.as_deref(), Some(want.as_str()));
    // A good submission still passes.
    assert!(grade("conntrack", Candidate::A, &good, true).ok());
}

/// The review's two compile bombs (round 2 of #197), which took the grader's own process to
/// 6.5 GB in 8.8 s and to 2.4 GB in 37.8 s: each is now a compile error of the child, at
/// once (the frontend's limits, decision 10).
#[test]
fn the_reviews_compile_bombs_are_compile_errors() {
    let _serial = setup();
    let t = Instant::now();
    let g = grade(
        "conntrack",
        Candidate::A,
        "extern fn output(v: u32);\nconst T: [u32; 16000000] = [7; 16000000];\n#[entry]\nfn main() {\n    output(T[3]);\n}\n",
        true,
    );
    assert!(!g.compiled, "{g:?}");
    assert!(g.error.unwrap().contains("const_too_large"));
    let mut src = String::from("extern fn output(v: u32);\nstruct S0 { a: u8, b: u8 }\n");
    for i in 1..=20 {
        src += &format!("struct S{i} {{ a: S{}, b: S{} }}\n", i - 1, i - 1);
    }
    src += "fn f(p: &S20) -> u8 { return p.a.a.a; }\n#[entry]\nfn main() {\n    output(1);\n}\n";
    let g = grade("conntrack", Candidate::A, &src, true);
    assert!(!g.compiled, "{g:?}");
    assert!(g.error.unwrap().contains("type_too_large"));
    assert!(t.elapsed() < Duration::from_secs(30), "{:?}", t.elapsed());
}

/// A compile that passes the child's time or memory limit fails the grade with a message that
/// says which, and the grader goes on. The programs are within the frontend's limits: an enum
/// of 20,000 variants and a `match` of all of them (slow to compile), and `Vec`s nested 300
/// deep (each level's methods are generated: large to compile).
#[test]
fn a_compile_past_its_limits_fails_the_grade_and_not_the_grader() {
    let _serial = setup();
    let n = 20_000;
    let vs: Vec<String> = (0..n).map(|i| format!("V{i}")).collect();
    let arms: String = (0..n)
        .map(|i| format!("        E::V{i} => {{ output({i}); }}\n"))
        .collect();
    let slow = format!(
        "extern fn input(i: u32) -> u32;\nextern fn output(v: u32);\nenum E {{ {} }}\nfn pick(x: u32) -> E {{ if x == 0 {{ return E::V1; }} return E::V0; }}\n#[entry]\nfn main() {{\n    let e = pick(input(0));\n    match e {{\n{arms}    }}\n}}\n",
        vs.join(", ")
    );
    set_onuri_compile_timeout(Duration::from_secs(1));
    let t = Instant::now();
    let g = grade("conntrack", Candidate::A, &slow, true);
    set_onuri_compile_timeout(ONURI_COMPILE_TIMEOUT);
    assert!(!g.compiled && g.passed == 0, "{g:?}");
    assert_eq!(
        g.error.as_deref(),
        Some("compile exceeded the time limit of 1 s")
    );
    assert!(t.elapsed() < Duration::from_secs(10), "{:?}", t.elapsed());
    let large = format!(
        "extern fn output(v: u32);\n#[entry]\nfn main() {{\n    let v: {}u32{} = Vec::new();\n    output(v.len());\n}}\n",
        "Vec<".repeat(300),
        ">".repeat(300)
    );
    set_onuri_child_memory(1 << 30);
    let g = grade("conntrack", Candidate::A, &large, true);
    set_onuri_child_memory(ONURI_CHILD_MEM_BYTES);
    assert!(!g.compiled && g.passed == 0, "{g:?}");
    assert_eq!(
        g.error.as_deref(),
        Some("compile exceeded the memory limit of 1024 MiB")
    );
    // The grader goes on: a reference still passes.
    assert!(
        grade(
            "conntrack",
            Candidate::A,
            &reference("conntrack.a.onu"),
            true
        )
        .ok()
    );
}
