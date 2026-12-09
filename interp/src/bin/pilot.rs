//! `pilot` — run the RFC-0001 AI pilot and the benchmark by hand (pilot/README.md).
//!
//!   pilot prompt <task> <lang> [--agentic]             the agent's first prompt
//!   pilot grade <task> <lang> <file|dir> [--visible-only]   grade a submission
//!   pilot regrade <task> <outputs> --checker-version <v>   check saved outputs again
//!   pilot draft prompt <text> python --agentic             a draft task's prompt
//!   pilot draft run <text> python <file|dir> <cases>       run a draft's cases, check nothing
//!
//! `<lang>` is one of `A`, `B`, `C`, `rust`, `python`, `ts`. `<task>.start` is a maintenance
//! task's starting behaviour (for checking a starting program by hand). A directory is a program of
//! several files (`main.<ext>` is the entry). `grade` prints on stdout one JSON line that may be
//! shown to the agent as is, and on stderr one with the researchers' data (case counts include
//! hidden cases). With `--visible-only` (fix rounds of ADR-0010 decision 5), only the visible
//! cases run and both lines hold only their results. `--agentic` gives the prompt of an agent
//! that writes files and runs `grade` (ADR-0010 decision 5). Run from the repository root.
//!
//! Onuri submissions are compiled once in a child process of this binary and graded one case
//! per child process, with the same 30 s limit per case as the other languages, so a hang or a
//! stack overflow fails the case instead of the grader (ADR-0008 decision 4, ADR-0042 decision
//! 9). `grade` refuses to run (exit status 2) if it cannot start such children: it never grades
//! in its own process (ADR-0042 decision 13).
//!
//! Exit status of `grade`: 0 every case passed; 1 a case failed or the program did not compile;
//! 2 usage, an unreadable submission, or no isolation; 3 the grade passed its deadline
//! (`pilot::GRADE_DEADLINE`, marked `"grade_timed_out": true` in both lines) or the grader met
//! a fault of its own (`"harness_error": true`): a failure of the grader and not of the
//! program (ADR-0042 decision 12); or, for a contract-graded task, the grade is held (`"held":
//! true`: a checker faulted on a case, ADR-0056 decision 6).
//!
//! `regrade` (ADR-0056 decision 6) checks a contract-graded task's saved outputs (the file
//! holding a grade's `"outputs"`) again under the checker built into this binary, which must be
//! version `<v>`, without running any program. It prints the same two lines as `grade` (the
//! stderr one with `"regraded": true` and `"checker_version"`), with the same exit statuses;
//! 2 if the outputs cannot be checked again (another version, other cases, malformed).
//!
//! `draft` (ADR-0056 amendment 4 item 1, `guard.py gate`) takes a draft task that has no
//! registered task: `<text>` is its task text, registered for the command as a task's text, so
//! `prompt` gives exactly the prompt a registered task with that text gets, and `run` runs the
//! program on every case of the cases file (`pilot::DRAFT_CASES_MAGIC`) exactly as `grade` runs
//! a Python program's cases, under the limits the text states. `run` checks no output: it prints
//! one JSON line with every case's output or error (`pilot::draft_report`), for
//! `bench/stage2/sandbox.py`, which has the draft's checker check them in a view without the
//! program. Exit status of `run`: 0 the cases ran (or the program did not compile); 2 usage, an
//! unreadable submission or cases file, or no isolation; 3 the run passed its deadline or the
//! grader met a fault of its own.

use std::process::ExitCode;

use onuri_interp::bench::STAGE1;
use onuri_interp::pilot::{
    BENCH, DRAFT_TASK, Lang, TASKS, TASKS2, draft_report, grade_outcome, is_task,
    isolate_native_runs_checked, isolate_onuri_runs_checked, load_submission, parse_draft_cases,
    prompt, prompt_agentic, register_draft, regrade_outcome, run_case_if_child, run_draft,
};

// The public grader never has `bench-check`'s `external-checkers` (security re-review of #267):
// with it, any crate of the build could build a contract outside `bench-check`'s rules.
const _: () = assert!(
    !onuri_interp::bench::EXTERNAL_CHECKERS,
    "the public grader must not be built with bench-check's `external-checkers`"
);

/// Fix rounds of an agentic attempt (ADR-0010 decision 5).
const ROUNDS: u32 = 5;

