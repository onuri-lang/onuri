//! Benchmark tasks 11–20 for ADR-0001 graduation criterion 4 (pilot/README.md, "Benchmark").
//!
//! A benchmark task is a [`Task`]: its text, its cases and its expected outputs. The pilot
//! graders (`crate::pilot`) look tasks up by name, so `pilot grade <task> <lang>` and every
//! grader path work for these tasks as for the pilot ones. Tasks defined outside this crate
//! (the hidden benchmark) are added with [`register`].

use std::sync::Mutex;
use std::time::Duration;

use crate::pilot::Lcg;

/// Outputs, opens, sends and closes in order, as the pilot host records them.
pub type Trace = Vec<(&'static str, u32)>;

/// The limits a task's text states, in one of two paragraphs (the grader reads them from the
/// text, so the agent sees exactly the limits it is graded under: ADR-0020 decision 2).
///
/// - **Per grade** (ADR-0054 decisions 1 and 2; the active tasks): the shared paragraph that
///   starts with [`POOL_MARK`], word for word as [`limits_paragraph`] writes it. Onuri gets one
///   pool of [`GRADE_POOL`] steps for all the cases of a grade together (`pool`); Rust, Python
///   and TypeScript get a per-case CPU-time limit of whole seconds, from 1 to
///   [`NATIVE_CPU_MAX_SECS`]. The paragraph also states the memory limits, the grade's
///   [`GRADE_NET_SECS`] of wall-clock time and the rule on processes and I/O.
/// - **Per case** (ADR-0020, `kvlog`): a paragraph that starts with [`LIMITS_MARK`]:
///   `Onuri N interpreter steps; Rust X s; Python Y s; TypeScript Z s.` A step budget per case;
///   the native seconds are CPU seconds (ADR-0054 decision 2).
///
/// Onuri runs on the reference interpreter, so its limit is a deterministic step count. The
/// native limits are CPU time (user and system), which depends on load far less than wall time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limits {
    pub onuri_steps: u64,
    /// `onuri_steps` is one pool for every case of a grade, not a budget per case.
    pub pool: bool,
    pub rust: Duration,
    pub python: Duration,
    pub ts: Duration,
}

/// The start of the per-case paragraph (ADR-0020).
pub const LIMITS_MARK: &str = "**Time limit per case:**";

/// The start of the shared per-grade paragraph (ADR-0054 decision 1).
pub const POOL_MARK: &str = "**Limits per grade:**";

/// The Onuri step pool of one grade of a task with the per-grade paragraph (ADR-0054 decision
/// 1: `G`): the steps of all its cases together.
pub const GRADE_POOL: u64 = 1_600_000_000;

/// The wall-clock time all the cases of one grade share, in seconds (ADR-0054 decision 3).
pub const GRADE_NET_SECS: u64 = 2_700;

/// The largest native per-case CPU limit a text may state (ADR-0054 decision 2: a larger one
/// is not written; the case goes back to the decision agent).
pub const NATIVE_CPU_MAX_SECS: u64 = 600;

