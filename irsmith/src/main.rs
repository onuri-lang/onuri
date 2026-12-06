//! `irsmith`: the IR-Csmith command line.
//!
//! ```text
//! irsmith run [--from S] [--count N] [--jobs J] [--backends x64,a64,qemu-a64,thumb]
//!             [--out DIR] [--reduce N] [--budget N]
//!     Generates programs S..S+N, runs each on the interpreter and the backends, and reports
//!     mismatches. Each mismatch is written to DIR as `<backend>-<seed>.orig.oir`; the first N
//!     of each backend and class are also minimized to `<backend>-<seed>.oir` (N = 3). Exits
//!     1 on any mismatch, rejection, timeout or unusable program.
//! irsmith show SEED             Prints the program of SEED.
//! irsmith show-gpu SEED         Prints the kernel of SEED of the `gpu` profile with its launch
//!                               (compared on a device by `cg-spirv/tests/smith.rs`).
//! irsmith check FILE.oir        Runs a repro (its `; cases:` line) everywhere and prints the ends.
//! irsmith reduce FILE.oir --backend B --case "1 2" [--budget N]
//! irsmith cover [--from S] [--count N]
//!     Compares the coverage of programs S..S+N with the oracle corpora.
//! ```
//!
//! Backends default to all this host runs: `x64` natively on Linux x86-64, `a64` on a64-sim,
//! `qemu-a64` when `ONURI_QEMU_AARCH64=1` (binary `ONURI_QEMU_AARCH64_BIN` or `qemu-aarch64`),
//! `thumb` on thumb-sim.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;

use irsmith::cover::{self, Counts};
use irsmith::reduce::{self, Target};
use irsmith::run::{self, Backend};
use irsmith::{Verdict, generator, text};

struct Args {
    rest: Vec<String>,
}

impl Args {
    fn opt(&mut self, name: &str) -> Option<String> {
        let k = self.rest.iter().position(|a| a == name)?;
        self.rest.remove(k);
        if k < self.rest.len() {
            Some(self.rest.remove(k))
        } else {
            die(&format!("{name} needs a value"))
        }
    }
    fn num(&mut self, name: &str, default: u64) -> u64 {
        self.opt(name).map_or(default, |v| {
            v.parse()
                .unwrap_or_else(|_| die(&format!("{name}: not a number: {v}")))
        })
    }
    fn backends(&mut self) -> Vec<Box<dyn Backend>> {
        match self.opt("--backends") {
            Some(l) => run::backends_named(&l).unwrap_or_else(|e| die(&e)),
            None => run::all_backends(),
        }
    }
}

fn die(msg: &str) -> ! {
    eprintln!("irsmith: {msg}");
    std::process::exit(2)
}

fn main() {
    let mut all: Vec<String> = std::env::args().skip(1).collect();
    if all.is_empty() {
        die("usage: irsmith run|show|show-gpu|check|reduce|cover … (see the source docs)");
    }
    let cmd = all.remove(0);
    let mut a = Args { rest: all };
    match cmd.as_str() {
        "run" => cmd_run(&mut a),
        "show" => {
            let seed: u64 = a
                .rest
                .first()
                .and_then(|s| s.parse().ok())
                .unwrap_or_else(|| die("show SEED"));
            let p = generator::generate(seed);
            print!("{}", repro_text(&p.module, &p.cases, &[header(&p)]));
        }
        "show-gpu" => {
            let seed: u64 = a
                .rest
                .first()
                .and_then(|s| s.parse().ok())
                .unwrap_or_else(|| die("show-gpu SEED"));
            print!("{}", irsmith::gpu::generate(seed).repro(&[]));
        }
        "check" => cmd_check(&mut a),
        "reduce" => cmd_reduce(&mut a),
        "cover" => cmd_cover(&mut a),
        c => die(&format!("unknown command `{c}`")),
    }
}

fn header(p: &generator::Program) -> String {
    format!("irsmith seed {} ({:?} profile)", p.seed, p.profile)
}

/// The module as text with a corpus-style `; cases:` line.
fn repro_text(m: &onuri_interp::ir::Module, cases: &[Vec<u32>], notes: &[String]) -> String {
    let cs: Vec<String> = cases
        .iter()
        .map(|c| c.iter().map(u32::to_string).collect::<Vec<_>>().join(" "))
        .collect();
    let mut notes = notes.to_vec();
    notes.push(format!("cases: {}", cs.join(" | ")));
    text::print(m, &notes)
}

