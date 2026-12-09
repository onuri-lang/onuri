//! `pilot draft` (ADR-0056 amendment 4 item 1, `bench/stage2/guard.py gate`): a draft task's
//! prompt is exactly the prompt a registered task with the same text gets, and its cases run as a
//! Python grade runs them, with no output checked.

use onuri_interp::pilot::{
    DRAFT_CASES_MAGIC, DRAFT_ERROR_MAX, DRAFT_OUTPUT_MAX, parse_draft_cases,
};

const PILOT: &str = env!("CARGO_BIN_EXE_pilot");

fn root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
}

fn tmp(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("onuri-draft-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn a_drafts_prompt_is_a_registered_tasks_prompt() {
    let d = tmp("prompt");
    let text = onuri_interp::bench::find("minidb").unwrap().text;
    std::fs::write(d.join("TASK.md"), text).unwrap();
    let real = std::process::Command::new(PILOT)
        .args(["prompt", "minidb", "python", "--agentic"])
        .current_dir(root())
        .output()
        .unwrap();
    let draft = std::process::Command::new(PILOT)
        .args(["draft", "prompt"])
        .arg(d.join("TASK.md"))
        .args(["python", "--agentic"])
        .current_dir(root())
        .output()
        .unwrap();
    assert!(real.status.success() && draft.status.success());
    assert_eq!(
        String::from_utf8(real.stdout).unwrap(),
        String::from_utf8(draft.stdout).unwrap()
    );
    // Only Python, and a malformed limits paragraph is refused as for a registered task.
    let rust = std::process::Command::new(PILOT)
        .args(["draft", "prompt"])
        .arg(d.join("TASK.md"))
        .args(["rust", "--agentic"])
        .current_dir(root())
        .output()
        .unwrap();
    assert_eq!(rust.status.code(), Some(2));
    std::fs::write(
        d.join("TASK.md"),
        "x\n\n**Limits per grade:** Rust 5 s, Python 7 s.\n",
    )
    .unwrap();
    let bad = std::process::Command::new(PILOT)
        .args(["draft", "prompt"])
        .arg(d.join("TASK.md"))
        .args(["python", "--agentic"])
        .current_dir(root())
        .output()
        .unwrap();
    assert_eq!(bad.status.code(), Some(2));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn the_cases_file() {
    let m = DRAFT_CASES_MAGIC;
    assert_eq!(
        parse_draft_cases(&format!("{m}\n3 1 2\n\n4294967295\n")).unwrap(),
        vec![vec![3, 1, 2], vec![], vec![u32::MAX]]
    );
    assert_eq!(
        parse_draft_cases(&format!("{m}\n")).unwrap(),
        Vec::<Vec<u32>>::new()
    );
    for bad in [
        "3 1 2\n".to_string(),
        format!("{m}\n3 1 2"),
        format!("{m}\n4294967296\n"),
        format!("{m}\n1  2\n"),
        format!("{m}\n-1\n"),
    ] {
        assert!(parse_draft_cases(&bad).is_err(), "{bad:?}");
    }
}

#[cfg(target_os = "linux")]
#[test]
fn a_drafts_cases_run_and_nothing_is_checked() {
    let d = tmp("run");
    std::fs::write(d.join("TASK.md"), "Sort the input words.\n").unwrap();
    std::fs::write(
        d.join("cases.txt"),
        format!("{DRAFT_CASES_MAGIC}\n3 1 2\n\n7\n"),
    )
    .unwrap();
    std::fs::write(
        d.join("main.py"),
        "import host\nn = host.input_len()\nif n == 1:\n    raise ValueError('one')\nfor w in sorted(host.input(i) for i in range(n)):\n    host.output(w)\n",
    )
    .unwrap();
    let out = std::process::Command::new(PILOT)
        .args(["draft", "run"])
        .arg(d.join("TASK.md"))
        .arg("python")
        .arg(d.join("main.py"))
        .arg(d.join("cases.txt"))
        .output()
        .unwrap();
    let (stdout, stderr) = (
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
    if out.status.code() == Some(2) && stderr.contains("cannot isolate native runs") {
        eprintln!("skipped: {stderr}");
        let _ = std::fs::remove_dir_all(&d);
        return;
    }
    assert_eq!(out.status.code(), Some(0), "{stdout} {stderr}");
    assert_eq!(stdout.lines().count(), 1, "{stdout}");
    assert!(stdout.starts_with("{\"draft_run\": 1, \"compiled\": true, \"error\": null, \"grade_timed_out\": false, \"harness_error\": false"), "{stdout}");
    assert!(
        stdout.contains("\"cases\": [{\"output\": [1, 2, 3]}, {\"output\": []}, {\"error\": \"program: ValueError: one (main.py:4)\", \"failure\": \"crashed\"}]"),
        "{stdout}"
    );
    // A program that does not compile: no case runs.
    std::fs::write(d.join("main.py"), "def (\n").unwrap();
    let out = std::process::Command::new(PILOT)
        .args(["draft", "run"])
        .arg(d.join("TASK.md"))
        .arg("python")
        .arg(d.join("main.py"))
        .arg(d.join("cases.txt"))
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(0), "{stdout}");
    assert!(
        stdout.contains("\"compiled\": false") && stdout.contains("\"cases\": []"),
        "{stdout}"
    );
    let _ = std::fs::remove_dir_all(&d);
}

/// Security review of #278, S1: an output past the cap is the program's `wrong_output`, decided
/// in the grader; only its length leaves it, so the line stays small whatever the program prints.
#[cfg(target_os = "linux")]
#[test]
fn an_output_past_the_cap_is_wrong_and_never_leaves_the_grader() {
    let d = tmp("cap");
    std::fs::write(d.join("TASK.md"), "Print.\n").unwrap();
    std::fs::write(d.join("cases.txt"), format!("{DRAFT_CASES_MAGIC}\n1\n2\n")).unwrap();
    std::fs::write(
        d.join("main.py"),
        format!(
            "import host\nn = 5_000_000 if host.input(0) == 1 else {DRAFT_OUTPUT_MAX}\nfor i in range(n):\n    host.output(4000000000 + i % 1000)\n"
        ),
    )
    .unwrap();
    let out = std::process::Command::new(PILOT)
        .args(["draft", "run"])
        .arg(d.join("TASK.md"))
        .arg("python")
        .arg(d.join("main.py"))
        .arg(d.join("cases.txt"))
        .output()
        .unwrap();
    let (stdout, stderr) = (
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
    if out.status.code() == Some(2) && stderr.contains("cannot isolate native runs") {
        eprintln!("skipped: {stderr}");
        let _ = std::fs::remove_dir_all(&d);
        return;
    }
    assert_eq!(out.status.code(), Some(0), "{stderr}");
    assert!(
        stdout.contains(&format!(
            "{{\"error\": \"output of 5000000 words is longer than the {DRAFT_OUTPUT_MAX} words a case may output\", \"failure\": \"wrong_output\"}}"
        )),
        "{}",
        &stdout[..stdout.len().min(500)]
    );
    // The second case, exactly at the cap, is an output; the whole line stays small.
    assert!(
        stdout.contains("{\"output\": [4000000000, "),
        "{}",
        &stdout[..stdout.len().min(500)]
    );
    assert!(stdout.len() < 16 << 10, "{} bytes", stdout.len());
    let _ = std::fs::remove_dir_all(&d);
}

/// Security re-review of #278, R1: a crash with a long message stays the program's `crashed`;
/// its text is cut in the grader, so the line's size never depends on the program.
#[cfg(target_os = "linux")]
#[test]
fn a_long_error_is_cut_and_stays_the_programs() {
    let d = tmp("longerr");
    std::fs::write(d.join("TASK.md"), "Crash.\n").unwrap();
    std::fs::write(d.join("cases.txt"), format!("{DRAFT_CASES_MAGIC}\n1\n2\n")).unwrap();
    std::fs::write(
        d.join("main.py"),
        "import host\nraise RuntimeError('\"\\\\' * 50000)\n",
    )
    .unwrap();
    let out = std::process::Command::new(PILOT)
        .args(["draft", "run"])
        .arg(d.join("TASK.md"))
        .arg("python")
        .arg(d.join("main.py"))
        .arg(d.join("cases.txt"))
        .output()
        .unwrap();
    let (stdout, stderr) = (
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
    if out.status.code() == Some(2) && stderr.contains("cannot isolate native runs") {
        eprintln!("skipped: {stderr}");
        let _ = std::fs::remove_dir_all(&d);
        return;
    }
    assert_eq!(out.status.code(), Some(0), "{stderr}");
    assert_eq!(
        stdout.matches("\"failure\": \"crashed\"").count(),
        2,
        "{}",
        &stdout[..stdout.len().min(300)]
    );
    assert!(
        stdout.contains(" bytes)\""),
        "{}",
        &stdout[..stdout.len().min(300)]
    );
    // Two cases, each at most DRAFT_ERROR_MAX bytes of error, escaped.
    assert!(
        stdout.len() < 2 * 6 * (DRAFT_ERROR_MAX + 64) + 4096,
        "{} bytes",
        stdout.len()
    );
    let _ = std::fs::remove_dir_all(&d);
}