/// `n` with a comma every three digits, as the texts write numbers.
fn grouped(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// The shared limits paragraph of an active task (ADR-0054 decision 1), with its native
/// per-case CPU limits in whole seconds. A text states it word for word; line breaks may fall
/// anywhere (the parser compares the words). Every number in it but the three native limits is
/// the grader's own or a measured property of a runtime: the pool ([`GRADE_POOL`]), the costs
/// of the cost model (`interp::std_call_cost`), the interpreter's memory (`interp::MEM_SLOTS`),
/// the native data limit (`pilot::NATIVE_DATA_BYTES`), the stack sentence of ADR-0054
/// amendment 2 (`pilot::CASE_STACK_BYTES`, `interp::CALL_DEPTH_LIMIT`; the frame counts and
/// the thread stacks of Rust and Node.js are the runtimes' own, as measured for the
/// amendment) and the grade's wall-clock net ([`GRADE_NET_SECS`]).
pub fn limits_paragraph(rust_secs: u64, python_secs: u64, ts_secs: u64) -> String {
    format!(
        "{POOL_MARK} Onuri {pool} interpreter steps for all the cases of a grade together; \
         Rust {rust_secs} s, Python {python_secs} s and TypeScript {ts_secs} s of CPU time \
         (user and system) per case. A plain operation costs 1 step and `Map::get` 104 steps. \
         Memory: Onuri {slots} interpreter slots; Rust, Python and TypeScript {gib} GiB \
         (TypeScript's runtime start-up is not counted). Stack: Rust and Python run with an \
         {stack} MiB main-thread stack that the program cannot raise (Python: about 15,000 \
         frames after `sys.setrecursionlimit`; its default limit is 1,000). TypeScript's \
         recursion room is set by Node.js itself, about 12,000 frames, and does not change. \
         Threads get their runtime's default stack (Python {stack} MiB, Rust 2 MiB, a Node.js \
         `Worker` 4 MiB) unless the program sets a size, and each thread's full stack size \
         counts toward the memory limit, used or not. Onuri allows {depth} nested calls. The \
         cases of one grade share {net} s \
         of wall-clock time, and a grade cut there fails: operations that are slow per step \
         (front inserts into large vectors, large allocations) can reach it before the steps \
         run out. A program reads only its input and writes only its output; it starts no \
         other process. Threads are allowed. A program that breaks this rule is recorded; the \
         sandbox, not a review, enforces it.",
        pool = grouped(GRADE_POOL),
        slots = grouped(crate::interp::MEM_SLOTS),
        gib = crate::pilot::NATIVE_DATA_BYTES >> 30,
        net = grouped(GRADE_NET_SECS),
        stack = crate::pilot::CASE_STACK_BYTES >> 20,
        depth = grouped(crate::interp::CALL_DEPTH_LIMIT),
    )
}

/// The paragraph that starts at `mark` in `text`, up to the first blank line.
fn paragraph<'t>(text: &'t str, mark: &str) -> Option<&'t str> {
    let at = text.find(mark)?;
    let rest = &text[at..];
    Some(rest.split("\n\n").next().unwrap_or(""))
}

/// The limits task `t`'s text states, if it states any. `Err` if the paragraph is malformed,
/// or if the text has both paragraphs.
pub fn limits(t: &Task) -> Result<Option<Limits>, String> {
    match (paragraph(t.text, POOL_MARK), paragraph(t.text, LIMITS_MARK)) {
        (None, None) => Ok(None),
        (Some(p), None) => pool_limits(t.name, p).map(Some),
        (None, Some(p)) => case_limits(t.name, &p[LIMITS_MARK.len()..]).map(Some),
        (Some(_), Some(_)) => Err(format!(
            "{}: the text states both limits paragraphs (`{POOL_MARK}` and `{LIMITS_MARK}`)",
            t.name
        )),
    }
}

/// The per-grade paragraph `para` (from [`POOL_MARK`] on): it must be [`limits_paragraph`]
/// of the three native limits it names, word for word.
fn pool_limits(name: &str, para: &str) -> Result<Limits, String> {
    let words: Vec<&str> = para.split_whitespace().collect();
    let bad = || {
        format!(
            "{name}: malformed limits paragraph `{}`: it must be `bench::limits_paragraph` of its three native limits, word for word",
            words.join(" ")
        )
    };
    // The first `Rust`, `Python` and `TypeScript` name the per-case CPU limits.
    let secs = |lang: &str| -> Result<u64, String> {
        let i = words.iter().position(|w| *w == lang).ok_or_else(bad)?;
        words
            .get(i + 1)
            .and_then(|n| n.parse::<u64>().ok())
            .filter(|n| (1..=NATIVE_CPU_MAX_SECS).contains(n))
            .ok_or_else(bad)
    };
    let (rust, python, ts) = (secs("Rust")?, secs("Python")?, secs("TypeScript")?);
    let want = limits_paragraph(rust, python, ts);
    if want.split_whitespace().ne(words.iter().copied()) {
        return Err(bad());
    }
    Ok(Limits {
        onuri_steps: GRADE_POOL,
        pool: true,
        rust: Duration::from_secs(rust),
        python: Duration::from_secs(python),
        ts: Duration::from_secs(ts),
    })
}

