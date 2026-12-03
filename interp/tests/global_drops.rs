//! RFC-0013 pass-5 review: the programs of `data/global_drops/`. A destructor that changes the
//! `global var` holding the storage it is dropped from (`G[0].clear()` whose `close` runs
//! `G.pop()`) dropped one element twice (`global_reentrant_drop`), and a whole global
//! collection bound by value (`let w = G;`) left two owners of its resources or read
//! uninitialized memory (`global_whole_value` on main before #109; now B1's
//! `move_out_of_global`). The `ok` programs must still run, each
//! destructor once.

use onuri_interp::front::{Candidate, compile_with};
use onuri_interp::host::TaskHost;
use onuri_interp::interp::Machine;

enum Run {
    /// Accepted, and `main` returns this.
    Ok(u64),
    /// Rejected under this rule, with a message that contains this.
    Err(&'static str, &'static str),
}

fn dir() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/global_drops")
}

const REENTRANT: &str = "global_reentrant_drop";
/// B1 (RFC-0012 §4.7, #109): a whole global is never moved or copied out as a value.
const WHOLE: &str = "move_out_of_global";

#[test]
fn global_drop_programs_are_rejected_or_run_safely() {
    let cases: &[(&str, Run)] = &[
        // `G.clear()` itself: `truncate` moves each element out before its destructor runs.
        ("ok01", Run::Ok(211)),
        // `pop` moves the element out; it is dropped after the call returns.
        ("ok02", Run::Ok(211)),
        // A destructor that does not change the global holding the storage.
        ("ok03", Run::Ok(5)),
        ("ok04", Run::Ok(7)),
        ("ok05", Run::Ok(211)),
        // `truncate`, a destructor that changes `G` through a call, a computed index, a
        // resource nested in a plain holder struct.
        (
            "p01",
            Run::Err(REENTRANT, "`truncate` drops elements stored inside"),
        ),
        (
            "p02",
            Run::Err(
                REENTRANT,
                "`clear` drops elements stored inside the `global var` `GE`",
            ),
        ),
        (
            "p03",
            Run::Err(REENTRANT, "`clear` drops elements stored inside"),
        ),
        (
            "p04",
            Run::Err(
                REENTRANT,
                "`clear` drops elements stored inside the `global var` `GW`",
            ),
        ),
        // A whole global collection as the value of a branch, block, `let _` or `unsafe` block.
        ("p05", Run::Err(WHOLE, "cannot move `H` out of a global")),
        ("p06", Run::Err(WHOLE, "cannot move `G` out of a global")),
        ("p07", Run::Err(WHOLE, "cannot move `G` out of a global")),
        ("p08", Run::Err(WHOLE, "cannot move `G` out of a global")),
        // The reviewer's programs: q5 returned 312 (three destructor calls for two `Conn`s) on
        // the interpreter and on x64 (q5o); z1–z10 bound `G` by `let`/`var`.
        (
            "q5",
            Run::Err(REENTRANT, "`clear` drops elements stored inside"),
        ),
        (
            "q5o",
            Run::Err(REENTRANT, "`clear` drops elements stored inside"),
        ),
        ("z1", Run::Err(WHOLE, "cannot move `G` out of a global")),
        ("z10", Run::Err(WHOLE, "cannot move `H` out of a global")),
        ("z2", Run::Err(WHOLE, "cannot move `G` out of a global")),
        ("z3", Run::Err(WHOLE, "cannot move `G` out of a global")),
        ("z4", Run::Err(WHOLE, "cannot move `G` out of a global")),
        ("z5", Run::Err("", "cannot assign a resource to `w`")),
        ("z6", Run::Err(WHOLE, "cannot move `G` out of a global")),
        ("z7", Run::Err(WHOLE, "cannot move `G` out of a global")),
        ("z8", Run::Err(WHOLE, "cannot move `G` out of a global")),
        ("z9", Run::Err(WHOLE, "cannot move `G` out of a global")),
    ];
    let mut names: Vec<String> = std::fs::read_dir(dir())
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "onu"))
        .map(|p| p.file_stem().unwrap().to_string_lossy().to_string())
        .collect();
    names.sort();
    let listed: Vec<String> = cases.iter().map(|(n, _)| n.to_string()).collect();
    assert_eq!(names, listed, "every program has a verdict");
    for (name, want) in cases {
        let src = std::fs::read_to_string(dir().join(format!("{name}.onu"))).unwrap();
        let (m, v) = match (compile_with(&src, Candidate::A), want) {
            (Err(d), Run::Err(rule, w)) => {
                let j = d.to_json();
                assert!(d.msg.contains(w), "{name}: {j}");
                assert!(
                    rule.is_empty() || j.contains(&format!("\"rule\": \"{rule}\"")),
                    "{name}: {j}"
                );
                continue;
            }
            (Err(d), Run::Ok(_)) => panic!("{name} is rejected: {}", d.to_json()),
            (Ok(_), Run::Err(_, w)) => panic!("{name} is accepted, want `{w}`"),
            (Ok(m), Run::Ok(v)) => (m, *v),
        };
        let r = std::thread::scope(|s| {
            std::thread::Builder::new()
                .stack_size(onuri_interp::interp::STACK_BYTES)
                .spawn_scoped(s, || {
                    let mut vm = Machine::new(&m, TaskHost::new(vec![])).unwrap();
                    vm.run_entry().map(|o| format!("{o:?}"))
                })
                .unwrap()
                .join()
                .unwrap()
        });
        let out = r.unwrap_or_else(|d| panic!("{name}: {}", d.to_json()));
        assert!(out.contains(&format!("v: {v},")), "{name}: {out}");
    }
}
