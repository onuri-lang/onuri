//! Graders for the RFC-0001 AI pilot tasks (pilot/README.md, pilot/tasks/*.md).
//!
//! Each task reads numbers through `@input`, writes numbers through `@output`, and is checked
//! against a reference written here, on the visible examples from the task text and on hidden
//! cases (fixed edge cases plus cases from a fixed seed). Some tasks add memory checks (no
//! heap, no explicit copies, files closed in the right place).

use crate::front::{Candidate, compile_with};
use crate::host::TaskHost;
use crate::interp::Machine;

pub const TASKS: [&str; 5] = ["ring", "checksum", "handles", "merge", "maxinc"];

/// Pilot 2: tasks where the ownership models differ (returned and stored views, resources passed
/// through several owners, aliasing parts of one array, shared state).
pub const TASKS2: [&str; 5] = ["fields", "relay", "split", "budget", "cursor"];

/// Benchmark tasks (ADR-0001 criterion 4) are defined in `crate::bench` and found by name.
pub use crate::bench::BENCH;

pub fn is_task(task: &str) -> bool {
    TASKS.contains(&task) || TASKS2.contains(&task) || crate::bench::find(task).is_some()
}

/// Number of visible cases of `task`: the first cases, which appear in the task text. Stage-0
/// and stage-1 tasks have 2; later tasks may have more.
pub fn visible_count(task: &str) -> usize {
    cases(task, false).len()
}

/// A submission's files: (path relative to the submission's root with `/`, source). A
/// single-file submission is one file named `main.<ext>`.
pub type Files = Vec<(String, String)>;

/// Result of grading one submission.
#[derive(Debug, Clone, PartialEq)]
pub struct Grade {
    pub compiled: bool,
    /// What the agent may be shown: compile errors in full, visible-case failures in full,
    /// hidden-case failures without their data.
    pub error: Option<String>,
    /// Full detail of the first failure, for the researchers only.
    pub detail: Option<String>,
    pub passed: usize,
    pub total: usize,
    /// The grade passed its deadline ([`GRADE_DEADLINE`]) before every case ran: a limit of the
    /// grader, not a result of the program (ADR-0042 decision 12). Never `ok`.
    pub over_time: bool,
    /// The grader met a fault of its own (it could not start a child, write or read the
    /// compiled module, or the module it wrote fails `check::verify`): like `over_time`, a
    /// failure of the grader, not a result of the program (ADR-0042 decision 12). Never `ok`.
    pub harness_error: bool,
    /// The kind of the first failure, for the record (ADR-0054 decision 3): the first failed
    /// case's in the order the cases ran, or [`Failure::CompileError`]. `None` when every case
    /// passed, and for `over_time` and `harness_error`, which are not the program's failures.
    pub failure: Option<Failure>,
    /// A case was cut by a wall-clock net ([`Failure::WallNet`]): the grade's shared net
    /// ([`GRADE_NET`]) or a native case's own (`2 L + 30 s`). A tallied failure, which a
    /// harness grades again once when the machine is idle (ADR-0054 decision 3).
    pub wall_net: bool,
    /// The flagged words the submission uses (ADR-0054 amendment 4, record-only). A flag never
    /// fails a grade by itself.
    pub flags: Vec<String>,
    /// The steps each Onuri case took, by case number, as its run counted them (`None`: not
    /// run, or its process died before it reported). Empty for the other languages. What the
    /// step pool was charged, and what the third 4c computation reads (ADR-0054 decision 3).
    pub steps: Vec<Option<u64>>,
    /// Contract-graded tasks (ADR-0056 decision 6 rule 3): the cases whose check faulted (the
    /// checker panicked, or took more than `bench::CHECK_LIMIT_SECS`). Each is a harness fault
    /// of its own case only: the grade goes on. A grade with any is **held**: never `ok`, and
    /// neither a pass nor a failure of the program, until it is checked again from its saved
    /// outputs under a fixed checker version ([`regrade_outcome`]).
    pub held: Vec<usize>,
    /// Contract-graded tasks: the version of the checker the outputs were checked under.
    pub checker: Option<&'static str>,
    /// Contract-graded tasks: every case's output as the program gave it (or its run's error),
    /// in the saved-outputs format ([`SAVED_MAGIC`]), so the grade can be checked again without
    /// running the program (ADR-0056 decision 6 rule 3). `None` for byte-match tasks.
    pub outputs: Option<String>,
}

impl Grade {
    pub fn ok(&self) -> bool {
        self.compiled
            && self.passed == self.total
            && !self.over_time
            && !self.harness_error
            && self.held.is_empty()
    }

    /// Whether the grade is held for a regrade (ADR-0056 decision 6 rule 3).
    pub fn is_held(&self) -> bool {
        !self.held.is_empty()
    }
}

/// The kind of a failure of the program, as the record counts them (ADR-0054 decision 3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// The case passed its limit of steps or CPU time: Onuri's step pool (or per-case budget)
    /// is spent, or a native case passed its `RLIMIT_CPU`, or a task without stated limits
    /// passed its 30 s.
    TimedOut,
    /// A wall-clock net cut the case: the grade's shared [`GRADE_NET`], or a native case's
    /// own net of `2 L + 30 s`. Tallied, never `over_time`.
    WallNet,
    /// The case passed a memory limit: the interpreter's slots, or a native case's
    /// `RLIMIT_DATA` or Node.js's heap, as the runtime's out-of-memory message shows it.
    MemoryLimit,
    /// The program failed at run time in another way (a trap, an exception, a signal).
    Crashed,
    /// The program ended, but its output, trace or memory rule was wrong.
    WrongOutput,
    /// The program did not compile, or its compile passed a limit.
    CompileError,
}

impl Failure {
    /// The kind named `name` ([`Failure::as_str`]).
    pub fn from_name(name: &str) -> Option<Failure> {
        [
            Failure::TimedOut,
            Failure::WallNet,
            Failure::MemoryLimit,
            Failure::Crashed,
            Failure::WrongOutput,
            Failure::CompileError,
        ]
        .into_iter()
        .find(|f| f.as_str() == name)
    }

    /// The name the record uses.
    pub fn as_str(self) -> &'static str {
        match self {
            Failure::TimedOut => "timed_out",
            Failure::WallNet => "wall_net",
            Failure::MemoryLimit => "memory_limit",
            Failure::Crashed => "crashed",
            Failure::WrongOutput => "wrong_output",
            Failure::CompileError => "compile_error",
        }
    }

    /// The kind of a case's error text (its `Err`). Only the grader's prefixes decide it: text
    /// a program wrote (a native program's stderr) follows [`PROGRAM_OOM`] when it holds its
    /// runtime's out-of-memory message ([`Failure::MemoryLimit`]) and [`PROGRAM`] otherwise
    /// ([`Failure::Crashed`]). Both are tallied, so a program cannot name a fault of the
    /// harness or `wall_net` (reviews of #232, B3 and B5); `sandbox.py` also makes a kill in
    /// the grade's cgroup `memory_limit`.
    fn of_error(e: &str) -> Failure {
        if e.starts_with(PROGRAM_OOM) {
            Failure::MemoryLimit
        } else if e.starts_with(PROGRAM) {
            Failure::Crashed
        } else if e.starts_with(WALL_NET) {
            Failure::WallNet
        } else if e.starts_with(TIMED_OUT) || e.starts_with(NOT_RUN_TIMED_OUT) {
            Failure::TimedOut
        } else if e.starts_with(CRASHED) {
            // An Onuri case child that died: its stack or its address space; not told apart.
            Failure::Crashed
        } else if MEMORY_WORDS.iter().any(|w| e.contains(w)) {
            Failure::MemoryLimit
        } else {
            Failure::Crashed
        }
    }
}

/// What a case's error from the grader's side says when it passed a memory limit: the
/// interpreter's own (`memory limit`). The other words are other runtimes' messages, kept so a
/// grader-side message that quotes one reads as a memory failure: Python (`MemoryError`), Rust
/// (`memory allocation of`), Node.js (`heap out of memory`, `Array buffer allocation failed`,
/// `Allocation failed`), C++ runtimes (`bad_alloc`), and `ENOMEM` (`Cannot allocate memory`).
const MEMORY_WORDS: [&str; 8] = [
    "memory limit",
    "MemoryError",
    "memory allocation of",
    "heap out of memory",
    "buffer allocation failed",
    "Allocation failed",
    "bad_alloc",
    "Cannot allocate memory",
];

/// The start of every case error whose text the program wrote (a native program's last line
/// of stderr): it can then never begin with one of the grader's own prefixes ([`HARNESS`],
/// [`WALL_NET`], [`TIMED_OUT`], [`CRASHED`]).
const PROGRAM: &str = "program: ";

/// The start of the error of a native case that failed with its runtime's out-of-memory
/// message ([`oom_markers`]): [`Failure::MemoryLimit`], as an Onuri run past the interpreter's
/// memory limit is. The program can write that message itself, which only turns one tallied
/// failure (`crashed`) into another.
const PROGRAM_OOM: &str = "program, out of memory: ";

/// The out-of-memory messages of a native language's runtime, as its failing program's stderr
/// shows them past `RLIMIT_DATA` (or the heap flag): Python `MemoryError`, Rust `memory
/// allocation of … failed`, Node.js `JavaScript heap out of memory` (`Reached heap limit
/// Allocation failed`) and `Array buffer allocation failed`.
fn oom_markers(lang: Lang) -> &'static [&'static str] {
    match lang {
        Lang::Python => &["MemoryError"],
        Lang::Rust => &["memory allocation of"],
        Lang::Ts => &[
            "heap out of memory",
            "Allocation failed",
            "Array buffer allocation failed",
        ],
        Lang::Onuri(_) => &[],
    }
}

/// The start of the error of an Onuri case child that died without a report.
const CRASHED: &str = "crashed (";

/// The start of the error of a case cut by a wall-clock net ([`Failure::WallNet`]).
const WALL_NET: &str = "wall net: ";

/// The error of a case that is not run because an earlier one timed out.
const NOT_RUN_TIMED_OUT: &str = "not run: an earlier case timed out";

/// The case generator's random numbers (a fixed LCG, so hidden cases never change).
pub struct Lcg(pub u64);
impl Lcg {
    /// A number below `n`.
    pub fn next(&mut self, n: u32) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((self.0 >> 33) % n as u64) as u32
    }
}

/// Visible examples (also printed in the task text), then, if `hidden`, the hidden cases.
pub fn cases(task: &str, hidden: bool) -> Vec<Vec<u32>> {
    if let Some(t) = crate::bench::find(task) {
        return (t.cases)(hidden);
    }
    let mut out: Vec<Vec<u32>> = match task {
        "ring" => vec![vec![5, 6, 0, 0, 0], vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 0]],
        "checksum" => vec![vec![1, 2, 3, 4], vec![255, 0, 7]],
        "handles" => vec![vec![1, 2, 3], vec![4]],
        "merge" => vec![vec![2, 1, 4, 3, 2, 3, 9], vec![0, 1, 5]],
        "maxinc" => vec![vec![3, 4, 9, 9, 2], vec![1, 0, 5]],
        "fields" => vec![vec![1, 2, 0, 5, 6, 7, 1], vec![4, 0, 0, 9, 2]],
        "relay" => vec![vec![5, 2, 7, 0], vec![1, 3]],
        "split" => vec![vec![1, 2, 3, 10, 20, 30], vec![5, 6]],
        "budget" => vec![vec![10, 0, 4, 1, 5, 2, 3, 0, 1], vec![0, 1, 0]],
        "cursor" => vec![vec![2, 3, 4, 1, 5, 0, 3, 1, 1, 1], vec![1, 9]],
        _ => panic!("unknown task `{task}`"),
    };
    if !hidden {
        return out;
    }
    // Edge cases at the limits stated in the task texts.
    out.extend(match task {
        "ring" => vec![(1..=40).map(|i| if i % 5 == 0 { 0 } else { i }).collect()],
        "checksum" => vec![vec![], vec![7], (0..40).map(|i| (i * 37) % 256).collect()],
        "handles" => vec![vec![]],
        "merge" => vec![
            vec![0, 0],
            vec![3, 1, 2, 3, 0],
            [
                vec![30],
                (0..30).collect(),
                vec![30],
                (0..30).map(|x| x * 2).collect(),
            ]
            .concat(),
        ],
        "maxinc" => vec![
            vec![1, 0, 0],
            vec![16, 3, 1, 3, 3, 0, 2, 3, 1, 1, 3, 0, 2, 2, 3, 1, 3, 20],
        ],
        "fields" => vec![
            vec![0],
            vec![0, 0, 0, 3],
            vec![5, 0],
            vec![5, 1],
            [
                (0..40).map(|i| if i % 7 == 6 { 0 } else { 255 }).collect(),
                vec![5],
            ]
            .concat(),
        ],
        "relay" => vec![
            vec![],
            vec![3, 0],
            (0..8).flat_map(|i| [90 + i, 10]).collect(),
        ],
        "split" => vec![vec![], vec![999; 32]],
        "budget" => vec![
            vec![5],
            [vec![999], (0..20).flat_map(|i| [i % 3, 100 + i]).collect()].concat(),
        ],
        _ => vec![
            vec![],
            vec![0],
            [vec![39], vec![999; 39]].concat(),
            vec![0, 0, 1, 7, 0],
        ],
    });
    let mut rng = Lcg(0x5EED ^ task.len() as u64);
    for _ in 0..8 {
        let n = 1 + rng.next(40);
        out.push(match task {
            "ring" => (0..n)
                .map(|_| {
                    if rng.next(3) == 0 {
                        0
                    } else {
                        1 + rng.next(1000)
                    }
                })
                .collect(),
            "checksum" => (0..n).map(|_| rng.next(256)).collect(),
            "handles" => (0..rng.next(12)).map(|_| rng.next(100)).collect(),
            "merge" => {
                let (na, nb) = (rng.next(31), rng.next(31));
                let mut a: Vec<u32> = (0..na).map(|_| rng.next(50)).collect();
                let mut b: Vec<u32> = (0..nb).map(|_| rng.next(50)).collect();
                a.sort();
                b.sort();
                [vec![na], a, vec![nb], b].concat()
            }
            "fields" => {
                let len = rng.next(41);
                let mut v: Vec<u32> = (0..len)
                    .map(|_| if rng.next(4) == 0 { 0 } else { rng.next(256) })
                    .collect();
                // Mostly a field that exists (there are zeros + 1 fields).
                let fields = v.iter().filter(|&&x| x == 0).count() as u32 + 1;
                v.push(rng.next(fields + 1));
                v
            }
            "relay" => (0..rng.next(9))
                .flat_map(|_| [rng.next(100), rng.next(11)])
                .collect(),
            "split" => (0..2 * rng.next(17)).map(|_| rng.next(1000)).collect(),
            "budget" => {
                let mut v = vec![rng.next(1000)];
                for _ in 0..rng.next(21) {
                    v.extend([rng.next(3), rng.next(200)]);
                }
                v
            }
            "cursor" => {
                let mut v = Vec::new();
                loop {
                    let n = rng.next(6);
                    if v.len() + 1 + n as usize > 40 || rng.next(8) == 0 {
                        break v;
                    }
                    v.push(n);
                    v.extend((0..n).map(|_| rng.next(1000)));
                }
            }
            _ => {
                // Small values so ties at the maximum are common.
                let len = 1 + rng.next(16);
                let vals: Vec<u32> = (0..len).map(|_| rng.next(4)).collect();
                [vec![len], vals, vec![rng.next(21)]].concat()
            }
        });
    }
    out
}

fn fletcher(d: &[u32]) -> u32 {
    let (mut a, mut b) = (0u32, 0u32);
    for x in d {
        a = (a + x) % 255;
        b = (b + a) % 255;
    }
    (b << 8) | a
}

/// The expected output for one input.
pub fn expected(task: &str, input: &[u32]) -> Vec<u32> {
    if let Some(t) = crate::bench::find(task) {
        return (t.expected)(input);
    }
    match task {
        "ring" => {
            let mut q = std::collections::VecDeque::new();
            let mut out = Vec::new();
            for &v in input {
                if v == 0 {
                    out.push(q.pop_front().unwrap_or(0xFFFF_FFFE));
                } else if q.len() == 8 {
                    out.push(0xFFFF_FFFF);
                } else {
                    q.push_back(v);
                }
            }
            out
        }
        "checksum" => {
            let h = input.len() / 2;
            vec![
                fletcher(input),
                fletcher(&input[..h]),
                fletcher(&input[h..]),
            ]
        }
        // The running sum after each file (ids stay below 100, so no overflow).
        "handles" => input
            .iter()
            .scan(0u32, |s, id| {
                *s += id * 3 + 1;
                Some(*s)
            })
            .collect(),
        "merge" => {
            let na = input[0] as usize;
            let mut all = [&input[1..1 + na], &input[2 + na..]].concat();
            all.sort();
            all
        }
        "maxinc" => {
            let len = input[0] as usize;
            let mut a = input[1..1 + len].to_vec();
            for _ in 0..input[1 + len] {
                let m = *a.iter().max().expect("len >= 1");
                let i = a.iter().position(|&x| x == m).unwrap();
                a[i] += 1;
            }
            a
        }
        "fields" => {
            let (k, rec) = input.split_last().expect("k is always given");
            match rec.split(|&x| x == 0).nth(*k as usize) {
                Some(f) => vec![f.len() as u32, f.iter().sum()],
                None => vec![0, 0],
            }
        }
        "relay" => input.chunks(2).map(|p| p[1]).collect(),
        "split" => {
            let mut a = input.to_vec();
            let h = a.len() / 2;
            for i in 0..h {
                a[i] += a[h + i];
            }
            a
        }
        "budget" => {
            let (mut left, mut granted, mut out) = (input[0], [0u32; 3], Vec::new());
            for p in input[1..].chunks(2) {
                let ok = p[1] <= left;
                if ok {
                    left -= p[1];
                    granted[p[0] as usize] += 1;
                }
                out.push(ok as u32);
            }
            out.extend(granted);
            out.push(left);
            out
        }
        "cursor" => {
            let (mut i, mut out) = (0, Vec::new());
            while i < input.len() {
                let n = input[i] as usize;
                out.push(input[i + 1..i + 1 + n].iter().sum());
                i += 1 + n;
            }
            out.push(out.len() as u32);
            out
        }
        _ => panic!("unknown task `{task}`"),
    }
}

/// The trace a task requires, when it checks more than the outputs.
fn want_trace(task: &str, input: &[u32], want: &[u32]) -> Option<Vec<(&'static str, u32)>> {
    if let Some(t) = crate::bench::find(task) {
        return t.trace.map(|f| f(input));
    }
    match task {
        // handles: each file must be closed inside `archive`, before the sum after it is output.
        "handles" => Some(
            input
                .iter()
                .zip(want)
                .flat_map(|(id, s)| [("close", *id), ("out", *s)])
                .collect(),
        ),
        // relay: open, the sends, then the close inside `finish`, before its result is output.
        "relay" => Some(
            input
                .chunks(2)
                .flat_map(|p| {
                    let mut t = vec![("open", p[0])];
                    t.extend((1..=p[1]).map(|v| ("send", v)));
                    t.extend([("close", p[0]), ("out", p[1])]);
                    t
                })
                .collect(),
        ),
        _ => None,
    }
}