fn main() -> ExitCode {
    // This process may be a child that runs one Onuri case for `grade` (ADR-0008 decision 4).
    if let Some(code) = run_case_if_child() {
        return code;
    }
    // Maintenance tasks: `<task>.start` grades a starting program on the old behaviour.
    for t in onuri_interp::bench::STAGE2 {
        if let Some(start) = onuri_interp::stage2::starting(t) {
            onuri_interp::bench::register(start);
        }
    }
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("regrade") {
        return regrade(&args[2..]);
    }
    if args.get(1).map(String::as_str) == Some("draft") {
        return draft(&args[2..]);
    }
    let usage = || {
        eprintln!(
            "usage: pilot prompt <task> <A|B|C|rust|python|ts> [--agentic] | pilot grade <task> <A|B|C|rust|python|ts> <file|dir> [--visible-only]"
        );
        ExitCode::from(2)
    };
    let (Some(cmd), Some(task), Some(lang)) = (args.get(1), args.get(2), args.get(3)) else {
        return usage();
    };
    let Some(lang) = Lang::parse(lang) else {
        return usage();
    };
    if !is_task(task) {
        eprintln!(
            "unknown task `{task}`; tasks: {}, {}, {}, {}",
            TASKS.join(", "),
            TASKS2.join(", "),
            BENCH.join(", "),
            STAGE1.join(", ")
        );
        return ExitCode::from(2);
    }
    // On stderr only: prompts may be captured with `2>&1`.
    if cmd == "grade" && onuri_interp::stage2::is_candidate(task) {
        eprintln!(
            "note: `{task}` is a candidate (ADR-0020), not part of a stage-2 run until the mini guard settles"
        );
    }
    let rest: Vec<&str> = args[4..].iter().map(String::as_str).collect();
    match (cmd.as_str(), rest.as_slice()) {
        ("prompt", [] | ["--agentic"]) => {
            let root = std::path::Path::new(".");
            let p = if rest.is_empty() {
                prompt(task, lang, root)
            } else {
                prompt_agentic(task, lang, root, ROUNDS)
            };
            match p {
                Ok(p) => {
                    print!("{p}");
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("{e} (run from the repository root)");
                    ExitCode::from(2)
                }
            }
        }
        ("grade", [file] | [file, "--visible-only"]) => {
            // Fail closed: no grade without isolation (ADR-0042 decision 13), and a native
            // program never runs where it can reach the grader (decision 12).
            if let Err(e) = isolate_onuri_runs_checked(std::env::current_exe()) {
                eprintln!("{e}");
                return ExitCode::from(2);
            }
            if !matches!(lang, Lang::Onuri(_))
                && let Err(e) = isolate_native_runs_checked()
            {
                eprintln!("{e}");
                return ExitCode::from(2);
            }
            let visible_only = rest.len() == 2;
            match grade_outcome(task, lang, std::path::Path::new(file), visible_only) {
                Ok(r) => {
                    println!("{}", r.out);
                    eprintln!("{}", r.detail);
                    if r.over_time || r.harness_error || r.held {
                        ExitCode::from(3)
                    } else if r.ok {
                        ExitCode::SUCCESS
                    } else {
                        ExitCode::FAILURE
                    }
                }
                Err(e) => {
                    eprintln!("{e}");
                    ExitCode::from(2)
                }
            }
        }
        _ => usage(),
    }
}

/// `pilot regrade <task> <outputs> --checker-version <v>`.
fn regrade(args: &[String]) -> ExitCode {
    let [task, file, flag, version] = args else {
        eprintln!("usage: pilot regrade <task> <outputs> --checker-version <v>");
        return ExitCode::from(2);
    };
    if flag != "--checker-version" || !is_task(task) {
        eprintln!("usage: pilot regrade <task> <outputs> --checker-version <v>");
        return ExitCode::from(2);
    }
    match regrade_outcome(task, std::path::Path::new(file), version) {
        Ok(r) => {
            println!("{}", r.out);
            eprintln!("{}", r.detail);
            if r.held {
                ExitCode::from(3)
            } else if r.ok {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(2)
        }
    }
}

/// `pilot draft prompt <text> python --agentic` and `pilot draft run <text> python <file|dir>
/// <cases>`.
fn draft(args: &[String]) -> ExitCode {
    let usage = || {
        eprintln!(
            "usage: pilot draft prompt <text> python --agentic | pilot draft run <text> python <file|dir> <cases>"
        );
        ExitCode::from(2)
    };
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    let (cmd, text, lang, rest) = match a.as_slice() {
        [cmd, text, lang, rest @ ..] => (*cmd, *text, *lang, rest),
        _ => return usage(),
    };
    let Some(lang @ Lang::Python) = Lang::parse(lang) else {
        return usage();
    };
    let text = match std::fs::read_to_string(text) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("{text}: {e}");
            return ExitCode::from(2);
        }
    };
    if let Err(e) = register_draft(text) {
        eprintln!("{e}");
        return ExitCode::from(2);
    }
    match (cmd, rest) {
        ("prompt", ["--agentic"]) => {
            match prompt_agentic(DRAFT_TASK, lang, std::path::Path::new("."), ROUNDS) {
                Ok(p) => {
                    print!("{p}");
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("{e} (run from the repository root)");
                    ExitCode::from(2)
                }
            }
        }
        ("run", [file, cases]) => {
            // Fail closed, as `grade` does: no case runs without isolation.
            if let Err(e) = isolate_onuri_runs_checked(std::env::current_exe()) {
                eprintln!("{e}");
                return ExitCode::from(2);
            }
            if let Err(e) = isolate_native_runs_checked() {
                eprintln!("{e}");
                return ExitCode::from(2);
            }
            let cs = match std::fs::read_to_string(cases)
                .map_err(|e| format!("{cases}: {e}"))
                .and_then(|t| parse_draft_cases(&t))
            {
                Ok(cs) => cs,
                Err(e) => {
                    eprintln!("{e}");
                    return ExitCode::from(2);
                }
            };
            let files = match load_submission(std::path::Path::new(file), lang) {
                Ok(f) => f,
                Err(e) => {
                    eprintln!("{e}");
                    return ExitCode::from(2);
                }
            };
            match run_draft(lang, &files, &cs) {
                Ok(r) => {
                    println!("{}", draft_report(&r));
                    if r.over_time || r.harness_error {
                        ExitCode::from(3)
                    } else {
                        ExitCode::SUCCESS
                    }
                }
                Err(e) => {
                    eprintln!("{e}");
                    ExitCode::from(2)
                }
            }
        }
        _ => usage(),
    }
}
