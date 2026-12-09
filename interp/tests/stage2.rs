//! Stage-2 benchmark tasks (ADR-0010 decision 5): every reference is a package that passes every
//! case in every language, the texts match the graders, the cases stay within the texts' limits, at
//! least 3 plausible mistakes fail in each reference (each on at least 2 cases), the Onuri and Rust
//! references are at least 600 lines long (500 for shape A, ADR-0055 amendment 1) and every
//! reference has at least 4 files (6 for the harder set of ADR-0020). Also the grader's visible-only mode, used in fix rounds.
//!
//! CI cost (ADR-0020): the references and mutations of each task are one test (`per_task!`), so
//! tasks run in parallel; a mutation stops after its 2nd failing case, cheap cases first; heavy
//! cases (`stage2::heavy`) run only in the ignored `heavy_cases` tests with `STAGE2_HEAVY=1`
//! (`cargo test --release -p onuri-interp --test stage2 -- --ignored heavy_cases`), which the
//! `stage2-heavy` CI job is meant to run.

use std::path::{Path, PathBuf};

use onuri_interp::bench::{STAGE2, check_text, find};
use onuri_interp::front::Candidate;
use onuri_interp::pilot::{
    Lang, Subset, cases, grade_files, grade_files_subset, grade_report, is_task, load_submission,
    prompt, prompt_agentic, visible_count,
};
use onuri_interp::stage2;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn lang_of(key: &str) -> Lang {
    Lang::parse(key).unwrap()
}

fn reference_dir(task: &str, dir: &str) -> PathBuf {
    root().join("pilot/reference").join(task).join(dir)
}

fn reference(task: &str, key: &str) -> Vec<(String, String)> {
    let dir = stage2::LANG_DIRS.iter().find(|(k, _)| *k == key).unwrap().1;
    load_submission(&reference_dir(task, dir), lang_of(key)).unwrap_or_else(|e| panic!("{e}"))
}

/// Lines that are neither blank nor only a comment.
fn code_lines(files: &[(String, String)], comment: &str) -> usize {
    files
        .iter()
        .flat_map(|(_, s)| s.lines())
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with(comment))
        .count()
}

/// The size rule of ADR-0010 decision 5, for the Onuri and Rust references of build tasks.
const MIN_LINES: usize = 600;
/// ADR-0055 amendment 1: shape-A tasks (`stage2::SHAPE_A`) need at least 500 code lines; so do
/// shape-B tasks (`stage2::SHAPE_B`, ADR-0056 decision 6), except `stage2::NO_SIZE_MINIMUM`
/// (ADR-0056 amendment 6 item 1).
const MIN_LINES_SHAPE_A: usize = 500;
const MIN_FILES: usize = 4;
/// ADR-0020: the harder set (`stage2::HARDER`) needs at least 6 files.
const MIN_FILES_HARDER: usize = 6;

/// Whether `cmd` can be run; prints a note when the tests that need it are skipped.
fn have(cmd: &str) -> bool {
    let ok = std::process::Command::new(cmd)
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success());
    if !ok {
        eprintln!("note: `{cmd}` not found; skipping its stage-2 tests");
    }
    ok
}

fn langs() -> Vec<&'static str> {
    let mut v = vec!["A", "rust"];
    if have("python3") {
        v.push("python");
    }
    if have("node") {
        v.push("ts");
    }
    v
}

/// Whether the heavy cases run (`STAGE2_HEAVY=1`, the `stage2-heavy` CI job).
fn heavy_on() -> bool {
    std::env::var("STAGE2_HEAVY").is_ok_and(|v| v == "1")
}

/// Every hidden case but the heavy ones, and stop after `stop_after` failures.
fn light(task: &'static str, stop_after: Option<usize>) -> Subset {
    Subset {
        skip: std::rc::Rc::new(move |c| stage2::heavy(task, c)),
        stop_after,
    }
}

/// Every reference passes every case that is not heavy.
fn check_references(task: &'static str) {
    assert!(is_task(task), "{task}");
    assert!(cases(task, true).len() >= 20, "{task}: too few cases");
    for key in langs() {
        let g = grade_files_subset(task, lang_of(key), &reference(task, key), light(task, None));
        assert!(g.ok(), "{task} {key}: {g:?}");
    }
}