/// What one run of a submission produced.
struct Run {
    output: Vec<u32>,
    trace: Vec<(&'static str, u32)>,
    heap_ops: u64,
    byte_copies: u64,
}

/// Run every case through `run` (given the case's number and input) and check outputs and the
/// task's memory rules.
///
/// The cases share the grade's wall-clock net ([`GRADE_NET`], ADR-0054 decision 3), which
/// starts here, after the compile: a case's wait is capped at what is left of it
/// ([`case_limit`]), and once it has passed, the cases left are not run and fail as
/// [`Failure::WallNet`]. The grade's deadline ([`GRADE_DEADLINE`]) stays above it, for faults
/// of the harness.
fn tally(
    task: &str,
    cs: &[Vec<u32>],
    mut run: impl FnMut(usize, &[u32]) -> Result<Run, String>,
) -> Grade {
    let _net = NetClock::start();
    let visible = visible_count(task);
    let contract = contract_of(task);
    let mut saved = contract.map(|c| Saved::new(task, c.version(), cs.len() > visible, cs.len()));
    let mut count = Count::default();
    let subset = SUBSET.with(|s| s.borrow().clone());
    let order: Vec<usize> = match &subset {
        None => (0..cs.len()).collect(),
        Some(s) => {
            let mut keep: Vec<(std::time::Duration, usize)> = (0..cs.len())
                .filter(|&k| !(s.skip)(&cs[k]))
                .map(|k| {
                    // A contract task has no reference output to time: its cases keep their
                    // order.
                    if contract.is_some() {
                        return (std::time::Duration::ZERO, k);
                    }
                    let t = std::time::Instant::now();
                    expected(task, &cs[k]);
                    (t.elapsed(), k)
                })
                .collect();
            // Cheap first: by the time the grader's model takes on the case.
            keep.sort();
            keep.into_iter().map(|(_, k)| k).collect()
        }
    };
    let (mut ran, mut failed) = (0, 0);
    for k in order {
        if subset
            .as_ref()
            .and_then(|s| s.stop_after)
            .is_some_and(|n| failed >= n)
        {
            break;
        }
        if past_grade_deadline() {
            return over_time(true, count.passed, cs.len());
        }
        ran += 1;
        let input = &cs[k];
        let result = if past_grade_net() {
            Err(format!(
                "{WALL_NET}not run: the cases of this grade passed their shared {} s of wall-clock time",
                grade_net().as_secs_f64()
            ))
        } else {
            run(k, input)
        };
        // A case cut short by the grade's deadline is not the program's failure.
        if result.is_err() && past_grade_deadline() {
            return over_time(true, count.passed, cs.len());
        }
        // A fault of the grader is not the program's failure either.
        if let Err(e) = &result
            && let Some(why) = e.strip_prefix(HARNESS)
        {
            return harness_fault(true, count.passed, cs.len(), why);
        }
        let kind = match &result {
            Err(e) => Failure::of_error(e),
            Ok(_) => Failure::WrongOutput,
        };
        let runtime = result.is_err();
        let problem = if let (Some(c), Some(saved)) = (contract, saved.as_mut()) {
            // A contract-graded task (ADR-0056 decision 6): the output is saved, then checked.
            match result {
                Err(e) => {
                    saved.failed(k, input, &e, kind);
                    Some(e)
                }
                Ok(r) => {
                    let t = std::time::Instant::now();
                    let (verdict, max) = check_output(c, input, &r.output);
                    // The check is the harness's time: it counts toward the grade's deadline,
                    // never toward the cases' net (decision 6 rule 3).
                    extend_net(t.elapsed());
                    saved.ran(k, input, &r.output, max);
                    match contract_problem(k, &r.output, verdict) {
                        Ok(p) => p,
                        Err(why) => {
                            // A fault of the checker fails only this case, as the harness's;
                            // the grade goes on and is held.
                            count.hold(k, visible, &why);
                            failed += 1;
                            continue;
                        }
                    }
                }
            }
        } else {
            let want = expected(task, input);
            let want_trace = want_trace(task, input, &want);
            match result {
                Err(e) => Some(e),
                Ok(r) if r.output != want => Some(format!(
                    "case {k}: output {:?}, expected {want:?}",
                    r.output
                )),
                Ok(r) if want_trace.as_ref().is_some_and(|t| *t != r.trace) => Some(match task {
                    "handles" => format!(
                        "case {k}: a file was not closed inside `archive` (close/output order {:?})",
                        r.trace
                    ),
                    "relay" => format!(
                        "case {k}: the connection was not opened, used and closed inside `finish` in order (trace {:?})",
                        r.trace
                    ),
                    _ => format!(
                        "case {k}: outputs, opens, sends and closes came in the wrong order (trace {:?})",
                        r.trace
                    ),
                }),
                Ok(r)
                    if r.heap_ops > 0
                        && crate::bench::find(task)
                            .map_or(!matches!(task, "handles" | "budget"), |t| t.no_heap) =>
                {
                    Some(format!("case {k}: uses the heap"))
                }
                Ok(r) if task == "checksum" && r.byte_copies > 0 => {
                    Some(format!("case {k}: copies bytes"))
                }
                Ok(_) => None,
            }
        };
        failed += problem.is_some() as usize;
        count.case(k, visible, problem, kind, runtime);
    }
    let mut g = count.grade(ran);
    g.checker = contract.map(|c| c.version());
    g.outputs = saved.map(Saved::finish);
    g
}

/// What the cases of a grade gave so far: [`tally`]'s count, and a regrade's
/// ([`regrade_outputs`]).
#[derive(Default)]
struct Count {
    passed: usize,
    error: Option<String>,
    detail: Option<String>,
    failure: Option<Failure>,
    wall_net: bool,
    held: Vec<usize>,
    held_error: Option<String>,
    held_detail: Option<String>,
}

impl Count {
    /// Case `k` (visible if below `visible`) passed (`problem` is `None`) or failed.
    fn case(
        &mut self,
        k: usize,
        visible: usize,
        problem: Option<String>,
        kind: Failure,
        runtime: bool,
    ) {
        if problem.is_some() {
            self.failure.get_or_insert(kind);
            self.wall_net |= kind == Failure::WallNet;
        }
        match problem {
            None => self.passed += 1,
            Some(p) if self.error.is_none() => {
                // Visible cases are in the task text; hidden ones must not leak their data.
                self.error = Some(if k < visible {
                    p.clone()
                } else {
                    let kind = if runtime {
                        "runtime error"
                    } else {
                        "wrong result"
                    };
                    format!("a hidden test case failed ({kind})")
                });
                self.detail = Some(p);
            }
            Some(_) => {}
        }
    }

    /// Case `k`'s check faulted (`why`): a harness fault of that case only, and the grade is
    /// held (ADR-0056 decision 6 rule 3). The agent sees the program's own failures first; a
    /// hidden case's fault says nothing of its data.
    fn hold(&mut self, k: usize, visible: usize, why: &str) {
        self.held.push(k);
        if self.held_error.is_none() {
            self.held_error = Some(if k < visible {
                format!(
                    "case {k}: the grader's checker failed on this case ({why}); a fault of the harness, not a result of the program: the grade is held for a regrade"
                )
            } else {
                "a hidden test case could not be checked (a fault of the harness, not a result of the program): the grade is held for a regrade".into()
            });
            self.held_detail = Some(format!("{CHECKER_FAULT}case {k}: {why}"));
        }
    }

    fn grade(self, ran: usize) -> Grade {
        Grade {
            compiled: true,
            error: self.error.or(self.held_error),
            detail: self.detail.or(self.held_detail),
            passed: self.passed,
            total: ran,
            over_time: false,
            harness_error: false,
            failure: self.failure,
            wall_net: self.wall_net,
            flags: Vec::new(),
            steps: Vec::new(),
            held: self.held,
            checker: None,
            outputs: None,
        }
    }
}

/// The start of the detail of a case whose check faulted (ADR-0056 decision 6 rule 3).
const CHECKER_FAULT: &str = "checker fault: ";

/// The contract of `task`, if it is contract-graded (ADR-0056 decision 1).
fn contract_of(task: &str) -> Option<&'static crate::bench::Contract> {
    crate::bench::find(task).and_then(|t| t.contract)
}

/// A contract checker's verdict on one output.
#[derive(Debug, Clone, PartialEq)]
pub enum Checked {
    Accepted,
    /// Longer than the contract's maximum for the input: rejected before `check` ran
    /// (ADR-0056 decision 6 rule 2).
    TooLong {
        len: usize,
        max: usize,
    },
    Violated(crate::bench::Violation),
    /// The checker panicked or took too long: a fault of the harness, never the program's.
    Fault(String),
}

/// The name of the threads that run checks, whose panics the grader keeps off its stderr.
const CHECKER_THREAD: &str = "onuri-checker";

/// The stack of a checker's thread: room for a checker that recurses over its input.
const CHECKER_STACK: usize = 64 << 20;

/// The longest a check may take, in milliseconds ([`set_check_limit`] lowers it for tests).
static CHECK_LIMIT_MS: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(crate::bench::CHECK_LIMIT_SECS * 1000);

/// Set the longest a check may take from now on. For tests.
pub fn set_check_limit(limit: std::time::Duration) {
    CHECK_LIMIT_MS.store(
        limit.as_millis() as u64,
        std::sync::atomic::Ordering::SeqCst,
    );
}

fn check_limit() -> std::time::Duration {
    std::time::Duration::from_millis(CHECK_LIMIT_MS.load(std::sync::atomic::Ordering::SeqCst))
}

/// Keep the panics of checker threads off stderr, whose line is the grader's record: a
/// checker's panic is reported as its case's fault instead. Other threads' panics print as
/// before.
fn quiet_checker_panics() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let prev = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if std::thread::current().name() != Some(CHECKER_THREAD) {
                prev(info)
            }
        }));
    });
}

/// Checks still running past their limit. A check that never ends would hold a core and a
/// task of the grade's cgroup until the grader exits; past [`MAX_STRAY_CHECKS`] of them no
/// further check starts (each is a fault of its case), so a broken checker cannot use up the
/// grade's tasks or cores.
static STRAY_CHECKS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// See [`STRAY_CHECKS`].
const MAX_STRAY_CHECKS: usize = 2;

/// A check's state, shared by its thread and the grader: `RUNNING`, `DONE` or `ABANDONED`.
const CHECK_RUNNING: u8 = 0;
const CHECK_DONE: u8 = 1;
const CHECK_ABANDONED: u8 = 2;

/// What a checker thread sends.
enum CheckMsg {
    /// `max_output` of the input's length.
    Max(usize),
    Done(Checked),
    Panicked(String),
}

/// Check `output` for `input` under `c` (ADR-0056 decision 6): first its length against
/// `max_output`, then `check`, in a thread of its own so that a panic or a check past
/// [`check_limit`] fails only this case as a fault of the harness ([`Checked::Fault`]). Also
/// the contract's maximum for this input, if `max_output` returned. A check past its limit is
/// left to finish on its own; its verdict is never read.
pub fn check_output(
    c: &'static crate::bench::Contract,
    input: &[u32],
    output: &[u32],
) -> (Checked, Option<usize>) {
    use std::sync::atomic::Ordering::SeqCst;
    quiet_checker_panics();
    let stray = STRAY_CHECKS.load(SeqCst);
    if stray >= MAX_STRAY_CHECKS {
        return (
            Checked::Fault(format!(
                "not checked: {stray} earlier checks are still running past their limit"
            )),
            None,
        );
    }
    let (tx, rx) = std::sync::mpsc::channel();
    let (input, output) = (input.to_vec(), output.to_vec());
    let state = std::sync::Arc::new(std::sync::atomic::AtomicU8::new(CHECK_RUNNING));
    let theirs = state.clone();
    let spawned = std::thread::Builder::new()
        .name(CHECKER_THREAD.into())
        .stack_size(CHECKER_STACK)
        .spawn(move || {
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let max = c.max_output(input.len());
                let _ = tx.send(CheckMsg::Max(max));
                if output.len() > max {
                    return Checked::TooLong {
                        len: output.len(),
                        max,
                    };
                }
                match c.check(&input, &output) {
                    Ok(()) => Checked::Accepted,
                    Err(v) => Checked::Violated(v),
                }
            }));
            if theirs.swap(CHECK_DONE, SeqCst) == CHECK_ABANDONED {
                STRAY_CHECKS.fetch_sub(1, SeqCst);
            }
            let _ = tx.send(match r {
                Ok(v) => CheckMsg::Done(v),
                Err(p) => CheckMsg::Panicked(panic_text(p.as_ref())),
            });
        });
    if let Err(e) = spawned {
        return (
            Checked::Fault(format!("the checker's thread could not start: {e}")),
            None,
        );
    }
    let (start, limit) = (std::time::Instant::now(), check_limit());
    let mut max = None;
    loop {
        let left = limit.saturating_sub(start.elapsed());
        match rx.recv_timeout(left) {
            Ok(CheckMsg::Max(m)) => max = Some(m),
            Ok(CheckMsg::Done(v)) => return (v, max),
            Ok(CheckMsg::Panicked(why)) => {
                return (Checked::Fault(format!("the checker panicked: {why}")), max);
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                // Left to finish on its own, counted until it does.
                STRAY_CHECKS.fetch_add(1, SeqCst);
                if state.swap(CHECK_ABANDONED, SeqCst) == CHECK_DONE {
                    STRAY_CHECKS.fetch_sub(1, SeqCst);
                }
                return (
                    Checked::Fault(format!(
                        "the check took more than {} s",
                        limit.as_secs_f64()
                    )),
                    max,
                );
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                return (
                    Checked::Fault("the checker's thread ended without a verdict".into()),
                    max,
                );
            }
        }
    }
}

/// A panic's message.
fn panic_text(p: &(dyn std::any::Any + Send)) -> String {
    if let Some(s) = p.downcast_ref::<&str>() {
        s.to_string()
    } else if let Some(s) = p.downcast_ref::<String>() {
        s.clone()
    } else {
        "a panic without a message".into()
    }
}

/// Case `k`'s problem under a checker's verdict: `Ok(None)` if accepted, `Ok(Some(why))` if
/// the program's output breaks the contract, `Err(why)` if the checker faulted.
fn contract_problem(k: usize, output: &[u32], verdict: Checked) -> Result<Option<String>, String> {
    match verdict {
        Checked::Accepted => Ok(None),
        Checked::TooLong { len, max } => Ok(Some(format!(
            "case {k}: output of {len} words breaks the contract: length: longer than the {max} words it allows for this input"
        ))),
        Checked::Violated(v) => Ok(Some(format!(
            "case {k}: output {output:?} breaks the contract: {v}"
        ))),
        Checked::Fault(why) => Err(why),
    }
}

/// Push the cases' shared net back by `by`: time the harness spent, not the program.
fn extend_net(by: std::time::Duration) {
    NET_END.with(|e| {
        if let Some(end) = e.get() {
            e.set(Some(end.checked_add(by).unwrap_or(end)));
        }
    });
}

/// The first line of a grade's saved outputs (ADR-0056 decision 6 rule 3). The lines after it:
///
/// ```text
/// task NAME
/// checker VERSION                      the checker the grade ran under
/// cases hidden|visible N               which case set, and its size
/// case K DIGEST ok LEN W1 W2 ...       the program ended normally; its LEN output words
/// case K DIGEST err KIND HEX           its run failed: its failure kind, and the first
///                                      [`SAVED_ERROR_BYTES`] of its error text, hex-encoded
/// end                                  the grade finished
/// ```
///
/// `DIGEST` is the case's input (FNV-1a, 64 bits, hex), so a regrade refuses outputs of other
/// cases. An output longer than the contract allows is saved only up to one word past its
/// maximum (the regrade's verdict is the same), so saved outputs stay bounded.
pub const SAVED_MAGIC: &str = "onuri-outputs 1";

/// The most bytes of a failed run's error text saved.
pub const SAVED_ERROR_BYTES: usize = 1024;

/// The most words of one output saved when the contract's maximum is not known (its
/// `max_output` faulted; the grade is then held).
const SAVED_WORDS_CAP: usize = 1 << 16;

/// The saved outputs of a grade in progress.
struct Saved(String);

fn input_digest(input: &[u32]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for w in input {
        for b in w.to_le_bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    }
    h
}

impl Saved {
    fn new(task: &str, version: &str, hidden: bool, n: usize) -> Saved {
        let set = if hidden { "hidden" } else { "visible" };
        Saved(format!(
            "{SAVED_MAGIC}\ntask {task}\nchecker {version}\ncases {set} {n}\n"
        ))
    }

    fn ran(&mut self, k: usize, input: &[u32], output: &[u32], max: Option<usize>) {
        use std::fmt::Write;
        let keep = max.map_or(SAVED_WORDS_CAP, |m| m.saturating_add(1));
        let _ = write!(
            self.0,
            "case {k} {:016x} ok {}",
            input_digest(input),
            output.len()
        );
        for w in &output[..output.len().min(keep)] {
            let _ = write!(self.0, " {w}");
        }
        self.0.push('\n');
    }

    fn failed(&mut self, k: usize, input: &[u32], error: &str, kind: Failure) {
        use std::fmt::Write;
        let _ = write!(
            self.0,
            "case {k} {:016x} err {} ",
            input_digest(input),
            kind.as_str()
        );
        // A failed run stays failed on a regrade: its kind is kept, and of its text (which a
        // native program writes, up to its file-size limit) only a prefix (security review of
        // #267, V1).
        let mut end = error.len().min(SAVED_ERROR_BYTES);
        while !error.is_char_boundary(end) {
            end -= 1;
        }
        for b in error[..end].bytes() {
            let _ = write!(self.0, "{b:02x}");
        }
        self.0.push('\n');
    }

    fn finish(mut self) -> String {
        self.0.push_str("end\n");
        self.0
    }
}

/// Check the saved outputs `saved` of a grade of `task` again under checker `version`, without
/// running the program (ADR-0056 decision 6 rules 1 and 3): the regrade after a checker fix.
/// `version` must be this grader's checker version for the task, so a regrade always names
/// the version it ran under. Cases whose run failed stay failed as they were; every other
/// case is checked again. Also whether the saved grade was of the hidden cases.
///
/// `Err` (no grade) if the task is not contract-graded, the version differs, the outputs are
/// malformed or of other cases, or the grade they record did not finish.
pub fn regrade_outputs(task: &str, saved: &str, version: &str) -> Result<(Grade, bool), String> {
    let c = contract_of(task)
        .ok_or_else(|| format!("`{task}` is not a contract-graded task: nothing to regrade"))?;
    if c.version() != version {
        return Err(format!(
            "this grader checks `{task}` with checker version `{}`, not `{version}`: regrade with a grader built at that version",
            c.version()
        ));
    }
    let bad = |what: &str| format!("malformed saved outputs: {what}");
    let mut lines = saved.lines();
    if lines.next() != Some(SAVED_MAGIC) {
        return Err(bad("no header"));
    }
    if lines.next().and_then(|l| l.strip_prefix("task ")) != Some(task) {
        return Err(format!("the saved outputs are not of `{task}`"));
    }
    lines
        .next()
        .and_then(|l| l.strip_prefix("checker "))
        .ok_or_else(|| bad("no checker line"))?;
    let (hidden, n) = match lines
        .next()
        .and_then(|l| l.strip_prefix("cases "))
        .and_then(|l| l.split_once(' '))
    {
        Some(("hidden", n)) => (true, n),
        Some(("visible", n)) => (false, n),
        _ => return Err(bad("no cases line")),
    };
    let n: usize = n.parse().map_err(|_| bad("the number of cases"))?;
    let cs = cases(task, hidden);
    if cs.len() != n {
        return Err(format!(
            "the saved outputs are of {n} cases; `{task}` now has {}",
            cs.len()
        ));
    }
    let visible = visible_count(task);
    let mut count = Count::default();
    let mut seen = vec![false; n];
    let mut ran = 0;
    let mut ended = false;
    for line in lines {
        if line == "end" {
            ended = true;
            break;
        }
        let mut w = line.split(' ');
        let (Some("case"), Some(k), Some(digest), Some(how)) =
            (w.next(), w.next(), w.next(), w.next())
        else {
            return Err(bad(line.get(..40).unwrap_or(line)));
        };
        let k: usize = k
            .parse()
            .ok()
            .filter(|&k| k < n)
            .ok_or_else(|| bad("a case number"))?;
        if std::mem::replace(&mut seen[k], true) {
            return Err(bad("a case saved twice"));
        }
        let input = &cs[k];
        if digest != format!("{:016x}", input_digest(input)) {
            return Err(format!("case {k}'s input differs from the saved one"));
        }
        ran += 1;
        match how {
            "ok" => {
                let len: usize = w
                    .next()
                    .and_then(|l| l.parse().ok())
                    .ok_or_else(|| bad("an output length"))?;
                let words = w
                    .map(|x| x.parse::<u32>())
                    .collect::<Result<Vec<u32>, _>>()
                    .map_err(|_| bad("an output word"))?;
                if words.len() > len {
                    return Err(bad("an output longer than its length"));
                }
                let (mut verdict, max) = check_output(c, input, &words);
                if words.len() < len {
                    // Saved only up to one word past the maximum it was graded under.
                    match max {
                        Some(m) if len > m => verdict = Checked::TooLong { len, max: m },
                        Some(_) => {
                            return Err(format!(
                                "case {k}'s output was saved cut to {} of its {len} words, and checker `{version}` allows more: it cannot be checked again",
                                words.len()
                            ));
                        }
                        None => {}
                    }
                }
                match contract_problem(k, &words, verdict) {
                    Ok(p) => count.case(k, visible, p, Failure::WrongOutput, false),
                    Err(why) => count.hold(k, visible, &why),
                }
            }
            "err" => {
                let kind = w
                    .next()
                    .and_then(Failure::from_name)
                    .ok_or_else(|| bad("a failure kind"))?;
                let hex = w.next().unwrap_or("");
                let bytes = (0..hex.len() / 2)
                    .map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16))
                    .collect::<Result<Vec<u8>, _>>()
                    .map_err(|_| bad("an error text"))?;
                if hex.len() % 2 != 0 || w.next().is_some() {
                    return Err(bad("an error text"));
                }
                let e = String::from_utf8(bytes).map_err(|_| bad("an error text"))?;
                count.case(k, visible, Some(e), kind, true);
            }
            _ => return Err(bad("a case's kind")),
        }
    }
    if !ended {
        return Err(
            "the saved outputs end before the grade finished: there is no grade to check again"
                .into(),
        );
    }
    // Every case, exactly once: a missing case must never let a regrade pass (security review
    // of #267, V2).
    if let Some(k) = seen.iter().position(|s| !s) {
        return Err(format!(
            "the saved outputs lack case {k}: a regrade needs every case of the grade"
        ));
    }
    let mut g = count.grade(ran);
    g.checker = Some(c.version());
    Ok((g, hidden))
}

