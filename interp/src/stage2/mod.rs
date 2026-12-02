//! Stage-2 benchmark tasks (ADR-0010 decision 5; `bench/stage2/README.md`).
//!
//! Build tasks are packages of at least 4 files whose Onuri and Rust references are 600
//! non-blank, non-comment lines or more; maintenance tasks give a working program and a change
//! request. Attempts are agentic: they write files and run the grader on the visible cases
//! (`pilot grade --visible-only`) for up to 5 fix rounds, inside the sandbox of
//! `bench/stage2/sandbox.py`. Each task is a [`Task`], graded like every other benchmark task;
//! a task's references live in `pilot/reference/<task>/<lang>/` as packages.

use crate::bench::Task;

pub mod linker;
pub mod minidb;
pub mod regex;
pub mod transport;

pub const NAMES: [&str; 4] = ["minidb", "linker", "regex", "transport"];

pub static TASKS: [&Task; 4] = [&minidb::TASK, &linker::TASK, &regex::TASK, &transport::TASK];

/// The reference directory name of each language under `pilot/reference/<task>/`.
pub const LANG_DIRS: [(&str, &str); 4] = [
    ("A", "a"),
    ("rust", "rust"),
    ("python", "python"),
    ("ts", "ts"),
];

/// Whether `c` is within the limits stated in the text of task `name`.
pub fn within(name: &str, c: &[u32]) -> bool {
    match name {
        "minidb" => minidb::within(c),
        "linker" => linker::within(c),
        "regex" => regex::within(c),
        "transport" => transport::within(c),
        _ => panic!("`{name}` is not a stage-2 task"),
    }
}

/// A plausible mistake in one reference: in language `lang` (a key of [`LANG_DIRS`]), file
/// `file` of the package, replace `from` by `to` once. Each one must make the reference fail.
pub struct Mutation {
    pub lang: &'static str,
    pub file: &'static str,
    pub from: &'static str,
    pub to: &'static str,
    /// The mistake, for the record.
    pub why: &'static str,
}

/// The mutations of task `name`: at least 3 per language (ADR-0010 decision 5, ADR-0008
/// decision 1).
pub fn mutations(name: &str) -> &'static [Mutation] {
    match name {
        "minidb" => minidb::MUTATIONS,
        "linker" => linker::MUTATIONS,
        "regex" => regex::MUTATIONS,
        "transport" => transport::MUTATIONS,
        _ => panic!("`{name}` is not a stage-2 task"),
    }
}