/// Every reference passes the heavy cases.
fn check_heavy(task: &'static str) {
    if !heavy_on() {
        eprintln!("note: set STAGE2_HEAVY=1 to run the heavy cases of {task}");
        return;
    }
    for key in langs() {
        let only_heavy = Subset {
            skip: std::rc::Rc::new(move |c| !stage2::heavy(task, c)),
            stop_after: None,
        };
        let g = grade_files_subset(task, lang_of(key), &reference(task, key), only_heavy);
        assert!(g.ok(), "{task} {key} (heavy cases): {g:?}");
    }
    // The natural Onuri reference that sets the step budget (ADR-0020 decision 6) passes every
    // case within it.
    let natural = reference_dir(task, "a-map");
    if natural.is_dir() {
        let files = load_submission(&natural, lang_of("A")).unwrap();
        let g = grade_files(task, lang_of("A"), &files, true);
        assert!(g.ok(), "{task} a-map: {g:?}");
    }
}

/// One test per task for the costly checks (its references and its mutations), so that tasks
/// run in parallel; an ignored one per task for its heavy cases.
macro_rules! per_task {
    ($($t:ident),* $(,)?) => {
        $(
            mod $t {
                #[test]
                fn references_and_mutations() {
                    super::check_references(stringify!($t));
                    super::check_mutations(stringify!($t));
                }

                #[test]
                #[ignore = "heavy cases: run with STAGE2_HEAVY=1 (the stage-2-heavy CI job)"]
                fn heavy_cases() {
                    super::check_heavy(stringify!($t));
                }
            }
        )*

        #[test]
        fn every_task_has_its_tests() {
            let mut listed = vec![$(stringify!($t)),*];
            let mut all = STAGE2.to_vec();
            listed.sort();
            all.sort();
            assert_eq!(listed, all, "add new stage-2 tasks to `per_task!`");
        }
    };
}

per_task!(
    minidb, linker, regex, billing, router, transport, sched, kvlog, fairshare, nandkv
);

fn is_maintenance(task: &str) -> bool {
    onuri_interp::bench::is_maintenance(find(task).unwrap())
}

#[test]
fn references_are_packages_and_long_enough() {
    for task in STAGE2 {
        for (key, _) in stage2::LANG_DIRS {
            let files = reference(task, key);
            // ADR-0056 amendment 6 item 1: amendment-5 tasks follow ADR-0010's 4-file rule and
            // have no line minimum.
            let exempt = stage2::NO_SIZE_MINIMUM.contains(&task);
            let min = if stage2::HARDER.contains(&task) && !exempt {
                MIN_FILES_HARDER
            } else {
                MIN_FILES
            };
            assert!(files.len() >= min, "{task} {key}: {} files", files.len());
            let comment = if key == "python" { "#" } else { "//" };
            let n = code_lines(&files, comment);
            // Build tasks only: a maintenance task's size rule is on its starting program.
            if (key == "A" || key == "rust") && !is_maintenance(task) && !exempt {
                let min = if stage2::SHAPE_A.contains(&task) || stage2::SHAPE_B.contains(&task) {
                    MIN_LINES_SHAPE_A
                } else {
                    MIN_LINES
                };
                assert!(n >= min, "{task} {key}: {n} lines");
            }
        }
    }
}

/// The starting program of maintenance task `task` in language `key`.
fn starting_program(task: &str, key: &str) -> Vec<(String, String)> {
    let dir = stage2::LANG_DIRS.iter().find(|(k, _)| *k == key).unwrap().1;
    let path = root().join(stage2::STARTING_DIR).join(task).join(dir);
    load_submission(&path, lang_of(key)).unwrap_or_else(|e| panic!("{e}"))
}

/// ADR-0010 decision 5: a working multi-file program of 500-1,000 lines. The Onuri and Rust
/// programs have at least 500 lines of code (not blank, not only a comment); the Python and
/// TypeScript ones are their natural translations, which may be shorter. None has more than
/// 1,000 non-blank lines.
const MAINTENANCE_MIN_CODE: usize = 500;
const MAINTENANCE_MAX_LINES: usize = 1000;

