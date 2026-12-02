//! The interpreter's call-depth limit (spec/ir-v0.md section 7, "Stack"): unbounded
//! recursion ends in a `stack overflow` trap, not in a host stack overflow that aborts the
//! process (RFC-0007 section 11, ADR-0008 follow-up).

use onuri_interp::front::{Candidate, compile_with};
use onuri_interp::host::EmbeddedHost;
use onuri_interp::interp::{CALL_DEPTH_LIMIT, Machine, Outcome, with_stack};
use onuri_interp::ir::Module;
use onuri_interp::parse::parse;

/// `@down` recurses without a base case; `@main` calls it once.
const DOWN: &str = "onuri.ir 0
fn @down(%n: u32) -> u32 {
^entry:
    %one = const u32 1
    %m = add.wrap %n, %one
    %r = call @down(%m)
    ret %r
}
entry
fn @main() -> u32 {
^entry:
    %z = const u32 0
    %r = call @down(%z)
    ret %r
}
";

/// Runs `m`'s entry with the default limit on a large stack: (error kind, message, line,
/// deepest call depth).
fn run(m: &Module) -> (String, String, usize, u64) {
    with_stack(|| {
        let mut vm = Machine::new(m, EmbeddedHost::new(1)).unwrap();
        let d = vm.run_entry().expect_err("unbounded recursion must trap");
        (
            d.kind.to_string(),
            d.msg.clone(),
            d.line,
            vm.stats.max_call_depth,
        )
    })
}

#[test]
fn unbounded_recursion_traps_at_the_limit() {
    let m = parse(DOWN).unwrap();
    let (kind, msg, line, depth) = run(&m);
    assert_eq!((kind.as_str(), msg.as_str()), ("trap", "stack overflow"));
    // Reported at the call that would go past the limit.
    assert_eq!(line, 6);
    assert_eq!(depth, CALL_DEPTH_LIMIT);
}

#[test]
fn unbounded_destructor_recursion_traps() {
    // RFC-0007 section 11: every drop of an `R` makes and drops another `R`.
    let src = "#[drop(close)] resource struct R { id: u32 }\n\
               fn close(r: R) {\n    let n = R { id: r.id +% 1 };\n    let _ = n;\n}\n\
               #[entry]\n\
               fn main() {\n    let r = R { id: 0 };\n    let _ = r;\n}\n";
    let m = compile_with(src, Candidate::A).unwrap_or_else(|d| panic!("{}", d.to_json()));
    let (kind, msg, _, depth) = run(&m);
    assert_eq!((kind.as_str(), msg.as_str()), ("trap", "stack overflow"));
    assert_eq!(depth, CALL_DEPTH_LIMIT);
}

#[test]
fn the_limit_counts_active_frames_exactly() {
    // `@main` plus `@sum(n)` .. `@sum(0)`: n + 2 frames.
    let src = "onuri.ir 0
fn @sum(%n: u32) -> u32 {
^entry:
    %z = const u32 0
    %one = const u32 1
    %b = eq %n, %z
    cond_br %b, ^done, ^more
^done:
    ret %z
^more:
    %m = sub.wrap %n, %one
    %r = call @sum(%m)
    %s = add.wrap %r, %n
    ret %s
}
entry
fn @main() -> u32 {
^entry:
    %n = const u32 100
    %r = call @sum(%n)
    ret %r
}
";
    let m = parse(src).unwrap();
    let run_with = |limit| {
        let mut vm = Machine::new(&m, EmbeddedHost::new(1)).unwrap();
        vm.depth_limit = Some(limit);
        (vm.run_entry(), vm.stats.max_call_depth)
    };
    let (ok, depth) = run_with(102);
    assert_eq!(depth, 102);
    assert!(
        matches!(ok, Ok(Outcome::Returned(_))),
        "{:?}",
        ok.map_err(|d| d.to_json())
    );
    let (err, depth) = run_with(101);
    assert_eq!(depth, 101);
    let d = err.unwrap_err();
    assert_eq!((d.kind, d.msg.as_str()), ("trap", "stack overflow"));
}

#[test]
fn the_oir_binary_reports_the_trap() {
    let dir = std::env::temp_dir().join(format!("oir-depth-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("down.oir");
    std::fs::write(&file, DOWN).unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_oir"))
        .arg("run")
        .arg(&file)
        .output()
        .unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(stdout.contains("stack overflow"), "{stdout}");
    assert!(
        stdout.contains(&format!("\"max_call_depth\": {CALL_DEPTH_LIMIT}")),
        "{stdout}"
    );
}

/// Under an address-space limit too low for a `STACK_BYTES` thread, `oir run` still runs
/// (`with_stack` retries with smaller stacks) instead of panicking.
#[cfg(target_os = "linux")]
#[test]
fn the_oir_binary_runs_under_an_address_space_limit() {
    let dir = std::env::temp_dir().join(format!("oir-rlimit-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("ret.oir");
    std::fs::write(
        &file,
        "onuri.ir 0\nentry\nfn @main() -> u32 {\n^entry:\n    %r = const u32 7\n    ret %r\n}\n",
    )
    .unwrap();
    let out = std::process::Command::new("sh")
        .args(["-c", "ulimit -v 300000 && exec \"$0\" run \"$1\""])
        .arg(env!("CARGO_BIN_EXE_oir"))
        .arg(&file)
        .output()
        .unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert!(stdout.contains("Returned"), "{stdout}");
}