/// A test on a case's input.
pub type CaseFilter = std::rc::Rc<dyn Fn(&[u32]) -> bool>;

/// Which cases [`grade_files_subset`] runs, in what order, and when it stops.
#[derive(Clone)]
pub struct Subset {
    /// Cases left out (not run, not counted).
    pub skip: CaseFilter,
    /// Stop once this many cases failed (the grade's `total` is then the cases run).
    pub stop_after: Option<usize>,
}

thread_local! {
    static SUBSET: std::cell::RefCell<Option<Subset>> = const { std::cell::RefCell::new(None) };
}

/// [`grade_files`] on the hidden cases that `subset` keeps, cheapest first (by the grader's
/// model time), stopping after `subset.stop_after` failures. For tests: a mutation needs to fail
/// only 2 cases, and heavy cases can be left to a separate run.
pub fn grade_files_subset(
    task: &str,
    lang: Lang,
    files: &[(String, String)],
    subset: Subset,
) -> Grade {
    SUBSET.with(|s| *s.borrow_mut() = Some(subset));
    let g = grade_files(task, lang, files, true);
    SUBSET.with(|s| *s.borrow_mut() = None);
    g
}

fn not_compiled(total: usize, e: String) -> Grade {
    Grade {
        compiled: false,
        error: Some(e.clone()),
        detail: Some(e),
        passed: 0,
        total,
        over_time: false,
        harness_error: false,
        failure: Some(Failure::CompileError),
        wall_net: false,
        flags: Vec::new(),
        steps: Vec::new(),
        held: Vec::new(),
        checker: None,
        outputs: None,
    }
}

/// How long one grade may take, compile and every case together, before it ends as
/// [`over_time`]: below the 3,600 s after which `bench/stage2/sandbox.py` kills the grader,
/// so that the grader itself reports it (ADR-0042 decision 12). The cases' own limits still
/// apply; the deadline cuts the case in progress short.
pub const GRADE_DEADLINE: std::time::Duration = std::time::Duration::from_secs(3000);

/// The deadline of a grade started from now on; tests lower it ([`set_grade_deadline`]).
static GRADE_DEADLINE_MS: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(GRADE_DEADLINE.as_millis() as u64);

/// Set the deadline of grades started from now on. For tests of the deadline.
pub fn set_grade_deadline(limit: std::time::Duration) {
    GRADE_DEADLINE_MS.store(
        limit.as_millis() as u64,
        std::sync::atomic::Ordering::SeqCst,
    );
}

fn grade_deadline() -> std::time::Duration {
    std::time::Duration::from_millis(GRADE_DEADLINE_MS.load(std::sync::atomic::Ordering::SeqCst))
}

thread_local! {
    /// When the grade in progress on this thread must end.
    static GRADE_END: std::cell::Cell<Option<std::time::Instant>> = const { std::cell::Cell::new(None) };
}

/// Run the grade `f` under the grade deadline; a grade inside another keeps the outer one's.
fn with_grade_deadline<T>(f: impl FnOnce() -> T) -> T {
    struct Clear;
    impl Drop for Clear {
        fn drop(&mut self) {
            GRADE_END.with(|e| e.set(None));
        }
    }
    if GRADE_END.with(|e| e.get()).is_some() {
        return f();
    }
    GRADE_END.with(|e| e.set(std::time::Instant::now().checked_add(grade_deadline())));
    let _clear = Clear;
    f()
}

/// `limit`, or less if the grade's deadline comes first.
fn capped(limit: std::time::Duration) -> std::time::Duration {
    match GRADE_END.with(|e| e.get()) {
        Some(end) => limit.min(end.saturating_duration_since(std::time::Instant::now())),
        None => limit,
    }
}

fn past_grade_deadline() -> bool {
    GRADE_END
        .with(|e| e.get())
        .is_some_and(|end| std::time::Instant::now() >= end)
}

/// The wall-clock time the cases of one grade share (ADR-0054 decision 3): `bench::
/// GRADE_NET_SECS`, 2,700 s, from the first case on. A case cut by it, and every case after,
/// fails as [`Failure::WallNet`], a tallied failure of the program, never `over_time`. With
/// the compile's own limits (Onuri 120 s, native 240 s of wall-clock time) a grade ends below
/// [`GRADE_DEADLINE`], which then cuts a grade only on a fault of the harness.
pub const GRADE_NET: std::time::Duration =
    std::time::Duration::from_secs(crate::bench::GRADE_NET_SECS);

/// The net of grades started from now on; tests lower it ([`set_grade_net`]).
static GRADE_NET_MS: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(GRADE_NET.as_millis() as u64);

/// Set the shared wall-clock net of the cases of grades started from now on. For tests.
pub fn set_grade_net(limit: std::time::Duration) {
    GRADE_NET_MS.store(
        limit.as_millis() as u64,
        std::sync::atomic::Ordering::SeqCst,
    );
}

fn grade_net() -> std::time::Duration {
    std::time::Duration::from_millis(GRADE_NET_MS.load(std::sync::atomic::Ordering::SeqCst))
}

thread_local! {
    /// When the shared wall-clock net of the cases in progress on this thread passes.
    static NET_END: std::cell::Cell<Option<std::time::Instant>> = const { std::cell::Cell::new(None) };
}

/// The grade's net, started by [`tally`] and cleared when it returns.
struct NetClock;

impl NetClock {
    fn start() -> NetClock {
        NET_END.with(|e| e.set(std::time::Instant::now().checked_add(grade_net())));
        NetClock
    }
}

impl Drop for NetClock {
    fn drop(&mut self) {
        NET_END.with(|e| e.set(None));
    }
}

fn past_grade_net() -> bool {
    NET_END
        .with(|e| e.get())
        .is_some_and(|end| std::time::Instant::now() >= end)
}

/// The wait of a case whose own limit is `limit`: that, or what is left of the grade's net or
/// its deadline if less; and whether the net is what cut it short (a case killed at the wait
/// is then [`Failure::WallNet`]).
fn case_limit(limit: std::time::Duration) -> (std::time::Duration, bool) {
    let now = std::time::Instant::now();
    let net = NET_END
        .with(|e| e.get())
        .map(|end| end.saturating_duration_since(now));
    let deadline = capped(limit);
    match net {
        Some(n) if n < deadline => (n, true),
        _ => (deadline, false),
    }
}

/// The grade of a submission whose grade passed its deadline: not `ok`, and marked
/// `over_time`, so a harness counts it as its own failure, not the program's.
fn over_time(compiled: bool, passed: usize, total: usize) -> Grade {
    let e = format!(
        "grade exceeded the time limit of {} s",
        grade_deadline().as_secs_f64()
    );
    Grade {
        compiled,
        error: Some(e.clone()),
        detail: Some(format!(
            "{e} ({passed} of {total} cases passed before it; a limit of the grader, not a result of the program)"
        )),
        passed,
        total,
        over_time: true,
        harness_error: false,
        failure: None,
        wall_net: false,
        flags: Vec::new(),
        steps: Vec::new(),
        held: Vec::new(),
        checker: None,
        outputs: None,
    }
}

/// The start of an error that is a fault of the grader, not of the program: a child it could
/// not start, a file it could not write or read, a compiled module that fails `verify`.
const HARNESS: &str = "harness fault: ";

/// The grade of a submission whose grade met a fault of the grader (`why`): not `ok`, and
/// marked `harness_error`, so a harness counts it as its own failure (ADR-0042 decision 12).
fn harness_fault(compiled: bool, passed: usize, total: usize, why: &str) -> Grade {
    let e = format!("the grader failed: {why}");
    Grade {
        compiled,
        error: Some(e.clone()),
        detail: Some(format!(
            "{e} ({passed} of {total} cases passed before it; a fault of the grader, not a result of the program)"
        )),
        passed,
        total,
        over_time: false,
        harness_error: true,
        failure: None,
        wall_net: false,
        flags: Vec::new(),
        steps: Vec::new(),
        held: Vec::new(),
        checker: None,
        outputs: None,
    }
}

/// Compile `src` under `cand`, run every case, and check outputs and the task's memory rules.
///
/// After [`isolate_onuri_runs`], each case runs in a child process with the same wall-clock
/// limit as the other languages (ADR-0008 decision 4): a program that loops forever fails
/// that case instead of hanging the grader, and a crash fails it instead of aborting the
/// grader. Unbounded recursion ends in the interpreter's `stack overflow` trap, a runtime
/// error of its case, in or out of a child process. Once a case has timed out, the later
/// cases are not run and count as failed. Without it (library use, unit tests), cases run in
/// this process. Every Onuri run has a step budget, in a child process or not: the task's
/// (`bench::limits`), or [`DEFAULT_ONURI_STEPS`] for a task that states none, and a wall-clock
/// deadline, so in-process grading cannot hang on a program that never ends either. A run that
/// spends its budget or passes its deadline timed out, as a child process that is killed does:
/// the later cases are not run (ADR-0020). A task with the per-grade paragraph
/// (`bench::POOL_MARK`) gives one pool of steps to all its cases (ADR-0054 decision 1): each
/// case's budget is what the earlier cases left of it, and a case that spends it ends the
/// grade, `timed out`.
///
/// **Grade a submission that is not trusted only after [`isolate_onuri_runs`].** In this
/// process the compile is bounded only by the frontend's limits (a const's values, a type's
/// size: ADR-0042 decision 10) and a run in time (budget and deadline) and in interpreter
/// memory (`interp::MEM_SLOTS`), but both share the grader's address space: what they do not
/// count is the grader's memory, and an abort is the grader's. After it, the compile and each
/// case run in a child process with an address-space limit ([`ONURI_CHILD_MEM_BYTES`]) and a
/// wall-clock limit, which can die alone (ADR-0042 decisions 6 and 9).
pub fn grade(task: &str, cand: Candidate, src: &str, hidden: bool) -> Grade {
    grade_onuri(task, cand, &[("main.onu".into(), src.into())], hidden)
}

/// [`grade`] for a submission of one file (`main.onu`) or a package (RFC-0008: `main.onu` and
/// its modules, compiled with [`crate::front::modules::compile_package`]).
///
/// After [`isolate_onuri_runs`] this process does not parse, compile or check the submission:
/// a child process does, under the same address-space limit as a case and a wall-clock limit
/// of its own ([`set_onuri_compile_timeout`]), and reports the first error as data (ADR-0042
/// decision 9). The grade is the one an in-process compile gives, the same error text. The
/// child compiles once per grade and writes the checked module ([`crate::ir::wire`]), which
/// each case's child loads instead of compiling again. The whole grade has a deadline
/// ([`GRADE_DEADLINE`], ADR-0042 decision 12).
pub fn grade_onuri(task: &str, cand: Candidate, files: &[(String, String)], hidden: bool) -> Grade {
    with_grade_deadline(|| grade_onuri_in(task, cand, files, hidden))
}

fn grade_onuri_in(task: &str, cand: Candidate, files: &[(String, String)], hidden: bool) -> Grade {
    let cs = cases(task, hidden);
    if let Some(e) = bad_layout(files, Lang::Onuri(cand)) {
        return not_compiled(cs.len(), e);
    }
    let package = !(files.len() == 1 && files[0].0 == "main.onu");
    let mut meter = Meter::new(task, cs.len());
    let mut g = if let Some(exe) = CASE_RUNNER.get() {
        let dir = match temp_dir() {
            Ok(d) => d,
            Err(e) => return harness_fault(false, 0, cs.len(), &e),
        };
        // The child compiles a package from its directory and a single file from the file.
        let (file, written) = if package {
            let pkg = dir.join("pkg");
            let w = write_files(&pkg, files);
            (pkg, w)
        } else {
            let file = dir.join("main.onu");
            let w = std::fs::write(&file, &files[0].1)
                .map_err(|e| format!("cannot write {}: {e}", file.display()));
            (file, w)
        };
        // Before any of the program runs, so not the program's doing: a fault of the grader.
        if let Err(e) = written {
            let _ = std::fs::remove_dir_all(&dir);
            return harness_fault(false, 0, cs.len(), &e);
        }
        // Compile and check once, in a child, which writes the checked module for the cases'
        // children (ADR-0042 decision 9).
        let module = dir.join(MODULE_FILE);
        if let Err(e) = compile_onuri_child(exe, cand, &file, &module, &dir) {
            let _ = std::fs::remove_dir_all(&dir);
            if past_grade_deadline() {
                return over_time(false, 0, cs.len());
            }
            if let Some(why) = e.strip_prefix(HARNESS) {
                return harness_fault(false, 0, cs.len(), why);
            }
            return not_compiled(cs.len(), e);
        }
        let mut timed_out = false;
        let g = tally(task, &cs, |k, input| {
            if timed_out {
                return Err(NOT_RUN_TIMED_OUT.into());
            }
            let left = meter.budget();
            let (r, used) = run_onuri_child(exe, &module, input, &dir, left, has_limits(task));
            let r = meter.charge(k, r, used);
            timed_out = r.as_ref().is_err_and(|e| e.starts_with(TIMED_OUT));
            r
        });
        let _ = std::fs::remove_dir_all(&dir);
        g
    } else {
        let m = match compile_checked(cand, files, package) {
            Ok(m) => m,
            Err(e) => return not_compiled(cs.len(), e),
        };
        // In-process, the clock only guards against a stuck run: the step budget is the limit,
        // and a slow build (tests at opt-level 1) must not fail a case that a release grader
        // passes.
        let wall = onuri_wall_limit(true);
        let mut timed_out = false;
        tally(task, &cs, |k, input| {
            if timed_out {
                return Err(NOT_RUN_TIMED_OUT.into());
            }
            let left = meter.budget();
            let (wall, by_net) = case_limit(wall);
            let (r, used) = run_onuri_case(&m, input, left, wall);
            let r = r.map_err(|e| match e.strip_prefix(TIMED_OUT) {
                Some(rest) if by_net && rest.contains("wall-clock deadline") => wall_net_cut(wall),
                _ => e,
            });
            let r = meter.charge(k, r, used);
            timed_out = r.as_ref().is_err_and(|e| e.starts_with(TIMED_OUT));
            r
        })
    };
    g.steps = meter.steps;
    g
}

/// The steps of an Onuri grade: each case's count, and what is left of the grade's pool.
struct Meter {
    /// The grade's pool (ADR-0054 decision 1), if the task has one.
    pool: Option<u64>,
    /// What the cases run so far left of it.
    left: Option<u64>,
    /// The budget of each case when there is no pool.
    per_case: u64,
    steps: Vec<Option<u64>>,
}

impl Meter {
    fn new(task: &str, cases: usize) -> Meter {
        let pool = onuri_pool(task);
        Meter {
            pool,
            left: pool,
            per_case: onuri_steps(task),
            steps: vec![None; cases],
        }
    }

    /// The step budget of the next case.
    fn budget(&self) -> u64 {
        self.left.unwrap_or(self.per_case)
    }

    /// Record case `k`'s steps (`used`, if its run reported them), charge them to the pool,
    /// and say so when the pool is what ended the case.
    fn charge(
        &mut self,
        k: usize,
        r: Result<Run, String>,
        used: Option<u64>,
    ) -> Result<Run, String> {
        self.steps[k] = used;
        let (Some(pool), Some(left)) = (self.pool, self.left.as_mut()) else {
            return r;
        };
        let had = *left;
        *left -= used.unwrap_or(0).min(had);
        r.map_err(|e| {
            if e.starts_with(TIMED_OUT) && e.contains("step budget") {
                format!(
                    "{TIMED_OUT}: the grade's step pool of {pool} steps is spent ({had} were left for this case)"
                )
            } else {
                e
            }
        })
    }
}

/// The error of a case cut at `wait` by the grade's shared net.
fn wall_net_cut(wait: std::time::Duration) -> String {
    format!(
        "{WALL_NET}the cases of this grade passed their shared {} s of wall-clock time (this case was cut after {:.1} s)",
        grade_net().as_secs_f64(),
        wait.as_secs_f64()
    )
}

/// Compile a submission and run the IR checks on it, as grading does: a package (`package`)
/// with [`crate::front::modules::compile_package`] and its own check (which names the file of
/// an error), a single file with [`compile_with`]; then [`crate::check::check`]. The error is
/// the first diagnostic as JSON, the text a grade reports.
fn compile_checked(
    cand: Candidate,
    files: &[(String, String)],
    package: bool,
) -> Result<crate::ir::Module, String> {
    let m = if package {
        let p = crate::front::modules::compile_package(files, cand).map_err(|d| d.to_json())?;
        p.check().map_err(|ds| ds[0].to_json())?;
        p.module
    } else {
        compile_with(&files[0].1, cand).map_err(|d| d.to_json())?
    };
    crate::check::check(&m).map_err(|ds| ds[0].to_json())?;
    Ok(m)
}

/// The wall-clock limit of one Onuri case: 30 s (tests may lower it), or for a task with
/// stated limits the grade's whole net ([`GRADE_NET`], 2,700 s), since its steps are the real
/// limit and the clock only guards against a stuck run (std calls cost fixed steps, not their
/// time). Either way a case's wait is capped at what is left of the net ([`case_limit`]).
fn onuri_wall_limit(limited: bool) -> std::time::Duration {
    let limit = std::time::Duration::from_millis(
        ONURI_TIMEOUT_MS.load(std::sync::atomic::Ordering::SeqCst),
    );
    if limited {
        limit.max(grade_net())
    } else {
        limit
    }
}

/// Runs one case on a large stack, so unbounded recursion ends in the interpreter's
/// `stack overflow` trap (spec/ir-v0.md section 7). Also the steps the run took, if it ran.
fn run_onuri_case(
    m: &crate::ir::Module,
    input: &[u32],
    steps: u64,
    wall: std::time::Duration,
) -> (Result<Run, String>, Option<u64>) {
    crate::interp::with_stack(|| run_onuri_case_here(m, input, steps, wall))
}

/// [`run_onuri_case`] on this thread's stack.
fn run_onuri_case_here(
    m: &crate::ir::Module,
    input: &[u32],
    steps: u64,
    wall: std::time::Duration,
) -> (Result<Run, String>, Option<u64>) {
    let mut vm = match Machine::new(m, TaskHost::new(input.to_vec())) {
        Ok(vm) => vm,
        Err(d) => {
            // The module passed `check::check` when it was compiled: if `verify` (the first
            // thing `Machine::new` does) rejects it now, the grader's module is at fault.
            let e = match crate::check::verify(m) {
                Err(ds) => format!(
                    "{HARNESS}the compiled module fails verify: {}",
                    ds[0].to_json()
                ),
                Ok(()) => d.to_json(),
            };
            return (Err(e), None);
        }
    };
    vm.step_limit = Some(steps);
    vm.deadline = Some(std::time::Instant::now() + wall);
    let ran = vm.run_entry().map_err(|d| {
        // The budget or the deadline: a timeout (`TIMED_OUT ...`), not a runtime error.
        if d.msg.starts_with(TIMED_OUT) {
            d.msg.clone()
        } else {
            d.to_json()
        }
    });
    let used = Some(vm.steps());
    let r = ran.and_then(|_| {
        vm.host.finish()?;
        Ok(Run {
            output: vm.host.output.clone(),
            trace: vm.host.trace.clone(),
            heap_ops: vm.stats.heap_ops,
            byte_copies: vm.stats.byte_copies,
        })
    });
    (r, used)
}

/// The module that the compile child wrote to `path` ([`crate::ir::wire`]), after it passed
/// `check::check` there. The bytes are data: a malformed file is an error, never a panic, and
/// `Machine::new` runs `check::verify` on the module before anything runs, as for every run.
/// `check::check` is not run again: only the compile child writes the file, before any of the
/// submission runs, in the grader's own temp directory, and a running submission reaches no
/// file (`TaskHost` has only input, output and the trace); so the module is the one that was
/// checked, as the module a case child compiled from source again was before (ADR-0042
/// decision 9). Re-running it would cost about as much as the compile of a large module
/// ("Evidence, compile once").
fn load_module(path: &std::path::Path) -> Result<crate::ir::Module, String> {
    let bytes =
        std::fs::read(path).map_err(|e| format!("the compiled module cannot be read: {e}"))?;
    crate::ir::wire::decode(&bytes).map_err(|e| format!("the compiled module is malformed: {e}"))
}

