//! #223, from the round-3 review of PR #216: a native case ends with every process it started
//! (R3-N2), `kill(0)` in a case reaches only the case's own processes (R3-N4), and a
//! submission cannot make the grader panic while it writes the program's files (R3-N3). Its
//! own test binary: `isolate_native_runs_checked` and the grade's net are global to the process.

#![cfg(target_os = "linux")]

use std::time::{Duration, Instant};

use onuri_interp::pilot::{
    Failure, GRADE_NET, Lang, grade_files, isolate_native_runs_checked, set_grade_net,
};

/// The tests change the grade's net, which is global: they run one at a time.
static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn serial() -> std::sync::MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|e| e.into_inner())
}

fn have(tool: &str) -> bool {
    std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
        .any(|d| d.join(tool).is_file())
}

/// The processes whose command line holds `token`, with their parents.
fn holding(token: &str) -> Vec<(u32, u32)> {
    let mut found = Vec::new();
    for e in std::fs::read_dir("/proc").unwrap().flatten() {
        let Ok(pid) = e.file_name().to_string_lossy().parse::<u32>() else {
            continue;
        };
        let cmd = std::fs::read(e.path().join("cmdline")).unwrap_or_default();
        if !String::from_utf8_lossy(&cmd).contains(token) {
            continue;
        }
        let stat = std::fs::read_to_string(e.path().join("stat")).unwrap_or_default();
        let ppid = stat
            .rfind(')')
            .and_then(|i| stat[i + 1..].split_whitespace().nth(1))
            .and_then(|p| p.parse().ok())
            .unwrap_or(0);
        found.push((pid, ppid));
    }
    found
}

/// A Python program that clears its parent-death signal (`--kill-child`'s), ignores the
/// signals that end `unshare`, starts a helper in a session of its own (its command line holds
/// `token`), runs `then`, and sleeps past any limit of the test.
fn escaper(token: &str, then: &str) -> String {
    format!(
        "import ctypes, os, signal, sys, time\n\
         ctypes.CDLL(None).prctl(1, 0, 0, 0, 0)\n\
         for s in (signal.SIGUSR1, signal.SIGHUP, signal.SIGTERM, signal.SIGINT):\n    \
             signal.signal(s, signal.SIG_IGN)\n\
         if os.fork() == 0:\n    \
             os.setsid()\n    \
             os.execv(sys.executable, [sys.executable, '-c', 'import time\\nwhile True: time.sleep(1)', '{token}'])\n\
         time.sleep(0.2)\n\
         {then}\n\
         time.sleep(600)\n"
    )
}

/// R3-N2 and R3-N4. Cut at the grade's net, the case ends with its program and the helper the
/// program started, though the program cleared its parent-death signal and the helper left
/// its process group; before, both ran on after the grade. With `kill(0, SIGUSR1)` first:
/// before, that also reached `unshare` (same process group), which died, so the case was
/// `crashed` at once and nothing was left to kill the program; now it reaches only the case's
/// own processes, and the case runs to the net (`wall_net`).
#[test]
fn a_native_case_ends_with_every_process_it_started() {
    let _s = serial();
    if !have("python3") {
        eprintln!("note: no `python3`; skipping");
        return;
    }
    if let Err(e) = isolate_native_runs_checked() {
        eprintln!("note: {e}; skipping");
        return;
    }
    for (name, then) in [("plain", "pass"), ("kill0", "os.kill(0, signal.SIGUSR1)")] {
        let token = format!("onuri-escaper-{}-{name}", std::process::id());
        let src = escaper(&token, then);
        set_grade_net(Duration::from_secs(3));
        let g = grade_files(
            "router",
            Lang::Python,
            &[("main.py".to_string(), src)],
            false,
        );
        set_grade_net(GRADE_NET);
        // The helper is gone within a moment of the grade's end (the kernel ends a PID
        // namespace's processes after its first one).
        let t = Instant::now();
        let mut left = holding(&token);
        while !left.is_empty() && t.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(50));
            left = holding(&token);
        }
        // Clean up after a failure: the helper and its parent, the case's program.
        for &(pid, ppid) in &left {
            let _ = std::process::Command::new("kill")
                .args(["-KILL", &pid.to_string(), &ppid.to_string()])
                .status();
        }
        assert!(
            left.is_empty(),
            "{name}: still running after the grade: {left:?}"
        );
        assert!(g.compiled && !g.ok() && !g.harness_error, "{name}: {g:?}");
        assert_eq!(g.failure, Some(Failure::WallNet), "{name}: {g:?}");
    }
}

/// R3-N3. A submission with a directory named like a file the grader adds (its runtime,
/// `package.json`) made the grader panic writing that file (exit 101, a fault of the harness
/// the program chose). It is the program's failure, before any temp dir is made.
#[test]
fn a_directory_named_like_a_grader_file_is_the_programs_failure() {
    let _s = serial();
    for (lang, main, clash) in [
        (Lang::Python, ("main.py", "print(1)\n"), "pilot_rt.py/a.py"),
        (
            Lang::Rust,
            ("main.rs", "fn main() {}\n"),
            "pilot_rt.rs/a.rs",
        ),
        (
            Lang::Ts,
            ("main.ts", "console.log(1);\n"),
            "pilot_rt.ts/a.ts",
        ),
        (
            Lang::Ts,
            ("main.ts", "console.log(1);\n"),
            "package.json/a.ts",
        ),
    ] {
        let files = [
            (main.0.to_string(), main.1.to_string()),
            (clash.to_string(), "\n".to_string()),
        ];
        let g = grade_files("router", lang, &files, false);
        assert!(!g.compiled && !g.harness_error, "{clash}: {g:?}");
        assert_eq!(g.failure, Some(Failure::CompileError), "{clash}: {g:?}");
        assert!(
            g.error.as_deref().is_some_and(|e| e.contains(clash)),
            "{clash}: {g:?}"
        );
    }
}