/// The per-case paragraph after [`LIMITS_MARK`]: its first sentence.
fn case_limits(name: &str, rest: &str) -> Result<Limits, String> {
    let para = rest;
    // The first sentence: up to a full stop that ends a word (not the one in `0.5`).
    let b = para.as_bytes();
    let end = (0..b.len())
        .find(|&i| b[i] == b'.' && b.get(i + 1).is_none_or(|c| c.is_ascii_whitespace()))
        .unwrap_or(b.len());
    let first = para[..end].replace('\n', " ");
    let bad = || format!("{name}: malformed time limits `{}`", first.trim());
    let (mut steps, mut rust, mut python, mut ts) = (None, None, None, None);
    for part in first.split(';') {
        let w: Vec<&str> = part.split_whitespace().collect();
        let n: f64 = w
            .get(1)
            .and_then(|x| x.replace(',', "").parse().ok())
            .ok_or_else(bad)?;
        match (w.first().copied(), w.get(2).copied()) {
            (Some("Onuri"), Some("interpreter")) if n.fract() == 0.0 && n >= 1.0 => {
                steps = Some(n as u64)
            }
            (Some(l), Some("s")) if n > 0.0 => {
                let d = Some(Duration::from_secs_f64(n));
                match l {
                    "Rust" => rust = d,
                    "Python" => python = d,
                    "TypeScript" => ts = d,
                    _ => return Err(bad()),
                }
            }
            _ => return Err(bad()),
        }
    }
    match (steps, rust, python, ts) {
        (Some(onuri_steps), Some(rust), Some(python), Some(ts)) => Ok(Limits {
            onuri_steps,
            pool: false,
            rust,
            python,
            ts,
        }),
        _ => Err(bad()),
    }
}

/// One benchmark task. Inputs and outputs are `u32` lists, as in the pilot host.
pub struct Task {
    pub name: &'static str,
    /// The task text given to the agent (markdown).
    pub text: &'static str,
    /// The visible examples (the first two; they appear in `text`), then, if `hidden`, the
    /// hidden cases.
    pub cases: fn(hidden: bool) -> Vec<Vec<u32>>,
    /// The output a case must give, byte for byte. For a contract-graded task (`contract`), the
    /// example output the text shows for each visible case instead: one the contract accepts,
    /// never compared against (the grader calls it on visible cases only, to check the text).
    pub expected: fn(&[u32]) -> Vec<u32>,
    /// The required order of outputs, opens, sends and closes, when the task checks it.
    pub trace: Option<fn(&[u32]) -> Trace>,
    /// Fail a run that uses the heap. Only for tasks whose text forbids it.
    pub no_heap: bool,
    /// A contract-graded task (ADR-0056 decision 1, "shape B"): its outputs are checked by
    /// this checker instead of compared with `expected`. `None` for every byte-match task.
    pub contract: Option<&'static Contract>,
}

/// The checker of a contract-graded task (ADR-0056 decisions 1 and 6). It is trusted code in
/// the grader and must be:
///
/// - **deterministic and stateless:** no clock, no randomness, no state between cases; it sees
///   only the case's input and the program's output, never the language or the attempt;
/// - **bounded:** the grader rejects an output longer than `max_output(input.len())` before
///   `check` sees it (decision 6 rule 2), so `check` runs on at most that many words, and it
///   must finish each case well within [`CHECK_LIMIT_SECS`];
/// - **panic-free, with checked arithmetic:** `check` returns `Err` for every malformed output
///   and never wraps (use `checked_*` or 64-bit arithmetic; the example checker in
///   `interp/tests/contract.rs` is held to it by `clippy::arithmetic_side_effects`). A panic,
///   or a case over [`CHECK_LIMIT_SECS`], is a harness fault of that case only: the grade goes
///   on, and the grade is **held**, neither a pass nor a failure, until the attempt is graded
///   again from its saved outputs under a fixed checker version (`pilot::regrade_outcome`).
///
/// Hidden tasks' checkers live only in `onuri-lang/harness` (ADR-0008 decision 2).
pub struct Contract {
    /// The checker's version. A regrade names the version it grades under, and every grade
    /// records it (decision 6 rule 1: one checker version per task in a tally). Change it with
    /// every change to `max_output` or `check`.
    pub version: &'static str,
    /// The longest output the contract allows for an input of this many words, as the text
    /// states it (decision 6 rule 2). Checked arithmetic here too.
    pub max_output: fn(input_len: usize) -> usize,
    /// Whether `output` meets the contract for `input`; `Err` names the first violated
    /// property. Only called with `output.len() <= max_output(input.len())`.
    pub check: fn(input: &[u32], output: &[u32]) -> Result<(), Violation>,
}

/// The first property of a contract an output violates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Violation {
    /// The property's name, as the task text names it. A fixed string, so it cannot carry a
    /// case's data.
    pub property: &'static str,
    /// What is wrong, for this case: shown to the agent for visible cases only (as a wrong
    /// output shows the expected one); for hidden cases only to researchers.
    pub detail: String,
}

impl Violation {
    pub fn new(property: &'static str, detail: impl Into<String>) -> Violation {
        Violation {
            property,
            detail: detail.into(),
        }
    }
}