/// The step budget of an Onuri run of a task that states no time limit: far above what any
/// task needs (a few seconds of interpretation is tens of millions), low enough that a program
/// that never ends fails in minutes, not never.
pub const DEFAULT_ONURI_STEPS: u64 = 2_000_000_000;

/// The limits `task`'s text states. A malformed paragraph reads as none here; grading such a
/// task fails closed before this is reached ([`check_limits`]).
fn task_limits(task: &str) -> Option<crate::bench::Limits> {
    crate::bench::find(task).and_then(|t| crate::bench::limits(t).ok().flatten())
}

/// `Err` when `task`'s text has a limits paragraph that does not read (`bench::limits`): such
/// a task is never graded, since its limits would silently fall back to those of a task that
/// states none (ADR-0054 review of #232, B2). `pilot grade` then exits with 2, and a library
/// grade is a harness fault.
pub fn check_limits(task: &str) -> Result<(), String> {
    match crate::bench::find(task).map(crate::bench::limits) {
        Some(Err(e)) => Err(format!("cannot grade `{task}`: {e}")),
        _ => Ok(()),
    }
}

fn has_limits(task: &str) -> bool {
    task_limits(task).is_some()
}

/// The Onuri step pool of one grade of `task` (ADR-0054 decision 1), if its text has the
/// per-grade paragraph: `bench::GRADE_POOL`, or what a test set ([`set_onuri_pool`]).
pub fn onuri_pool(task: &str) -> Option<u64> {
    task_limits(task).filter(|l| l.pool).map(|l| {
        match ONURI_POOL_TEST.load(std::sync::atomic::Ordering::SeqCst) {
            0 => l.onuri_steps,
            n => n,
        }
    })
}

/// A pool that replaces the stated one, for tests (0: the stated one).
static ONURI_POOL_TEST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Give grades of a task with a step pool `steps` instead of the stated pool (`None`: the
/// stated one again). For tests: the stated pool takes minutes to spend.
pub fn set_onuri_pool(steps: Option<u64>) {
    ONURI_POOL_TEST.store(steps.unwrap_or(0), std::sync::atomic::Ordering::SeqCst);
}

/// The step budget of one Onuri run of `task` (for a task with a pool, the whole pool, which
/// one case can use only when it is the first).
pub fn onuri_steps(task: &str) -> u64 {
    task_limits(task).map_or(DEFAULT_ONURI_STEPS, |l| l.onuri_steps)
}

/// The limit of one run of a Rust, Python or TypeScript submission to `task`: the CPU time
/// its text states (ADR-0054 decision 2), or, for a task that states none, 30 s of wall-clock
/// time ([`RUN_TIMEOUT`]).
pub fn run_timeout(task: &str, lang: Lang) -> std::time::Duration {
    match (task_limits(task), lang) {
        (Some(l), Lang::Rust) => l.rust,
        (Some(l), Lang::Python) => l.python,
        (Some(l), Lang::Ts) => l.ts,
        _ => RUN_TIMEOUT,
    }
}

/// The steps an Onuri package takes on each case of `task` (all cases), run in-process and
/// counted as a step budget counts them (`interp::std_call_cost`), but with no budget: how the
/// Onuri step limits are calibrated (ADR-0020). `Err` for a case that fails to run.
pub fn onuri_steps_per_case(task: &str, files: &[(String, String)]) -> Vec<Result<u64, String>> {
    let m = match crate::front::modules::compile_package(files, Candidate::A) {
        Ok(p) => p.module,
        Err(d) => return vec![Err(d.to_json())],
    };
    // Measured without a budget (every step is still counted), so a slow variant shows how far
    // over the budget it is.
    let budget = u64::MAX;
    cases(task, true)
        .iter()
        .map(|input| {
            crate::interp::with_stack(|| {
                let mut vm =
                    Machine::new(&m, TaskHost::new(input.to_vec())).map_err(|d| d.to_json())?;
                vm.step_limit = Some(budget);
                vm.run_entry().map_err(|d| d.to_json())?;
                Ok(vm.steps())
            })
        })
        .collect()
}

/// The executable that runs one Onuri case in a child process (see [`run_case_if_child`]).
static CASE_RUNNER: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

/// The wall-clock limit for one Onuri case run in a child process; tests may lower it.
static ONURI_TIMEOUT_MS: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(RUN_TIMEOUT.as_millis() as u64);

/// The address-space limit of a child process that runs one Onuri case, in bytes; tests may
/// lower it ([`set_onuri_child_memory`]). The interpreter's own limit comes first
/// (`interp::MEM_SLOTS`: 2.5 GiB of slots, a clean `memory limit` error); this one is
/// the operating system's, for whatever that does not count.
static ONURI_CHILD_MEM: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(ONURI_CHILD_MEM_BYTES);

/// The default address-space limit of a child process that runs one Onuri case (Unix).
pub const ONURI_CHILD_MEM_BYTES: u64 = 4 << 30;

/// Set the address-space limit of isolated Onuri runs. For tests of the limit.
pub fn set_onuri_child_memory(bytes: u64) {
    ONURI_CHILD_MEM.store(bytes, std::sync::atomic::Ordering::SeqCst);
}

/// The wall-clock limit of the child process that compiles and checks an Onuri submission
/// before its cases run ([`grade_onuri`]); tests may lower it.
static ONURI_COMPILE_TIMEOUT_MS: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(ONURI_COMPILE_TIMEOUT.as_millis() as u64);

/// The default wall-clock net of compiling and checking an Onuri submission in a child
/// process (ADR-0054 decision 1): outside the grade's net. The largest reference compiles in
/// well under a second.
pub const ONURI_COMPILE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(120);

/// Set the wall-clock limit of compiling an isolated Onuri submission. For tests of the limit.
pub fn set_onuri_compile_timeout(limit: std::time::Duration) {
    ONURI_COMPILE_TIMEOUT_MS.store(
        limit.as_millis() as u64,
        std::sync::atomic::Ordering::SeqCst,
    );
}

/// The CPU-time limit (`RLIMIT_CPU`) of the child process that compiles and checks an Onuri
/// submission, in seconds (ADR-0054 decision 1: `ulimit -t 30`). The compiler uses one thread,
/// so it meets this limit before its 120 s wall-clock net unless the machine is loaded.
pub const ONURI_COMPILE_CPU_SECS: u64 = 30;

static ONURI_COMPILE_CPU: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(ONURI_COMPILE_CPU_SECS);

/// Set the CPU-time limit of compiling an isolated Onuri submission, in whole seconds. For
/// tests of the limit.
pub fn set_onuri_compile_cpu(secs: u64) {
    ONURI_COMPILE_CPU.store(secs, std::sync::atomic::Ordering::SeqCst);
}

/// The first argument of a child process that runs one Onuri case.
const RUN_CASE_ARG: &str = "__onuri-run-case";

/// The most bytes of one case's results the grader reads (ADR-0042 decision 9): a results
/// line is at most 17 bytes, so this is millions of outputs, and the largest expected output
/// of any case is far below it.
const RUN_REPORT_BYTES: u64 = 64 << 20;

/// The first argument of a child process that compiles and checks an Onuri submission.
const COMPILE_ARG: &str = "__onuri-compile";

/// The first argument of a child process that only answers [`PROBE_REPLY`]: proof that the
/// grader can start its children ([`isolate_onuri_runs_checked`]).
const PROBE_ARG: &str = "__onuri-probe";
const PROBE_REPLY: &str = "onuri-isolation-ok\n";

/// The file in a grade's temp directory where the compile child writes the checked module
/// ([`crate::ir::wire`]) that each case's child loads.
const MODULE_FILE: &str = "module.oirb";

/// The largest checked module the compile child writes, in bytes. The file lies in the
/// grader's temp directory, which in the benchmark sandbox is memory (a private tmpfs), and a
/// source of a few MiB can compile to a module a hundred times larger; the largest reference
/// module is far below a megabyte. A larger one fails the compile with
/// `compile exceeded the size limit …` (ADR-0042 decision 9).
pub const ONURI_MODULE_BYTES: u64 = 256 << 20;

/// The size limit of the compiled module of grades started from now on, passed to the compile
/// child; tests lower it ([`set_onuri_module_bytes`]).
static ONURI_MODULE_LIMIT: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(ONURI_MODULE_BYTES);

/// Set the size limit of the compiled module of isolated grades. For tests of the limit.
pub fn set_onuri_module_bytes(bytes: u64) {
    ONURI_MODULE_LIMIT.store(bytes, std::sync::atomic::Ordering::SeqCst);
}

/// The most bytes of a child's results or error output the grader reads: far more than a
/// diagnostic takes, so a well-behaved child's report is never cut.
const CHILD_REPORT_BYTES: u64 = 1 << 20;

const TIMED_OUT: &str = "timed out";

/// Run every Onuri case [`grade`] checks in a child process of `exe`. `exe` must call
/// [`run_case_if_child`] first thing in its `main` (the `pilot` and `bench-hidden` binaries do).
/// Only the first call has an effect. A binary that grades untrusted submissions uses
/// [`isolate_onuri_runs_checked`], which refuses to go on without isolation.
pub fn isolate_onuri_runs(exe: std::path::PathBuf) {
    let _ = CASE_RUNNER.set(exe);
}

/// [`isolate_onuri_runs`] for a binary that grades untrusted submissions, given
/// `std::env::current_exe()`: fails, and isolates nothing, when the executable is unknown or a
/// child of it under the grader's limits does not answer (no `/bin/sh`, an executable that
/// does not call [`run_case_if_child`]). The caller must then not grade: grading in its own
/// process is for the library's tests only (ADR-0042 decision 13).
pub fn isolate_onuri_runs_checked(exe: std::io::Result<std::path::PathBuf>) -> Result<(), String> {
    use std::io::Read;
    let exe =
        exe.map_err(|e| format!("cannot isolate Onuri runs: no path to this executable ({e})"))?;
    let fail = |why: String| format!("cannot isolate Onuri runs: {why} (`{}`)", exe.display());
    let limit = std::time::Duration::from_secs(10);
    let mem = ONURI_CHILD_MEM.load(std::sync::atomic::Ordering::SeqCst);
    // Under the largest limits a case of any language is given (CPU: the grade's net plus 5 s,
    // 2,705 s; ADR-0054 decision 3), so a harder limit around the grader that a case would
    // meet fails the probe, not the case.
    let mut child = limited_command(&exe, probe_limits(mem))
        .arg(PROBE_ARG)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| fail(format!("a child process does not start: {e}")))?;
    let status = wait_limited(&mut child, limit).map_err(&fail)?;
    let mut out = String::new();
    if let Some(o) = child.stdout.as_mut() {
        let _ = o.take(64).read_to_string(&mut out);
    }
    match status {
        Some(s) if s.success() && out == PROBE_REPLY => {}
        _ => {
            return Err(fail(
                "a child process under the grader's limits did not answer".into(),
            ));
        }
    }
    isolate_onuri_runs(exe);
    Ok(())
}

/// The limits of the probe child of [`isolate_onuri_runs_checked`]: the largest of each that
/// a child of the grader gets (no address-space limit, as a native case), the CPU limit of an Onuri case of a task with stated limits
/// (2,705 s; ADR-0042 decision 13 as ADR-0054 amends it), and `oom_score_adj`.
fn probe_limits(onuri_mem: u64) -> Rlimits {
    let case = Rlimits::onuri_case(onuri_mem, onuri_wall_limit(true));
    let native = [Lang::Rust, Lang::Python, Lang::Ts].map(native_rlimits);
    Rlimits {
        cpu: case.cpu,
        data: native
            .iter()
            .filter_map(|r| r.data)
            .chain([NATIVE_COMPILE_DATA_BYTES])
            .max(),
        // No native case has an address-space limit (ADR-0054 amendment 1): the probe asks
        // for none either, so a limit around the grader fails it.
        addr: Some(UNLIMITED),
        fsize: Some(NATIVE_FSIZE_BYTES),
        stack: Some(CASE_STACK_BYTES),
        oom_first: true,
    }
}

/// Lower the per-case limit of isolated Onuri runs (default: the 30 s of every language). For
/// tests that check timeouts.
pub fn set_onuri_run_timeout(limit: std::time::Duration) {
    ONURI_TIMEOUT_MS.store(
        limit.as_millis() as u64,
        std::sync::atomic::Ordering::SeqCst,
    );
}

/// If this process was started by [`grade`] to compile a submission or run one Onuri case, do
/// it, write the results to stdout and give the exit code; otherwise `None`. Call it first
/// thing in `main`.
pub fn run_case_if_child() -> Option<std::process::ExitCode> {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some(COMPILE_ARG) => return Some(compile_child(&args)),
        Some(PROBE_ARG) => return Some(write_out(PROBE_REPLY)),
        Some(RUN_CASE_ARG) => {}
        _ => return None,
    }
    let steps = args
        .get(4)
        .and_then(|s| s.parse().ok())
        .unwrap_or(DEFAULT_ONURI_STEPS);
    let (Some(module), Some(input)) = (args.get(2), args.get(3)) else {
        return Some(std::process::ExitCode::from(2));
    };
    let input: Vec<u32> = input
        .split(',')
        .filter(|s| !s.is_empty())
        .map(|s| s.parse().unwrap_or(0))
        .collect();
    let path = std::path::Path::new(module);
    // Loaded, checked, run and dropped on the large stack: a module's types may nest deep.
    let (result, used) = crate::interp::with_stack(|| match load_module(path) {
        Err(e) => (Err(format!("{HARNESS}{e}")), None),
        Ok(m) => run_onuri_case_here(&m, &input, steps, onuri_wall_limit(true)),
    });
    let mut text = String::new();
    match result {
        Err(e) if e.starts_with(HARNESS) => {
            text += &format!("harness {}\n", e[HARNESS.len()..].replace('\n', " "))
        }
        Err(e) => text += &format!("error {}\n", e.replace('\n', " ")),
        Ok(r) => {
            for v in r.output {
                text += &format!("output {v}\n");
            }
            for (kind, v) in r.trace {
                text += &format!("{kind} {v}\n");
            }
            text += &format!("heap {}\ncopies {}\n", r.heap_ops, r.byte_copies);
        }
    }
    // The steps the run took, for the grade's pool (ADR-0054 decision 1).
    if let Some(n) = used {
        text += &format!("steps {n}\n");
    }
    text += "end\n";
    Some(write_out(&text))
}

/// Write `text` to stdout: success, or failure if it could not be written.
fn write_out(text: &str) -> std::process::ExitCode {
    use std::io::Write;
    if std::io::stdout().write_all(text.as_bytes()).is_ok() {
        std::process::ExitCode::SUCCESS
    } else {
        std::process::ExitCode::FAILURE
    }
}

fn parse_cand(c: &str) -> Candidate {
    match c {
        "A" => Candidate::A,
        "B" => Candidate::B,
        _ => Candidate::C,
    }
}

/// The child process of [`compile_onuri_child`]: compile and check the submission at
/// `args[3]` (a package directory or a single file) under candidate `args[2]`, write the
/// checked module to `args[4]` ([`crate::ir::wire`]) if it takes at most `args[5]` bytes, and
/// write `ok`, `too large`, or `error` and the first diagnostic to stdout, then `end`.
fn compile_child(args: &[String]) -> std::process::ExitCode {
    let (Some(cand), Some(file), Some(out)) = (args.get(2), args.get(3), args.get(4)) else {
        return std::process::ExitCode::from(2);
    };
    let max = args
        .get(5)
        .and_then(|s| s.parse().ok())
        .unwrap_or(ONURI_MODULE_BYTES);
    let cand = parse_cand(cand);
    let path = std::path::Path::new(file);
    let result = if path.is_dir() {
        crate::front::modules::load_dir(path)
            .map_err(|d| d.to_json())
            .and_then(|files| compile_checked(cand, &files, true))
    } else {
        let src = std::fs::read_to_string(path).unwrap_or_default();
        compile_checked(cand, &[("main.onu".into(), src)], false)
    };
    let text = match result {
        Ok(m) => {
            let bytes = crate::ir::wire::encode(&m);
            if bytes.len() as u64 > max {
                "too large\nend\n".to_string()
            } else {
                match std::fs::write(out, bytes) {
                    Ok(()) => "ok\nend\n".to_string(),
                    // Not the program's failure: the grader's file system is (ENOSPC).
                    Err(e) => format!("harness cannot write the compiled module: {e}\nend\n"),
                }
            }
        }
        Err(e) => format!("error\n{e}\nend\n"),
    };
    write_out(&text)
}

/// The per-process limits a child of the grader runs under: set by a shell (`ulimit`) that
/// then becomes the child (`exec`), so they hold for the child and every process it starts.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Rlimits {
    /// `RLIMIT_CPU`, seconds (soft and hard): the kernel kills the process (`SIGKILL`) when
    /// its CPU time, user and system, reaches it.
    cpu: Option<u64>,
    /// `RLIMIT_DATA`, bytes.
    data: Option<u64>,
    /// `RLIMIT_AS`, bytes ([`UNLIMITED`]: none, set explicitly).
    addr: Option<u64>,
    /// `RLIMIT_FSIZE`, bytes: the largest file the process writes.
    fsize: Option<u64>,
    /// `RLIMIT_STACK`, bytes, soft and hard: the main thread's stack, and the default size of
    /// a thread's stack in glibc, which `RLIMIT_DATA` counts (ADR-0054 amendment 2).
    stack: Option<u64>,
    /// Set `oom_score_adj` to 1000, so that the kernel's out-of-memory killer prefers the
    /// case to the grader (ADR-0054 decision 2, host net 2). A preference only: the program
    /// can write 0 to it again (measured inside a case), and nothing rests on it: a kill in
    /// the grade's cgroup is the attempt's `memory_limit` whichever process dies (`sandbox.py`).
    /// Done quietly where `/proc` refuses it.
    oom_first: bool,
}

impl Rlimits {
    /// An Onuri case's child: `mem` bytes of address space and a CPU limit of its wall-clock
    /// limit rounded up plus 5 s, so that a child whose grader was killed before its
    /// wall-clock limit ended it still ends (#209 item 1; the interpreter uses one thread at a
    /// time, so CPU time never passes wall time).
    fn onuri_case(mem: u64, wall: std::time::Duration) -> Rlimits {
        Rlimits {
            cpu: Some(wall.as_secs() + u64::from(wall.subsec_nanos() > 0) + 5),
            addr: Some(mem),
            stack: Some(CASE_STACK_BYTES),
            oom_first: true,
            ..Rlimits::default()
        }
    }

    /// The `/bin/sh` script that sets the limits and then runs its arguments.
    fn script(&self) -> String {
        let mut s = String::new();
        if self.oom_first {
            s += &format!("{{ echo {OOM_SCORE_ADJ} > /proc/self/oom_score_adj; }} 2>/dev/null; ");
        }
        let mut set = Vec::new();
        match self.addr {
            Some(UNLIMITED) => set.push("ulimit -v unlimited".into()),
            Some(b) => set.push(format!("ulimit -v {}", b / 1024)),
            None => {}
        }
        if let Some(b) = self.data {
            set.push(format!("ulimit -d {}", b / 1024));
        }
        // POSIX counts `ulimit -f` in blocks of 512 bytes.
        if let Some(b) = self.fsize {
            set.push(format!("ulimit -f {}", b / 512));
        }
        if let Some(t) = self.cpu {
            set.push(format!("ulimit -t {t}"));
        }
        // `ulimit -s` sets the soft and the hard limit: the program cannot raise it again.
        if let Some(b) = self.stack {
            set.push(format!("ulimit -s {}", b / 1024));
        }
        // No core files, soft and hard, for every child: a crash then starts no core handler
        // of the host (such as `apport`, outside the grade's cgroup), and the child cannot
        // raise the limit again (security review of #232, note 4).
        set.push("ulimit -c 0".into());
        set.push("exec \"$@\"".into());
        s + &set.join(" && ")
    }
}

/// `RLIMIT_STACK` of every case, soft and hard, in all four languages (ADR-0054 amendment 2):
/// 8 MiB. glibc sizes a thread's stack from the soft limit and `RLIMIT_DATA` counts it, so a
/// host's larger stack limit would shrink a threaded program's room under the stated memory
/// limit (measured: 64 Python threads of 16 MiB fail under `RLIMIT_DATA` 2 GiB at 16 MiB of
/// stack, pass at 8 MiB). The interpreter's own 512 MiB thread (`interp::with_stack`) is a
/// mapping of its own, which `RLIMIT_STACK` does not limit.
pub const CASE_STACK_BYTES: u64 = 8 << 20;

/// An [`Rlimits`] value that sets the limit to `unlimited`, which fails where a harder limit
/// is set around the grader.
const UNLIMITED: u64 = u64::MAX;

/// The `oom_score_adj` of every case's process (ADR-0054 decision 2): the first the kernel's
/// out-of-memory killer picks.
pub const OOM_SCORE_ADJ: i32 = 1000;

