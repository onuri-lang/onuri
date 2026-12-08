//! The contract grader mode (ADR-0056 decisions 1 and 6): a task may give a checker
//! (`bench::Contract`) instead of a byte-match `expected`. The example task here is a test
//! fixture, not a benchmark task: an "order" contract (print the indices of the input in an
//! order that sorts its values; ties in any order), which more than one correct program
//! meets with different outputs.
//!
//! The grade's settings (the net, the check limit, the fault switch) are global: the tests
//! here run one at a time.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use onuri_interp::bench::{Contract, Task, Violation, check_text, register};
use onuri_interp::front::Candidate;
use onuri_interp::pilot::{
    Checked, Grade, SAVED_MAGIC, Subset, check_output, grade, grade_files, grade_files_subset,
    regrade_outputs, set_check_limit, set_grade_net,
};

static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn serial() -> std::sync::MutexGuard<'static, ()> {
    let g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    for t in [&ORDER, &FAULTY, &SLOW] {
        register(t);
    }
    g
}

/// The example checker lives with the checkers, in `bench-check` (built with overflow checks,
/// under the arithmetic lints: ADR-0056 decision 6 rule 4).
use bench_check::example as order;

const ORDER_TEXT: &str = "# Task: order (a test fixture)\n\n\
Print the indices `0..n` of the input's `n` values, each once, in an order in which the values \
never decrease. Ties may come in any order. The output has at most `n` words.\n\n\
Properties: `count` (n words), `range` (each below n), `distinct`, `order`.\n\n\
| Input | Output |\n|---|---|\n| 3 1 2 | 1 2 0 |\n| 5 5 1 | 2 0 1 |\n";

fn order_cases(hidden: bool) -> Vec<Vec<u32>> {
    onuri_interp::bench::build(
        "contract-order",
        hidden,
        [vec![3, 1, 2], vec![5, 5, 1]],
        || vec![vec![], vec![7], vec![4, 4, 4, 4], (0..20).rev().collect()],
        |rng| (0..1 + rng.next(12)).map(|_| rng.next(4)).collect(),
    )
}

/// The example rows: a stable order.
fn order_example(input: &[u32]) -> Vec<u32> {
    let mut p: Vec<u32> = (0..input.len() as u32).collect();
    p.sort_by_key(|&i| input[i as usize]);
    p
}

static ORDER_CONTRACT: Contract = Contract {
    version: "order-1",
    max_output: order::max_output,
    check: order::check,
    overflow_probe: bench_check::overflow_probe,
};

static ORDER: Task = Task {
    name: "contract-order",
    text: ORDER_TEXT,
    cases: order_cases,
    expected: order_example,
    trace: None,
    no_heap: false,
    contract: Some(&ORDER_CONTRACT),
};

/// Until fixed, the faulty checker panics on any output that starts with index 0 of an input
/// of 3 or more values: visible case 1 (`5 5 1`) is spared, so are inputs shorter than 3.
static FIXED: AtomicBool = AtomicBool::new(false);

fn faulty_check(input: &[u32], output: &[u32]) -> Result<(), Violation> {
    if !FIXED.load(Ordering::SeqCst) && input.len() >= 3 && output.first() == Some(&0) {
        panic!("the faulty checker's bug");
    }
    order::check(input, output)
}

static FAULTY_CONTRACT: Contract = Contract {
    version: "faulty-1",
    max_output: order::max_output,
    check: faulty_check,
    overflow_probe: bench_check::overflow_probe,
};

static FAULTY: Task = Task {
    name: "contract-faulty",
    text: ORDER_TEXT,
    contract: Some(&FAULTY_CONTRACT),
    ..ORDER_LIKE
};

/// Checks of the slow checker started.
static SLOW_STARTED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// A checker that takes 150 ms per case (the net and limit tests).
fn slow_check(input: &[u32], output: &[u32]) -> Result<(), Violation> {
    SLOW_STARTED.fetch_add(1, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(150));
    order::check(input, output)
}

static SLOW_CONTRACT: Contract = Contract {
    version: "slow-1",
    max_output: order::max_output,
    check: slow_check,
    overflow_probe: bench_check::overflow_probe,
};

static SLOW: Task = Task {
    name: "contract-slow",
    text: ORDER_TEXT,
    contract: Some(&SLOW_CONTRACT),
    ..ORDER_LIKE
};