#[test]
fn maintenance_tasks_start_from_a_working_program() {
    let langs = langs();
    for task in STAGE2.iter().copied().filter(|t| is_maintenance(t)) {
        let start = stage2::starting(task).unwrap_or_else(|| panic!("{task}: no starting task"));
        assert_eq!(start.name, format!("{task}.start"));
        onuri_interp::bench::register(start);
        // The change must matter, and must leave something to break.
        let new = find(task).unwrap();
        let (mut changed, mut kept) = (0, 0);
        for (k, c) in cases(task, true).iter().enumerate() {
            let differs = (new.expected)(c) != (start.expected)(c);
            if k == 0 {
                assert!(
                    differs,
                    "{task}: the first visible case must show the change"
                );
            }
            if differs { changed += 1 } else { kept += 1 }
        }
        assert!(
            changed >= 5 && kept >= 5,
            "{task}: {changed} new cases, {kept} regression cases"
        );
        assert!(
            cases(task, false)
                .iter()
                .any(|c| (new.expected)(c) == (start.expected)(c)),
            "{task}: show a regression case among the visible ones"
        );
        for (key, _) in stage2::LANG_DIRS {
            let files = starting_program(task, key);
            assert!(
                files.len() >= MIN_FILES,
                "{task} start {key}: {} files",
                files.len()
            );
            let n = files
                .iter()
                .flat_map(|(_, s)| s.lines())
                .filter(|l| !l.trim().is_empty())
                .count();
            assert!(n <= MAINTENANCE_MAX_LINES, "{task} start {key}: {n} lines");
            if key == "A" || key == "rust" {
                let code = code_lines(&files, "//");
                assert!(
                    code >= MAINTENANCE_MIN_CODE,
                    "{task} start {key}: {code} lines of code"
                );
            }
            if !langs.contains(&key) {
                continue;
            }
            // It works: it passes every case as the old behaviour defines them...
            let g = grade_files(start.name, lang_of(key), &files, true);
            assert!(g.ok(), "{task} start {key}: {g:?}");
            // ...and the change request is still to do.
            let g = grade_files(task, lang_of(key), &files, true);
            assert!(!g.ok(), "{task} start {key} already passes the new cases");
        }
    }
}

#[test]
fn task_texts_match_the_graders() {
    for task in STAGE2 {
        let t = find(task).unwrap();
        check_text(t).unwrap();
        let file = std::fs::read_to_string(root().join(format!("pilot/tasks/{task}.md"))).unwrap();
        assert_eq!(t.text, file, "{task}");
        assert!(
            visible_count(task) >= 3,
            "{task}: give at least 3 visible cases"
        );
        for key in ["A", "rust", "python", "ts"] {
            let p = prompt(task, lang_of(key), &root()).unwrap();
            assert!(p.contains(&format!("# Task: {task}")), "{task}");
            let p = prompt_agentic(task, lang_of(key), &root(), 5).unwrap();
            assert!(
                p.contains("`grade`") && p.contains("solution/main."),
                "{task}"
            );
            assert!(!p.contains("single fenced code block"), "{task}");
        }
    }
}

#[test]
fn every_case_is_within_the_limits_of_its_text() {
    for task in STAGE2 {
        for (k, c) in cases(task, true).iter().enumerate() {
            assert!(
                c.len() <= 256 && stage2::within(task, c),
                "{task} case {k} is out of bounds: {c:?}"
            );
            // The runtimes record at most 256 outputs, opens, sends and closes.
            let out = (find(task).unwrap().expected)(c);
            assert!(out.len() <= 250, "{task} case {k}: {} outputs", out.len());
        }
    }
}

#[test]
fn hidden_cases_are_not_all_alike() {
    for task in STAGE2 {
        let t = find(task).unwrap();
        // A contract task has no expected output (only the visible examples): its cases must
        // differ themselves (ADR-0056 decision 1).
        let mut outs: Vec<Vec<u32>> = if t.contract.is_some() {
            cases(task, true)
        } else {
            cases(task, true).iter().map(|c| (t.expected)(c)).collect()
        };
        outs.sort();
        outs.dedup();
        assert!(
            outs.len() >= 15,
            "{task}: only {} distinct outputs",
            outs.len()
        );
    }
}

#[test]
fn every_error_code_occurs_in_the_cases() {
    // The hidden cases must reach every status the text defines (minidb: 0 to 11).
    let t = find("minidb").unwrap();
    let all: Vec<u32> = cases("minidb", true)
        .iter()
        .flat_map(|c| (t.expected)(c))
        .collect();
    for code in 0..=11 {
        assert!(all.contains(&code), "no case outputs {code}");
    }
}

