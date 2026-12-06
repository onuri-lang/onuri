//! IR-Csmith: random, verifier-valid IR v0 programs run on the reference interpreter and on
//! every backend, compared run by run.
//!
//! IR v0 defines every result, overflow and trap (spec/ir-v0.md, E6), so unlike C's Csmith no
//! undefined-behaviour filter is needed: a program built by [`generator`] has one meaning, and any
//! backend whose output words or end (normal exit, trap) differ from the interpreter's has
//! miscompiled it (or the interpreter is wrong). [`reduce`] shrinks such a program to a small
//! repro, [`text`] prints it as IR text, and [`cover`] compares what the generated programs
//! exercise with the hand-written oracle corpora.
//!
//! [`gpu`] is a separate profile for device kernels (ADR-0025 criterion 5b, ADR-0033): there a
//! program must be made defined by construction, and the comparison runs in
//! `cg-spirv/tests/smith.rs`.
//!
//! Entry points: the `irsmith` binary (`cargo run -p irsmith --release -- run --count 100000`)
//! and the fixed-seed smoke test (`tests/smoke.rs`).

pub mod cover;
pub mod generator;
pub mod gpu;
pub mod reduce;
pub mod run;
pub mod text;

#[allow(clippy::all)]
#[path = "../../cg-x64/tests/corpus/mod.rs"]
pub mod corpus;

use std::collections::BTreeMap;

use generator::{Profile, Program};
use run::{Backend, End, Outcome, agrees};

/// Stack of the worker threads: the interpreter recurses once per IR call.
pub const STACK: usize = 256 << 20;

/// Whether an environment flag is set: present and not empty, `0`, `false`, `no` or `off`.
pub fn flag(name: &str) -> bool {
    std::env::var(name).is_ok_and(|v| {
        !matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "" | "0" | "false" | "no" | "off"
        )
    })
}

/// What one backend did with one program.
#[derive(Clone, Debug)]
pub enum Verdict {
    /// Every case agrees with the interpreter.
    Agree,
    /// The first case that does not.
    Mismatch {
        case: usize,
        want: Outcome,
        got: Outcome,
    },
    /// The backend refused to lower the module.
    Rejected(String),
    /// The backend ran out of stack where the interpreter did not (an allowed divergence).
    StackDiverges,
    /// A run of the backend passed the process time limit where the interpreter finished:
    /// a hang or a loaded host, reported apart from mismatches.
    Timeout { case: usize },
    /// Not meant for this backend (its profile).
    NotRun,
}