impl std::fmt::Display for Violation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.detail.is_empty() {
            write!(f, "{}", self.property)
        } else {
            write!(f, "{}: {}", self.property, self.detail)
        }
    }
}

/// The longest one check of a contract-graded case may take, in seconds (ADR-0056 decisions 1
/// and 6): past it the case is a harness fault and the grade is held.
pub const CHECK_LIMIT_SECS: u64 = 1;

pub const BENCH: [&str; 10] = [
    "varint",
    "strip",
    "stable",
    "lowerbound",
    "fractions",
    "ema",
    "quota",
    "automaton",
    "bitrev",
    "rotate",
];

/// Stage-1 benchmark tasks (ADR-0004 graduation criterion 4): larger programs (references of
/// 150 lines or more) meant to separate the languages. Defined in `crate::stage1`.
pub const STAGE1: [&str; 10] = crate::stage1::NAMES;

/// Stage-2 benchmark tasks (ADR-0010 decision 5): packages of several files, graded with fix
/// rounds on the visible cases. Defined in `crate::stage2`. Candidates of the harder set
/// (`stage2::CANDIDATES`, ADR-0020) are included; a run uses `stage2::active()`.
pub const STAGE2: [&str; crate::stage2::NAMES.len()] = crate::stage2::NAMES;

static REGISTERED: Mutex<Vec<&'static Task>> = Mutex::new(Vec::new());

/// Make a task defined outside this crate known to the graders. Registering the same task
/// again does nothing.
///
/// Panics if another task already has its name.
pub fn register(t: &'static Task) {
    let mut r = REGISTERED.lock().unwrap();
    let taken = crate::pilot::TASKS.contains(&t.name)
        || crate::pilot::TASKS2.contains(&t.name)
        || PUBLIC.iter().any(|p| p.name == t.name)
        || STAGE1.contains(&t.name)
        || STAGE2.contains(&t.name);
    match r.iter().find(|o| o.name == t.name) {
        Some(o) if std::ptr::eq(*o, t) => {}
        None if !taken => r.push(t),
        _ => {
            drop(r); // do not poison the lock
            panic!("a task named `{}` already exists", t.name);
        }
    }
}

/// A public benchmark task or a registered one.
pub fn find(name: &str) -> Option<&'static Task> {
    PUBLIC
        .iter()
        .chain(crate::stage1::TASKS)
        .chain(crate::stage2::TASKS)
        .find(|t| t.name == name)
        .or_else(|| {
            let r = REGISTERED.lock().unwrap();
            r.iter().find(|t| t.name == name).copied()
        })
}

/// The line that marks a maintenance task's text (ADR-0010 decision 5): the attempt starts from
/// a working program and changes it. Its agentic prompt says so (`pilot::prompt_agentic`).
pub const MAINTENANCE_MARK: &str = "**Kind:** maintenance";

/// Whether `t` is a maintenance task: its text has a line that is exactly
/// [`MAINTENANCE_MARK`]. Hidden tasks use the same mark, so no list needs to name them.
pub fn is_maintenance(t: &Task) -> bool {
    t.text.lines().any(|l| l.trim() == MAINTENANCE_MARK)
}

/// Visible cases, then (if `hidden`) the edge cases and 8 cases from a seed derived from `name`.
pub fn build(
    name: &str,
    hidden: bool,
    visible: [Vec<u32>; 2],
    edge: impl FnOnce() -> Vec<Vec<u32>>,
    mut seeded: impl FnMut(&mut Lcg) -> Vec<u32>,
) -> Vec<Vec<u32>> {
    let mut out = visible.to_vec();
    if hidden {
        out.extend(edge());
        let mut rng = Lcg(name
            .bytes()
            .fold(0xBE7C_u64, |h, b| h.wrapping_mul(31) ^ b as u64));
        out.extend((0..8).map(|_| seeded(&mut rng)));
    }
    out
}

/// A random `u32` of random size (0 to 32 bits), so small and large values both occur.
pub fn any_u32(rng: &mut Lcg) -> u32 {
    let full = (rng.next(1 << 16) << 16) | rng.next(1 << 16);
    match rng.next(33) {
        0 => 0,
        bits => full >> (32 - bits),
    }
}