fn cmd_run(a: &mut Args) {
    let from = a.num("--from", 1);
    let count = a.num("--count", 1000);
    let jobs = a.num(
        "--jobs",
        std::thread::available_parallelism().map_or(1, |n| n.get()) as u64,
    ) as usize;
    let out = PathBuf::from(a.opt("--out").unwrap_or_else(|| "irsmith-out".into()));
    let reduce_n = a.num("--reduce", 3);
    let budget = a.num("--budget", 4000) as usize;
    let backends = a.backends();
    std::fs::create_dir_all(&out).unwrap_or_else(|e| die(&format!("{}: {e}", out.display())));
    let names: Vec<&str> = backends.iter().map(|b| b.name()).collect();
    eprintln!(
        "irsmith: programs {from}..{}, {jobs} jobs, backends {names:?}",
        from + count
    );
    let reduced: Mutex<BTreeMap<(String, String), u64>> = Mutex::new(BTreeMap::new());
    let done = std::sync::atomic::AtomicU64::new(0);
    let start = std::time::Instant::now();
    let t = irsmith::campaign(from..from + count, jobs, &backends, &|r| {
        let n = done.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        if n.is_multiple_of(1000) {
            eprintln!("  {n} programs, {:.0} s", start.elapsed().as_secs_f64());
        }
        for (b, v) in &r.verdicts {
            let Verdict::Mismatch { case, want, got } = v else {
                continue;
            };
            let class = irsmith::class(want, got);
            let p = &r.program;
            eprintln!(
                "MISMATCH {b} seed {} case {case} ({class}): interpreter {want}; {b} {got}",
                p.seed
            );
            let notes = vec![
                header(p),
                format!("backend {b}, input {:?}: {class}", p.cases[*case]),
                format!("interpreter: {want}"),
                format!("{b}: {got}"),
            ];
            let orig = repro_text(&p.module, &p.cases, &notes);
            let _ = std::fs::write(out.join(format!("{b}-{}.orig.oir", p.seed)), orig);
            let go = {
                let mut m = reduced.lock().unwrap();
                let k = m.entry((b.to_string(), class.clone())).or_default();
                *k += 1;
                *k <= reduce_n
            };
            if !go {
                continue;
            }
            let be = backends.iter().find(|x| x.name() == *b).unwrap();
            let tg = Target {
                backend: be.as_ref(),
                case: p.cases[*case].clone(),
                class: class.clone(),
            };
            let small = reduce::reduce(&p.module, &tg, budget);
            let w = run::interp(&small, &tg.case);
            let g = be
                .run(&small, std::slice::from_ref(&tg.case))
                .map(|g| g[0].to_string())
                .unwrap_or_else(|e| format!("rejected: {e}"));
            let notes = vec![
                format!(
                    "{} (minimized from {} to {} items)",
                    header(p),
                    reduce::size(&p.module),
                    reduce::size(&small)
                ),
                format!("backend {b}, input {:?}: {class}", tg.case),
                format!("interpreter: {w}"),
                format!("{b}: {g}"),
            ];
            let txt = repro_text(&small, std::slice::from_ref(&tg.case), &notes);
            let _ = std::fs::write(out.join(format!("{b}-{}.oir", p.seed)), &txt);
            eprintln!(
                "  minimized to {}",
                out.join(format!("{b}-{}.oir", p.seed)).display()
            );
        }
    });
    eprintln!("{:.0} s", start.elapsed().as_secs_f64());
    print!("{}", t.summary());
    // A rejection is a finding too: a generated program is valid IR inside what each backend
    // is meant to lower. So is a timeout (a hang, or a host too loaded for the limit).
    if !t.mismatches.is_empty()
        || !t.bad_programs.is_empty()
        || !t.rejected.is_empty()
        || !t.timeouts.is_empty()
    {
        std::process::exit(1);
    }
}

fn read_file(a: &mut Args) -> (onuri_interp::ir::Module, Vec<Vec<u32>>) {
    let f = a
        .rest
        .first()
        .cloned()
        .unwrap_or_else(|| die("needs FILE.oir"));
    a.rest.remove(0);
    let src = std::fs::read_to_string(&f).unwrap_or_else(|e| die(&format!("{f}: {e}")));
    let m = text::read(&src).unwrap_or_else(|e| die(&format!("{f}: {e}")));
    (m, irsmith::corpus::cases_of(&src))
}

