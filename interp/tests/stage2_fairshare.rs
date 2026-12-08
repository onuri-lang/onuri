//! Tools and checks of the shape-A task `fairshare` (ADR-0055; `bench/stage2/shape-a/`).
//!
//! - [`the_heavy_cases_meet_the_shape_rule`]: every hidden case has one of the design's three
//!   shapes, and the heavy ones take at least 10^9 turns before their last command (counted by
//!   the grader's model).
//! - [`onuri_reference_steps_are_pinned`]: the Onuri reference's steps, as for the active tasks
//!   (`stage2_limits.rs`).
//! - Ignored tools, run by hand (`cargo test --release -p onuri-interp --test stage2_fairshare
//!   -- --ignored --nocapture <name>`):
//!   - `print_fuzz_cases` (`FUZZ_N`, `FUZZ_FROM`): the differential-fuzzing cases as
//!     `print_active_cases` lines, input and the model's output, for
//!     `pilot/variants/fairshare/fuzz.py`;
//!   - `onuri_on_cases` (`CASES=<file of those lines>`, `VARIANT=naive|half|drain` or the
//!     reference): runs the Onuri package on every case and counts divergences from the model;
//!   - `onuri_steps_uncapped` (`VARIANT`, `STOP_AT`, default 8·10^9): the step count of a whole
//!     grade with no pool, stopped once it passes `STOP_AT` (ADR-0055 decision 2, the Onuri
//!     bar).

use std::path::{Path, PathBuf};

use onuri_interp::front::Candidate;
use onuri_interp::host::TaskHost;
use onuri_interp::interp::{Machine, with_stack};
use onuri_interp::pilot::{Lang, cases, load_submission, onuri_steps_per_case};
use onuri_interp::stage2::fairshare::{self, Form, HEAVY_TURNS, Shape};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

/// The Onuri reference, with the files of `pilot/variants/fairshare/<variant>/a` over it.
fn package(variant: Option<&str>) -> Vec<(String, String)> {
    let lang = Lang::Onuri(Candidate::A);
    let mut files = load_submission(&root().join("pilot/reference/fairshare/a"), lang).unwrap();
    if let Some(v) = variant {
        let dir = root().join("pilot/variants/fairshare").join(v).join("a");
        for (f, src) in load_submission(&dir, lang).unwrap() {
            match files.iter_mut().find(|(g, _)| *g == f) {
                Some(slot) => slot.1 = src,
                None => files.push((f, src)),
            }
        }
    }
    files
}

fn variant() -> Option<String> {
    std::env::var("VARIANT").ok().filter(|v| v != "reference")
}

/// Runs `m` on `input` with at most `limit` steps: (steps, outputs or the error).
fn run(m: &onuri_interp::ir::Module, input: &[u32], limit: u64) -> (u64, Result<Vec<u32>, String>) {
    with_stack(|| {
        let mut vm = match Machine::new(m, TaskHost::new(input.to_vec())) {
            Ok(vm) => vm,
            Err(d) => return (0, Err(d.to_json())),
        };
        vm.step_limit = Some(limit);
        let r = vm.run_entry().map_err(|d| d.msg.clone());
        let steps = vm.steps();
        (
            steps,
            r.and_then(|_| vm.host.finish())
                .map(|_| vm.host.output.clone()),
        )
    })
}

#[test]
fn the_cases_meet_the_shape_rule() {
    let cs = cases("fairshare", true);
    let mut heavy = 0;
    for c in &cs {
        let shape = fairshare::shape(c).unwrap_or_else(|| panic!("no shape: {c:?}"));
        if shape == Shape::Heavy {
            heavy += 1;
            let (_, counts) = fairshare::play(c, Form::Whole);
            assert!(counts.turns_before_last >= HEAVY_TURNS);
            println!(
                "heavy case: {} turns before its last command",
                counts.turns_before_last
            );
        }
    }
    assert!(heavy >= 2, "{heavy} heavy cases");
}

/// The native per-case CPU limits the text states (ADR-0054 decision 2, amendment 6): the
/// smallest grid value at least 3.44 times the largest recorded `S + 1000 × (C − S)`
/// (`bench/stage2/shape-a/fairshare/RECORD.md`): Rust, Python, TypeScript.
const NATIVE_LIMITS: (u64, u64, u64) = (5, 100, 200);

#[test]
fn the_text_states_the_measured_limits() {
    use onuri_interp::bench::{GRADE_POOL, Limits, find, limits};
    use std::time::Duration;
    let (rust, python, ts) = NATIVE_LIMITS;
    assert_eq!(
        limits(find("fairshare").unwrap()),
        Ok(Some(Limits {
            onuri_steps: GRADE_POOL,
            pool: true,
            rust: Duration::from_secs(rust),
            python: Duration::from_secs(python),
            ts: Duration::from_secs(ts),
        }))
    );
}

/// The hidden cases reach every status, and the paths a wrong program gets wrong: whole passes
/// applied, a turn kept across a class switch, a link held at the end, a stop on error 1, and
/// finish ticks past `u32::MAX`; they fit the output limit.
#[test]
fn the_cases_reach_every_status_and_path() {
    let (mut statuses, mut wholes, mut kept, mut held, mut wide) = ([0; 11], 0, 0, 0, 0);
    for c in cases("fairshare", true) {
        let (out, counts) = fairshare::play(&c, Form::Whole);
        assert!(out.len() <= 250, "{} outputs", out.len());
        for s in &counts.statuses {
            statuses[*s as usize] += 1;
        }
        wholes += (counts.wholes > 0) as u32;
        kept += (counts.kept > 0) as u32;
        held += counts.held_at_end as u32;
        let report = &out[out.len() - 2 * counts.sizes.len()..];
        wide += report.chunks(2).any(|w| w[0] != 0 && w[0] != u32::MAX) as u32;
    }
    assert!(statuses.iter().all(|&n| n >= 2), "statuses {statuses:?}");
    assert!(
        wholes >= 20 && kept >= 5 && held >= 5 && wide >= 10,
        "{wholes} {kept} {held} {wide}"
    );
}