#[test]
fn every_linker_error_code_occurs_in_the_cases() {
    // linker: every error code (1 to 9) is the first error of some case, a failed case's
    // first word is its error count, and some cases link (0).
    let t = find("linker").unwrap();
    let outs: Vec<Vec<u32>> = cases("linker", true)
        .iter()
        .map(|c| (t.expected)(c))
        .collect();
    assert!(outs.iter().any(|o| o[0] == 0), "no case links");
    for code in 1..=9 {
        assert!(
            outs.iter().any(|o| o[0] > 0 && o[1] == code),
            "no case reports error {code}"
        );
    }
}

#[test]
fn every_regex_outcome_occurs_in_the_cases() {
    // Every syntax error code (as `code position`), and every subject result after a parsed
    // pattern (0 no match, 1 match, 2 out of steps).
    let t = find("regex").unwrap();
    let outs: Vec<Vec<u32>> = cases("regex", true)
        .iter()
        .map(|c| (t.expected)(c))
        .collect();
    for code in 1..=11 {
        assert!(
            outs.iter().any(|o| o.len() == 2 && o[0] == code),
            "no case reports syntax error {code}"
        );
    }
    for r in 0..=2 {
        assert!(
            outs.iter().any(|o| o[0] == 0 && o.len() > 2 && o[2] == r),
            "no case's first subject has result {r}"
        );
    }
}

#[test]
fn regex_library_use_is_flagged_for_review() {
    // The regex text forbids library engines; the grader flags a use (recorded only).
    let detail = |lang: Lang, file: &str, src: &str| {
        grade_files("regex", lang, &[(file.to_string(), src.to_string())], false)
            .detail
            .unwrap_or_default()
    };
    if have("python3") {
        let d = detail(Lang::Python, "main.py", "import re\nhost.output(0)\n");
        assert!(d.contains("flagged (recorded): uses `import re`"), "{d}");
        // Raising the recursion limit alone is not flagged as `sys.`.
        let d = detail(
            Lang::Python,
            "main.py",
            "import sys\nsys.setrecursionlimit(5000)\nhost.output(0)\n",
        );
        assert!(!d.contains("flagged"), "{d}");
        let d = detail(
            Lang::Python,
            "main.py",
            "import sys\nsys.exit\nhost.output(0)\n",
        );
        assert!(d.contains("`sys.`"), "{d}");
    }
    if have("node") {
        let d = detail(Lang::Ts, "main.ts", "const r = /a+b/;\nhost.output(0);\n");
        assert!(d.contains("regex literal"), "{d}");
        // The heuristic's hit is in the grade's `flags` too, with a stable label.
        let g = grade_files(
            "regex",
            Lang::Ts,
            &[(
                "main.ts".into(),
                "const r = /a+b/;\nhost.output(0);\n".into(),
            )],
            false,
        );
        assert!(
            g.flags
                .iter()
                .any(|f| f == onuri_interp::pilot::REGEX_LITERAL_FLAG),
            "{:?}",
            g.flags
        );
        let d = detail(
            Lang::Ts,
            "main.ts",
            "const r = 6 / 3 / 2;\nhost.output(0);\n",
        );
        assert!(!d.contains("regex literal"), "{d}");
        let d = detail(
            Lang::Ts,
            "main.ts",
            "const m = \"ab\".match(new RegExp(\"a\"));\nhost.output(0);\n",
        );
        assert!(d.contains("`RegExp`") && !d.contains("`.match(`"), "{d}");
        // ADR-0054 amendment 5: `.match(` and `.exec(` alone are ordinary method names.
        let d = detail(
            Lang::Ts,
            "main.ts",
            "const m = { match(x: number) { return x; }, exec(x: number) { return x; } };\nhost.output(m.match(0) + m.exec(0));\n",
        );
        assert!(!d.contains("flagged"), "{d}");
    }
}