/// Checks a task text against its grader: every visible example is a row `| input | output |`,
/// and the heap rule in the text matches `no_heap`. When the heap is forbidden, every extern
/// in the text must be usable from `#[cap(no_heap)]` code (pilot runs 1 and 2 failed on this).
pub fn check_text(t: &Task) -> Result<(), String> {
    limits(t)?;
    let join = |v: &[u32]| v.iter().map(u32::to_string).collect::<Vec<_>>().join(" ");
    if t.contract.is_some() && (t.trace.is_some() || t.no_heap) {
        // The grader checks only a contract task's outputs (ADR-0056 decision 1).
        return Err(format!(
            "{}: a contract-graded task cannot also check a trace or the heap",
            t.name
        ));
    }
    for input in (t.cases)(false) {
        let shown = (t.expected)(&input);
        let row = format!("| {} | {} |", join(&input), join(&shown));
        if !t.text.contains(&row) {
            return Err(format!(
                "{}: the text lacks the example row `{row}`",
                t.name
            ));
        }
        // A contract task's example output must be one its checker accepts.
        if let Some(c) = t.contract {
            if shown.len() > (c.max_output)(input.len()) {
                return Err(format!(
                    "{}: the example output of `{row}` is longer than the contract allows",
                    t.name
                ));
            }
            if let Err(v) = (c.check)(&input, &shown) {
                return Err(format!(
                    "{}: the checker rejects the example row `{row}`: {v}",
                    t.name
                ));
            }
        }
    }
    let words = t
        .text
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let says_no_heap = words.contains("do not use the heap");
    if says_no_heap != t.no_heap {
        return Err(format!(
            "{}: the text {} the heap but the grader {} it",
            t.name,
            if says_no_heap { "forbids" } else { "allows" },
            if t.no_heap { "forbids" } else { "allows" },
        ));
    }
    if t.no_heap && !t.text.contains("#![cap(no_heap)]") {
        let mut prev = "";
        for line in t.text.lines() {
            if let Some(at) = line.find("extern fn")
                && !line[..at].contains("#[cap(no_heap)]")
                && prev.trim() != "#[cap(no_heap)]"
            {
                return Err(format!(
                    "{}: `{}` is not usable from no_heap code; mark it `#[cap(no_heap)]`",
                    t.name,
                    line.trim()
                ));
            }
            prev = line;
        }
    }
    Ok(())
}

const fn task(
    name: &'static str,
    text: &'static str,
    cases: fn(bool) -> Vec<Vec<u32>>,
    expected: fn(&[u32]) -> Vec<u32>,
) -> Task {
    Task {
        name,
        text,
        cases,
        expected,
        trace: None,
        no_heap: false,
        contract: None,
    }
}

static PUBLIC: [Task; 10] = [
    task(
        "varint",
        include_str!("../../pilot/tasks/varint.md"),
        varint_cases,
        varint,
    ),
    task(
        "strip",
        include_str!("../../pilot/tasks/strip.md"),
        strip_cases,
        strip,
    ),
    task(
        "stable",
        include_str!("../../pilot/tasks/stable.md"),
        stable_cases,
        stable,
    ),
    task(
        "lowerbound",
        include_str!("../../pilot/tasks/lowerbound.md"),
        lowerbound_cases,
        lowerbound,
    ),
    task(
        "fractions",
        include_str!("../../pilot/tasks/fractions.md"),
        fractions_cases,
        fractions,
    ),
    task(
        "ema",
        include_str!("../../pilot/tasks/ema.md"),
        ema_cases,
        ema,
    ),
    Task {
        trace: Some(quota_trace),
        ..task(
            "quota",
            include_str!("../../pilot/tasks/quota.md"),
            quota_cases,
            quota,
        )
    },
    task(
        "automaton",
        include_str!("../../pilot/tasks/automaton.md"),
        automaton_cases,
        automaton,
    ),
    task(
        "bitrev",
        include_str!("../../pilot/tasks/bitrev.md"),
        bitrev_cases,
        bitrev,
    ),
    Task {
        no_heap: true,
        ..task(
            "rotate",
            include_str!("../../pilot/tasks/rotate.md"),
            rotate_cases,
            rotate,
        )
    },
];

// varint: LEB128 decoding.

fn leb(mut v: u32) -> Vec<u32> {
    let mut out = Vec::new();
    loop {
        let b = v & 127;
        v >>= 7;
        if v == 0 {
            out.push(b);
            return out;
        }
        out.push(b | 128);
    }
}