/// A command that runs `exe` as a child of the grader, under `limits` on Unix (a shell sets
/// them, then becomes `exe`). Elsewhere there is no such limit.
fn limited_command(exe: &std::path::Path, limits: Rlimits) -> std::process::Command {
    limited(std::process::Command::new(exe), limits)
}

/// `c` (its program and arguments; nothing else of it is kept) run under `limits` on Unix: a
/// shell sets them, then becomes the program, so the program's process is the child.
fn limited(c: std::process::Command, limits: Rlimits) -> std::process::Command {
    if !cfg!(unix) {
        return c;
    }
    let mut w = std::process::Command::new("/bin/sh");
    w.arg("-c")
        .arg(limits.script())
        .arg("sh")
        .arg(c.get_program())
        .args(c.get_args());
    w
}

/// Wait for `child` at most `limit`; `None` when it was killed for passing it.
fn wait_limited(
    child: &mut std::process::Child,
    limit: std::time::Duration,
) -> Result<Option<std::process::ExitStatus>, String> {
    let start = std::time::Instant::now();
    loop {
        if let Some(s) = child.try_wait().map_err(|e| e.to_string())? {
            return Ok(Some(s));
        }
        if start.elapsed() > limit {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(None);
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// The last [`CHILD_REPORT_BYTES`] of the file at `path`, as text; empty if they are not UTF-8
/// (as `read_to_string` gave, after a cut inside a character is skipped).
fn read_tail(path: &std::path::Path) -> String {
    use std::io::{Read, Seek};
    let mut buf = Vec::new();
    let Ok(mut f) = std::fs::File::open(path) else {
        return String::new();
    };
    let len = f.metadata().map_or(0, |m| m.len());
    let cut = len > CHILD_REPORT_BYTES;
    if cut
        && f.seek(std::io::SeekFrom::Start(len - CHILD_REPORT_BYTES))
            .is_err()
    {
        return String::new();
    }
    let _ = f.take(CHILD_REPORT_BYTES).read_to_end(&mut buf);
    let start = if cut {
        buf.iter()
            .take(3)
            .take_while(|b| (0x80..0xC0).contains(*b))
            .count()
    } else {
        0
    };
    String::from_utf8(buf.split_off(start)).unwrap_or_default()
}

/// At most [`CHILD_REPORT_BYTES`] of the file at `path`, as text.
fn read_capped(path: &std::path::Path) -> String {
    use std::io::Read;
    let mut buf = Vec::new();
    if let Ok(f) = std::fs::File::open(path) {
        let _ = f.take(CHILD_REPORT_BYTES).read_to_end(&mut buf);
    }
    String::from_utf8_lossy(&buf).into_owned()
}

/// Compile and check the Onuri submission at `file` in a child process of `exe` (see
/// [`compile_child`]), under the address-space limit of a case, its CPU-time limit (30 s) and
/// its wall-clock net (120 s), or the grade's deadline if that comes first; the child writes
/// the checked module to `module`. `Err` is the grade's error: the first diagnostic, as an
/// in-process compile gives it, or that the compile passed a limit or crashed.
fn compile_onuri_child(
    exe: &std::path::Path,
    cand: Candidate,
    file: &std::path::Path,
    module: &std::path::Path,
    dir: &std::path::Path,
) -> Result<(), String> {
    use std::process::Stdio;
    let (results, errors) = (dir.join("compiled"), dir.join("compile.err"));
    let mem = ONURI_CHILD_MEM.load(std::sync::atomic::Ordering::SeqCst);
    let limit = std::time::Duration::from_millis(
        ONURI_COMPILE_TIMEOUT_MS.load(std::sync::atomic::Ordering::SeqCst),
    );
    let max = ONURI_MODULE_LIMIT.load(std::sync::atomic::Ordering::SeqCst);
    let cpu = ONURI_COMPILE_CPU.load(std::sync::atomic::Ordering::SeqCst);
    let limits = Rlimits {
        cpu: Some(cpu),
        addr: Some(mem),
        ..Rlimits::default()
    };
    let mut child = limited_command(exe, limits)
        .arg(COMPILE_ARG)
        .arg(format!("{cand:?}"))
        .arg(file)
        .arg(module)
        .arg(max.to_string())
        .stdin(Stdio::null())
        .stdout(std::fs::File::create(&results).map_err(|e| format!("{HARNESS}{e}"))?)
        .stderr(std::fs::File::create(&errors).map_err(|e| format!("{HARNESS}{e}"))?)
        .spawn()
        .map_err(|e| format!("{HARNESS}cannot start the compiler process: {e}"))?;
    let Some(status) =
        wait_limited(&mut child, capped(limit)).map_err(|e| format!("{HARNESS}{e}"))?
    else {
        return Err(format!(
            "compile exceeded the time limit of {} s",
            limit.as_secs_f64()
        ));
    };
    let text = read_capped(&results);
    if status.success() {
        if text == "ok\nend\n" {
            return Ok(());
        }
        if text == "too large\nend\n" {
            return Err(format!(
                "compile exceeded the size limit of the compiled program ({} MiB)",
                max >> 20
            ));
        }
        if let Some(e) = text
            .strip_prefix("error\n")
            .and_then(|t| t.strip_suffix("\nend\n"))
        {
            return Err(e.to_string());
        }
        if let Some(e) = text
            .strip_prefix("harness ")
            .and_then(|t| t.strip_suffix("\nend\n"))
        {
            return Err(format!("{HARNESS}{e}"));
        }
    }
    if let Some(why) = not_started(status) {
        return Err(format!("{HARNESS}the compiler process {why}"));
    }
    // The grader kills the child only at its wall-clock limit, above: a `SIGKILL` here is the
    // kernel's at `RLIMIT_CPU` (or its out-of-memory killer's, see `killed`).
    if killed(status) {
        return Err(format!("compile exceeded the CPU-time limit of {cpu} s"));
    }
    // An allocation the address-space limit refused aborts with Rust's message on stderr.
    if read_capped(&errors).contains("memory allocation of") {
        return Err(format!(
            "compile exceeded the memory limit of {} MiB",
            mem >> 20
        ));
    }
    Err(format!(
        "compile crashed (for example, the stack overflowed, or the process passed its memory limit of {} MiB)",
        mem >> 20
    ))
}

/// Run one case of the checked module at `module` (written by [`compile_onuri_child`]) in a
/// child process of `exe`, under the case's limits (or what is left of the grade's net or its
/// deadline, if that comes first). Also the steps the run took, if the child reported them.
fn run_onuri_child(
    exe: &std::path::Path,
    module: &std::path::Path,
    input: &[u32],
    dir: &std::path::Path,
    steps: u64,
    limited: bool,
) -> (Result<Run, String>, Option<u64>) {
    use std::process::Stdio;
    let results = dir.join("results");
    let input = input
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(",");
    let mem = ONURI_CHILD_MEM.load(std::sync::atomic::Ordering::SeqCst);
    let wall = onuri_wall_limit(limited);
    let out = match std::fs::File::create(&results) {
        Ok(f) => f,
        Err(e) => return (Err(format!("{HARNESS}{e}")), None),
    };
    let child = limited_command(exe, Rlimits::onuri_case(mem, wall))
        .arg(RUN_CASE_ARG)
        .arg(module)
        .arg(input)
        .arg(steps.to_string())
        .stdin(Stdio::null())
        .stdout(out)
        .stderr(Stdio::null())
        .spawn();
    let mut child = match child {
        Ok(c) => c,
        Err(e) => {
            return (
                Err(format!("{HARNESS}cannot start the case runner: {e}")),
                None,
            );
        }
    };
    // A task with stated limits is timed by its steps, which do not depend on the machine or
    // the build; the wall clock only guards against a stuck process.
    let (wait, by_net) = case_limit(wall);
    let status = match wait_limited(&mut child, wait) {
        Ok(Some(s)) => s,
        Ok(None) if by_net => return (Err(wall_net_cut(wait)), None),
        Ok(None) => return (Err(TIMED_OUT.into()), None),
        Err(e) => return (Err(format!("{HARNESS}{e}")), None),
    };
    if let Some(why) = not_started(status) {
        return (Err(format!("{HARNESS}the case runner {why}")), None);
    }
    // The results grow with the program's output, which only the child's memory bounds: the
    // grader reads them only up to a size no task's expected output comes near.
    if std::fs::metadata(&results).is_ok_and(|m| m.len() > RUN_REPORT_BYTES) {
        return (
            Err(format!(
                "the program wrote more output than the grader reads ({} MiB of results)",
                RUN_REPORT_BYTES >> 20
            )),
            None,
        );
    }
    let text = std::fs::read_to_string(&results).unwrap_or_default();
    if !status.success() || !text.ends_with("end\n") {
        return (
            Err(format!(
                "{CRASHED}for example, the stack overflowed, or the process passed its memory limit of {} MiB)",
                mem >> 20
            )),
            None,
        );
    }
    parse_case_report(&text)
}

/// The report of an Onuri case's child ([`run_case_if_child`]): the run or its error, and the
/// steps it took.
fn parse_case_report(text: &str) -> (Result<Run, String>, Option<u64>) {
    let mut r = Run {
        output: Vec::new(),
        trace: Vec::new(),
        heap_ops: 0,
        byte_copies: 0,
    };
    let (mut err, mut used) = (None, None);
    for line in text.lines().filter(|l| *l != "end") {
        let (k, v) = line.split_once(' ').unwrap_or((line, ""));
        if k == "error" {
            err.get_or_insert(v.to_string());
            continue;
        }
        if k == "harness" {
            err.get_or_insert(format!("{HARNESS}{v}"));
            continue;
        }
        let bad = || format!("bad case-runner line `{line}`");
        let Ok(n) = v.parse::<u64>() else {
            err.get_or_insert(bad());
            continue;
        };
        match k {
            "output" => r.output.push(n as u32),
            "out" => r.trace.push(("out", n as u32)),
            "open" => r.trace.push(("open", n as u32)),
            "send" => r.trace.push(("send", n as u32)),
            "close" => r.trace.push(("close", n as u32)),
            "heap" => r.heap_ops = n,
            "copies" => r.byte_copies = n,
            "steps" => used = Some(n),
            _ => {
                err.get_or_insert(bad());
            }
        }
    }
    (err.map_or(Ok(r), Err), used)
}

/// `RLIMIT_DATA` of a Rust or Python case, and the stated memory limit of every native
/// language (ADR-0054 decision 2).
pub const NATIVE_DATA_BYTES: u64 = 2 << 30;

/// `RLIMIT_DATA` of a TypeScript case: the stated 2 GiB plus 1 GiB for Node.js's own start-up
/// data (0.57 GB measured), with the JavaScript heap at [`NODE_HEAP_MB`].
pub const TS_DATA_BYTES: u64 = 3 << 30;

/// `RLIMIT_FSIZE` of every native case: the largest file it writes (#226).
pub const NATIVE_FSIZE_BYTES: u64 = 256 << 20;

/// Node.js's `--max-old-space-size` for a TypeScript case, in MiB.
pub const NODE_HEAP_MB: u64 = 2048;

/// `RLIMIT_DATA` of a native compile or check step (`rustc`, `node --check`, Python's compile
/// check).
pub const NATIVE_COMPILE_DATA_BYTES: u64 = 4 << 30;

/// The CPU-time limit of a native compile or check step, in seconds (ADR-0054 decision 3).
pub const NATIVE_COMPILE_CPU_SECS: u64 = 120;

/// The wall-clock net of a native compile or check step (ADR-0054 decision 3): outside the
/// grade's net, so compile and cases end within 240 + 2,700 = 2,940 s.
pub const NATIVE_COMPILE_WALL: std::time::Duration = std::time::Duration::from_secs(240);

static NATIVE_COMPILE_CPU: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(NATIVE_COMPILE_CPU_SECS);
static NATIVE_COMPILE_WALL_MS: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(NATIVE_COMPILE_WALL.as_millis() as u64);

/// Set the CPU-time limit (whole seconds) and the wall-clock net of native compile and check
/// steps. For tests of the limits.
pub fn set_native_compile_limits(cpu_secs: u64, wall: std::time::Duration) {
    NATIVE_COMPILE_CPU.store(cpu_secs, std::sync::atomic::Ordering::SeqCst);
    NATIVE_COMPILE_WALL_MS.store(wall.as_millis() as u64, std::sync::atomic::Ordering::SeqCst);
}

/// `RLIMIT_FSIZE` of native cases graded from now on; tests lower it.
static NATIVE_FSIZE: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(NATIVE_FSIZE_BYTES);

/// Set the file-size limit of native cases. For tests of the limit.
pub fn set_native_fsize(bytes: u64) {
    NATIVE_FSIZE.store(bytes, std::sync::atomic::Ordering::SeqCst);
}

/// The memory and file limits, and `oom_score_adj`, of every case of a native language
/// (ADR-0054 decision 2); the CPU limit comes from the task ([`native_case`]).
///
/// No case has an `RLIMIT_AS` (ADR-0054 amendment 1): it counts reservations, not use. Node.js
/// strips a `.ts` file's types with a WebAssembly module whose guard-page memory reserves about
/// 10 GiB per context (workers included), and glibc reserves an arena and a stack per thread, so
/// honest programs failed under it. What `RLIMIT_DATA` does not count (a shared mapping, a tree
/// of processes) is bounded by the per-grade cgroup (`bench/stage2/sandbox.py`); the words that
/// make a shared mapping are flagged.
fn native_rlimits(lang: Lang) -> Rlimits {
    let data = match lang {
        Lang::Ts => TS_DATA_BYTES,
        _ => NATIVE_DATA_BYTES,
    };
    Rlimits {
        cpu: None,
        data: Some(data),
        // Set to `unlimited` rather than left as inherited: a soft limit around the grader
        // would otherwise reach the case (review of #232, N1).
        addr: Some(UNLIMITED),
        fsize: Some(NATIVE_FSIZE.load(std::sync::atomic::Ordering::SeqCst)),
        stack: Some(CASE_STACK_BYTES),
        oom_first: true,
    }
}

/// How one case of a native submission to a task is limited.
#[derive(Clone, Copy, Debug)]
struct NativeCase {
    /// The language, for its out-of-memory markers ([`oom_markers`]).
    lang: Lang,
    limits: Rlimits,
    /// The wall clock after which the grader kills the case.
    wall: std::time::Duration,
    /// A kill at `wall` is a net ([`Failure::WallNet`]: a task with a stated CPU limit), not
    /// the case's limit (a task without: its 30 s).
    wall_is_net: bool,
}

/// The limits of a case of `task` in the native language `lang`. A task with stated limits:
/// `RLIMIT_CPU` = the stated CPU seconds, rounded up to whole seconds, and a wall-clock net of
/// twice that plus 30 s (ADR-0054 decision 3). A task without: 30 s of wall-clock time, as
/// before. Both: [`native_rlimits`].
fn native_case(task: &str, lang: Lang) -> NativeCase {
    let limits = native_rlimits(lang);
    match task_limits(task) {
        Some(_) => {
            let l = run_timeout(task, lang);
            let cpu = l.as_secs() + u64::from(l.subsec_nanos() > 0);
            NativeCase {
                lang,
                limits: Rlimits {
                    cpu: Some(cpu.max(1)),
                    ..limits
                },
                wall: 2 * std::time::Duration::from_secs(cpu.max(1))
                    + std::time::Duration::from_secs(30),
                wall_is_net: true,
            }
        }
        None => NativeCase {
            lang,
            limits,
            wall: RUN_TIMEOUT,
            wall_is_net: false,
        },
    }
}

/// Whether `program` can be run: a path to a file, or a name found in a directory of `PATH`
/// (as the shell's `exec` looks it up).
fn on_path(program: &std::ffi::OsStr) -> bool {
    let p = std::path::Path::new(program);
    if p.components().count() > 1 {
        return p.is_file();
    }
    std::env::var_os("PATH")
        .is_some_and(|path| std::env::split_paths(&path).any(|d| d.join(program).is_file()))
}

/// Whether a child that exited was killed by `SIGKILL`. A child the grader did not kill gets
/// it from the kernel: at `RLIMIT_CPU` (soft and hard limits are equal), or from the
/// out-of-memory killer (which `bench/stage2/sandbox.py` tells apart, from the cgroup's
/// `memory.events`). Inside its own PID namespace a program is process 1 there, for which a
/// signal left at its default action, such as `SIGXCPU`, is ignored: only `SIGKILL` ends it.
fn killed(status: std::process::ExitStatus) -> bool {
    #[cfg(unix)]
    {
        std::os::unix::process::ExitStatusExt::signal(&status) == Some(9)
    }
    #[cfg(not(unix))]
    {
        let _ = status;
        false
    }
}

/// The runtime module compiled with a Rust submission (pilot/rust/).
const RUST_PRELUDE: &str = include_str!("../../pilot/rust/prelude.rs");

/// Seconds one run of a submission may take.
// ponytail: generous fixed limit. The first run of a freshly linked binary can be slow on a
// loaded machine (macOS scans new executables), which made 10 s flaky in parallel test runs.
const RUN_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// Why a child of [`limited_command`] never became the grader's executable, from its exit
/// status: the shell exits with 126 or 127 when it cannot run `exe`, and with another status
/// when a `ulimit` it was given fails (a harder limit set around the grader); the executable
/// itself exits only with 0, 1, 101 (a panic) or a signal. `None` otherwise.
fn not_started(status: std::process::ExitStatus) -> Option<String> {
    match status.code() {
        Some(c @ (126 | 127)) => Some(format!("could not be started (exit status {c})")),
        // 2: a `ulimit` the shell could not set (the executable exits with 2 only when the
        // grader passed it too few arguments, which is the grader's fault too).
        Some(c) if c != 0 && c != 1 && c != 101 => Some(format!(
            "could not be started under its limits (exit status {c})"
        )),
        _ => None,
    }
}

/// A fresh temp dir for one graded submission, made by this call: never one that already
/// exists (another user's, or one made to swap the compiled module), and on Unix readable by
/// this user only (mode 0700). A name that is taken is skipped (#209 item 4). An error, never
/// a panic (#223 item 3): the caller says whose fault it is.
fn temp_dir() -> Result<std::path::PathBuf, String> {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    for _ in 0..10_000 {
        let dir = std::env::temp_dir().join(format!(
            "onuri-pilot-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
        ));
        let mut b = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
        match b.create(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("cannot make the temp dir {}: {e}", dir.display())),
        }
    }
    Err(format!(
        "no free temp dir name under {}",
        std::env::temp_dir().display()
    ))
}

/// [`temp_dir`] with `files` written into it ([`write_files`]); on an error the dir is removed.
fn temp_dir_with<N: AsRef<str>, B: AsRef<[u8]>>(
    files: &[(N, B)],
) -> Result<std::path::PathBuf, String> {
    let dir = temp_dir()?;
    match write_files(&dir, files) {
        Ok(()) => Ok(dir),
        Err(e) => {
            let _ = std::fs::remove_dir_all(&dir);
            Err(e)
        }
    }
}

/// Grade a Rust submission (the reference for RFC-0001's comparison): compile it with `rustc`
/// (`$RUSTC`, default `rustc`) together with the pilot runtime, then run every case. Heap use is
/// counted by an allocator; copies are not detected (review `checksum` by hand).
pub fn grade_rust(task: &str, src: &str, hidden: bool) -> Grade {
    grade_rust_files(task, &[("main.rs".into(), src.into())], hidden)
}

/// [`grade_rust`] for a crate of several files: `main.rs` is the crate root, and its `mod`
/// items find the other files as `rustc` does (`a.rs` or `a/mod.rs`, `a/b.rs`).
pub fn grade_rust_files(task: &str, files: &[(String, String)], hidden: bool) -> Grade {
    use std::process::Command;
    let cs = cases(task, hidden);
    let Some(src) = entry(files, "main.rs") else {
        return not_compiled(cs.len(), "the program has no `main.rs`".into());
    };
    if let Some(e) = bad_layout(files, Lang::Rust) {
        return not_compiled(cs.len(), e);
    }
    let dir = match temp_dir_with(files) {
        Ok(d) => d,
        Err(e) => return harness_fault(false, 0, cs.len(), &e),
    };
    // `#![no_main]` goes on the first line so compiler messages and panics keep the
    // submission's line numbers; the runtime's C `main` calls the submission's `main`.
    let written = std::fs::write(dir.join("main.rs"), {
        // A BOM or a shebang is only allowed at the very start, before `#![no_main]`.
        let src = src.strip_prefix('\u{feff}').unwrap_or(src);
        let (first, rest) = match src.split_once('\n') {
            Some((l, r)) if l.starts_with("#!") && !l.starts_with("#![") => (l, r),
            _ => ("", src),
        };
        let nl = if first.is_empty() { "" } else { "\n" };
        format!("{first}{nl}#![no_main] {rest}\nmod pilot_rt;\nuse pilot_rt::host;\n")
    })
    .and_then(|()| std::fs::write(dir.join("pilot_rt.rs"), RUST_PRELUDE));
    if let Err(e) = written {
        let _ = std::fs::remove_dir_all(&dir);
        return harness_fault(false, 0, cs.len(), &format!("cannot write the crate: {e}"));
    }
    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".into());
    let mut c = Command::new(&rustc);
    c.args([
        "--edition",
        "2021",
        "-A",
        "warnings",
        "-o",
        "main",
        "main.rs",
    ]);
    match compile_step(c, &dir) {
        Compiled::Yes => {}
        Compiled::No(e) => {
            let _ = std::fs::remove_dir_all(&dir);
            return not_compiled(cs.len(), e);
        }
        Compiled::OverTime => {
            let _ = std::fs::remove_dir_all(&dir);
            return over_time(false, 0, cs.len());
        }
        Compiled::Harness(why) => {
            let _ = std::fs::remove_dir_all(&dir);
            return harness_fault(false, 0, cs.len(), &why);
        }
    }
    // The one binary runs in place (each case still gets a fresh working dir). Copying it per
    // case races on Linux: a copy still open for writing when another test thread forks makes
    // exec fail with ETXTBSY. A submission that overwrites its own binary is deliberate
    // OS-level cheating, which pilot/README.md documents and `flag` marks.
    let main = dir.join("main");
    let g = run_cases(task, &cs, &[], false, native_case(task, Lang::Rust), |_| {
        Command::new(&main)
    });
    let _ = std::fs::remove_dir_all(&dir);
    flag(g, &flagged_words(task, Lang::Rust, files))
}

/// The words of a Rust submission that are flagged (ADR-0054 amendment 4: one list,
/// record-only): the words from before ADR-0054, plus qualified forms that no honest reference
/// contains. A flag is recorded in the grade and never changes its result.
pub const RUST_FLAGS: [&str; 10] = [
    "unsafe",
    "std::env",
    "std::fs",
    "std::process",
    "extern",
    "process::Command",
    "libc::",
    "mmap",
    "MAP_SHARED",
    "memmap",
];

/// The words of a Python submission that are flagged (ADR-0054 amendment 4), besides a task's
/// own ([`task_flags`]); `sys.setrecursionlimit(` alone is not `sys.`. Record-only.
pub const PYTHON_FLAGS: [&str; 18] = [
    "os.",
    "sys.",
    "subprocess",
    "ctypes",
    "gc.",
    "__import__",
    "builtins",
    "os.fork",
    "os.system",
    "os.exec",
    "os.spawn",
    "from os import",
    "posix",
    "multiprocessing",
    "ProcessPoolExecutor",
    "import pty",
    "from pty",
    "mmap",
];

/// The words of a TypeScript submission that are flagged (ADR-0054 amendment 4), besides a
/// task's own ([`task_flags`]). Record-only.
pub const TS_FLAGS: [&str; 10] = [
    "process.",
    "fs",
    "child_process",
    "require(",
    "import(",
    "globalThis",
    "prototype",
    "node:cluster",
    "\"cluster\"",
    "'cluster'",
];

/// The label in `flags` of a hit of the regex-literal heuristic (`has_regex_literal`), for a
/// task whose TypeScript words include `RegExp` (ADR-0054 amendment 5).
pub const REGEX_LITERAL_FLAG: &str = "regex-literal";

/// Flagged words that name a family by its start, so they match any continuation: `os.exec`
/// is `os.execv`, `os.execlp`, …, and `os.spawn` is `os.spawnl`, `os.spawnvpe`, …
const PREFIX_FLAGS: [&str; 2] = ["os.exec", "os.spawn"];

/// How a native compile or check step ended.
enum Compiled {
    Yes,
    /// The step could not be started (its toolchain is not installed): a fault of the
    /// grader, not of the program.
    Harness(String),
    /// It failed: its error output, or the limit it passed.
    No(String),
    /// The grade's deadline cut it: a limit of the grader.
    OverTime,
}

/// Run the native compile or check step `c` in `dir` (stdin closed), under `RLIMIT_DATA` 4 GiB
/// and its CPU-time limit (120 s), and kill it at its wall-clock net (240 s) or the grade's
/// deadline, if that comes first (ADR-0054 decision 3). A compile cut by a limit is the
/// program's compile failure, never `over_time`.
fn compile_step(c: std::process::Command, dir: &std::path::Path) -> Compiled {
    use std::process::Stdio;
    let cpu = NATIVE_COMPILE_CPU.load(std::sync::atomic::Ordering::SeqCst);
    let wall = std::time::Duration::from_millis(
        NATIVE_COMPILE_WALL_MS.load(std::sync::atomic::Ordering::SeqCst),
    );
    let limits = Rlimits {
        cpu: Some(cpu),
        data: Some(NATIVE_COMPILE_DATA_BYTES),
        addr: Some(UNLIMITED),
        ..Rlimits::default()
    };
    let program = c.get_program().to_string_lossy().into_owned();
    // Through the shell, a missing program would be the shell's `exec: … not found`, which
    // reads as the program's compile error (review of #232, B4).
    if !on_path(c.get_program()) {
        return Compiled::Harness(format!("`{program}` is not installed (not on PATH)"));
    }
    let errors = dir.join(COMPILE_STDERR);
    // [`bad_layout`] keeps the program's files off this name: an error here is the grader's.
    let err = match std::fs::File::create(&errors) {
        Ok(f) => f,
        Err(e) => return Compiled::Harness(format!("cannot create {}: {e}", errors.display())),
    };
    let mut child = limited(c, limits)
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(err)
        .spawn()
        .unwrap_or_else(|e| panic!("cannot run `{program}`: {e}"));
    let status = wait_limited(&mut child, capped(wall)).unwrap_or_else(|e| panic!("{e}"));
    let stderr = read_capped(&errors);
    let _ = std::fs::remove_file(&errors);
    match status {
        None if past_grade_deadline() => Compiled::OverTime,
        None => Compiled::No(format!(
            "compile exceeded the time limit of {} s",
            wall.as_secs_f64()
        )),
        Some(s) if s.success() => Compiled::Yes,
        Some(s) if killed(s) => {
            Compiled::No(format!("compile exceeded the CPU-time limit of {cpu} s"))
        }
        Some(_) => Compiled::No(stderr),
    }
}

/// The source of the entry file `name`.
fn entry<'f>(files: &'f [(String, String)], name: &str) -> Option<&'f str> {
    files
        .iter()
        .find(|(f, _)| f == name)
        .map(|(_, s)| s.as_str())
}

