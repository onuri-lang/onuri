//! The limits of the active stage-2 tasks (ADR-0054 decision 4 item 4): every active text states
//! the shared limits paragraph with its task's native CPU limits, and each Onuri reference's step
//! count (its largest case and its whole grade) is pinned, so that a change of the interpreter's
//! cost model or of a reference shows up here before the limits it was measured under drift.
//!
//! The measurements behind the native limits (`S`, `C`, the memory peaks) and the naive variants
//! of `pilot/variants/` are recorded in `pilot/variants/README.md`. The ignored test
//! [`onuri_variants_under_the_pool`] grades the Onuri variants under the grade pool
//! (`cargo test --release -p onuri-interp --test stage2_limits -- --ignored --nocapture`,
//! `VARIANT=<task>/<variant>` for one of them).

use std::path::{Path, PathBuf};

use onuri_interp::bench::find;
use onuri_interp::front::Candidate;
use onuri_interp::host::TaskHost;
use onuri_interp::interp::{Machine, with_stack};
use onuri_interp::pilot::{Lang, cases, expected, load_submission, onuri_steps_per_case};
use onuri_interp::stage2;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

/// The Onuri step pool of one grade (ADR-0054 decision 1, `G`).
const GRADE_POOL: u64 = 1_600_000_000;

/// The shared limits paragraph of ADR-0054 decision 1, with a task's native per-case CPU limits
/// in whole seconds. The grader's parser (`bench::limits`, decision 4 item 2) reads this
/// paragraph; it must be the grader's own wording, word for word.
fn limits_paragraph(rust: u64, python: u64, ts: u64) -> String {
    format!(
        "**Limits per grade:** Onuri 1,600,000,000 interpreter steps for all the cases of a grade \
         together; Rust {rust} s, Python {python} s and TypeScript {ts} s of CPU time (user and \
         system) per case. A plain operation costs 1 step and `Map::get` 104 steps. Memory: \
         Onuri 33,554,432 interpreter slots; Rust, Python and TypeScript 2 GiB (TypeScript's \
         runtime start-up is not counted). Stack: Rust and Python run with an 8 MiB main-thread \
         stack that the program cannot raise (Python: about 15,000 frames after \
         `sys.setrecursionlimit`; its default limit is 1,000). TypeScript's recursion room is set \
         by Node.js itself, about 12,000 frames, and does not change. Threads get their runtime's \
         default stack (Python 8 MiB, Rust 2 MiB, a Node.js `Worker` 4 MiB) unless the program \
         sets a size, and each thread's full stack size counts toward the memory limit, used or \
         not. Onuri allows 65,536 nested calls. The cases of one grade share 2,700 s of wall-clock \
         time, and a grade cut there fails: operations that are slow per step (front inserts \
         into large vectors, large allocations) can reach it before the steps run out. A \
         program reads only its input and writes only its output; it starts no other process. \
         Threads are allowed. A program that breaks this rule is recorded; the sandbox, not a \
         review, enforces it."
    )
}

/// Each active task's native per-case CPU limits (ADR-0054 decision 2, amendment 6): the smallest
/// of 1, 2, 5, 10, 20, 50, 100, 200 and 500 s that is at least 3.44 times the largest recorded
/// `S + 1000 × (C − S)` of the task and language (`pilot/variants/README.md`): (task, Rust,
/// Python, TypeScript).
const NATIVE_LIMITS: [(&str, u64, u64, u64); 7] = [
    ("minidb", 2, 50, 200),
    ("linker", 5, 50, 500),
    ("regex", 2, 50, 500),
    ("billing", 2, 50, 200),
    ("router", 5, 100, 500),
    ("transport", 5, 50, 200),
    ("sched", 5, 50, 200),
];

/// Each active Onuri reference's steps (`pilot/reference/<task>/a`, every case): (task, the
/// largest case, the whole grade).
const REFERENCE_STEPS: [(&str, u64, u64); 7] = [
    ("minidb", 21_159, 531_346),
    ("linker", 220_184, 3_699_784),
    ("regex", 375_963, 1_885_533),
    ("billing", 34_718, 774_424),
    ("router", 37_323, 764_276),
    ("transport", 144_281, 1_739_104),
    ("sched", 126_952, 1_693_617),
];