fn cmd_check(a: &mut Args) {
    let (m, cases) = read_file(a);
    let backends = a.backends();
    irsmith::with_stack(|| {
        for c in &cases {
            let want = run::interp(&m, c);
            println!("{c:?}: interpreter {want}");
            for b in &backends {
                match b.run(&m, std::slice::from_ref(c)) {
                    Ok(g) => {
                        let tag = if run::agrees(&want, &g[0]) {
                            "ok "
                        } else {
                            "BAD"
                        };
                        println!("  {tag} {}: {}", b.name(), g[0]);
                    }
                    Err(e) => println!("  --- {}: rejected: {e}", b.name()),
                }
            }
        }
    });
}

fn cmd_reduce(a: &mut Args) {
    let name = a.opt("--backend").unwrap_or_else(|| die("--backend B"));
    let case: Vec<u32> = a
        .opt("--case")
        .unwrap_or_default()
        .split_whitespace()
        .map(|n| n.parse().unwrap_or_else(|_| die("--case: numbers")))
        .collect();
    let budget = a.num("--budget", 4000) as usize;
    let (m, _) = read_file(a);
    let be = run::backends_named(&name)
        .unwrap_or_else(|e| die(&e))
        .remove(0);
    irsmith::with_stack(|| {
        let want = run::interp(&m, &case);
        let got = be
            .run(&m, std::slice::from_ref(&case))
            .unwrap_or_else(|e| die(&format!("rejected: {e}")));
        if run::agrees(&want, &got[0]) {
            die("no mismatch on that input");
        }
        let tg = Target {
            backend: be.as_ref(),
            case: case.clone(),
            class: irsmith::class(&want, &got[0]),
        };
        let small = reduce::reduce(&m, &tg, budget);
        let w = run::interp(&small, &case);
        let g = be.run(&small, std::slice::from_ref(&case)).unwrap();
        let notes = vec![
            format!("minimized for {name}: {}", tg.class),
            format!("interpreter: {w}"),
            format!("{name}: {}", g[0]),
        ];
        print!("{}", repro_text(&small, &[case], &notes));
    });
}

fn cmd_cover(a: &mut Args) {
    let from = a.num("--from", 1);
    let count = a.num("--count", 2000);
    irsmith::with_stack(|| {
        let (mut gi, mut ga, mut gt) = (Counts::new(), Counts::new(), Counts::new());
        for seed in from..from + count {
            let p = generator::generate(seed);
            cover::ir_keys(&p.module, &mut gi);
            if seed.is_multiple_of(4) {
                cover::a64_forms(&p.module, &mut ga);
            }
            if p.profile == generator::Profile::Small {
                let o = cg_thumb::lower::Options {
                    input: p.cases[0].clone(),
                    ..Default::default()
                };
                cover::thumb_insts(&p.module, &o, &mut gt);
            }
        }
        let (mut oi, mut oa) = (Counts::new(), Counts::new());
        for p in irsmith::corpus::programs() {
            cover::ir_keys(&p.module, &mut oi);
            cover::a64_forms(&p.module, &mut oa);
        }
        let ot = thumb_oracle_insts();
        report("IR keys", &gi, &oi);
        report("A64 encoding forms", &ga, &oa);
        report("Thumb instructions", &gt, &ot);
    });
}

fn report(what: &str, made: &Counts, oracle: &Counts) {
    println!(
        "== {what}: generated {} keys, oracle {} keys",
        made.len(),
        oracle.len()
    );
    println!(
        "  only generated ({}): {:?}",
        cover::only_in(made, oracle).len(),
        cover::only_in(made, oracle)
    );
    println!(
        "  only oracle ({}): {:?}",
        cover::only_in(oracle, made).len(),
        cover::only_in(oracle, made)
    );
    let combos: Vec<String> = made
        .iter()
        .filter(|(k, _)| k.starts_with('+'))
        .map(|(k, n)| format!("{k}={n}/{}", oracle.get(k).copied().unwrap_or(0)))
        .collect();
    if !combos.is_empty() {
        println!("  combination keys (generated/oracle occurrences): {combos:?}");
    }
}

#[allow(dead_code, clippy::all)]
#[path = "../../cg-thumb/tests/common/oracle.rs"]
mod thumb_oracle;

/// The instructions `cg-thumb` assembles for its oracle programs.
fn thumb_oracle_insts() -> Counts {
    let mut c = Counts::new();
    for (_, src) in thumb_oracle::programs() {
        let m = thumb_oracle::module(&src);
        let mut o = thumb_oracle::opts();
        if let Some(i) = thumb_oracle::input(&src) {
            o.input = i.to_vec();
        }
        cover::thumb_insts(&m, &o, &mut c);
    }
    c
}