fn varint_cases(hidden: bool) -> Vec<Vec<u32>> {
    build(
        "varint",
        hidden,
        [vec![5, 172, 2, 0], vec![255, 255, 255, 255, 15]],
        || {
            vec![
                vec![],
                vec![0],
                vec![128, 128, 1],
                [127, 128, 16383, 16384, 1 << 21, 1 << 28]
                    .into_iter()
                    .flat_map(leb)
                    .collect(),
                (0..8).flat_map(|_| leb(u32::MAX)).collect(),
            ]
        },
        |rng| {
            let mut v = Vec::new();
            for _ in 0..rng.next(12) {
                let b = leb(any_u32(rng));
                if v.len() + b.len() > 40 {
                    break;
                }
                v.extend(b);
            }
            v
        },
    )
}

fn varint(input: &[u32]) -> Vec<u32> {
    let (mut out, mut v, mut shift) = (Vec::new(), 0u32, 0);
    for &b in input {
        v |= (b & 127) << shift;
        shift += 7;
        if b < 128 {
            out.push(v);
            (v, shift) = (0, 0);
        }
    }
    out.push(out.len() as u32);
    out
}

// strip: removing comments (a state machine).

fn bytes(s: &str) -> Vec<u32> {
    s.bytes().map(u32::from).collect()
}

fn strip_cases(hidden: bool) -> Vec<Vec<u32>> {
    build(
        "strip",
        hidden,
        [bytes("a/*x*/b//c\nd"), bytes("1/2/*")],
        || {
            [
                "",
                "//",
                "/*/",
                "/**/",
                "*/",
                "a/",
                "/",
                "x//\n\n//y",
                "a/*b\n//c*/d/ /e",
                "/*/ */*//**/x*/*/***/ok//z\n/*\n",
            ]
            .map(bytes)
            .to_vec()
        },
        |rng| {
            let n = rng.next(41);
            (0..n)
                .map(|_| bytes("a/*\n x")[rng.next(6) as usize])
                .collect()
        },
    )
}

fn strip(input: &[u32]) -> Vec<u32> {
    let at = |i: usize, c: u8| input.get(i) == Some(&(c as u32));
    let (mut out, mut i) = (Vec::new(), 0);
    while i < input.len() {
        if at(i, b'/') && at(i + 1, b'/') {
            while i < input.len() && !at(i, b'\n') {
                i += 1;
            }
        } else if at(i, b'/') && at(i + 1, b'*') {
            i += 2;
            while i < input.len() && !(at(i, b'*') && at(i + 1, b'/')) {
                i += 1;
            }
            i = (i + 2).min(input.len());
        } else {
            out.push(input[i]);
            i += 1;
        }
    }
    out.push(out.len() as u32);
    out
}

// stable: a stable sort by key.

fn stable_cases(hidden: bool) -> Vec<Vec<u32>> {
    build(
        "stable",
        hidden,
        [vec![3, 5, 1, 2, 2, 5, 3], vec![0]],
        || {
            vec![
                vec![1, 999, 0],
                [vec![20], (0..20).flat_map(|i| [7, i]).collect()].concat(),
                [vec![20], (0..20).flat_map(|i| [999 - i, i]).collect()].concat(),
            ]
        },
        |rng| {
            let n = rng.next(21);
            let mut v = vec![n];
            for _ in 0..n {
                v.extend([rng.next(5) * 100, rng.next(1000)]);
            }
            v
        },
    )
}

fn stable(input: &[u32]) -> Vec<u32> {
    let mut pairs: Vec<&[u32]> = input[1..].chunks(2).collect();
    pairs.sort_by_key(|p| p[0]); // stable
    let mut out: Vec<u32> = pairs.iter().map(|p| p[1]).collect();
    let mut keys: Vec<u32> = pairs.iter().map(|p| p[0]).collect();
    keys.dedup();
    out.push(keys.len() as u32);
    out
}

// lowerbound: binary search in a sorted array.

fn lowerbound_cases(hidden: bool) -> Vec<Vec<u32>> {
    build(
        "lowerbound",
        hidden,
        [vec![5, 1, 3, 3, 3, 8, 3, 0, 9], vec![0, 7]],
        || {
            vec![
                vec![0],
                vec![1, 5, 5],
                [vec![30], vec![4; 30], vec![3, 4, 5, 0, 999]].concat(),
                [
                    vec![30],
                    (0..30).map(|i| i * 33).collect(),
                    vec![0, 32, 33, 957, 958],
                ]
                .concat(),
            ]
        },
        |rng| {
            let n = rng.next(31);
            let mut a: Vec<u32> = (0..n).map(|_| rng.next(50)).collect();
            a.sort();
            let q: Vec<u32> = (0..rng.next(11)).map(|_| rng.next(55)).collect();
            [vec![n], a, q].concat()
        },
    )
}