const ORDER_LIKE: Task = Task {
    name: "",
    text: ORDER_TEXT,
    cases: order_cases,
    expected: order_example,
    trace: None,
    no_heap: false,
    contract: None,
};

/// An order program in Onuri: picks, for each position, the least `(value, key)` after the
/// last one picked, where `key` is the index (`stable`) or the index counted from the end (ties
/// reversed). `extra` words are printed after.
fn program(stable: bool, extra: u32) -> String {
    let (key, out) = if stable {
        ("i", "bi")
    } else {
        ("n - 1 - i", "n - 1 - bi")
    };
    format!(
        "extern fn input_len() -> u32;\nextern fn input(i: u32) -> u32;\nextern fn output(v: u32);\n\n\
#[entry]\nfn main() {{\n    let n = input_len();\n    var have = 0u32;\n    var pv = 0u32;\n    var pk = 0u32;\n    var k = 0u32;\n\
    while k < n {{\n        var found = 0u32;\n        var bv = 0u32;\n        var bi = 0u32;\n        var i = 0u32;\n\
        while i < n {{\n            let v = input(i);\n            let key = {key};\n            var after = 1u32;\n\
            if have == 1 {{\n                if v < pv {{ after = 0; }}\n                if v == pv {{ if key <= pk {{ after = 0; }} }}\n            }}\n\
            if after == 1 {{\n                var better = 0u32;\n                if found == 0 {{ better = 1; }}\n\
                if found == 1 {{\n                    if v < bv {{ better = 1; }}\n                    if v == bv {{ if key < bi {{ better = 1; }} }}\n                }}\n\
                if better == 1 {{ found = 1; bv = v; bi = key; }}\n            }}\n            i = i + 1;\n        }}\n\
        output({out});\n        have = 1;\n        pv = bv;\n        pk = bi;\n        k = k + 1;\n    }}\n\
    var e = 0u32;\n    while e < {extra} {{ output(0); e = e + 1; }}\n}}\n",
    )
}

/// Prints the indices in input order: right only when the input does not decrease.
const IDENTITY: &str = "extern fn input_len() -> u32;\nextern fn output(v: u32);\n\n#[entry]\nfn main() {\n    var i = 0u32;\n    while i < input_len() { output(i); i = i + 1; }\n}\n";

fn outputs(g: &Grade) -> &str {
    g.outputs
        .as_deref()
        .expect("a contract grade saves its outputs")
}

#[test]
fn the_example_task_text_is_checked_against_its_checker() {
    let _s = serial();
    check_text(&ORDER).unwrap();
    // A contract task checks outputs only.
    let heap = Task {
        no_heap: true,
        ..ORDER_LIKE
    };
    let heap = Task {
        contract: Some(&ORDER_CONTRACT),
        ..heap
    };
    assert!(check_text(&heap).unwrap_err().contains("cannot also check"));
    // An example row the checker rejects is refused.
    let bad = Task {
        text: "| 3 1 2 | 0 1 2 |\n| 5 5 1 | 2 0 1 |\n",
        expected: |i| (0..i.len() as u32).collect(),
        contract: Some(&ORDER_CONTRACT),
        ..ORDER_LIKE
    };
    assert!(check_text(&bad).unwrap_err().contains("rejects"));
}

#[test]
fn two_correct_programs_with_different_outputs_both_pass() {
    let _s = serial();
    let a = grade("contract-order", Candidate::A, &program(true, 0), true);
    let b = grade("contract-order", Candidate::A, &program(false, 0), true);
    assert!(a.ok(), "{a:?}");
    assert!(b.ok(), "{b:?}");
    assert_eq!(a.total, order_cases(true).len());
    assert_eq!(a.checker, Some("order-1"));
    // The outputs differ on the ties, which byte-match grading would have failed.
    assert_ne!(outputs(&a), outputs(&b));
    assert!(outputs(&b).contains("ok 4 3 2 1 0"), "{}", outputs(&b));
}