/// One program checked on every backend.
pub struct Report {
    pub program: Program,
    /// The interpreter's outcome of every case.
    pub want: Vec<Outcome>,
    /// A generator bug: the module does not verify, or the interpreter reports a runtime error,
    /// runs out of steps or of stack.
    pub bad_program: Option<String>,
    pub verdicts: Vec<(&'static str, Verdict)>,
}

/// The mismatch class kept while reducing: which way the end differs, or `out` when only the
/// output words do.
pub fn class(want: &Outcome, got: &Outcome) -> String {
    let e = |o: &Outcome| match &o.end {
        End::Ok => "ok",
        End::Trap(_) => "trap",
        End::StackOverflow => "stack",
        End::Error(_) => "error",
        End::Crash(_) => "crash",
        End::Timeout => "timeout",
    };
    if e(want) == e(got) {
        if want.end != got.end {
            "trap-kind".into()
        } else {
            "out".into()
        }
    } else {
        format!("{}->{}", e(want), e(got))
    }
}

/// Runs the interpreter on every case of `p`, or says why the program is not usable.
pub fn reference(p: &Program) -> Result<Vec<Outcome>, String> {
    if let Err(e) = onuri_interp::check::verify(&p.module) {
        return Err(format!("verify: {}", e[0].to_json()));
    }
    let want: Vec<Outcome> = p.cases.iter().map(|c| run::interp(&p.module, c)).collect();
    for (k, w) in want.iter().enumerate() {
        match &w.end {
            End::Error(e) => return Err(format!("case {k}: interpreter error: {e}")),
            End::Timeout => return Err(format!("case {k}: interpreter step budget")),
            End::StackOverflow => return Err(format!("case {k}: interpreter stack overflow")),
            _ => {}
        }
    }
    Ok(want)
}

/// Checks `p` on every backend. Call on a thread with a [`STACK`]-sized stack.
pub fn check(p: Program, backends: &[Box<dyn Backend>]) -> Report {
    let want = match reference(&p) {
        Ok(w) => w,
        Err(e) => {
            return Report {
                program: p,
                want: vec![],
                bad_program: Some(e),
                verdicts: vec![],
            };
        }
    };
    let mut verdicts = Vec::new();
    for b in backends {
        if !b.accepts(p.profile) {
            verdicts.push((b.name(), Verdict::NotRun));
            continue;
        }
        let v = match b.run(&p.module, &p.cases) {
            Err(e) => Verdict::Rejected(e),
            Ok(got) => {
                let mut v = Verdict::Agree;
                for (k, (w, g)) in want.iter().zip(got).enumerate() {
                    if g.end == End::StackOverflow && w.end != End::StackOverflow {
                        v = Verdict::StackDiverges;
                        break;
                    }
                    if g.end == End::Timeout && w.end != End::Timeout {
                        v = Verdict::Timeout { case: k };
                        break;
                    }
                    if !agrees(w, &g) {
                        v = Verdict::Mismatch {
                            case: k,
                            want: w.clone(),
                            got: g,
                        };
                        break;
                    }
                }
                v
            }
        };
        verdicts.push((b.name(), v));
    }
    Report {
        program: p,
        want,
        bad_program: None,
        verdicts,
    }
}

/// Totals over a campaign.
#[derive(Default)]
pub struct Totals {
    pub programs: u64,
    pub small: u64,
    pub bad_programs: Vec<(u64, String)>,
    /// Interpreter ends over every case: `ok`, `trap/<kind>`.
    pub ends: BTreeMap<String, u64>,
    pub outputs: u64,
    pub runs: BTreeMap<&'static str, u64>,
    pub agree: BTreeMap<&'static str, u64>,
    pub rejected: BTreeMap<(&'static str, String), u64>,
    pub stack_diverges: BTreeMap<&'static str, u64>,
    /// (backend, seed, case) of every run past the time limit.
    pub timeouts: Vec<(&'static str, u64, usize)>,
    /// (backend, seed, case, class)
    pub mismatches: Vec<(&'static str, u64, usize, String)>,
}

impl Totals {
    pub fn add(&mut self, r: &Report) {
        self.programs += 1;
        if r.program.profile == Profile::Small {
            self.small += 1;
        }
        if let Some(e) = &r.bad_program {
            self.bad_programs.push((r.program.seed, e.clone()));
            return;
        }
        for w in &r.want {
            let k = match &w.end {
                End::Ok => "ok".to_string(),
                End::Trap(k) => format!("trap/{}", k.as_deref().unwrap_or("?")),
                e => format!("{e:?}"),
            };
            *self.ends.entry(k).or_default() += 1;
            self.outputs += w.out.len() as u64;
        }
        for (b, v) in &r.verdicts {
            match v {
                Verdict::NotRun => continue,
                Verdict::Agree => *self.agree.entry(b).or_default() += 1,
                Verdict::Rejected(e) => {
                    // Group rejections by their message without numbers.
                    let key: String = e
                        .chars()
                        .filter(|c| !c.is_ascii_digit())
                        .take(100)
                        .collect();
                    *self.rejected.entry((b, key)).or_default() += 1;
                }
                Verdict::StackDiverges => *self.stack_diverges.entry(b).or_default() += 1,
                Verdict::Timeout { case } => self.timeouts.push((b, r.program.seed, *case)),
                Verdict::Mismatch { case, want, got } => {
                    self.mismatches
                        .push((b, r.program.seed, *case, class(want, got)));
                }
            }
            *self.runs.entry(b).or_default() += 1;
        }
    }

    pub fn summary(&self) -> String {
        use std::fmt::Write as _;
        let mut s = String::new();
        let _ = writeln!(
            s,
            "{} programs ({} small, {} full), {} not usable",
            self.programs,
            self.small,
            self.programs - self.small,
            self.bad_programs.len()
        );
        let cases: u64 = self.ends.values().sum();
        let _ = writeln!(
            s,
            "interpreter: {cases} runs, {} output words; ends {:?}",
            self.outputs, self.ends
        );
        for (b, n) in &self.runs {
            let _ = writeln!(
                s,
                "{b}: {n} programs, {} agree, {} mismatch, {} rejected, {} stack divergences, {} timeouts",
                self.agree.get(b).unwrap_or(&0),
                self.mismatches.iter().filter(|m| m.0 == *b).count(),
                self.rejected
                    .iter()
                    .filter(|((x, _), _)| x == b)
                    .map(|(_, n)| n)
                    .sum::<u64>(),
                self.stack_diverges.get(b).unwrap_or(&0),
                self.timeouts.iter().filter(|t| t.0 == *b).count(),
            );
        }
        for ((b, e), n) in &self.rejected {
            let _ = writeln!(s, "  rejected by {b} ({n}x): {e}");
        }
        for (seed, e) in self.bad_programs.iter().take(10) {
            let _ = writeln!(s, "  not usable: seed {seed}: {e}");
        }
        for (b, seed, case) in &self.timeouts {
            let _ = writeln!(s, "  TIMEOUT {b} seed {seed} case {case}");
        }
        for (b, seed, case, class) in &self.mismatches {
            let _ = writeln!(s, "  MISMATCH {b} seed {seed} case {case}: {class}");
        }
        s
    }
}

/// Generates and checks the programs of `seeds` on `jobs` threads; `each` sees every report
/// (on the worker thread, in no particular order).
pub fn campaign(
    seeds: std::ops::Range<u64>,
    jobs: usize,
    backends: &[Box<dyn Backend>],
    each: &(dyn Fn(&Report) + Sync),
) -> Totals {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU64, Ordering};
    let next = AtomicU64::new(seeds.start);
    let totals = Mutex::new(Totals::default());
    std::thread::scope(|s| {
        for _ in 0..jobs.max(1) {
            std::thread::Builder::new()
                .stack_size(STACK)
                .spawn_scoped(s, || {
                    loop {
                        let seed = next.fetch_add(1, Ordering::Relaxed);
                        if seed >= seeds.end {
                            break;
                        }
                        let r = check(generator::generate(seed), backends);
                        each(&r);
                        totals.lock().unwrap().add(&r);
                    }
                })
                .expect("worker thread");
        }
    });
    let mut t = totals.into_inner().unwrap();
    t.mismatches.sort();
    t.timeouts.sort();
    t.bad_programs.sort();
    t
}

/// Runs `f` on a thread with a [`STACK`]-sized stack.
pub fn with_stack<T: Send>(f: impl FnOnce() -> T + Send) -> T {
    std::thread::scope(|s| {
        std::thread::Builder::new()
            .stack_size(STACK)
            .spawn_scoped(s, f)
            .expect("thread")
            .join()
            .expect("worker panicked")
    })
}
