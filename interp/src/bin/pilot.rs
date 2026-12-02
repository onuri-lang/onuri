//! `pilot` — run the RFC-0001 AI pilot by hand (pilot/README.md).
//!
//!   pilot prompt <task> <A|B|C|rust|python|ts>          the agent's first prompt
//!   pilot grade <task> <A|B|C|rust|python|ts> <file>    grade a submission
//!
//! `grade` prints on stdout one JSON line that may be shown to the agent as is, and on stderr
//! one with the researchers' data (case counts include hidden cases). Run from the repository
//! root.
//!
//! Onuri submissions are graded one case per child process of this binary, with the same 30 s
//! limit per case as the other languages, so a hang or a stack overflow fails the case instead
//! of the grader (ADR-0008 decision 4).

use std::process::ExitCode;

use onuri_interp::bench::STAGE1;
use onuri_interp::pilot::{
    BENCH, Lang, TASKS, TASKS2, grade_lang, is_task, isolate_onuri_runs, prompt, run_case_if_child,
};

fn json_str(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o += "\\\"",
            '\\' => o += "\\\\",
            '\n' => o += "\\n",
            c if (c as u32) < 0x20 => o += &format!("\\u{:04x}", c as u32),
            c => o.push(c),
        }
    }
    o + "\""
}

fn main() -> ExitCode {
    // This process may be a child that runs one Onuri case for `grade` (ADR-0008 decision 4).
    if let Some(code) = run_case_if_child() {
        return code;
    }
    if let Ok(exe) = std::env::current_exe() {
        isolate_onuri_runs(exe);
    }
    let args: Vec<String> = std::env::args().collect();
    let usage = || {
        eprintln!(
            "usage: pilot prompt <task> <A|B|C|rust|python|ts> | pilot grade <task> <A|B|C|rust|python|ts> <file>"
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
    match (cmd.as_str(), args.get(4)) {
        ("prompt", None) => match prompt(task, lang, std::path::Path::new(".")) {
            Ok(p) => {
                print!("{p}");
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("{e} (run from the repository root)");
                ExitCode::from(2)
            }
        },
        ("grade", Some(file)) => {
            let src = match std::fs::read_to_string(file) {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("{file}: {e}");
                    return ExitCode::from(2);
                }
            };
            let g = grade_lang(task, lang, &src);
            let opt = |s: &Option<String>| s.as_deref().map_or("null".into(), json_str);
            println!(
                "{{\"compiled\": {}, \"ok\": {}, \"error\": {}}}",
                g.compiled,
                g.ok(),
                opt(&g.error)
            );
            eprintln!(
                "{{\"passed\": {}, \"total\": {}, \"detail\": {}}}",
                g.passed,
                g.total,
                opt(&g.detail)
            );
            if g.ok() {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        _ => usage(),
    }
}