#[test]
fn a_violated_property_is_shown_for_visible_cases_only() {
    let _s = serial();
    // Visible case 0 (`3 1 2`) breaks `order`: the agent sees the property and the output.
    let g = grade("contract-order", Candidate::A, IDENTITY, false);
    assert!(!g.ok());
    let e = g.error.clone().unwrap();
    assert_eq!(
        e,
        "case 0: output [0, 1, 2] breaks the contract: order: the value at position 0 is larger than the next"
    );
    assert_eq!(g.failure, Some(onuri_interp::pilot::Failure::WrongOutput));
    // A program right on the visible cases and wrong on a hidden one: nothing of the hidden
    // case reaches the agent's line, as for byte-match tasks.
    let src = program(true, 0).replacen(
        "while k < n {",
        "if n > 3 { var j = 0u32; while j < n { output(j); j = j + 1; } k = n; }\n    while k < n {",
        1,
    );
    let g = grade("contract-order", Candidate::A, &src, true);
    assert!(!g.ok());
    assert_eq!(
        g.error.as_deref(),
        Some("a hidden test case failed (wrong result)")
    );
    assert!(g.detail.unwrap().contains("breaks the contract: order"));
}

#[test]
fn an_output_past_the_contracts_maximum_is_rejected_before_the_check() {
    let _s = serial();
    let g = grade("contract-order", Candidate::A, &program(true, 3), false);
    assert_eq!(
        g.error.as_deref(),
        Some(
            "case 0: output of 6 words breaks the contract: length: longer than the 3 words it allows for this input"
        )
    );
    // The checker never sees it: one that would panic on it gives `TooLong`, not a fault.
    static PANICS: Contract = Contract {
        version: "p",
        max_output: |n| n,
        check: |_, _| panic!("called"),
        overflow_probe: bench_check::overflow_probe,
    };
    let (v, max) = check_output(&PANICS, &[1, 2], &[0, 1, 2]);
    assert_eq!(v, Checked::TooLong { len: 3, max: 2 });
    assert_eq!(max, Some(2));
    // Saved up to one word past the maximum, with the full length.
    let big = program(true, 5000);
    let g = grade("contract-order", Candidate::A, &big, false);
    assert!(outputs(&g).contains("case 0 "), "{}", outputs(&g));
    let line = outputs(&g)
        .lines()
        .find(|l| l.starts_with("case 0 "))
        .unwrap();
    let words: Vec<&str> = line.split(' ').collect();
    assert_eq!(words[4], "5003");
    assert_eq!(words.len(), 5 + 4);
    // And a regrade of it says the same.
    let (r, hidden) = regrade_outputs("contract-order", outputs(&g), "order-1").unwrap();
    assert!(!hidden);
    assert_eq!(r.error, g.error);
}

#[test]
fn a_checker_panic_fails_only_its_case_and_holds_the_grade() {
    let _s = serial();
    FIXED.store(false, Ordering::SeqCst);
    let g = grade("contract-faulty", Candidate::A, &program(true, 0), true);
    // The grade went on past the faults: every case ran, the others were checked.
    assert_eq!(g.total, order_cases(true).len());
    assert!(!g.held.is_empty() && g.held.len() < g.total, "{g:?}");
    assert_eq!(g.passed + g.held.len(), g.total);
    assert!(!g.ok() && g.is_held());
    // Not the program's failure: no failure kind.
    assert_eq!(g.failure, None);
    assert!(!g.harness_error && !g.over_time);
    // Visible case 0 (`3 1 2` → `1 2 0`) is spared; the first held one is hidden: its line
    // says nothing of its data.
    assert!(g.held[0] >= 2);
    assert_eq!(
        g.error.as_deref(),
        Some(
            "a hidden test case could not be checked (a fault of the harness, not a result of the program): the grade is held for a regrade"
        )
    );
    assert!(
        g.detail
            .as_deref()
            .unwrap()
            .starts_with("checker fault: case ")
    );
    assert!(
        g.detail
            .as_deref()
            .unwrap()
            .contains("the faulty checker's bug")
    );

    // The regrade under the fixed checker checks the saved outputs, without the program.
    let saved = outputs(&g).to_string();
    assert!(saved.starts_with(SAVED_MAGIC));
    FIXED.store(true, Ordering::SeqCst);
    let (r, hidden) = regrade_outputs("contract-faulty", &saved, "faulty-1").unwrap();
    assert!(hidden);
    assert!(r.ok(), "{r:?}");
    assert_eq!(r.checker, Some("faulty-1"));
    // Only the grader's own version can regrade.
    let e = regrade_outputs("contract-faulty", &saved, "faulty-2").unwrap_err();
    assert!(
        e.contains("checker version `faulty-1`, not `faulty-2`"),
        "{e}"
    );
    FIXED.store(false, Ordering::SeqCst);
}