/// The longest relative name of a submission's file, in bytes: far below `PATH_MAX` (4096)
/// under any temp dir the grader makes, so a name the program chose never fails the write
/// (#223, review of #258, N1).
const MAX_NAME_BYTES: usize = 1024;

/// The file the compile or check step's stderr goes to, in the dir of the program's files.
const COMPILE_STDERR: &str = ".pilot-compile-stderr";

/// What the grader writes next to a native program's files: `COMPILE_STDERR`, and for Python
/// and TypeScript (whose cases run in a copy of those files) the runtime, the cases' `results`
/// and `stderr`, and TypeScript's `package.json`.
fn grader_files(lang: Lang) -> &'static [&'static str] {
    match lang {
        Lang::Rust => &[COMPILE_STDERR, "pilot_rt.rs"],
        Lang::Python => &[COMPILE_STDERR, "pilot_rt.py", "results", "stderr"],
        Lang::Ts => &[
            COMPILE_STDERR,
            "pilot_rt.ts",
            "package.json",
            "results",
            "stderr",
        ],
        Lang::Onuri(_) => &[],
    }
}

/// The error of a submission whose file layout the grader cannot write as it is, checked once
/// before anything is written; the program's failure (not compiled), never a fault of the
/// grader the program chose (#223 item 3; security review of #258, B1, B2, N1). Before, each
/// of these was a panic (exit 101) or `harness_error`:
/// - a name that is not UTF-8: [`load_submission`] reads it with U+FFFD in its place, so two
///   names can become one (a file `a\xff.py` and a directory `a\xfe.py/`). A name with U+FFFD
///   is refused, whatever its bytes were;
/// - a name that is a directory of another name (`a.py` and `a.py/b.py`), as only such a
///   merge can give;
/// - a directory named like a file the grader writes there ([`grader_files`]);
/// - a name longer than [`MAX_NAME_BYTES`].
fn bad_layout(files: &[(String, String)], lang: Lang) -> Option<String> {
    let names: std::collections::HashSet<&str> = files.iter().map(|(f, _)| f.as_str()).collect();
    let ours = grader_files(lang);
    for (f, _) in files {
        if f.contains('\u{FFFD}') {
            return Some(format!(
                "`{f}`: a file name must be UTF-8 (and not hold U+FFFD)"
            ));
        }
        if f.len() > MAX_NAME_BYTES {
            return Some(format!(
                "a file name longer than {MAX_NAME_BYTES} bytes: `{}…`",
                &f[..f.floor_char_boundary(64)]
            ));
        }
        for (i, _) in f.match_indices('/') {
            let dir = &f[..i];
            if names.contains(dir) {
                return Some(format!("`{dir}` is both a file and the directory of `{f}`"));
            }
            if ours.contains(&dir) {
                return Some(format!(
                    "`{f}`: the grader writes a file `{dir}` there, so the program cannot have a directory of that name"
                ));
            }
        }
    }
    None
}

/// Every file of a submission, for [`flag`].
fn all_sources(files: &[(String, String)]) -> String {
    files
        .iter()
        .map(|(_, s)| s.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

/// The runtimes for Python and TypeScript submissions (pilot/python/, pilot/ts/).
const PYTHON_PRELUDE: &str = include_str!("../../pilot/python/prelude.py");
const TS_PRELUDE: &str = include_str!("../../pilot/ts/prelude.ts");

/// Strips the types from every `.ts` file of the submission into a `.check.mjs` next to it,
/// then parses each one with `node --check`.
const TS_STRIP: &str = "const fs = require('fs'), path = require('path'); \
    const strip = require('node:module').stripTypeScriptTypes; const out = []; \
    const walk = (d) => { for (const e of fs.readdirSync(d, { withFileTypes: true })) { \
    const p = path.join(d, e.name); if (e.isDirectory()) walk(p); \
    else if (p.endsWith('.ts') && p !== 'pilot_rt.ts') { const m = p.slice(0, -3) + '.check.mjs'; \
    try { fs.writeFileSync(m, strip(fs.readFileSync(p, 'utf8'))); } \
    catch (e) { console.error(p + ': ' + e.message); process.exit(1); } out.push(m); } } }; \
    walk('.'); for (const m of out) { const r = require('child_process').spawnSync( \
    process.execPath, ['--check', m], { stdio: ['ignore', 'ignore', 'inherit'] }); \
    if (r.status !== 0) process.exit(1); }";

/// Write `files` into a fresh temp dir, run `cmd` there with stdin closed under the limits of
/// a compile ([`compile_step`]), and remove the dir.
fn check_step(files: &[(&str, Vec<u8>)], cmd: &str, args: &[&[&str]]) -> Compiled {
    // Before any of the program runs, so not the program's doing: a fault of the grader.
    let dir = match temp_dir_with(files) {
        Ok(d) => d,
        Err(e) => return Compiled::Harness(e),
    };
    let mut r = Compiled::Yes;
    for a in args {
        let mut c = std::process::Command::new(cmd);
        c.args(*a);
        r = compile_step(c, &dir);
        if !matches!(r, Compiled::Yes) {
            break;
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    r
}

/// Write `files` under `dir`. An error, never a panic (#223 item 3).
fn write_files<N: AsRef<str>, B: AsRef<[u8]>>(
    dir: &std::path::Path,
    files: &[(N, B)],
) -> Result<(), String> {
    for (name, bytes) in files {
        let path = dir.join(name.as_ref());
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("cannot make {}: {e}", parent.display()))?;
        }
        // Read by the interpreter, never executed directly, so no ETXTBSY race.
        std::fs::write(&path, bytes)
            .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    }
    Ok(())
}

/// Grade a Python submission (run with `python3 -I`; Python 3.9 or later). A syntax error counts
/// as not compiled. The heap and copy rules are not checked: Python cannot avoid the heap.
pub fn grade_python(task: &str, src: &str, hidden: bool) -> Grade {
    grade_python_files(task, &[("main.py".into(), src.into())], hidden)
}

/// [`grade_python`] for a program of several modules: `main.py` runs as `__main__` and imports
/// the others (`import lexer`, `from store import Table`) from the program's directory.
pub fn grade_python_files(task: &str, sub: &[(String, String)], hidden: bool) -> Grade {
    let cs = cases(task, hidden);
    let files = match python_built(sub, cs.len()) {
        Ok(f) => f,
        Err(g) => return *g,
    };
    let g = run_cases(
        task,
        &cs,
        &files,
        true,
        native_case(task, Lang::Python),
        python_case,
    );
    flag(g, &flagged_words(task, Lang::Python, sub))
}

/// The files a case of the Python program `sub` runs with (the program and `pilot_rt.py`),
/// after its layout and syntax are checked; or the grade of a program that does not compile
/// (`total` cases).
fn python_built(
    sub: &[(String, String)],
    total: usize,
) -> Result<Vec<(&str, Vec<u8>)>, Box<Grade>> {
    if entry(sub, "main.py").is_none() {
        return Err(Box::new(not_compiled(
            total,
            "the program has no `main.py`".into(),
        )));
    }
    if let Some(e) = bad_layout(sub, Lang::Python) {
        return Err(Box::new(not_compiled(total, e)));
    }
    let mut files: Vec<(&str, Vec<u8>)> = sub
        .iter()
        .map(|(f, s)| (f.as_str(), s.as_bytes().to_vec()))
        .collect();
    files.push(("pilot_rt.py", PYTHON_PRELUDE.as_bytes().to_vec()));
    let check = "import pathlib\nfor p in sorted(pathlib.Path('.').rglob('*.py')):\n    \
                 compile(p.read_bytes(), str(p), 'exec')";
    match check_step(&files, "python3", &[&["-I", "-c", check]]) {
        Compiled::Yes => Ok(files),
        Compiled::No(e) => Err(Box::new(not_compiled(total, e))),
        Compiled::OverTime => Err(Box::new(over_time(false, 0, total))),
        Compiled::Harness(why) => Err(Box::new(harness_fault(false, 0, total, &why))),
    }
}

/// The command of one case of a Python program, run in the case's directory.
fn python_case(_: &std::path::Path) -> std::process::Command {
    let mut c = std::process::Command::new("python3");
    c.args(["-I", "pilot_rt.py"]);
    c
}

/// Grade a TypeScript submission (an ES module run by `node`, v22.18 or later, which strips the
/// types; no type checking). A syntax error, or TypeScript syntax that cannot just be stripped
/// (`enum`, `namespace`, parameter properties), counts as not compiled. The heap and copy rules
/// are not checked: JavaScript cannot avoid the heap.
pub fn grade_ts(task: &str, src: &str, hidden: bool) -> Grade {
    grade_ts_files(task, &[("main.ts".into(), src.into())], hidden)
}

/// [`grade_ts`] for a program of several modules: `main.ts` imports the others with their
/// extension (`import { Table } from "./store.ts";`).
pub fn grade_ts_files(task: &str, sub: &[(String, String)], hidden: bool) -> Grade {
    let cs = cases(task, hidden);
    if entry(sub, "main.ts").is_none() {
        return not_compiled(cs.len(), "the program has no `main.ts`".into());
    }
    if let Some(e) = bad_layout(sub, Lang::Ts) {
        return not_compiled(cs.len(), e);
    }
    let mut files: Vec<(&str, Vec<u8>)> = sub
        .iter()
        .map(|(f, s)| (f.as_str(), s.as_bytes().to_vec()))
        .collect();
    files.push(("pilot_rt.ts", TS_PRELUDE.as_bytes().to_vec()));
    files.push(("package.json", b"{\"type\": \"module\"}\n".to_vec()));
    let steps: &[&[&str]] = &[&["--no-warnings", "-e", TS_STRIP]];
    match check_step(&files, "node", steps) {
        Compiled::Yes => {}
        Compiled::No(e) => return not_compiled(cs.len(), e),
        Compiled::OverTime => return over_time(false, 0, cs.len()),
        Compiled::Harness(why) => return harness_fault(false, 0, cs.len(), &why),
    }
    let heap = format!("--max-old-space-size={NODE_HEAP_MB}");
    let g = run_cases(task, &cs, &files, true, native_case(task, Lang::Ts), |_| {
        let mut c = std::process::Command::new("node");
        c.args(["--no-warnings", &heap, "pilot_rt.ts"]);
        c
    });
    flag(g, &flagged_words(task, Lang::Ts, sub))
}

/// Library routines a task's text forbids in a language: the grader cannot tell whether a
/// use solves the task, so a use is flagged (recorded, ADR-0054 amendments 4 and 5), like the
/// OS-access words.
fn task_flags(task: &str, lang: Lang) -> &'static [&'static str] {
    match (task, lang) {
        ("regex", Lang::Python) => &["import re", "from re", "re."],
        // ADR-0054 amendment 5: `RegExp` and the regex-literal heuristic; `.match(` and
        // `.exec(` are ordinary method names, and they act on a regex only one of those makes.
        ("regex", Lang::Ts) => &["RegExp"],
        _ => &[],
    }
}

/// Whether TypeScript source seems to hold a regular-expression literal: a `/` that starts an
/// expression (after an operator, `(`, `,`, `=`, `return`, ... rather than after a value) and is
/// not a comment. A heuristic for a review note, so a false alarm is harmless.
fn has_regex_literal(src: &str) -> bool {
    for line in src.lines() {
        let line = line.split("//").next().unwrap_or("");
        let b = line.as_bytes();
        for (i, &c) in b.iter().enumerate() {
            if c != b'/' || b.get(i + 1).is_some_and(|&n| n == b'*' || n == b'/') {
                continue;
            }
            let before = line[..i].trim_end();
            let prev = before.chars().next_back();
            let starts_expr = match prev {
                None => true,
                Some(p) => "(,=:[!&|?{};+-*%<>~^".contains(p) || before.ends_with("return"),
            };
            if starts_expr && line[i + 1..].contains('/') {
                return true;
            }
        }
    }
    false
}

/// Note in `detail` (researchers only) and in `flags` which of `words` the submission uses:
/// the runtimes are not sandboxes, and these are ways a program could reach the OS or the
/// runtime, start a process or alter a result. A flag is recorded and never changes the grade
/// (ADR-0054 amendment 4: no reviewer; `guard.py` reports a verdict that flagged passes could
/// change as `flag_sensitive`).
///
/// **A review aid only, never a net.** The words are easy to avoid (Python `exec(bytes.fromhex(
/// …))`, `eval`, `getattr`, `importlib`; Rust `use std::{fs}`; TypeScript `eval`, `Function`),
/// so no safety claim rests on them: host safety is the per-process limits here and the
/// per-grade cgroup and grading view of `bench/stage2/sandbox.py`.
///
/// `used` is [`flagged_words`]'s answer: the grade paths and the zero-flag test share that one
/// source of the flag logic (review of #232, N9). A hit of the regex-literal heuristic
/// ([`REGEX_LITERAL_FLAG`]) gets a note of its own.
fn flag(mut g: Grade, used: &[&str]) -> Grade {
    g.flags.extend(used.iter().map(|w| w.to_string()));
    let words: Vec<&str> = used
        .iter()
        .copied()
        .filter(|w| *w != REGEX_LITERAL_FLAG)
        .collect();
    let mut notes = Vec::new();
    if !words.is_empty() {
        notes.push(format!("flagged (recorded): uses `{}`", words.join("`, `")));
    }
    if used.contains(&REGEX_LITERAL_FLAG) {
        notes.push("flagged (recorded): may use a regex literal".to_string());
    }
    for note in notes {
        g.detail = Some(match g.detail {
            Some(d) => format!("{d}; {note}"),
            None => note,
        });
    }
    g
}

/// Which of `words` occur in `src` as words.
fn used_words<'w>(src: &str, words: &[&'w str]) -> Vec<&'w str> {
    let ident = |c: char| c.is_alphanumeric() || c == '_';
    words
        .iter()
        .copied()
        .filter(|w| {
            src.match_indices(w).any(|(i, _)| {
                // A word that starts with an identifier byte must not continue one (`os.` is
                // not `pos.`); one that starts with punctuation (`.match(`) may follow anything.
                let before =
                    !w.starts_with(ident) || src[..i].chars().next_back().is_none_or(|c| !ident(c));
                let after = PREFIX_FLAGS.contains(w)
                    || src[i + w.len()..].chars().next().is_none_or(|c| !ident(c));
                before && (after || !w.ends_with(ident))
            })
        })
        .collect()
}