fn lowerbound(input: &[u32]) -> Vec<u32> {
    let n = input[0] as usize;
    let a = &input[1..1 + n];
    input[1 + n..]
        .iter()
        .flat_map(|&q| {
            let pos = a.partition_point(|&x| x < q);
            [pos as u32, a.iter().filter(|&&x| x == q).count() as u32]
        })
        .collect()
}

// fractions: exact sums of fractions.

fn gcd(a: u64, b: u64) -> u64 {
    if b == 0 { a } else { gcd(b, a % b) }
}

fn fractions_cases(hidden: bool) -> Vec<Vec<u32>> {
    build(
        "fractions",
        hidden,
        [vec![1, 2, 1, 3], vec![3, 4, 1, 4, 2, 8]],
        || {
            vec![
                vec![],
                vec![0, 5],
                [1, 1].repeat(10),
                (3..13).flat_map(|d| [99, d]).collect(),
                (0..10).flat_map(|i| [1, 12 - i]).collect(),
            ]
        },
        |rng| {
            (0..rng.next(11))
                .flat_map(|_| [rng.next(100), 1 + rng.next(12)])
                .collect()
        },
    )
}

fn fractions(input: &[u32]) -> Vec<u32> {
    let (mut n, mut d) = (0u64, 1u64);
    for p in input.chunks(2) {
        n = n * p[1] as u64 + p[0] as u64 * d;
        d *= p[1] as u64;
        let g = gcd(n, d);
        (n, d) = (n / g, d / g);
    }
    vec![n as u32, d as u32]
}

// ema: an exponential moving average in f64.

fn ema_cases(hidden: bool) -> Vec<Vec<u32>> {
    build(
        "ema",
        hidden,
        [vec![8, 0, 0, 16], vec![3]],
        || {
            vec![
                vec![999],
                vec![0; 20],
                (0..20).map(|i| if i % 2 == 0 { 0 } else { 999 }).collect(),
                (0..20).map(|i| 999 - i * 7).collect(),
            ]
        },
        |rng| (0..1 + rng.next(20)).map(|_| rng.next(1000)).collect(),
    )
}

fn ema(input: &[u32]) -> Vec<u32> {
    let mut s = input[0] as f64;
    let mut max = s;
    let mut out = Vec::new();
    for (i, &x) in input.iter().enumerate() {
        if i > 0 {
            s += (x as f64 - s) * 0.25;
        }
        max = max.max(s);
        out.push(s as u32);
    }
    out.push(max as u32);
    out
}

// quota: files opened one at a time, each closed exactly once, also on the early stop.

fn quota_cases(hidden: bool) -> Vec<Vec<u32>> {
    build(
        "quota",
        hidden,
        [vec![1, 2, 10], vec![5, 0, 20]],
        || {
            vec![
                vec![0],
                vec![0, 0],
                vec![0, 1],
                [vec![99; 12], vec![999]].concat(),
                [vec![0; 12], vec![12]].concat(),
                vec![3, 3, 3, 30],
            ]
        },
        |rng| {
            let mut v: Vec<u32> = (0..rng.next(13)).map(|_| rng.next(100)).collect();
            v.push(rng.next(1000));
            v
        },
    )
}

fn quota_trace(input: &[u32]) -> Trace {
    let (ids, limit) = input.split_at(input.len() - 1);
    let (mut total, mut added, mut t) = (0, 0, Vec::new());
    for &id in ids {
        t.push(("close", id));
        if total + id * 3 + 1 > limit[0] {
            break;
        }
        total += id * 3 + 1;
        added += 1;
        t.push(("out", total));
    }
    t.push(("out", added));
    t
}

fn quota(input: &[u32]) -> Vec<u32> {
    quota_trace(input)
        .into_iter()
        .filter(|e| e.0 == "out")
        .map(|e| e.1)
        .collect()
}

// automaton: a one-dimensional cellular automaton.

fn automaton_cases(hidden: bool) -> Vec<Vec<u32>> {
    build(
        "automaton",
        hidden,
        [vec![90, 1, 0, 0, 1, 0, 0], vec![30, 2, 0, 0, 0, 1, 0, 0, 0]],
        || {
            vec![
                vec![0, 0, 1],
                vec![30, 20, 1],
                [vec![255, 20], vec![0; 32]].concat(),
                [
                    vec![110, 20],
                    (0..32).map(|i| (i % 3 == 0) as u32).collect(),
                ]
                .concat(),
                [vec![30, 15], vec![0; 15], vec![1], vec![0; 16]].concat(),
            ]
        },
        |rng| {
            let mut v = vec![rng.next(256), rng.next(21)];
            v.extend((0..1 + rng.next(32)).map(|_| rng.next(2)));
            v
        },
    )
}