#[test]
fn a_visible_case_fault_names_the_fault_and_program_failures_come_first() {
    let _s = serial();
    FIXED.store(false, Ordering::SeqCst);
    // `3 1 2` with the identity starts with index 0: the checker panics on visible case 0.
    let g = grade("contract-faulty", Candidate::A, IDENTITY, false);
    assert_eq!(g.held, vec![0, 1]);
    assert!(g.error.as_deref().unwrap().starts_with(
        "case 0: the grader's checker failed on this case (the checker panicked: the faulty checker's bug)"
    ));
    // Visible case 1 (`5 5 1` → `0 1 2`) also starts with 0: held too. A program failure
    // elsewhere comes first on the agent's line.
    let src = "extern fn input_len() -> u32;\nextern fn input(i: u32) -> u32;\nextern fn output(v: u32);\n\n#[entry]\nfn main() {\n    if input(0) == 3 { output(0); output(1); output(2); } else { output(1); output(1); output(1); }\n}\n";
    let g = grade("contract-faulty", Candidate::A, src, false);
    assert_eq!(g.held, vec![0]);
    assert_eq!(
        g.error.as_deref(),
        Some("case 1: output [1, 1, 1] breaks the contract: distinct: index 1 again at position 1")
    );
    assert!(g.is_held() && !g.ok());
}

#[test]
fn a_check_over_its_limit_is_a_fault_of_its_case() {
    let _s = serial();
    set_check_limit(Duration::from_millis(50));
    let g = grade("contract-slow", Candidate::A, &program(true, 0), false);
    set_check_limit(Duration::from_secs(1));
    assert_eq!(g.held, vec![0, 1]);
    assert!(
        g.detail
            .unwrap()
            .contains("the check took more than 0.05 s")
    );
    // Under the real limit the same outputs pass (once the two left running have ended).
    std::thread::sleep(Duration::from_millis(300));
    let (r, _) = regrade_outputs("contract-slow", g.outputs.as_deref().unwrap(), "slow-1").unwrap();
    assert!(r.ok(), "{r:?}");
}

#[test]
fn checks_left_running_past_their_limit_stop_new_ones() {
    let _s = serial();
    set_check_limit(Duration::from_millis(10));
    SLOW_STARTED.store(0, Ordering::SeqCst);
    let g = grade("contract-slow", Candidate::A, &program(true, 0), true);
    set_check_limit(Duration::from_secs(1));
    // Every case is held: two time out and stay running, and while they do no check starts.
    assert_eq!(g.held.len(), 14);
    let started = SLOW_STARTED.load(Ordering::SeqCst);
    assert!(started < 14, "{started}");
    assert!(g.outputs.unwrap().contains("case 13 "));
    std::thread::sleep(Duration::from_millis(300));
}

#[test]
fn checker_time_counts_toward_the_deadline_but_not_the_net() {
    let _s = serial();
    // 14 cases at 150 ms of checking each: 2.1 s, against a net of 0.6 s. The program's own
    // time is far below the net, so no case is cut.
    set_grade_net(Duration::from_millis(600));
    let g = grade("contract-slow", Candidate::A, &program(true, 0), true);
    set_grade_net(onuri_interp::pilot::GRADE_NET);
    assert!(g.ok(), "{g:?}");
    assert!(!g.wall_net);
    assert_eq!(g.total, 14);
    // The deadline does count it: past it, the grade is over time (a limit of the grader).
    onuri_interp::pilot::set_grade_deadline(Duration::from_millis(600));
    let g = grade("contract-slow", Candidate::A, &program(true, 0), true);
    onuri_interp::pilot::set_grade_deadline(onuri_interp::pilot::GRADE_DEADLINE);
    assert!(g.over_time, "{g:?}");
}

