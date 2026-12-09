//! Stage-2 benchmark tasks (ADR-0010 decision 5; `bench/stage2/README.md`).
//!
//! Build tasks are packages of at least 4 files (6 for the harder set of ADR-0020) whose Onuri
//! and Rust references are 600 non-blank, non-comment lines or more; maintenance tasks give a working program and a change
//! request. Attempts are agentic: they write files and run the grader on the visible cases
//! (`pilot grade --visible-only`) for up to 5 fix rounds, inside the sandbox of
//! `bench/stage2/sandbox.py`. Each task is a [`Task`], graded like every other benchmark task;
//! a task's references live in `pilot/reference/<task>/<lang>/` as packages.

use crate::bench::Task;

pub mod billing;
pub mod fairshare;
pub mod kvlog;
pub mod linker;
pub mod minidb;
pub mod nandkv;
pub mod regex;
pub mod router;
pub mod sched;
pub mod transport;

pub const NAMES: [&str; 10] = [
    "minidb",
    "linker",
    "regex",
    "billing",
    "router",
    "transport",
    "sched",
    "kvlog",
    "fairshare",
    "nandkv",
];

/// Candidate tasks of the harder set (ADR-0020): registered, tested and gradable, but not part
/// of a stage-2 run until the mini guard (ADR-0020 decision 4) settles the new shape. Future
/// runs use [`active`]; a candidate becomes active when the guard accepts it and is removed
/// when the guard rejects it.
/// - `kvlog`: the first public candidate (2026-12-03).
/// - `fairshare`: the public shape-A candidate (ADR-0055 decision 2), until its mini guard.
/// - `nandkv`: the public shape-B candidate (ADR-0056), until its mini guard.
pub const CANDIDATES: [&str; 3] = ["kvlog", "fairshare", "nandkv"];

/// Whether `name` is a candidate stage-2 task, not yet part of a run.
pub fn is_candidate(name: &str) -> bool {
    CANDIDATES.contains(&name)
}

/// The default set for stage-2 runs: [`NAMES`] without [`CANDIDATES`].
pub fn active() -> impl Iterator<Item = &'static str> {
    NAMES.into_iter().filter(|n| !is_candidate(n))
}

pub static TASKS: [&Task; 10] = [
    &minidb::TASK,
    &linker::TASK,
    &regex::TASK,
    &billing::TASK,
    &router::TASK,
    &transport::TASK,
    &sched::TASK,
    &kvlog::TASK,
    &fairshare::TASK,
    &nandkv::TASK,
];

/// Tasks of the harder set (ADR-0020): their references have at least 6 files, not 4.
pub const HARDER: [&str; 3] = ["kvlog", "fairshare", "nandkv"];

/// Shape-A tasks (ADR-0055): their Onuri and Rust references need at least 500 code lines, not
/// 600 (ADR-0055 amendment 1).
pub const SHAPE_A: [&str; 1] = ["fairshare"];

/// Shape-B tasks (ADR-0056): contract-graded tasks of [`NAMES`], each a `bench::Task` whose
/// `contract` is a checker of the `bench-check` crate. Their Onuri and Rust references need at
/// least 500 code lines and 6 files (ADR-0056 decision 6, "Size"), except the tasks of
/// [`NO_SIZE_MINIMUM`] (ADR-0056 amendment 6 item 1).
/// - `nandkv`: the public shape-B candidate (ADR-0056 amendment 2), until its mini guard.
pub const SHAPE_B: [&str; 1] = [nandkv::NAME];

/// Shape-B tasks under ADR-0056 amendment 5's direction (a compact polynomial insight): no line
/// minimum, and ADR-0010's package rule of at least 4 files instead of ADR-0020's 6 (ADR-0056
/// amendment 6 item 1). Padding stays banned; reviewers check that the references are written
/// naturally. **Public tasks only:** hidden tasks of the class are exempted in the harness's own
/// test (ADR-0008 decision 2). None yet.
pub const NO_SIZE_MINIMUM: [&str; 0] = [];

/// Whether case `c` of task `name` is heavy (seconds per reference run in the interpreter):
/// `interp/tests/stage2.rs` runs those only with `STAGE2_HEAVY=1` (the `stage2-heavy` job);
/// grading always runs every case.
pub fn heavy(name: &str, c: &[u32]) -> bool {
    match name {
        "kvlog" => kvlog::heavy(c),
        "fairshare" => fairshare::heavy(c),
        _ => false,
    }
}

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
        "billing" => billing::within(c),
        "router" => router::within(c),
        "transport" => transport::within(c),
        "sched" => sched::within(c),
        "kvlog" => kvlog::within(c),
        "fairshare" => fairshare::within(c),
        "nandkv" => nandkv::within(c),
        _ => panic!("`{name}` is not a stage-2 task"),
    }
}

/// Where the starting programs of maintenance tasks live: `<dir>/<task>/<lang dir>/`, packages
/// like the references. An attempt starts with them in `solution/` (`sandbox.py new --files`).
pub const STARTING_DIR: &str = "pilot/maintenance";

/// For a maintenance task (`bench::is_maintenance`), the behaviour of its starting program, as
/// a task named `<task>.start`: the same text and cases, the old expected outputs. Cases where
/// the two tasks agree are regression cases; the others are new. `None` for build tasks.
pub fn starting(name: &str) -> Option<&'static Task> {
    match name {
        "billing" => Some(&billing::START),
        "router" => Some(&router::START),
        _ => None,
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
        "billing" => billing::MUTATIONS,
        "router" => router::MUTATIONS,
        "transport" => transport::MUTATIONS,
        "sched" => sched::MUTATIONS,
        "kvlog" => kvlog::MUTATIONS,
        "fairshare" => fairshare::MUTATIONS,
        "nandkv" => nandkv::MUTATIONS,
        _ => panic!("`{name}` is not a stage-2 task"),
    }
}