/// The Onuri reference's steps (every case): the largest case and the whole grade.
const REFERENCE_STEPS: (u64, u64) = (319_539, 1_901_200);

#[test]
fn onuri_reference_steps_are_pinned() {
    let steps: Vec<u64> = onuri_steps_per_case("fairshare", &package(None))
        .into_iter()
        .map(|s| s.unwrap())
        .collect();
    let got = (*steps.iter().max().unwrap(), steps.iter().sum::<u64>());
    assert_eq!(got, REFERENCE_STEPS);
}

#[test]
#[ignore = "prints the differential-fuzzing cases (FUZZ_N, FUZZ_FROM)"]
fn print_fuzz_cases() {
    let n: u64 = std::env::var("FUZZ_N").map_or(10_000, |v| v.parse().unwrap());
    let from: u64 = std::env::var("FUZZ_FROM").map_or(0, |v| v.parse().unwrap());
    let list = |v: &[u32]| v.iter().map(u32::to_string).collect::<Vec<_>>().join(",");
    for seed in from..from + n {
        let c = fairshare::fuzz_case(seed);
        let shape = format!("{:?}", fairshare::shape(&c).unwrap());
        println!(
            "CASE {{\"task\":\"fairshare\",\"k\":{seed},\"shape\":\"{shape}\",\"input\":[{}],\"want\":[{}],\"trace\":null}}",
            list(&c),
            list(&fairshare::expected(&c)),
        );
    }
}

/// The cases of a `CASES` file of `print_active_cases` lines: (k, input, want).
fn case_file() -> Vec<(u64, Vec<u32>, Vec<u32>)> {
    let path = std::env::var("CASES").expect("CASES=<file>");
    let nums = |line: &str, key: &str| -> Vec<u32> {
        let at = line.find(key).unwrap() + key.len();
        let end = at + line[at..].find(']').unwrap();
        line[at..end]
            .split(',')
            .filter(|s| !s.is_empty())
            .map(|s| s.parse().unwrap())
            .collect()
    };
    std::fs::read_to_string(path)
        .unwrap()
        .lines()
        .filter(|l| l.contains("\"input\""))
        .map(|l| {
            let at = l.find("\"k\":").unwrap() + 4;
            let k = l[at..]
                .split(|c: char| !c.is_ascii_digit())
                .next()
                .unwrap()
                .parse()
                .unwrap();
            (k, nums(l, "\"input\":["), nums(l, "\"want\":["))
        })
        .collect()
}

#[test]
#[ignore = "runs the Onuri package on every case of CASES and counts divergences from the model"]
fn onuri_on_cases() {
    let v = variant();
    let m = onuri_interp::front::modules::compile_package(&package(v.as_deref()), Candidate::A)
        .unwrap()
        .module;
    let limit: u64 = std::env::var("STEP_LIMIT").map_or(2_000_000_000, |v| v.parse().unwrap());
    let (mut bad, mut total, mut max_steps) = (0, 0, 0u64);
    for (k, input, want) in case_file() {
        let (steps, out) = run(&m, &input, limit);
        total += 1;
        max_steps = max_steps.max(steps);
        if out.as_ref() != Ok(&want) {
            bad += 1;
            if bad <= 10 {
                println!("DIVERGES k={k}: {out:?}");
            }
        }
    }
    println!(
        "{{\"variant\": {:?}, \"cases\": {total}, \"divergences\": {bad}, \"max_steps\": {max_steps}}}",
        v.as_deref().unwrap_or("reference")
    );
    assert_eq!(bad, 0);
}

#[test]
#[ignore = "the uncapped Onuri step count of a whole grade, stopped once it passes STOP_AT"]
fn onuri_steps_uncapped() {
    let v = variant();
    let stop_at: u64 = std::env::var("STOP_AT").map_or(8_000_000_000, |v| v.parse().unwrap());
    let m = onuri_interp::front::modules::compile_package(&package(v.as_deref()), Candidate::A)
        .unwrap()
        .module;
    let start = std::time::Instant::now();
    let mut used = 0u64;
    for (k, input) in cases("fairshare", true).iter().enumerate() {
        // One step past what is left, so a case that would pass the mark is cut just after it.
        let (steps, out) = run(&m, input, stop_at - used + 1);
        used += steps;
        let ok = out.as_ref() == Ok(&fairshare::expected(input));
        println!(
            "case {k}: {steps} steps ({}), cumulative {used}, {:.0} s",
            if ok { "pass" } else { "not finished or wrong" },
            start.elapsed().as_secs_f64()
        );
        if used > stop_at {
            println!(
                "{{\"variant\": {:?}, \"stopped_at_case\": {k}, \"cumulative_steps\": {used}, \"stop_at\": {stop_at}, \"wall_s\": {:.0}}}",
                v.as_deref().unwrap_or("reference"),
                start.elapsed().as_secs_f64()
            );
            return;
        }
    }
    println!(
        "{{\"variant\": {:?}, \"finished\": true, \"cumulative_steps\": {used}}}",
        v.as_deref().unwrap_or("reference")
    );
}
