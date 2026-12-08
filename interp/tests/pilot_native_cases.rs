//! #223, from the round-3 review of PR #216: a native case ends with every process it started
//! (R3-N2), `kill(0)` in a case reaches only the case's own processes (R3-N4), and a
//! submission cannot make the grader panic while it writes the program's files (R3-N3 and the
//! security review of #258). Its
//! own test binary: `isolate_native_runs_checked` and the grade's net are global to the process.

#![cfg(target_os = "linux")]

use std::time::{Duration, Instant};

use onuri_interp::front::Candidate;
use onuri_interp::pilot::{
    Failure, GRADE_NET, Lang, grade_files, isolate_native_runs_checked, load_submission,
    set_grade_net,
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

/// R3-N3, and the security review of #258 (B1, B2, N1). A layout the grader could not write
/// as it is made it panic (exit 101) or end with `harness_error`, a fault of the harness the
/// program chose: a directory named like a file the grader writes next to the program's files
/// (its runtime, `package.json`, the compile's stderr file, a case's `results`), a name that is
/// also the directory of another, and a name too long for the temp dir. Each is the program's
/// failure (not compiled), before any temp dir is made.
#[test]
fn a_layout_the_grader_cannot_write_is_the_programs_failure() {
    let _s = serial();
    let deep = format!("{}a.py", "d123456789/".repeat(100));
    for (lang, main, other) in [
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
        // B1: the compile or check step's stderr file.
        (
            Lang::Python,
            ("main.py", "print(1)\n"),
            ".pilot-compile-stderr/a.py",
        ),
        (
            Lang::Rust,
            ("main.rs", "fn main() {}\n"),
            ".pilot-compile-stderr/a.rs",
        ),
        (
            Lang::Ts,
            ("main.ts", "console.log(1);\n"),
            ".pilot-compile-stderr/a.ts",
        ),
        // A case's results file.
        (Lang::Python, ("main.py", "print(1)\n"), "results/a.py"),
        // A name that is also a directory (what two non-UTF-8 names can merge into).
        (Lang::Python, ("main.py", "print(1)\n"), "main.py/a.py"),
        (
            Lang::Onuri(Candidate::A),
            ("main.onu", ONURI_MAIN),
            "main.onu/a.onu",
        ),
        // N1: 1,104 bytes.
        (Lang::Python, ("main.py", "print(1)\n"), deep.as_str()),
    ] {
        let files = [
            (main.0.to_string(), main.1.to_string()),
            (other.to_string(), "\n".to_string()),
        ];
        let g = grade_files("router", lang, &files, false);
        let what = &other[..other.len().min(40)];
        assert!(!g.compiled && !g.harness_error, "{what}: {g:?}");
        assert_eq!(g.failure, Some(Failure::CompileError), "{what}: {g:?}");
    }
}

const ONURI_MAIN: &str = "extern fn output(v: u32);\n#[entry]\nfn main() {\n    output(1u32);\n}\n";

/// Security review of #258, B2: a file `a\xff.py` and a directory `a\xfe.py/` read as the same
/// name (`load_submission` reads a non-UTF-8 name with U+FFFD), which made the grader's write
/// fail before the program ran (`harness_error`). A name that is not UTF-8 is the program's
/// failure, through `pilot grade`'s own reading of the directory.
#[test]
fn a_name_that_is_not_utf8_is_the_programs_failure() {
    use std::os::unix::ffi::OsStrExt;
    let _s = serial();
    let root = std::env::temp_dir().join(format!("onuri-names-{}", std::process::id()));
    for (lang, main, ext) in [
        (Lang::Python, "print(1)\n", "py"),
        (Lang::Onuri(Candidate::A), ONURI_MAIN, "onu"),
    ] {
        let sub = root.join(ext);
        let name = |byte: u8, rest: &str| {
            let b = [b"a".as_slice(), &[byte], format!(".{ext}{rest}").as_bytes()].concat();
            sub.join(std::ffi::OsStr::from_bytes(&b))
        };
        std::fs::create_dir_all(name(0xfe, "")).unwrap();
        std::fs::write(sub.join(format!("main.{ext}")), main).unwrap();
        std::fs::write(name(0xff, ""), "\n").unwrap();
        std::fs::write(name(0xfe, &format!("/b.{ext}")), "\n").unwrap();
        let files = load_submission(&sub, lang).unwrap();
        let g = grade_files("router", lang, &files, false);
        assert!(!g.compiled && !g.harness_error, "{ext}: {g:?}");
        assert!(
            g.error.as_deref().is_some_and(|e| e.contains("UTF-8")),
            "{ext}: {g:?}"
        );
    }
    let _ = std::fs::remove_dir_all(&root);
}