/// The grader reads every active text (`bench::limits`, ADR-0054 decision 4 item 2): the
/// grade's pool and this table's native CPU limits; and this file's paragraph is the grader's
/// own, word for word (`bench::limits_paragraph`).
#[test]
fn the_grader_reads_every_active_text() {
    use onuri_interp::bench::{Limits, limits, limits_paragraph as grader_paragraph};
    use std::time::Duration;
    for (task, rust, python, ts) in NATIVE_LIMITS {
        assert_eq!(
            limits(find(task).unwrap()),
            Ok(Some(Limits {
                onuri_steps: GRADE_POOL,
                pool: true,
                rust: Duration::from_secs(rust),
                python: Duration::from_secs(python),
                ts: Duration::from_secs(ts),
            })),
            "{task}"
        );
        assert!(
            limits_paragraph(rust, python, ts)
                .split_whitespace()
                .eq(grader_paragraph(rust, python, ts).split_whitespace()),
            "{task}"
        );
    }
    assert_eq!(GRADE_POOL, onuri_interp::bench::GRADE_POOL);
}

#[test]
fn every_active_text_states_the_limits_paragraph() {
    let active: Vec<&str> = stage2::active().collect();
    assert_eq!(
        active,
        NATIVE_LIMITS.iter().map(|l| l.0).collect::<Vec<_>>(),
        "the active set changed: measure the new task's limits"
    );
    for (task, rust, python, ts) in NATIVE_LIMITS {
        let text = find(task).unwrap().text;
        let want = limits_paragraph(rust, python, ts);
        let at = text
            .find("**Limits per grade:**")
            .unwrap_or_else(|| panic!("{task}: the text states no limits paragraph"));
        let para = text[at..].split("\n\n").next().unwrap();
        assert!(
            para.split_whitespace().eq(want.split_whitespace()),
            "{task}: the limits paragraph is not the shared one:\n{para}\nwant:\n{want}"
        );
        assert_eq!(
            text.matches("**Limits per grade:**").count(),
            1,
            "{task}: one paragraph"
        );
        assert!(
            !text.contains("**Time limit per case:**"),
            "{task}: not both paragraphs"
        );
        for s in [rust, python, ts] {
            assert!((1..=600).contains(&s), "{task}: {s} s is outside 1..=600");
        }
    }
}

fn onuri_reference(task: &str) -> Vec<(String, String)> {
    let dir = root().join("pilot/reference").join(task).join("a");
    load_submission(&dir, Lang::Onuri(Candidate::A)).unwrap_or_else(|e| panic!("{e}"))
}

fn reference_steps(task: &str) -> Vec<u64> {
    onuri_steps_per_case(task, &onuri_reference(task))
        .into_iter()
        .map(|s| s.unwrap_or_else(|e| panic!("{task}: {e}")))
        .collect()
}

#[test]
fn active_onuri_reference_steps_are_pinned() {
    let active: Vec<&str> = stage2::active().collect();
    assert_eq!(
        active,
        REFERENCE_STEPS.iter().map(|l| l.0).collect::<Vec<_>>()
    );
    let mut got = Vec::new();
    for (task, _, _) in REFERENCE_STEPS {
        let steps = reference_steps(task);
        got.push((
            task,
            *steps.iter().max().unwrap(),
            steps.iter().sum::<u64>(),
        ));
    }
    assert_eq!(
        got, REFERENCE_STEPS,
        "an Onuri reference's step count changed: the limits of ADR-0054 were measured on the pinned counts"
    );
    for (task, max, total) in got {
        assert!(
            total < GRADE_POOL / 40,
            "{task}: a reference grade of {total} steps (largest case {max}) is not far below the pool"
        );
    }
}

/// What one Onuri grade under the pool gave.
struct PoolGrade {
    passed: usize,
    total: usize,
    /// Steps of each case run, up to the one where the pool ran out or the net cut the grade.
    steps: Vec<u64>,
    failure: Option<String>,
    wall: std::time::Duration,
}