#[test]
fn sched_cases_reach_every_status_and_fit_the_output() {
    // Every status the text defines (0 to 13) occurs, and every case's output stays within
    // what the runtimes record (256 words).
    let t = find("sched").unwrap();
    let mut all = Vec::new();
    for (k, c) in cases("sched", true).iter().enumerate() {
        let out = (t.expected)(c);
        assert!(
            out.len() <= 250,
            "sched case {k}: {} output words",
            out.len()
        );
        all.extend(stage2::sched::statuses(c));
    }
    for code in 0..=13 {
        assert!(all.contains(&code), "no sched command has status {code}");
    }
}

#[test]
fn transport_cases_reach_every_status_and_fit_the_trace() {
    // Every status the text defines (0 to 10) is the status of some event, and the whole
    // trace (outputs, opens, sends, closes) stays within what the runtimes record.
    let t = find("transport").unwrap();
    let trace = t.trace.unwrap();
    let mut all = Vec::new();
    for (k, c) in cases("transport", true).iter().enumerate() {
        let tr = trace(c);
        assert!(tr.len() <= 250, "transport case {k}: trace of {}", tr.len());
        all.extend(stage2::transport::statuses(c));
    }
    for code in 0..=10 {
        assert!(all.contains(&code), "no transport event has status {code}");
    }
}

/// At least 3 mutations per reference, each failing at least 2 cases (graded cheap cases first,
/// stopping at the 2nd failure; heavy cases left out).
fn check_mutations(task: &'static str) {
    let langs = langs();
    {
        let muts = stage2::mutations(task);
        for (key, _) in stage2::LANG_DIRS {
            let n = muts.iter().filter(|m| m.lang == key).count();
            assert!(n >= 3, "{task} {key}: give at least 3 mutations, not {n}");
        }
        for m in muts.iter().filter(|m| langs.contains(&m.lang)) {
            let mut files = reference(task, m.lang);
            let f = files
                .iter_mut()
                .find(|(name, _)| name == m.file)
                .unwrap_or_else(|| panic!("{task} {}: no file {}", m.lang, m.file));
            assert!(
                f.1.contains(m.from),
                "{task} {} {}: `{}` not in the reference",
                m.lang,
                m.file,
                m.from
            );
            f.1 = f.1.replacen(m.from, m.to, 1);
            let g = grade_files_subset(task, lang_of(m.lang), &files, light(task, Some(2)));
            // At least two cases catch every mutation, so none rests on a single case.
            let failed = g.total - g.passed;
            assert!(
                failed >= 2,
                "{task} {} ({}): `{}` -> `{}` fails {failed} case(s), not 2 or more",
                m.lang,
                m.why,
                m.from,
                m.to
            );
        }
    }
}