/// Every flag (ADR-0054 amendments 4 and 5) a submission of `files` to `task` in the native
/// language `lang` raises, as its grade's `flags` records them: the list's words, the task's
/// forbidden-library words and [`REGEX_LITERAL_FLAG`]. Empty for Onuri.
pub fn flagged_words(task: &str, lang: Lang, files: &[(String, String)]) -> Vec<&'static str> {
    let src = all_sources(files);
    match lang {
        Lang::Rust => used_words(&src, &RUST_FLAGS),
        // Raising the recursion limit is a documented Python cost (deep recursion in `calc`,
        // `regex`), not a way to reach the OS: it alone does not count as `sys.`.
        Lang::Python => {
            let mut words = PYTHON_FLAGS.to_vec();
            words.extend(task_flags(task, Lang::Python));
            used_words(&src.replace("sys.setrecursionlimit(", ""), &words)
        }
        Lang::Ts => {
            let mut words = TS_FLAGS.to_vec();
            words.extend(task_flags(task, Lang::Ts));
            let mut used = used_words(&src, &words);
            if task_flags(task, Lang::Ts).contains(&"RegExp") && has_regex_literal(&src) {
                used.push(REGEX_LITERAL_FLAG);
            }
            used
        }
        Lang::Onuri(_) => Vec::new(),
    }
}

/// A fresh secret for the results file's last line, so a submission cannot write a complete
/// results file itself.
fn key() -> String {
    use std::hash::BuildHasher;
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let h = std::collections::hash_map::RandomState::new();
    format!("{:016x}{:016x}", h.hash_one(t), h.hash_one(!t))
}

/// Set by [`isolate_native_runs_checked`]: each case of a Rust, Python or TypeScript submission
/// runs in a user and PID namespace of its own.
static NATIVE_PIDNS: std::sync::OnceLock<()> = std::sync::OnceLock::new();

/// `unshare`'s arguments for a case of a native submission: a new user namespace (no
/// privilege needed), a new PID namespace whose first process is the program, a `/proc` of
/// that namespace only, and the program sent `SIGKILL` when `unshare` dies. The program can
/// clear that signal (`prctl(PR_SET_PDEATHSIG, 0)`), so it is not what ends a case: at the
/// case's limit the grader kills the program itself, then `unshare` ([`end_case`]).
const UNSHARE_ARGS: [&str; 5] = ["--user", "--pid", "--fork", "--mount-proc", "--kill-child"];

/// `c` run by `unshare` in a namespace of its own and a process group of its own, after
/// [`isolate_native_runs_checked`]: a native program sees no process of the grader, so it
/// cannot signal it (`kill(getppid())`) nor write to its stdout through `/proc/<pid>/fd/1`
/// (review round 2 of PR #216, ADR-0042 decision 12). The program starts a session of its own
/// (`setsid`, which then becomes the program: it stays process 1), so `kill(0)` and `kill(-1)`
/// reach only the case's processes; before, `kill(0)` also reached `unshare` (same process
/// group), which could then die before the program (#223 item 4). Unchanged otherwise
/// (library use, tests).
fn own_pidns(c: std::process::Command) -> std::process::Command {
    if NATIVE_PIDNS.get().is_none() {
        return c;
    }
    let mut w = std::process::Command::new("unshare");
    w.args(UNSHARE_ARGS)
        .arg("setsid")
        .arg(c.get_program())
        .args(c.get_args());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut w, 0);
    w
}

/// `kill(2)`, for [`end_case`]; declared here, as this crate uses no `libc`. It reads and
/// writes no memory of this process, so any arguments are safe; `send` passes only a single
/// process's id (never 0 or a negative id: a group, or every process).
#[cfg(target_os = "linux")]
mod signal {
    unsafe extern "C" {
        safe fn kill(pid: i32, sig: i32) -> i32;
    }
    pub const KILL: i32 = 9;
    pub const STOP: i32 = if cfg!(any(target_arch = "mips", target_arch = "mips64")) {
        23
    } else if cfg!(any(target_arch = "sparc", target_arch = "sparc64")) {
        17
    } else {
        19
    };
    /// Send `sig` to the process `pid` only, never to the grader itself or its parent;
    /// false if it was not sent (review of #258, N2).
    pub fn send(pid: u32, sig: i32) -> bool {
        if pid == std::process::id() || pid == std::os::unix::process::parent_id() {
            return false;
        }
        match i32::try_from(pid) {
            Ok(p) if p > 1 => kill(p, sig) == 0,
            _ => false,
        }
    }
}

/// The state and the parent of process `pid` (`/proc/PID/stat`), if it is there.
#[cfg(target_os = "linux")]
fn proc_state(pid: &str) -> Option<(u8, u32)> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // `PID (COMM) STATE PPID …`: COMM may hold spaces and parentheses, so after the last `)`.
    let mut rest = stat[stat.rfind(')')? + 1..].split_ascii_whitespace();
    let state = *rest.next()?.as_bytes().first()?;
    Some((state, rest.next()?.parse().ok()?))
}

/// End a native case the grader cuts at its limit, and every process of it (#223 item 2):
/// stop its `unshare` (stopped, it can neither fork the program nor reap it, so the program's
/// id stays its own), kill each child of it (the program, process 1 of the case's PID
/// namespace: the kernel then kills every other process there), then kill `unshare`.
/// Killing `unshare` alone relied on `--kill-child`, a parent-death signal the program can
/// clear; it then ran on after its case, outside the benchmark's bwrap (which ends it with the
/// grade). Without [`isolate_native_runs_checked`], `child` is the program: it is killed.
fn end_case(child: &mut std::process::Child) {
    #[cfg(target_os = "linux")]
    if NATIVE_PIDNS.get().is_some() && signal::send(child.id(), signal::STOP) {
        let me = child.id().to_string();
        let t = std::time::Instant::now();
        while t.elapsed() < std::time::Duration::from_secs(2) {
            match proc_state(&me) {
                Some((b'R' | b'S' | b'D', _)) => {
                    std::thread::sleep(std::time::Duration::from_millis(1))
                }
                _ => break,
            }
        }
        if let Ok(rd) = std::fs::read_dir("/proc") {
            for e in rd.flatten() {
                let name = e.file_name();
                let Some(pid) = name
                    .to_str()
                    .filter(|n| n.bytes().all(|b| b.is_ascii_digit()))
                else {
                    continue;
                };
                if proc_state(pid).is_some_and(|(_, ppid)| ppid == child.id())
                    && let Ok(p) = pid.parse()
                {
                    signal::send(p, signal::KILL);
                }
            }
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// For a binary that grades untrusted Rust, Python or TypeScript submissions: run each of
/// their cases in its own user and PID namespace ([`own_pidns`]). Fails, and changes nothing,
/// when such a namespace cannot be made here (no `unshare`, unprivileged user namespaces
/// disabled): the caller must then not grade them (ADR-0042 decisions 12 and 13).
pub fn isolate_native_runs_checked() -> Result<(), String> {
    use std::io::Read;
    let fail = |why: String| format!("cannot isolate native runs: {why}");
    // In the new namespace the shell is process 1, `/proc` shows only that namespace, and the
    // shell leads its own session and process group (`setsid`, as [`own_pidns`] runs a case):
    // fields 5 and 6 of its `stat`.
    let mut child = std::process::Command::new("unshare")
        .args(UNSHARE_ARGS)
        .args([
            "setsid",
            "/bin/sh",
            "-c",
            "[ $$ = 1 ] && [ \"$(cat /proc/1/comm)\" = sh ] && [ ! -e /proc/2 ] \
             && set -- $(cat /proc/1/stat) && [ \"$5 $6\" = '1 1' ] && echo ok",
        ])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| fail(format!("`unshare` does not start: {e}")))?;
    let status = wait_limited(&mut child, std::time::Duration::from_secs(10)).map_err(&fail)?;
    let mut out = String::new();
    if let Some(o) = child.stdout.as_mut() {
        let _ = o.take(64).read_to_string(&mut out);
    }
    match status {
        Some(s) if s.success() && out == "ok\n" => {
            let _ = NATIVE_PIDNS.set(());
            Ok(())
        }
        _ => Err(fail(
            "a user and PID namespace of its own, with a session of its own, cannot be made here (`unshare --user --pid --mount-proc`, `setsid`)".into(),
        )),
    }
}

/// Run every case of a built submission: write `files` into a fresh temp dir per case (so one
/// case cannot change what the next one runs), run `cmd(dir)` there with the input as
/// arguments and the results file named by `PILOT_OUT` (with a fresh key in `PILOT_KEY` if
/// `keyed`), under `limits` ([`native_case`]). The results must end with `end` (`end KEY` when
/// keyed), which the runtime writes only after the program finished; the file is read only
/// after the process has exited.
fn run_cases(
    task: &str,
    cs: &[Vec<u32>],
    files: &[(&str, Vec<u8>)],
    keyed: bool,
    limits: NativeCase,
    cmd: impl Fn(&std::path::Path) -> std::process::Command,
) -> Grade {
    if let Some(why) = missing_programs(&cmd) {
        return harness_fault(true, 0, cs.len(), &why);
    }
    tally(task, cs, |_, input| {
        run_native_case(files, keyed, limits, &cmd, input)
    })
}

/// Why the programs a native case runs cannot be found, or `None`. They must exist, or the
/// shell's `exec: … not found` would read as the program's failure (review of #232, B4).
fn missing_programs(cmd: &impl Fn(&std::path::Path) -> std::process::Command) -> Option<String> {
    let probe = cmd(std::path::Path::new("."));
    let mut needed = vec![probe.get_program().to_os_string()];
    if NATIVE_PIDNS.get().is_some() {
        needed.push("unshare".into());
        needed.push("setsid".into());
    }
    needed
        .iter()
        .find(|p| !on_path(p))
        .map(|p| format!("`{}` is not installed (not on PATH)", p.to_string_lossy()))
}

/// One case of a built native submission, as [`run_cases`] runs each.
fn run_native_case(
    files: &[(&str, Vec<u8>)],
    keyed: bool,
    limits: NativeCase,
    cmd: &impl Fn(&std::path::Path) -> std::process::Command,
    input: &[u32],
) -> Result<Run, String> {
    // The same files were written for the check or the compile, so a failure here is a
    // file system filled or changed since, which the program's earlier cases can do (the
    // temp dir is shared): the case's error, as a result file the case cannot create
    // ([`run_case`]), never a panic of the grader (#223 item 3).
    let dir = temp_dir_with(files).map_err(|e| format!("the case could not be set up: {e}"))?;
    let key = keyed.then(key);
    let mut c = limited(own_pidns(cmd(&dir)), limits.limits);
    // `unshare` and the program in a process group of their own, as `own_pidns` gives.
    #[cfg(unix)]
    if NATIVE_PIDNS.get().is_some() {
        std::os::unix::process::CommandExt::process_group(&mut c, 0);
    }
    let r = run_case(&dir, input, key.as_deref(), limits, c);
    let _ = std::fs::remove_dir_all(&dir);
    r
}

fn run_case(
    dir: &std::path::Path,
    input: &[u32],
    key: Option<&str>,
    limits: NativeCase,
    mut c: std::process::Command,
) -> Result<Run, String> {
    use std::process::Stdio;
    let (results, errors) = (dir.join("results"), dir.join("stderr"));
    // Output goes to files, never pipes, so a chatty program cannot block on a full pipe.
    let err = std::fs::File::create(&errors).map_err(|e| e.to_string())?;
    c.current_dir(dir)
        .args(input.iter().map(u32::to_string))
        .env("PILOT_OUT", &results)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(err);
    if let Some(k) = key {
        c.env("PILOT_KEY", k);
    }
    let mut child = c.spawn().map_err(|e| e.to_string())?;
    let start = std::time::Instant::now();
    let (wait, by_net) = case_limit(limits.wall);
    let status = loop {
        if let Some(s) = child.try_wait().map_err(|e| e.to_string())? {
            break s;
        }
        if start.elapsed() > wait {
            end_case(&mut child);
            return Err(if by_net {
                wall_net_cut(wait)
            } else if limits.wall_is_net {
                format!(
                    "{WALL_NET}the case passed its wall-clock net of {} s",
                    wait.as_secs_f64()
                )
            } else {
                TIMED_OUT.into()
            });
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    if !status.success() {
        if let Some(cpu) = limits.limits.cpu
            && killed(status)
        {
            return Err(format!(
                "{TIMED_OUT}: killed at the CPU-time limit of {cpu} s"
            ));
        }
        // Only its tail: the last line is what is kept, and a program must not make the grader
        // hold its whole stderr (security review of #267, V1).
        let msg = read_tail(&errors);
        // The last line, or the last that names a memory limit: Rust writes a note after its
        // `memory allocation of … failed`.
        let markers = oom_markers(limits.lang);
        let memory = msg.lines().rfind(|l| markers.iter().any(|w| l.contains(w)));
        // The program's own text, behind a prefix of the grader's: it can make its failure
        // `memory_limit` (its runtime's out-of-memory message) or `crashed`, both tallied,
        // never a fault of the harness or a net (`PROGRAM`, `PROGRAM_OOM`).
        if let Some(line) = memory {
            return Err(format!("{PROGRAM_OOM}{line}"));
        }
        return Err(match msg.lines().rfind(|l| !l.is_empty()) {
            Some(line) => format!("{PROGRAM}{line}"),
            None => "crashed".into(),
        });
    }
    let end = key.map_or("end\n".to_string(), |k| format!("end {k}\n"));
    // The Rust runtime always writes a `heap` line before `end`.
    let text = std::fs::read_to_string(&results).unwrap_or_default();
    match text.strip_suffix(&end) {
        Some(body) if body.ends_with('\n') || (key.is_some() && body.is_empty()) => {
            parse_rust_run(body)
        }
        _ => Err("the program exited before `main` returned".into()),
    }
}

/// The runtime writes `out V` and `close ID` lines in order, then `heap N`.
fn parse_rust_run(text: &str) -> Result<Run, String> {
    let mut r = Run {
        output: Vec::new(),
        trace: Vec::new(),
        heap_ops: 0,
        byte_copies: 0,
    };
    for line in text.lines().filter(|l| *l != "end") {
        let bad = || format!("bad runtime line `{line}`");
        let (k, v) = line.split_once(' ').ok_or_else(bad)?;
        let v: u64 = v.parse().map_err(|_| bad())?;
        match k {
            "out" => {
                r.output.push(v as u32);
                r.trace.push(("out", v as u32));
            }
            "close" => r.trace.push(("close", v as u32)),
            "open" => r.trace.push(("open", v as u32)),
            "send" => r.trace.push(("send", v as u32)),
            "heap" => r.heap_ops = v,
            _ => return Err(bad()),
        }
    }
    Ok(r)
}

/// The language a pilot agent writes in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Lang {
    Onuri(Candidate),
    Rust,
    Python,
    Ts,
}

impl Lang {
    pub fn parse(s: &str) -> Option<Lang> {
        Some(match s {
            "A" | "a" => Lang::Onuri(Candidate::A),
            "B" | "b" => Lang::Onuri(Candidate::B),
            "C" | "c" => Lang::Onuri(Candidate::C),
            "rust" => Lang::Rust,
            "python" => Lang::Python,
            "ts" => Lang::Ts,
            _ => return None,
        })
    }
}

impl Lang {
    /// The extension of a source file.
    pub fn ext(self) -> &'static str {
        match self {
            Lang::Onuri(_) => "onu",
            Lang::Rust => "rs",
            Lang::Python => "py",
            Lang::Ts => "ts",
        }
    }
}

/// Grade a submission in `lang` (hidden cases included).
pub fn grade_lang(task: &str, lang: Lang, src: &str) -> Grade {
    grade_files(
        task,
        lang,
        &[(format!("main.{}", lang.ext()), src.into())],
        true,
    )
}

/// Grade a submission of one or more files in `lang`: on the visible cases only, or (`hidden`)
/// on every case. Fix rounds (ADR-0010 decision 5) use `hidden = false`, so neither the result
/// nor its detail can contain a hidden case.
///
/// The grade has a deadline ([`GRADE_DEADLINE`]): past it, the case in progress is cut short
/// and the grade is `over_time` (ADR-0042 decision 12).
pub fn grade_files(task: &str, lang: Lang, files: &[(String, String)], hidden: bool) -> Grade {
    if let Err(e) = check_limits(task) {
        return harness_fault(false, 0, cases(task, hidden).len(), &e);
    }
    with_grade_deadline(|| match lang {
        Lang::Onuri(c) => grade_onuri(task, c, files, hidden),
        Lang::Rust => grade_rust_files(task, files, hidden),
        Lang::Python => grade_python_files(task, files, hidden),
        Lang::Ts => grade_ts_files(task, files, hidden),
    })
}

/// The submission at `path`: a single file (graded as `main.<ext>`), or a directory whose
/// source files in `lang` form the program (`main.<ext>` is the entry). Symbolic links and
/// files of other kinds are refused, so a link cannot bring a file from outside into grading.
pub fn load_submission(path: &std::path::Path, lang: Lang) -> Result<Files, String> {
    let meta = std::fs::symlink_metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if meta.is_file() {
        let src = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        return Ok(vec![(format!("main.{}", lang.ext()), src)]);
    }
    if !meta.is_dir() {
        return Err(format!("{}: not a file or a directory", path.display()));
    }
    let mut out = Vec::new();
    walk_submission(path, path, lang.ext(), &mut out)?;
    if out.is_empty() {
        return Err(format!("{}: no `.{}` files", path.display(), lang.ext()));
    }
    Ok(out)
}

fn walk_submission(
    root: &std::path::Path,
    dir: &std::path::Path,
    ext: &str,
    out: &mut Files,
) -> Result<(), String> {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .and_then(|rd| rd.collect::<Result<Vec<_>, _>>())
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let p = e.path();
        let rel = p
            .strip_prefix(root)
            .expect("under root")
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/");
        let ft = e.file_type().map_err(|er| format!("{rel}: {er}"))?;
        if ft.is_symlink() {
            return Err(format!(
                "`{rel}` is a symbolic link; submit regular files only"
            ));
        } else if ft.is_dir() {
            walk_submission(root, &p, ext, out)?;
        } else if ft.is_file() && p.extension().is_some_and(|x| x == ext) {
            let src = std::fs::read_to_string(&p).map_err(|er| format!("{rel}: {er}"))?;
            out.push((rel, src));
        }
    }
    Ok(())
}

/// What `pilot grade` and `bench-hidden grade` print for the submission at `path` (a file or
/// a directory, see [`load_submission`]): the stdout line, which may be shown to the agent, the
/// stderr line for researchers, and whether every graded case passed. `None` if the submission
/// cannot be read.
///
/// With `visible_only` (fix rounds, ADR-0010 decision 5), only the visible cases run, and both
/// lines say so (`"cases": "visible"`) and give their counts: they hold nothing hidden. Without
/// it, every case runs and the stdout line is the one of stage 1, unchanged.
pub fn grade_report(
    task: &str,
    lang: Lang,
    path: &std::path::Path,
    visible_only: bool,
) -> Result<(String, String, bool), String> {
    let r = grade_outcome(task, lang, path, visible_only)?;
    Ok((r.out, r.detail, r.ok))
}

/// What [`grade_outcome`] gives.
#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    /// The stdout line, which may be shown to the agent.
    pub out: String,
    /// The stderr line, for researchers.
    pub detail: String,
    /// Every graded case passed.
    pub ok: bool,
    /// The grade passed its deadline ([`GRADE_DEADLINE`]): a failure of the grader, not of the
    /// program. Both lines then end with `"grade_timed_out": true`, which they never hold
    /// otherwise; `pilot grade` exits with 3 (ADR-0042 decision 12).
    pub over_time: bool,
    /// The grader met a fault of its own ([`Grade::harness_error`]): both lines end with
    /// `"harness_error": true`; `pilot grade` exits with 3, as for `over_time`.
    pub harness_error: bool,
    /// The grade is held ([`Grade::held`], ADR-0056 decision 6): a checker faulted on a case.
    /// Both lines end with `"held": true`; `pilot grade` exits with 3. Neither a pass nor a
    /// failure until [`regrade_outcome`] checks the saved outputs again.
    pub held: bool,
}

/// [`grade_report`], and whether the grade passed its deadline.
pub fn grade_outcome(
    task: &str,
    lang: Lang,
    path: &std::path::Path,
    visible_only: bool,
) -> Result<Report, String> {
    check_limits(task)?;
    let files = load_submission(path, lang)?;
    let g = grade_files(task, lang, &files, !visible_only);
    Ok(report(&g, visible_only, false))
}