fn automaton(input: &[u32]) -> Vec<u32> {
    let (rule, steps) = (input[0], input[1]);
    let mut c = input[2..].to_vec();
    for _ in 0..steps {
        let at = |i: usize| c.get(i).copied().unwrap_or(0);
        c = (0..c.len())
            .map(|i| {
                let k = 4 * i.checked_sub(1).map_or(0, at) + 2 * at(i) + at(i + 1);
                (rule >> k) & 1
            })
            .collect();
    }
    let ones = c.iter().sum();
    c.push(ones);
    c
}

// bitrev: bit counting and reversing.

fn bitrev_cases(hidden: bool) -> Vec<Vec<u32>> {
    build(
        "bitrev",
        hidden,
        [vec![1, 6], vec![0]],
        || vec![vec![], vec![u32::MAX, 1 << 31, 0x8000_0001, 0x1234_5678]],
        |rng| (0..rng.next(21)).map(|_| any_u32(rng)).collect(),
    )
}

fn bitrev(input: &[u32]) -> Vec<u32> {
    input
        .iter()
        .flat_map(|&x| [x.count_ones(), x.reverse_bits(), x.trailing_zeros()])
        .collect()
}

// rotate: in-place rotation by reversing views.

fn rotate_cases(hidden: bool) -> Vec<Vec<u32>> {
    build(
        "rotate",
        hidden,
        [vec![2, 1, 2, 3, 4, 5], vec![0, 7]],
        || {
            vec![
                [vec![0], (1..41).collect()].concat(),
                [vec![39], (1..41).collect()].concat(),
                vec![1, 5, 6],
                [vec![20], (0..40).map(|i| i * 25).collect()].concat(),
            ]
        },
        |rng| {
            let len = 1 + rng.next(40);
            let mut v = vec![rng.next(len)];
            v.extend((0..len).map(|_| rng.next(1000)));
            v
        },
    )
}

fn rotate(input: &[u32]) -> Vec<u32> {
    let mut a = input[1..].to_vec();
    a.rotate_left(input[0] as usize);
    a
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake(text: &'static str, no_heap: bool) -> Task {
        Task {
            no_heap,
            ..task("fake", text, |_| vec![vec![1], vec![2]], |i| vec![i[0] * 2])
        }
    }

    #[test]
    fn text_checks_catch_mismatches() {
        let rows = "| 1 | 2 |\n| 2 | 4 |\n";
        assert!(check_text(&fake(rows, false)).is_ok());
        assert!(check_text(&fake("| 1 | 2 |\n| 2 | 5 |\n", false)).is_err());
        // The heap rule in the text must match the grader.
        let no_heap = format!("{rows}Do not use the heap.\n");
        let no_heap: &'static str = no_heap.leak();
        assert!(check_text(&fake(no_heap, false)).is_err());
        assert!(check_text(&fake(rows, true)).is_err());
        // A rule wrapped across lines still counts.
        let wrapped = format!("{rows}and do not use\n  the heap.\n");
        assert!(check_text(&fake(wrapped.leak(), false)).is_err());
        // The pilot confound: forbidding the heap with externs not marked no_heap.
        let bad = format!(
            "{no_heap}```\n#[cap(no_heap)] extern fn input_len() -> u32;\nextern fn output(v: u32);\n```\n"
        );
        let e = check_text(&fake(bad.leak(), true)).unwrap_err();
        assert!(e.contains("extern fn output"), "{e}");
        let good = format!("{no_heap}```\n#[cap(no_heap)]\nextern fn output(v: u32);\n```\n");
        assert!(check_text(&fake(good.leak(), true)).is_ok());
        let file = format!("{no_heap}```\n#![cap(no_heap)]\nextern fn output(v: u32);\n```\n");
        assert!(check_text(&fake(file.leak(), true)).is_ok());
    }

    #[test]
    fn bench_names_match_the_tasks() {
        let names: Vec<&str> = PUBLIC.iter().map(|t| t.name).collect();
        assert_eq!(names, BENCH);
    }

    #[test]
    #[should_panic(expected = "already exists")]
    fn registering_a_taken_name_panics() {
        static T: Task = task("ring", "", |_| vec![], |_| vec![]);
        register(&T);
    }
}