#[test]
fn saved_outputs_are_refused_when_they_do_not_match() {
    let _s = serial();
    let g = grade("contract-order", Candidate::A, &program(true, 0), true);
    let saved = outputs(&g).to_string();
    // The same grade again from its saved outputs.
    let (r, _) = regrade_outputs("contract-order", &saved, "order-1").unwrap();
    assert_eq!((r.passed, r.total, r.ok()), (g.passed, g.total, true));
    // Another task, a grade cut short, another case's input, a case twice, a stray word.
    assert!(regrade_outputs("contract-faulty", &saved, "faulty-1").is_err());
    assert!(
        regrade_outputs("varint", &saved, "x")
            .unwrap_err()
            .contains("not a contract")
    );
    let cut = saved.replace("end\n", "");
    assert!(
        regrade_outputs("contract-order", &cut, "order-1")
            .unwrap_err()
            .contains("end before")
    );
    let line1 = saved.lines().find(|l| l.starts_with("case 1 ")).unwrap();
    let wrong = saved.replace(line1, &line1.replacen("case 1 ", "case 2 ", 1));
    assert!(regrade_outputs("contract-order", &wrong, "order-1").is_err());
    let twice = saved.replace("end\n", &format!("{line1}\nend\n"));
    assert!(
        regrade_outputs("contract-order", &twice, "order-1")
            .unwrap_err()
            .contains("twice")
    );
    let stray = saved.replace(line1, &format!("{line1} x"));
    assert!(regrade_outputs("contract-order", &stray, "order-1").is_err());
}

#[test]
fn a_regrade_needs_every_case() {
    let _s = serial();
    // Review of #267, V2: a file with no case, or with the failing cases dropped, never
    // regrades to a pass.
    let empty = format!("{SAVED_MAGIC}\ntask contract-order\nchecker x\ncases hidden 14\nend\n");
    let e = regrade_outputs("contract-order", &empty, "order-1").unwrap_err();
    assert!(e.contains("lack case 0"), "{e}");
    let g = grade("contract-order", Candidate::A, IDENTITY, true);
    assert!(!g.ok() && g.passed > 0);
    let saved = outputs(&g).to_string();
    let (r, _) = regrade_outputs("contract-order", &saved, "order-1").unwrap();
    assert_eq!((r.passed, r.total), (g.passed, g.total));
    let pruned: String = saved
        .lines()
        .filter(|l| {
            let Some(rest) = l.strip_prefix("case ") else {
                return true;
            };
            let k: usize = rest.split(' ').next().unwrap().parse().unwrap();
            let words: Vec<u32> = l.split(' ').skip(5).map(|w| w.parse().unwrap()).collect();
            let input = &order_cases(true)[k];
            order::check(input, &words).is_ok()
        })
        .map(|l| format!("{l}\n"))
        .collect();
    assert!(pruned.lines().count() < saved.lines().count());
    let e = regrade_outputs("contract-order", &pruned, "order-1").unwrap_err();
    assert!(e.contains("lack case"), "{e}");
}

#[test]
fn a_checker_crate_without_overflow_checks_is_never_trusted() {
    let _s = serial();
    // ADR-0056 decision 6 rule 4: a probe that wraps (as a crate without overflow checks
    // would) makes every check a fault, and the grade held: never a pass.
    static WRAPS: Contract = Contract {
        version: "w",
        max_output: |n| n,
        check: |_, _| Ok(()),
        overflow_probe: |x| x.wrapping_add(1),
    };
    let (v, _) = check_output(&WRAPS, &[1], &[0]);
    assert_eq!(
        v,
        Checked::Fault("not checked: the checker's crate was built without overflow checks".into())
    );
    let (v, _) = check_output(&ORDER_CONTRACT, &[1], &[0]);
    assert_eq!(v, Checked::Accepted);
}