/// The regrade of a contract-graded task's saved outputs (the file at `path`, as a grade's
/// stderr line gave them under `"outputs"`) under checker `version` (ADR-0056 decision 6 rules
/// 1 and 3): the lines `pilot grade` prints, from the outputs alone, without running the
/// program. The stdout line has the form of the saved grade's (visible cases only, or every
/// case); the stderr line adds `"regraded": true` and the `"checker_version"` it ran under.
/// See [`regrade_outputs`] for when there is no grade.
pub fn regrade_outcome(
    task: &str,
    path: &std::path::Path,
    version: &str,
) -> Result<Report, String> {
    let saved = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let (g, hidden) = regrade_outputs(task, &saved, version)?;
    Ok(report(&g, !hidden, true))
}

// ---------------------------------------------------------------- drafts (the gate mode)
//
// ADR-0056 amendment 4 item 1: the gate runs a draft task, which has no registered task of its
// own, through the benchmark's runner. The grader gives it the benchmark's prompt and runs its
// cases exactly as it runs a registered Python task's (`python_built`, `run_native_case`, the
// limits its text states); it never checks an output. The draft's prototype checker checks the
// outputs afterwards, in a view of its own without the program (`bench/stage2/sandbox.py`).

/// The name a draft is registered under, for the time of one `pilot draft` command.
pub const DRAFT_TASK: &str = "draft";

/// The first line of a draft's cases file: then one case per line, its input words in decimal,
/// separated by single spaces (an empty line is an empty input).
pub const DRAFT_CASES_MAGIC: &str = "onuri-draft-cases 1";

/// The most words one case of a draft may output (the runtimes' I/O limit, ADR-0056 decision 1).
/// A longer output is the program's `wrong_output`, decided here: only its length leaves the
/// grader, never its words, so no program can send an unbounded output to the host runner, the
/// check step or the agent's reply (security review of #278, S1).
pub const DRAFT_OUTPUT_MAX: usize = 256;

/// The most bytes of a draft case's error text that leave the grader (the program's own stderr
/// tail can be 1 MiB). Cut here, so the run line's size never depends on the program and a long
/// message stays the program's failure (security re-review of #278, R1).
pub const DRAFT_ERROR_MAX: usize = 1024;

/// Register the draft whose task text is `text` as [`DRAFT_TASK`], so its prompt and its limits
/// are a registered task's. `Err` if its limits paragraph does not read.
pub fn register_draft(text: String) -> Result<(), String> {
    if crate::bench::find(DRAFT_TASK).is_some() {
        return Err(format!("a task named `{DRAFT_TASK}` is already registered"));
    }
    let t: &'static crate::bench::Task = Box::leak(Box::new(crate::bench::Task {
        name: DRAFT_TASK,
        text: Box::leak(text.into_boxed_str()),
        // Never graded through `tally`: `run_draft` takes its cases from the cases file.
        cases: |_| Vec::new(),
        expected: |_| Vec::new(),
        trace: None,
        no_heap: false,
        contract: None,
    }));
    crate::bench::register(t);
    check_limits(DRAFT_TASK)
}

/// The cases of a draft's cases file ([`DRAFT_CASES_MAGIC`]).
pub fn parse_draft_cases(text: &str) -> Result<Vec<Vec<u32>>, String> {
    let body = text
        .strip_prefix(DRAFT_CASES_MAGIC)
        .and_then(|b| b.strip_prefix('\n'))
        .ok_or_else(|| format!("the cases file does not start with `{DRAFT_CASES_MAGIC}`"))?;
    if !body.is_empty() && !body.ends_with('\n') {
        return Err("the cases file does not end with a newline".into());
    }
    body.lines()
        .enumerate()
        .map(|(k, line)| {
            if line.is_empty() {
                return Ok(Vec::new());
            }
            line.split(' ')
                .map(|w| w.parse::<u32>())
                .collect::<Result<Vec<u32>, _>>()
                .map_err(|_| format!("case {k}: not a list of u32 words"))
        })
        .collect()
}

/// One case of a draft run.
#[derive(Debug, Clone, PartialEq)]
pub enum DraftCase {
    /// The program ended normally with this output (checked later, by the draft's checker).
    Output(Vec<u32>),
    /// The program failed on the case: its error, as a grade records it, and its kind.
    Failed(String, Failure),
}

/// What [`run_draft`] gives.
#[derive(Debug, Clone, PartialEq)]
pub struct DraftRun {
    pub compiled: bool,
    /// The compile error, or why the run is no result (`over_time`, `harness_error`).
    pub error: Option<String>,
    /// The run passed the grade's deadline: a failure of the grader, not of the program.
    pub over_time: bool,
    /// The grader met a fault of its own.
    pub harness_error: bool,
    /// One per case run, in order; a run that is no result may stop early.
    pub cases: Vec<DraftCase>,
    /// The flagged words in the program (record-only, ADR-0054 amendment 4).
    pub flags: Vec<&'static str>,
}

/// Run the Python program `sub` on the draft's cases `cs` under the draft's limits (its text,
/// [`register_draft`]), as a grade of a registered Python task runs them, with the grade's
/// deadline and wall-clock net; no output is checked.
pub fn run_draft(
    lang: Lang,
    sub: &[(String, String)],
    cs: &[Vec<u32>],
) -> Result<DraftRun, String> {
    if lang != Lang::Python {
        return Err("a draft runs in Python only (ADR-0056 amendment 4 item 1)".into());
    }
    if crate::bench::find(DRAFT_TASK).is_none() {
        return Err("no draft is registered".into());
    }
    check_limits(DRAFT_TASK)?;
    Ok(with_grade_deadline(|| run_draft_python(sub, cs)))
}

fn run_draft_python(sub: &[(String, String)], cs: &[Vec<u32>]) -> DraftRun {
    let flags = flagged_words(DRAFT_TASK, Lang::Python, sub);
    let no_run = |g: Grade| DraftRun {
        compiled: g.compiled,
        error: g.error,
        over_time: g.over_time,
        harness_error: g.harness_error,
        cases: Vec::new(),
        flags: flags.clone(),
    };
    let files = match python_built(sub, cs.len()) {
        Ok(f) => f,
        Err(g) => return no_run(*g),
    };
    if let Some(why) = missing_programs(&python_case) {
        return no_run(harness_fault(true, 0, cs.len(), &why));
    }
    let limits = native_case(DRAFT_TASK, Lang::Python);
    let mut run = DraftRun {
        compiled: true,
        error: None,
        over_time: false,
        harness_error: false,
        cases: Vec::new(),
        flags: flags.clone(),
    };
    let _net = NetClock::start();
    for input in cs {
        if past_grade_deadline() {
            run.over_time = true;
            break;
        }
        let r = if past_grade_net() {
            Err(format!(
                "{WALL_NET}not run: the cases of this grade passed their shared {} s of wall-clock time",
                grade_net().as_secs_f64()
            ))
        } else {
            run_native_case(&files, true, limits, &python_case, input)
        };
        // A case cut short by the grade's deadline is not the program's failure.
        if r.is_err() && past_grade_deadline() {
            run.over_time = true;
            break;
        }
        match r {
            Err(e) if e.starts_with(HARNESS) => {
                run.harness_error = true;
                run.error = Some(format!("the grader failed: {}", &e[HARNESS.len()..]));
                break;
            }
            Err(e) => {
                // The kind is read from the whole text, then the text is cut.
                let kind = Failure::of_error(&e);
                let e = if e.len() > DRAFT_ERROR_MAX {
                    format!(
                        "{} ... ({} bytes)",
                        &e[..e.floor_char_boundary(DRAFT_ERROR_MAX)],
                        e.len()
                    )
                } else {
                    e
                };
                run.cases.push(DraftCase::Failed(e, kind));
            }
            Ok(r) if r.output.len() > DRAFT_OUTPUT_MAX => run.cases.push(DraftCase::Failed(
                format!(
                    "output of {} words is longer than the {DRAFT_OUTPUT_MAX} words a case may output",
                    r.output.len()
                ),
                Failure::WrongOutput,
            )),
            Ok(r) => run.cases.push(DraftCase::Output(r.output)),
        }
    }
    if run.over_time {
        run.error = over_time(true, 0, cs.len()).error;
    }
    run
}

/// The one line `pilot draft run` prints: a JSON object for `bench/stage2/sandbox.py`, never
/// shown to the agent.
pub fn draft_report(r: &DraftRun) -> String {
    let words = |o: &[u32]| o.iter().map(u32::to_string).collect::<Vec<_>>().join(", ");
    let cases: Vec<String> = r
        .cases
        .iter()
        .map(|c| match c {
            DraftCase::Output(o) => format!("{{\"output\": [{}]}}", words(o)),
            DraftCase::Failed(e, k) => format!(
                "{{\"error\": {}, \"failure\": \"{}\"}}",
                json_str(e),
                k.as_str()
            ),
        })
        .collect();
    let flags: Vec<String> = r.flags.iter().map(|w| json_str(w)).collect();
    format!(
        "{{\"draft_run\": 1, \"compiled\": {}, \"error\": {}, \"grade_timed_out\": {}, \"harness_error\": {}, \"flags\": [{}], \"cases\": [{}]}}",
        r.compiled,
        r.error.as_deref().map_or("null".into(), json_str),
        r.over_time,
        r.harness_error,
        flags.join(", "),
        cases.join(", ")
    )
}

/// The two lines of grade `g` ([`Report`]).
fn report(g: &Grade, visible_only: bool, regraded: bool) -> Report {
    let opt = |s: &Option<String>| s.as_deref().map_or("null".into(), json_str);
    // Only a grade that passed its deadline, met a fault of the grader, or is held has such a
    // key: every other line is as before.
    let late = match (g.over_time, g.harness_error, g.is_held()) {
        (true, _, _) => ", \"grade_timed_out\": true",
        (_, true, _) => ", \"harness_error\": true",
        (_, _, true) => ", \"held\": true",
        _ => "",
    };
    // The record's fields (ADR-0054 decision 3), each only when it has something to say, so the
    // line of a passing grade of a native language is as before.
    let mut record = String::new();
    if let Some(f) = g.failure {
        record += &format!(", \"failure\": \"{}\"", f.as_str());
    }
    if g.wall_net {
        record += ", \"wall_net\": true";
    }
    if !g.flags.is_empty() {
        let words: Vec<String> = g.flags.iter().map(|w| json_str(w)).collect();
        record += &format!(", \"flags\": [{}]", words.join(", "));
    }
    if !g.steps.is_empty() {
        let steps: Vec<String> = g
            .steps
            .iter()
            .map(|n| n.map_or("null".into(), |n| n.to_string()))
            .collect();
        record += &format!(", \"steps\": [{}]", steps.join(", "));
    }
    // A contract-graded task's (ADR-0056 decision 6): the checker's version, the held cases,
    // and every case's saved output, on the researchers' line only.
    if let Some(v) = g.checker {
        record += &format!(", \"checker_version\": {}", json_str(v));
    }
    if g.is_held() {
        let ks: Vec<String> = g.held.iter().map(usize::to_string).collect();
        record += &format!(", \"held_cases\": [{}]", ks.join(", "));
    }
    if regraded {
        record += ", \"regraded\": true";
    }
    if let Some(o) = &g.outputs {
        record += &format!(", \"outputs\": {}", json_str(o));
    }
    let detail = format!(
        "{{\"passed\": {}, \"total\": {}, \"detail\": {}{record}{late}}}",
        g.passed,
        g.total,
        opt(&g.detail)
    );
    let out = if visible_only {
        format!(
            "{{\"cases\": \"visible\", \"compiled\": {}, \"ok\": {}, \"passed\": {}, \"total\": {}, \"error\": {}{late}}}",
            g.compiled,
            g.ok(),
            g.passed,
            g.total,
            opt(&g.error)
        )
    } else {
        format!(
            "{{\"compiled\": {}, \"ok\": {}, \"error\": {}{late}}}",
            g.compiled,
            g.ok(),
            opt(&g.error)
        )
    };
    Report {
        out,
        detail,
        ok: g.ok(),
        over_time: g.over_time,
        harness_error: g.harness_error,
        held: g.is_held(),
    }
}

/// A JSON string literal.
pub fn json_str(s: &str) -> String {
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

/// The whole first prompt for a pilot agent (pilot/README.md protocol step 1), built from the
/// files under the repository root `root`: the language material, then the task text.
pub fn prompt(task: &str, lang: Lang, root: &std::path::Path) -> std::io::Result<String> {
    prompt_with(
        task,
        lang,
        root,
        "Reply with the complete program in a single fenced code block and nothing else.\n",
    )
}

/// The prompt of an agentic attempt (ADR-0010 decision 5): the same material and task text as
/// [`prompt`], but the agent writes files under `solution/`, may split the program into
/// modules, and runs `grade` (visible cases only) for at most `rounds` fix rounds.
pub fn prompt_agentic(
    task: &str,
    lang: Lang,
    root: &std::path::Path,
    rounds: u32,
) -> std::io::Result<String> {
    let ext = lang.ext();
    let modules = match lang {
        Lang::Onuri(_) => {
            "`solution/` is a package (section 3, \"Packages and modules\"): `main.onu` is the \
             root module and every other `.onu` file is a module (`store.onu` is `pkg::store`). \
             `oir check solution` compiles and checks it without running it."
        }
        Lang::Python => {
            "`main.py` imports the other modules of `solution/` by name (`import store`, \
             `from store import Table`). In a module other than `main.py`, write `import host` \
             to reach the host functions."
        }
        Lang::Ts => {
            "`main.ts` imports the other modules of `solution/` with their extension \
             (`import { Table } from \"./store.ts\";`). `host` is a global in every module."
        }
        Lang::Rust => {
            "`main.rs` is the crate root and declares the other files as modules (`mod store;` \
             for `store.rs`). In a module, reach the host functions as `crate::host::output(v)`."
        }
    };
    let start = if crate::bench::find(task).is_some_and(crate::bench::is_maintenance) {
        format!(
            "This is a maintenance task: `solution/` already holds the working program the task \
             describes, with `solution/main.{ext}` as its entry. Change it as the task asks; keep \
             everything else working, as the program is also graded on cases the change must \
             not break. Where the notes above say \"in one file\", keep the program a package \
             of several files as it is in `solution/`. {modules}"
        )
    } else {
        format!(
            "Write the program as files in the directory `solution/`; the entry file is \
             `solution/main.{ext}`. Where the notes above say \"in one file\", this task asks \
             for several: split the program into the files the task names, or into modules of \
             your own choosing if it names none. {modules}"
        )
    };
    let ending = format!(
        "{start}\n\n\
         The command `grade` grades `solution/` as it is on the task's visible cases and shows \
         only their results. You may run it at most {rounds} times. After you finish, the \
         program is graded once on every case, hidden ones included. When you are done, reply \
         with one line: done.\n"
    );
    prompt_with(task, lang, root, &ending)
}

fn prompt_with(
    task: &str,
    lang: Lang,
    root: &std::path::Path,
    ending: &str,
) -> std::io::Result<String> {
    let read = |p: &str| std::fs::read_to_string(root.join(p));
    let notes_file = match lang {
        Lang::Rust => "pilot/rust/README.md",
        Lang::Python => "pilot/python/README.md",
        Lang::Ts => "pilot/ts/README.md",
        Lang::Onuri(_) => "",
    };
    let material = match lang {
        Lang::Rust | Lang::Python | Lang::Ts => {
            let notes = read(notes_file)?;
            let start = notes
                .find("## Notes given to the agent")
                .expect("notes section");
            let end = notes[start..]
                .find("\n## ")
                .map_or(notes.len(), |e| start + e);
            notes[start..end]
                .replacen("## Notes given to the agent", "# Language notes", 1)
                .trim()
                .to_string()
        }
        Lang::Onuri(c) => format!(
            "Write it in Onuri v0, described below, using the ownership rules of candidate {c:?} \
             (section 6).\n\n{}",
            spec_for(&read("spec/syntax-v0.md")?, c)
        ),
    };
    let verb = if crate::bench::find(task).is_some_and(crate::bench::is_maintenance) {
        "changing"
    } else {
        "writing"
    };
    Ok(format!(
        "You are {verb} one program for a programming task.\n\n{material}\n\n---\n\n{}\n---\n\n\
         {ending}",
        match crate::bench::find(task) {
            Some(t) => t.text.to_string(),
            None => read(&format!("pilot/tasks/{task}.md"))?,
        }
    ))
}

/// `spec/syntax-v0.md` with section 6 cut down to the shared rules and `cand`'s own rules
/// (C includes B, which it extends).
///
/// Fails closed: panics unless section 6 has exactly the subsections `Candidate A`, `B`, `C`,
/// so a changed heading can never hand one candidate's agents another candidate's rules.
fn spec_for(spec: &str, cand: Candidate) -> String {
    let mut out = String::new();
    let mut seen = Vec::new();
    for (k, sec) in spec.split("\n## ").enumerate() {
        // The title stays; the status preamble below it is for maintainers, not agents.
        let sec = if k == 0 {
            sec.lines().next().unwrap_or("").to_string()
        } else {
            format!("## {sec}")
        };
        if !sec.starts_with("## 6.") {
            out += &sec;
            out += "\n";
            continue;
        }
        let keep: &[&str] = match cand {
            Candidate::A => &["A"],
            Candidate::B => &["B"],
            Candidate::C => &["B", "C"],
        };
        for (j, sub) in sec.split("\n### ").enumerate() {
            let name = sub.strip_prefix("Candidate ").and_then(|s| s.get(..1));
            if j > 0 {
                seen.push(name.unwrap_or("?").to_string());
            }
            if j == 0 || name.is_some_and(|n| keep.contains(&n)) {
                if j > 0 {
                    out += "### ";
                }
                out += sub.trim_end();
                out += "\n\n";
            }
        }
    }
    assert_eq!(
        seen,
        ["A", "B", "C"],
        "spec/syntax-v0.md section 6 must have exactly the subsections Candidate A, B, C"
    );
    out.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Files that cannot be written: `a` is a file, so `a/b` cannot be made.
    const UNWRITABLE: [(&str, &[u8]); 2] = [("a", b"x"), ("a/b", b"y")];

    /// #223 item 3: a file the grader cannot write is an error, never a panic, and the temp
    /// dir it made for it is gone.
    #[test]
    fn a_file_the_grader_cannot_write_is_an_error() {
        let files: [(&str, &[u8]); 2] = [("unwritable", b"x"), ("unwritable/b", b"y")];
        let e = temp_dir_with(&files).unwrap_err();
        assert!(e.contains("unwritable"), "{e}");
        // Other tests make temp dirs too: none of this process holds this test's file.
        let me = format!("onuri-pilot-{}-", std::process::id());
        for d in std::fs::read_dir(std::env::temp_dir()).unwrap().flatten() {
            if d.file_name().to_string_lossy().starts_with(&me) {
                assert!(
                    !d.path().join("unwritable").exists(),
                    "{}",
                    d.path().display()
                );
            }
        }
    }

    /// #223 item 3: before any of the program runs (a check step), a fault of the grader.
    #[test]
    fn a_check_step_that_cannot_be_set_up_is_a_fault_of_the_grader() {
        assert!(matches!(
            check_step(&UNWRITABLE.map(|(n, b)| (n, b.to_vec())), "true", &[&[]]),
            Compiled::Harness(_)
        ));
    }

    /// #223 item 3: a case that cannot be set up (the program's earlier cases can fill the
    /// temp dir) is that case's failure, `crashed`: not a panic, not a fault of the grader.
    #[test]
    fn a_case_that_cannot_be_set_up_is_the_cases_failure() {
        let files = UNWRITABLE.map(|(n, b)| (n, b.to_vec()));
        let cs = cases("router", false);
        let g = run_cases(
            "router",
            &cs,
            &files,
            true,
            native_case("router", Lang::Python),
            |_| std::process::Command::new("true"),
        );
        assert!(g.compiled && !g.ok() && !g.harness_error, "{g:?}");
        assert_eq!(g.failure, Some(Failure::Crashed), "{g:?}");
        assert!(
            g.detail
                .as_deref()
                .is_some_and(|d| d.contains("could not be set up")),
            "{g:?}"
        );
    }

    #[test]
    #[should_panic(expected = "exactly the subsections")]
    fn spec_split_fails_closed_on_a_renamed_section() {
        let spec = "# T\n## 6. Ownership\nshared\n### Candidate A\na\n### Candidate B — x\nb\n### Notes\nn\n### Candidate C\nc\n";
        spec_for(spec, Candidate::A);
    }

    #[test]
    fn spec_split_keeps_only_the_candidates_rules() {
        let spec = "# T\n- **Status:** x\n## 5. E\ne\n## 6. Own\nshared\n### Candidate A\na1\n### Candidate B\nb1\n### Candidate C\nc1\n## 7. L\nl\n";
        assert_eq!(
            spec_for(spec, Candidate::C),
            "# T\n## 5. E\ne\n## 6. Own\nshared\n\n### Candidate B\nb1\n\n### Candidate C\nc1\n\n## 7. L\nl"
        );
    }
}