/// Grade the Onuri package `files` on every case of `task` as ADR-0054 decision 1 grades it:
/// each case gets the steps the earlier ones left; a spent pool fails the grade there.
fn grade_under_pool(task: &str, files: &[(String, String)]) -> PoolGrade {
    let start = std::time::Instant::now();
    let m = onuri_interp::front::modules::compile_package(files, Candidate::A)
        .unwrap_or_else(|d| panic!("{task}: does not compile: {}", d.to_json()))
        .module;
    let t = find(task).unwrap();
    let cs = cases(task, true);
    let mut g = PoolGrade {
        passed: 0,
        total: cs.len(),
        steps: Vec::new(),
        failure: None,
        wall: Default::default(),
    };
    let mut left = GRADE_POOL;
    for (k, input) in cs.iter().enumerate() {
        // The steps the case used, and its outputs or why it failed.
        let (steps, r) = with_stack(|| {
            let mut vm = match Machine::new(&m, TaskHost::new(input.clone())) {
                Ok(vm) => vm,
                Err(d) => return (0, Err(d.to_json())),
            };
            vm.step_limit = Some(left);
            // The grade's wall-clock net (ADR-0054 decision 3), counted from the first case.
            vm.deadline = Some(start + std::time::Duration::from_secs(2_700));
            let run = vm.run_entry().map_err(|d| d.msg.clone());
            let steps = vm.steps().min(left);
            let r = run
                .and_then(|_| vm.host.finish())
                .map(|_| (vm.host.output.clone(), vm.host.trace.clone()));
            (steps, r)
        });
        g.steps.push(steps);
        left -= steps;
        match r {
            Ok((out, trace)) => {
                let want = expected(task, input);
                if out != want || t.trace.is_some_and(|f| f(input) != trace) {
                    g.failure.get_or_insert(format!("case {k}: wrong output"));
                } else {
                    g.passed += 1;
                }
            }
            Err(e) if e.starts_with("timed out") => {
                let why = if e.contains("wall-clock") {
                    "the 2,700 s net cut the grade (`wall_net`)"
                } else {
                    "the pool ran out"
                };
                g.failure = Some(format!("case {k}: {why}"));
                break;
            }
            Err(e) => {
                g.failure.get_or_insert(format!("case {k}: {e}"));
            }
        }
    }
    g.wall = start.elapsed();
    g
}

/// The active tasks, or with `STAGE2_TASKS=a,b` those tasks, candidates included (for a
/// candidate's variants and `measure.py --tasks`).
fn tasks_from_env() -> Vec<&'static str> {
    match std::env::var("STAGE2_TASKS") {
        Ok(l) => stage2::NAMES
            .into_iter()
            .filter(|n| l.split(',').any(|x| x == *n))
            .collect(),
        Err(_) => stage2::active().collect(),
    }
}

#[test]
#[ignore = "grades the Onuri variants of pilot/variants under the grade pool (minutes each, release)"]
fn onuri_variants_under_the_pool() {
    let only = std::env::var("VARIANT").ok();
    for task in tasks_from_env() {
        let base = root().join("pilot/variants").join(task);
        let Ok(rd) = std::fs::read_dir(&base) else {
            continue;
        };
        let mut vs: Vec<String> = rd
            .filter_map(|e| e.ok())
            .filter(|e| e.path().join("a").is_dir())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        vs.sort();
        let reference = reference_steps(task);
        for v in vs {
            let name = format!("{task}/{v}");
            if only.as_ref().is_some_and(|o| *o != name) {
                continue;
            }
            // A variant is the reference with its own files over it.
            let mut files = onuri_reference(task);
            for (f, src) in load_submission(&base.join(&v).join("a"), Lang::Onuri(Candidate::A))
                .unwrap_or_else(|e| panic!("{name}: {e}"))
            {
                match files.iter_mut().find(|(g, _)| *g == f) {
                    Some(slot) => slot.1 = src,
                    None => files.push((f, src)),
                }
            }
            let g = grade_under_pool(task, &files);
            // The largest ratio of a case's steps to the reference's steps on that case: over
            // 1,000 is a failure under ADR-0054 decision 3's third 4c computation.
            let ratio = g
                .steps
                .iter()
                .zip(&reference)
                .map(|(s, r)| *s as f64 / (*r).max(1) as f64)
                .fold(0.0, f64::max);
            let max = g.steps.iter().max().copied().unwrap_or(0);
            println!(
                "{{\"variant\": \"{name}\", \"passed\": {}, \"total\": {}, \"cases_run\": {}, \"steps_total\": {}, \"steps_max_case\": {max}, \"max_ratio_to_reference\": {ratio:.1}, \"wall_s\": {:.1}, \"failure\": {}}}",
                g.passed,
                g.total,
                g.steps.len(),
                g.steps.iter().sum::<u64>(),
                g.wall.as_secs_f64(),
                g.failure.map_or("null".into(), |f| format!("{f:?}")),
            );
        }
    }
}

#[test]
#[ignore = "prints every case of the active tasks as JSON lines, for pilot/variants/measure.py"]
fn print_active_cases() {
    let list = |v: &[u32]| v.iter().map(u32::to_string).collect::<Vec<_>>().join(",");
    for task in tasks_from_env() {
        let t = find(task).unwrap();
        for (k, input) in cases(task, true).iter().enumerate() {
            let trace = t.trace.map_or("null".to_string(), |f| {
                let items: Vec<String> = f(input)
                    .iter()
                    .map(|(kind, v)| format!("[\"{kind}\",{v}]"))
                    .collect();
                format!("[{}]", items.join(","))
            });
            println!(
                "CASE {{\"task\":\"{task}\",\"k\":{k},\"input\":[{}],\"want\":[{}],\"trace\":{trace}}}",
                list(input),
                list(&expected(task, input)),
            );
        }
    }
}