/// Review of #267, V1: a native program that fails every case with a huge stderr line cannot
/// make the saved outputs (or the grade's lines) large.
#[test]
fn a_huge_stderr_on_every_failed_case_stays_small_in_the_record() {
    let _s = serial();
    let ok = std::process::Command::new("rustc")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success());
    if !ok {
        eprintln!("note: `rustc` not found; skipping");
        return;
    }
    let src = "fn main() {\n    use std::io::Write;\n    let _n = host::input_len();\n    let _ = std::io::stderr().write_all(&vec![b'A'; 8 << 20]);\n    std::process::exit(1);\n}\n";
    let g = grade_files(
        "contract-order",
        onuri_interp::pilot::Lang::Rust,
        &[("main.rs".into(), src.into())],
        true,
    );
    assert!(!g.ok() && g.compiled, "{:?}", g.error);
    assert_eq!((g.passed, g.total), (0, 14));
    let saved = outputs(&g);
    // 14 cases of at most 1 KiB of text each (2 KiB in hex), and a few header lines.
    assert!(saved.len() < 14 * 2200 + 200, "{}", saved.len());
    // Each failed case keeps its kind; a regrade keeps every case failed.
    assert_eq!(saved.matches(" err crashed ").count(), 14, "{saved}");
    let (r, _) = regrade_outputs("contract-order", saved, "order-1").unwrap();
    assert_eq!((r.passed, r.total, r.failure), (0, 14, g.failure));
    // The grader read only the tail of each stderr: the case's error is at most 1 MiB.
    assert!(g.detail.as_deref().unwrap().len() <= (1 << 20) + 100);
}

#[test]
fn a_failed_run_is_saved_and_stays_failed_on_regrade() {
    let _s = serial();
    // A trap on the input `7` (an index past the input), a runtime error.
    let src = program(true, 0).replace(
        "let n = input_len();",
        "let n = input_len();\n    if n == 1 { output(input(5)); }",
    );
    let g = grade("contract-order", Candidate::A, &src, true);
    assert!(!g.ok());
    assert!(outputs(&g).contains(" err "), "{}", outputs(&g));
    let (r, _) = regrade_outputs("contract-order", outputs(&g), "order-1").unwrap();
    assert_eq!(
        (r.passed, r.total, r.failure),
        (g.passed, g.total, g.failure)
    );
    assert_eq!(r.detail, g.detail);
}

#[test]
fn the_report_lines_of_a_contract_grade() {
    let _s = serial();
    FIXED.store(false, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("onuri-contract-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("main.onu");
    std::fs::write(&file, program(true, 0)).unwrap();
    let lang = onuri_interp::pilot::Lang::Onuri(Candidate::A);
    let r = onuri_interp::pilot::grade_outcome("contract-faulty", lang, &file, false).unwrap();
    assert!(r.held && !r.ok);
    assert!(r.out.ends_with(", \"held\": true}"), "{}", r.out);
    assert!(r.detail.contains("\"checker_version\": \"faulty-1\""));
    assert!(r.detail.contains("\"held_cases\": ["));
    assert!(
        r.detail
            .contains("\"outputs\": \"onuri-outputs 1\\ntask contract-faulty\\n")
    );
    // The agent's line holds no saved output.
    assert!(!r.out.contains("outputs"));
    // The regrade's lines, from a file of the saved outputs.
    let saved = dir.join("outputs");
    let g = grade_files(
        "contract-faulty",
        lang,
        &[("main.onu".into(), program(true, 0))],
        true,
    );
    std::fs::write(&saved, g.outputs.unwrap()).unwrap();
    FIXED.store(true, Ordering::SeqCst);
    let rr = onuri_interp::pilot::regrade_outcome("contract-faulty", &saved, "faulty-1").unwrap();
    FIXED.store(false, Ordering::SeqCst);
    assert!(rr.ok && !rr.held);
    assert_eq!(
        rr.out,
        "{\"compiled\": true, \"ok\": true, \"error\": null}"
    );
    assert!(rr.detail.contains("\"regraded\": true"));
    assert!(!rr.detail.contains("\"outputs\""));
    // A byte-match task's lines have none of these keys.
    std::fs::write(
        &file,
        "extern fn output(v: u32);\n#[entry]\nfn main() { output(1); }\n",
    )
    .unwrap();
    let b = onuri_interp::pilot::grade_outcome("varint", lang, &file, false).unwrap();
    for key in ["held", "checker_version", "outputs", "regraded"] {
        assert!(!b.out.contains(key) && !b.detail.contains(key), "{key}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_subset_grade_keeps_the_case_order_of_a_contract_task() {
    let _s = serial();
    let g = grade_files_subset(
        "contract-order",
        onuri_interp::pilot::Lang::Onuri(Candidate::A),
        &[("main.onu".into(), IDENTITY.into())],
        Subset {
            skip: std::rc::Rc::new(|_| false),
            stop_after: Some(1),
        },
    );
    // The first case in order fails (`3 1 2`), and the grade stops there.
    assert_eq!((g.passed, g.total), (0, 1));
}