#[test]
fn visible_only_grading_runs_only_the_visible_cases() {
    let dir = std::env::temp_dir().join(format!("onuri-visible-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for (name, src) in reference("minidb", "A") {
        let p = dir.join(&name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, src).unwrap();
    }
    let lang = Lang::Onuri(Candidate::A);
    let (out, detail, ok) = grade_report("minidb", lang, &dir, true).unwrap();
    let n = visible_count("minidb");
    assert!(ok);
    assert!(
        out.starts_with("{\"cases\": \"visible\", \"compiled\": true, \"ok\": true"),
        "{out}"
    );
    assert!(
        out.contains(&format!("\"passed\": {n}, \"total\": {n}")),
        "{out}"
    );
    assert!(detail.contains(&format!("\"total\": {n}")), "{detail}");
    // The full grade runs more cases; its stdout line keeps the stage-1 form.
    let (out, detail, ok) = grade_report("minidb", lang, &dir, false).unwrap();
    assert!(ok);
    assert_eq!(out, "{\"compiled\": true, \"ok\": true, \"error\": null}");
    assert!(!detail.contains(&format!("\"total\": {n},")), "{detail}");
    // A program that fails a hidden case but passes the visible ones: visible-only says ok,
    // and nothing in either line names a hidden case.
    let main = dir.join("main.onu");
    let src = std::fs::read_to_string(&main).unwrap();
    std::fs::write(&main, format!("{src}\n// changed\n")).unwrap();
    let (out, _, _) = grade_report("minidb", lang, &dir, true).unwrap();
    assert!(out.contains("\"ok\": true"), "{out}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn visible_only_never_shows_hidden_inputs() {
    // A wrong program: every line visible-only grading prints may only quote visible inputs.
    let dir = std::env::temp_dir().join(format!("onuri-visible-bad-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.py"), "host.output(0)\n").unwrap();
    if !have("python3") {
        return;
    }
    let (out, detail, ok) = grade_report("minidb", Lang::Python, &dir, true).unwrap();
    assert!(!ok);
    let n = visible_count("minidb");
    assert!(
        out.contains(&format!("\"passed\": 0, \"total\": {n}")),
        "{out}"
    );
    assert!(detail.contains("case 0:"), "{detail}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn submissions_with_symbolic_links_are_refused() {
    let dir = std::env::temp_dir().join(format!("onuri-link-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("main.py"), "import other\n").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink("/etc/hostname", dir.join("other.py")).unwrap();
    #[cfg(unix)]
    assert!(
        load_submission(&dir, Lang::Python)
            .unwrap_err()
            .contains("symbolic link")
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
#[ignore = "prints the expected outputs of the visible cases, for writing task texts"]
fn print_visible_examples() {
    for task in STAGE2 {
        let t = find(task).unwrap();
        for c in cases(task, false) {
            let j = |v: &[u32]| v.iter().map(u32::to_string).collect::<Vec<_>>().join(" ");
            println!("| {} | {} |", j(&c), j(&(t.expected)(&c)));
        }
    }
}

#[test]
fn kvlog_cases_reach_every_status_and_fit_the_output() {
    let t = find("kvlog").unwrap();
    let mut all = Vec::new();
    for (k, c) in cases("kvlog", true).iter().enumerate() {
        let out = (t.expected)(c);
        assert!(
            out.len() <= 250,
            "kvlog case {k}: {} output words",
            out.len()
        );
        all.extend(stage2::kvlog::statuses(c));
    }
    for code in 0..=11 {
        assert!(all.contains(&code), "no kvlog command has status {code}");
    }
}

fn probe_cases(_hidden: bool) -> Vec<Vec<u32>> {
    vec![vec![1], vec![2], vec![3]]
}

fn probe_expected(c: &[u32]) -> Vec<u32> {
    c.to_vec()
}

/// A task whose text states a tiny step budget, to show that it is applied in-process.
static PROBE: onuri_interp::bench::Task = onuri_interp::bench::Task {
    name: "limits-probe",
    text: "# Task: limits-probe\n\n**Time limit per case:** Onuri 20,000 interpreter steps; Rust 0.5 s;\nPython 2 s; TypeScript 3 s. More text.\n\n| 1 | 1 |\n| 2 | 2 |\n| 3 | 3 |\n",
    cases: probe_cases,
    expected: probe_expected,
    trace: None,
    no_heap: false,
    contract: None,
};

#[test]
fn time_limits_come_from_the_text_and_apply_in_process() {
    use onuri_interp::bench::{Limits, limits, register};
    use onuri_interp::pilot::{DEFAULT_ONURI_STEPS, onuri_steps, run_timeout};
    use std::time::Duration;
    // Every stage-2 text that states limits states them well.
    for task in STAGE2 {
        limits(find(task).unwrap()).unwrap();
    }
    register(&PROBE);
    let l = limits(&PROBE).unwrap().unwrap();
    assert_eq!(
        l,
        Limits {
            onuri_steps: 20000,
            pool: false,
            rust: Duration::from_millis(500),
            python: Duration::from_secs(2),
            ts: Duration::from_secs(3),
        }
    );
    assert_eq!(onuri_steps("limits-probe"), 20000);
    assert_eq!(
        run_timeout("limits-probe", Lang::Ts),
        Duration::from_secs(3)
    );
    // An active task states the shared paragraph (ADR-0054): the grade's pool and its native
    // CPU limits (`stage2_limits.rs` pins every task's numbers).
    assert_eq!(onuri_steps("minidb"), onuri_interp::bench::GRADE_POOL);
    assert_eq!(
        onuri_interp::pilot::onuri_pool("minidb"),
        Some(onuri_interp::bench::GRADE_POOL)
    );
    assert_eq!(run_timeout("minidb", Lang::Rust), Duration::from_secs(2));
    // A task that states none (`calc`, stage 1): the default budget, and the 30 s of every
    // language.
    assert!(limits(find("calc").unwrap()).unwrap().is_none());
    assert_eq!(onuri_steps("calc"), DEFAULT_ONURI_STEPS);
    assert_eq!(onuri_interp::pilot::onuri_pool("calc"), None);
    assert_eq!(run_timeout("calc", Lang::Rust), Duration::from_secs(30));
    // In-process grading (no child process) stops a program at the budget: a short echo
    // passes, the same echo after a long loop fails every case on the step budget.
    let echo = "extern fn input_len() -> u32;\nextern fn input(i: u32) -> u32;\nextern fn output(v: u32);\n\n#[entry]\nfn main() {\n    var s = 0u32;\n    for i in 0u32..LOOP {\n        s = s +% i;\n    }\n    if s == 1 {\n        output(s);\n    }\n    for i in 0..input_len() {\n        output(input(i));\n    }\n}\n";
    let lang = Lang::Onuri(Candidate::A);
    let short = echo.replace("LOOP", "10u32");
    let g = grade_files("limits-probe", lang, &[("main.onu".into(), short)], true);
    assert!(g.ok(), "{g:?}");
    let long = echo.replace("LOOP", "1000000u32");
    let g = grade_files("limits-probe", lang, &[("main.onu".into(), long)], true);
    assert_eq!(g.passed, 0, "{g:?}");
    assert!(
        g.detail.unwrap_or_default().contains("step budget"),
        "the budget, not a wrong output, fails it"
    );
    // A budget of 0 steps is malformed.
    static ZERO: onuri_interp::bench::Task = onuri_interp::bench::Task {
        name: "limits-zero",
        text: "# Task: limits-zero\n\n**Time limit per case:** Onuri 0 interpreter steps; Rust 1 s; Python 1 s;\nTypeScript 1 s.\n",
        cases: probe_cases,
        expected: probe_expected,
        trace: None,
        no_heap: false,
        contract: None,
    };
    assert!(limits(&ZERO).is_err());
}

#[test]
fn a_spent_budget_is_a_timeout_and_later_cases_are_not_run() {
    use onuri_interp::bench::register;
    register(&PROBE);
    // Only the first case (input `1`) loops past the budget; the other two would pass, but
    // after a timeout they are not run, as after a killed child process.
    let src = "extern fn input_len() -> u32;\nextern fn input(i: u32) -> u32;\nextern fn output(v: u32);\n\n#[entry]\nfn main() {\n    var s = 0u32;\n    if input(0) == 1u32 {\n        for i in 0u32..1000000u32 {\n            s = s +% i;\n        }\n    }\n    if s == 1u32 {\n        output(s);\n    }\n    for i in 0..input_len() {\n        output(input(i));\n    }\n}\n";
    let lang = Lang::Onuri(Candidate::A);
    let g = grade_files(
        "limits-probe",
        lang,
        &[("main.onu".into(), src.into())],
        true,
    );
    assert_eq!(g.passed, 0, "{g:?}");
    let d = g.detail.unwrap_or_default();
    assert!(d.starts_with("timed out: step budget"), "{d}");
}

#[test]
fn candidates_are_registered_but_not_active() {
    for c in stage2::CANDIDATES {
        assert!(STAGE2.contains(&c), "{c}");
        assert!(stage2::active().all(|t| t != c), "{c}");
    }
    assert_eq!(
        stage2::active().count() + stage2::CANDIDATES.len(),
        STAGE2.len()
    );
}

#[test]
#[ignore = "prints the interpreter steps of each Onuri reference per case, to calibrate step limits"]
fn print_onuri_reference_steps() {
    for task in STAGE2 {
        // The natural reference that sets the budget (ADR-0020 decision 6), where there is one.
        let natural = reference_dir(task, "a-map");
        if natural.is_dir() {
            let files = load_submission(&natural, lang_of("A")).unwrap();
            let steps = onuri_interp::pilot::onuri_steps_per_case(task, &files);
            let max = steps.iter().filter_map(|s| s.as_ref().ok()).max();
            println!("{task} (a-map): max {max:?} steps");
        }
        let steps = onuri_interp::pilot::onuri_steps_per_case(task, &reference(task, "A"));
        let ok: Vec<u64> = steps
            .iter()
            .filter_map(|s| s.as_ref().ok().copied())
            .collect();
        let max = ok.iter().max().copied().unwrap_or(0);
        println!(
            "{task}: max {max} steps over {} cases ({} failed to run)",
            ok.len(),
            steps.len() - ok.len()
        );
    }
}
