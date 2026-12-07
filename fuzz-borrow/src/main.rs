//! `oir-fuzz-borrow`: the borrow-checker soundness fuzzer (the `onuri_fuzz_borrow` library).
//!
//!   oir-fuzz-borrow fuzz [--seed S] [--count N | --secs T] [--threads J] [--legacy]
//!                        [--c-library] [--no-scope-views] [--out DIR] [--shadow [--reference]]
//!   oir-fuzz-borrow shadow PATH... [--threads J]         RFC-0013 M1 comparison per file
//!   oir-fuzz-borrow model [--n N] [--deep] [--only TEXT] [--shard I/M] [--threads J]
//!                         [--scripts DIR] [--ir @FUNC] [--no-tracker]
//!                                                       the generated collection functions
//!                                                       against the reference model, every
//!                                                       state up to N elements (ADR-0045);
//!                                                       `--scripts`: which hand-written
//!                                                       mutants (`*.ed`) the model kills;
//!                                                       `--ir`: print a generated function
//!                                                       of the drivers, numbered for scripts
//!   oir-fuzz-borrow mutate --model [--n N] [--deep] [--only TEXT] [--per K] [--kinds a,b]
//!                          [--seed S] [--threads J] [--out DIR] [--no-tracker]
//!                                                       mutate the generated functions of the
//!                                                       model's drivers: a mutant no case of
//!                                                       any driver with its function text
//!                                                       kills is a survivor (written to DIR,
//!                                                       with `survivors.txt` of their keys)
//!   oir-fuzz-borrow mutate [PATH...] [--seed S] [--count N] [--per K] [--threads J]
//!                          [--kinds a,b] [--c-library] [--out DIR]
//!                                                       the same mutants of accepted source
//!                                                       programs: which the IR check rejects
//!                                                       and which fault under the debug
//!                                                       checks and the tracker (a report)
//!   oir-fuzz-borrow dropsites [PATH...] [--seed S] [--count N]
//!                                                       where user destructors run inside
//!                                                       generated functions (a recorder)
//!   oir-fuzz-borrow gen SEED [--legacy] [--c-library]   print one program
//!   oir-fuzz-borrow run FILE... [--unchecked] [--physical-only]
//!                                                       run programs with the debug checks and
//!                                                       the loan tracker (RFC-0013 §11.4);
//!                                                       `--unchecked`: the frontend's loan pass
//!                                                       off; `--physical-only`: no loan tracker
//!   oir-fuzz-borrow min FILE                             minimize a failing program
//!
//! `fuzz` generates programs from consecutive seeds, runs every program the frontend accepts
//! with the interpreter's debug checks, minimizes each failure and writes it to `--out`
//! (default `fuzz-out`) as `<class>-<seed>.onu`, with the unminimized program next to it.
//! It prints one JSON line of counts at the end. A failure class seen once is not minimized
//! again (`--all` minimizes every one).
//!
//! With `--shadow` each program also goes through RFC-0013's IR borrow check (M1, shadow
//! mode). A program the old checker rejects and the IR check accepts is run with the old
//! checker's loan pass off, with the normal capacities and then with every growth of a `Vec`
//! reallocating (RFC-0013 §11.4): a fault there is an IR-check hole
//! (`ir-hole-<class>-<seed>.onu`).
//! A program the old checker accepts and the IR check rejects is an IR imprecision when it
//! runs clean (the first few are kept as `ir-strict-<seed>.onu`), and a frontend hole when it
//! faults (as without `--shadow`).
//!
//! With `--reference` as well, the IR check's errors on each program are compared with its
//! first version's pipeline (RFC-0013 §14.4 item 13); a difference is written as
//! `ir-reference-<seed>.onu` and counted.
//!
//! **Untracked functions.** The loan tracker runs each source function's marked IR. A function
//! whose marked IR cannot be lined up with the compiled function runs as plain IR, and the
//! tracker sees no loan marker, `move` or scope end in it. Every campaign prints how many
//! programs had such a function (`untracked_programs`, `untracked_functions`; the programs are
//! kept as `untracked-<seed>.onu`), and with `--shadow` the programs only the IR check accepts
//! that ran clean are split into `ir_only_clean_tracked`, which is the evidence for RFC-0013
//! stage 4, and `ir_only_clean_untracked_not_evidence`, which is not. `run` names them too.

use std::collections::HashSet;
use std::process::ExitCode;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use onuri_fuzz_borrow::{GenCfg, Shadow, Verdict, generate, minimize, run_source, same_failure};

fn arg<T: std::str::FromStr>(args: &[String], name: &str) -> Option<T> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .and_then(|v| v.parse().ok())
}

fn cfg(args: &[String]) -> GenCfg {
    let mut c = if args.iter().any(|a| a == "--legacy") {
        GenCfg::legacy()
    } else {
        GenCfg::current()
    };
    c.c_library = args.iter().any(|a| a == "--c-library");
    c.scope_views = !args.iter().any(|a| a == "--no-scope-views");
    c
}

fn class_of(v: &Verdict) -> String {
    match v {
        Verdict::Hole { class, .. } => class.replace(' ', "-"),
        Verdict::Internal { diag, .. } => {
            let k: String = diag
                .chars()
                .filter(|c| c.is_ascii_alphanumeric())
                .take(40)
                .collect();
            format!("internal-{k}")
        }
        _ => "none".into(),
    }
}

/// The source line a failure is reported at, with identifiers' digits and literals erased.
fn fault_line(v: &Verdict, src: &str) -> String {
    let diag = match v {
        Verdict::Hole { diag, .. } | Verdict::Internal { diag, .. } => diag,
        _ => return String::new(),
    };
    let line: usize = diag
        .split("\"line\": ")
        .nth(1)
        .and_then(|s| s.split(|c: char| !c.is_ascii_digit()).next())
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let l = src.lines().nth(line.wrapping_sub(1)).unwrap_or("");
    l.trim().chars().filter(|c| !c.is_ascii_digit()).collect()
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("gen") => {
            let seed = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(0);
            print!("{}", generate(seed, cfg(&args)));
            ExitCode::SUCCESS
        }
        Some("try") => {
            // One generated program with line numbers, and what it does.
            let seed = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(0);
            let src = generate(seed, cfg(&args));
            for (i, l) in src.lines().enumerate() {
                println!("{:3} {l}", i + 1);
            }
            println!("{:?}", run_source(&src));
            ExitCode::SUCCESS
        }
        Some("run") => {
            let mut bad = false;
            for f in &args[2..] {
                if f.starts_with("--") {
                    continue;
                }
                let src = match std::fs::read_to_string(f) {
                    Ok(s) => s,
                    Err(e) => {
                        eprintln!("{f}: {e}");
                        return ExitCode::from(2);
                    }
                };
                // `--unchecked`: with the frontend's loan pass off (a program the checker
                // rejects still runs); `--physical-only`: without the loan tracker.
                let go = || {
                    if args.iter().any(|a| a == "--unchecked") {
                        onuri_fuzz_borrow::run_source_without_old_checker(&src)
                    } else {
                        run_source(&src)
                    }
                };
                let v = if args.iter().any(|a| a == "--physical-only") {
                    onuri_fuzz_borrow::physical_checks_only(go)
                } else {
                    go()
                };
                bad |= matches!(v, Verdict::Hole { .. } | Verdict::Internal { .. });
                println!("{f}: {v:?}");
                let un = onuri_fuzz_borrow::take_untracked();
                if !un.is_empty() {
                    println!(
                        "{f}: UNTRACKED (ran as plain IR, the loan tracker saw no marker in them; this run is no evidence about their loans): {}",
                        un.join(", ")
                    );
                }
            }
            if bad {
                ExitCode::FAILURE
            } else {
                ExitCode::SUCCESS
            }
        }
        Some("min") => {
            let Some(src) = args.get(2).and_then(|f| std::fs::read_to_string(f).ok()) else {
                eprintln!("usage: oir-fuzz-borrow min FILE");
                return ExitCode::from(2);
            };
            let v = run_source(&src);
            if !matches!(v, Verdict::Hole { .. } | Verdict::Internal { .. }) {
                eprintln!("the program does not fail: {v:?}");
                return ExitCode::FAILURE;
            }
            let keep = same_failure(&v);
            let m = minimize(&src, &keep);
            print!("{m}");
            eprintln!("{:?}", run_source(&m));
            ExitCode::SUCCESS
        }
        Some("fuzz") => fuzz(&args),
        Some("mutate") => {
            // RFC-0013 §5.9: mutants of the generated collection functions (module docs of
            // `onuri_fuzz_borrow::mutate`). Bases: the files given, else generated programs.
            let mut files = Vec::new();
            let mut skip = false;
            for a in &args[2..] {
                if skip {
                    skip = false;
                } else if a.starts_with("--") {
                    skip = !matches!(
                        a.as_str(),
                        "--c-library"
                            | "--legacy"
                            | "--no-scope-views"
                            | "--model"
                            | "--deep"
                            | "--no-tracker"
                    );
                } else {
                    files.extend(
                        onuri_fuzz_borrow::onu_files(std::path::Path::new(a))
                            .into_iter()
                            .filter(|f| f.is_file()),
                    );
                }
            }
            let seed: u64 = arg(&args, "--seed").unwrap_or(1);
            let count: u64 = arg(&args, "--count").unwrap_or(1000);
            let per: usize = arg(&args, "--per").unwrap_or(8);
            let threads: usize = arg(&args, "--threads").unwrap_or(1);
            let out: String = arg(&args, "--out").unwrap_or_else(|| "mutate-out".to_string());
            // `--kinds a,b`: only these mutations (default: all).
            let kinds: Vec<onuri_fuzz_borrow::mutate::Kind> = match arg::<String>(&args, "--kinds")
            {
                None => onuri_fuzz_borrow::mutate::Kind::ALL.to_vec(),
                Some(ks) => {
                    let mut out = Vec::new();
                    for k in ks.split(',') {
                        match onuri_fuzz_borrow::mutate::Kind::ALL
                            .iter()
                            .find(|x| x.name() == k)
                        {
                            Some(x) => out.push(*x),
                            None => {
                                eprintln!("mutate: unknown kind `{k}`");
                                return ExitCode::from(2);
                            }
                        }
                    }
                    out
                }
            };
            if args.iter().any(|a| a == "--model") {
                // ADR-0045: the mutants of the model's drivers, judged by the reference model.
                // `--n N` (default 4), `--deep`, `--only TEXT`, `--per K` sites a driver.
                use onuri_fuzz_borrow::model;
                let n: u32 = arg(&args, "--n").unwrap_or(4);
                let deep = args.iter().any(|a| a == "--deep");
                let only: Option<String> = arg(&args, "--only");
                // `--no-tracker`: the debug checks without the loan tracker.
                model::set_tracker(!args.iter().any(|a| a == "--no-tracker"));
                let families: Vec<Vec<model::Config>> = model::families(n)
                    .into_iter()
                    .filter(|f| {
                        only.as_ref()
                            .is_none_or(|o| f[0].name().contains(o.as_str()))
                    })
                    .collect();
                let t0 = std::time::Instant::now();
                // The families with their suites (each must agree with the model as generated).
                let tracker = model::tracker();
                let next = AtomicU64::new(0);
                let built = Mutex::new(Vec::new());
                let failed = AtomicU64::new(0);
                std::thread::scope(|s| {
                    for _ in 0..threads {
                        std::thread::Builder::new()
                            .stack_size(256 << 20)
                            .spawn_scoped(s, || {
                                model::set_tracker(tracker);
                                loop {
                                    let i = next.fetch_add(1, Ordering::Relaxed) as usize;
                                    let Some(f) = families.get(i) else { break };
                                    match model::family(f, n, deep) {
                                        Some(fam) => built.lock().unwrap().push((i, fam)),
                                        None => {
                                            eprintln!(
                                                "{}: the family does not agree with the model",
                                                f[0].name()
                                            );
                                            failed.fetch_add(1, Ordering::Relaxed);
                                        }
                                    }
                                }
                            })
                            .unwrap();
                    }
                });
                if failed.into_inner() != 0 {
                    return ExitCode::FAILURE;
                }
                let mut built = built.into_inner().unwrap();
                built.sort_by_key(|x| x.0);
                let built: Vec<_> = built.into_iter().map(|x| x.1).collect();
                eprintln!(
                    "{} families built ({:.1}s)",
                    built.len(),
                    t0.elapsed().as_secs_f64()
                );
                let st =
                    onuri_fuzz_borrow::mutate::mutate_model(&built, seed, per, &kinds, threads);
                eprintln!("mutants judged ({:.1}s)", t0.elapsed().as_secs_f64());
                let _ = std::fs::create_dir_all(&out);
                let mut keys = String::new();
                for (k, sv) in st.survivors.iter().enumerate() {
                    keys.push_str(&format!("{}\n", sv.key()));
                    let _ = std::fs::write(
                        format!("{out}/survivor-{}.txt", k + 1),
                        format!(
                            "// key: {}\n// drivers: {}\n// mutation: {}\n{}",
                            sv.key(),
                            sv.drivers.join(", "),
                            sv.site.describe(),
                            sv.ir
                        ),
                    );
                }
                let _ = std::fs::write(format!("{out}/survivors.txt"), keys);
                let kills: String = st
                    .kills
                    .iter()
                    .map(|(by, what)| format!("{by} | {what}\n"))
                    .collect();
                let _ = std::fs::write(format!("{out}/killed.txt"), kills);
                println!("{}", st.to_json());
                return if st.survivors.is_empty() {
                    ExitCode::SUCCESS
                } else {
                    ExitCode::FAILURE
                };
            }
            let total = if files.is_empty() {
                count
            } else {
                files.len() as u64
            };
            let c = cfg(&args);
            let next = AtomicU64::new(0);
            let all = Mutex::new((onuri_fuzz_borrow::mutate::Stats::default(), 0u64));
            std::thread::scope(|s| {
                for _ in 0..threads {
                    std::thread::Builder::new()
                        .stack_size(256 << 20)
                        .spawn_scoped(s, || {
                            loop {
                                let i = next.fetch_add(1, Ordering::Relaxed);
                                if i >= total {
                                    break;
                                }
                                let (src, what) = match files.get(i as usize) {
                                    Some(f) => (
                                        std::fs::read_to_string(f).unwrap_or_default(),
                                        f.display().to_string(),
                                    ),
                                    None => (generate(seed + i, c), format!("seed {}", seed + i)),
                                };
                                let (st, holes) = onuri_fuzz_borrow::mutate::mutate_source_kinds(
                                    &src,
                                    seed + i,
                                    per,
                                    &kinds,
                                );
                                let mut g = all.lock().unwrap();
                                g.0.add(&st);
                                for h in holes {
                                    g.1 += 1;
                                    let _ = std::fs::create_dir_all(&out);
                                    let _ = std::fs::write(
                                        format!("{out}/mutant-hole-{}.txt", g.1),
                                        format!(
                                            "// base: {what}\n// mutation: {}\n// fault: {}\n{}\n// ---- program ----\n{src}",
                                            h.site.describe(),
                                            h.diag,
                                            h.ir
                                        ),
                                    );
                                    eprintln!("HOLE: {what}: {}: {}", h.site.describe(), h.diag);
                                }
                            }
                        })
                        .unwrap();
                }
            });
            let st = all.into_inner().unwrap().0;
            println!("{}", st.to_json());
            // A report: with no static length rule, "accepted and faults" is expected.
            if st.internal == 0 {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        Some("model") => {
            // ADR-0045: the generated collection functions against the reference model
            // (`onuri_fuzz_borrow::model`). `--n N`: states up to N elements (default 4);
            // `--deep`: two-command cases and two-command re-entry scripts as well;
            // `--only TEXT`: the drivers whose name contains TEXT.
            use onuri_fuzz_borrow::model;
            let n: u32 = arg(&args, "--n").unwrap_or(4);
            let deep = args.iter().any(|a| a == "--deep");
            let only: Option<String> = arg(&args, "--only");
            let threads: usize = arg(&args, "--threads").unwrap_or(1);
            // `--no-tracker`: the debug checks without the loan tracker.
            let no_tracker = args.iter().any(|a| a == "--no-tracker");
            // `--scripts DIR`: the hand-written mutants (`*.ed`) instead: which does the model
            // kill, for every number of elements up to N.
            if let Some(dir) = arg::<String>(&args, "--scripts") {
                model::set_tracker(!no_tracker);
                let mut files: Vec<_> = std::fs::read_dir(&dir)
                    .map(|d| d.filter_map(|e| Some(e.ok()?.path())).collect())
                    .unwrap_or_default();
                files.retain(|f: &std::path::PathBuf| f.extension().is_some_and(|e| e == "ed"));
                files.sort();
                let mut survived = 0;
                for f in &files {
                    let script = std::fs::read_to_string(f).unwrap_or_default();
                    let mut line = format!("{}:", f.file_name().unwrap().to_string_lossy());
                    for k in 1..=n {
                        let t = std::time::Instant::now();
                        let r = match model::kills_script(&script, k, deep) {
                            Ok(Some(_)) => "killed".to_string(),
                            Ok(None) => "SURVIVES".to_string(),
                            Err(e) => format!("error ({})", e.lines().next().unwrap_or("")),
                        };
                        if k == n && r != "killed" {
                            survived += 1;
                        }
                        line.push_str(&format!(" N={k} {r} ({:.1}s)", t.elapsed().as_secs_f64()));
                    }
                    println!("{line}");
                }
                println!(
                    "{{\"scripts\": {}, \"not_killed_at_n\": {survived}}}",
                    files.len()
                );
                return if survived == 0 {
                    ExitCode::SUCCESS
                } else {
                    ExitCode::FAILURE
                };
            }
            let t0 = std::time::Instant::now();
            // `--shard I/M`: the drivers whose index in `model::configs` is I modulo M.
            let shard: Option<(usize, usize)> = arg::<String>(&args, "--shard").and_then(|s| {
                let (i, m) = s.split_once('/')?;
                Some((i.parse().ok()?, m.parse().ok()?))
            });
            let configs: Vec<model::Config> = model::configs(n)
                .into_iter()
                .enumerate()
                .filter(|(k, _)| shard.is_none_or(|(i, m)| k % m == i))
                .map(|(_, c)| c)
                .filter(|c| only.as_ref().is_none_or(|o| c.name().contains(o.as_str())))
                .collect();
            // `--ir @FUNC`: print that generated function of each driver selected (the block
            // and instruction numbers an edit script of `tests/data/holes` uses), and stop.
            if let Some(f) = arg::<String>(&args, "--ir") {
                for c in &configs {
                    if let Ok(d) = model::driver(c)
                        && let Some(func) = d.module.func(&f)
                    {
                        println!("// {}", c.name());
                        for (bi, b) in func.blocks.iter().enumerate() {
                            println!("// block {bi}: ^{}", b.label);
                            for (k, i) in b.insts.iter().enumerate() {
                                println!("//   {k}: {}", onuri_interp::ir::print::inst(i));
                            }
                        }
                    }
                }
                return ExitCode::SUCCESS;
            }
            let next = AtomicU64::new(0);
            let total = Mutex::new((0u64, 0u64));
            std::thread::scope(|s| {
                for _ in 0..threads {
                    std::thread::Builder::new()
                        .stack_size(256 << 20)
                        .spawn_scoped(s, || {
                            loop {
                                model::set_tracker(!no_tracker);
                                let i = next.fetch_add(1, Ordering::Relaxed) as usize;
                                let Some(c) = configs.get(i) else { break };
                                let t = std::time::Instant::now();
                                let d = match model::driver(c) {
                                    Ok(d) => d,
                                    Err(e) => {
                                        println!("{}: does not compile: {e}", c.name());
                                        total.lock().unwrap().1 += 1;
                                        continue;
                                    }
                                };
                                let suite = model::suite(c, n, deep);
                                let ok = match model::validate(&suite, &d.module, &d) {
                                    None => {
                                        println!(
                                            "{}: {} cases agree ({:.1}s)",
                                            c.name(),
                                            suite.cases.len(),
                                            t.elapsed().as_secs_f64()
                                        );
                                        true
                                    }
                                    Some(m) => {
                                        println!("{}: MISMATCH\n{}", c.name(), m.describe());
                                        false
                                    }
                                };
                                let mut g = total.lock().unwrap();
                                g.0 += suite.cases.len() as u64;
                                g.1 += u64::from(!ok);
                            }
                        })
                        .unwrap();
                }
            });
            let (runs, bad) = total.into_inner().unwrap();
            println!(
                "{{\"n\": {n}, \"deep\": {deep}, \"runs\": {runs}, \"drivers_failing\": {bad}, \"seconds\": {:.1}}}",
                t0.elapsed().as_secs_f64()
            );
            if bad == 0 {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        Some("dropsites") => {
            // Where user destructors run inside generated collection functions (ADR-0045): the
            // accepted programs among the files given (or generated from `--seed`, `--count`)
            // are run with the debug checks, and each destructor entry under a generated
            // function is counted by the stack of generated functions.
            let mut files = Vec::new();
            let mut skip = false;
            for a in &args[2..] {
                if skip {
                    skip = false;
                } else if a.starts_with("--") {
                    skip = !matches!(a.as_str(), "--c-library" | "--legacy" | "--no-scope-views");
                } else {
                    files.extend(
                        onuri_fuzz_borrow::onu_files(std::path::Path::new(a))
                            .into_iter()
                            .filter(|f| f.is_file()),
                    );
                }
            }
            let seed: u64 = arg(&args, "--seed").unwrap_or(1);
            let count: u64 = arg(&args, "--count").unwrap_or(1000);
            let total = if files.is_empty() {
                count
            } else {
                files.len() as u64
            };
            let c = cfg(&args);
            let (mut all, mut ran) = (std::collections::BTreeMap::<String, u64>::new(), 0u64);
            let big = std::thread::Builder::new().stack_size(256 << 20);
            let work = || {
                for i in 0..total {
                    let src = match files.get(i as usize) {
                        Some(f) => std::fs::read_to_string(f).unwrap_or_default(),
                        None => generate(seed + i, c),
                    };
                    let (v, sites) = onuri_fuzz_borrow::record_drop_sites(|| run_source(&src));
                    ran += u64::from(!matches!(v, Verdict::Rejected(_)));
                    for (k, n) in sites {
                        *all.entry(k).or_default() += n;
                    }
                }
            };
            std::thread::scope(|s| {
                big.spawn_scoped(s, work).unwrap();
            });
            println!("programs {total}, accepted and run {ran}");
            for (k, n) in &all {
                println!("{n:>9}  {k}");
            }
            ExitCode::SUCCESS
        }
        Some("shadow") => {
            // RFC-0013 M1: the frontend against the IR borrow check, per file, one line each.
            let mut files = Vec::new();
            for a in &args[2..] {
                if !a.starts_with("--") {
                    files.extend(onuri_fuzz_borrow::onu_files(std::path::Path::new(a)));
                }
            }
            let threads: usize = arg(&args, "--threads").unwrap_or(1);
            let next = AtomicU64::new(0);
            let lines = Mutex::new(Vec::new());
            std::thread::scope(|s| {
                for _ in 0..threads {
                    std::thread::Builder::new()
                        .stack_size(256 << 20)
                        .spawn_scoped(s, || {
                            loop {
                                let i = next.fetch_add(1, Ordering::Relaxed) as usize;
                                let Some(f) = files.get(i) else { break };
                                let t = Instant::now();
                                let sh = if f.is_dir() {
                                    onuri_fuzz_borrow::shadow_dir(f)
                                } else {
                                    let src = std::fs::read_to_string(f).unwrap_or_default();
                                    onuri_fuzz_borrow::shadow(&src)
                                };
                                let (c, d) = onuri_fuzz_borrow::shadow_line(&sh);
                                lines.lock().unwrap().push(format!(
                                    "{}\t{c}\t{:.2}s\t{d}",
                                    f.display(),
                                    t.elapsed().as_secs_f64()
                                ));
                            }
                        })
                        .unwrap();
                }
            });
            let mut l = lines.into_inner().unwrap();
            l.sort();
            for x in l {
                println!("{x}");
            }
            ExitCode::SUCCESS
        }
        Some("reasons") => {
            // Why generated programs are rejected: the most common messages (generator tuning).
            let n: u64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(500);
            let mut tally: std::collections::BTreeMap<String, u64> = Default::default();
            for seed in 0..n {
                let src = generate(seed, cfg(&args));
                let v = run_source(&src);
                if !matches!(v, Verdict::Rejected(_)) {
                    for (feat, mark) in [
                        ("accepted c-library", "// c-library"),
                        ("accepted re-entry", "ext_call"),
                        ("accepted task", "async fn"),
                    ] {
                        if src.contains(mark) {
                            *tally.entry(feat.into()).or_default() += 1;
                        }
                    }
                }
                let k = match v {
                    Verdict::Rejected(m) => m
                        .split_once(": ")
                        .map_or(m.as_str(), |x| x.1)
                        .chars()
                        .take(70)
                        .collect(),
                    v => class_of(&v),
                };
                *tally.entry(k).or_default() += 1;
            }
            let mut v: Vec<_> = tally.into_iter().collect();
            v.sort_by_key(|a| std::cmp::Reverse(a.1));
            for (k, c) in v.iter().take(40) {
                println!("{c:6} {k}");
            }
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("usage: oir-fuzz-borrow fuzz|gen|run|min … (see the source header)");
            ExitCode::from(2)
        }
    }
}

fn fuzz(args: &[String]) -> ExitCode {
    let seed0: u64 = arg(args, "--seed").unwrap_or(1);
    let count: Option<u64> = arg(args, "--count");
    let secs: Option<u64> = arg(args, "--secs");
    let threads: usize = arg(args, "--threads").unwrap_or(1);
    let out: String = arg(args, "--out").unwrap_or_else(|| "fuzz-out".into());
    let all = args.iter().any(|a| a == "--all");
    let c = cfg(args);
    let _ = std::fs::create_dir_all(&out);
    let next = Arc::new(AtomicU64::new(seed0));
    let end = count.map(|n| seed0 + n);
    let deadline = secs.map(|s| Instant::now() + Duration::from_secs(s));
    let counts = Arc::new([
        AtomicU64::new(0),
        AtomicU64::new(0),
        AtomicU64::new(0),
        AtomicU64::new(0),
    ]);
    let seen: Arc<Mutex<HashSet<String>>> = Arc::new(Mutex::new(HashSet::new()));
    let shadow_mode = args.iter().any(|a| a == "--shadow");
    let reference = shadow_mode && args.iter().any(|a| a == "--reference");
    // Shadow mode: old accepts and IR rejects; old rejects and IR accepts; of those, IR holes;
    // both reject; reference mismatches; and, of the programs only the IR check accepts, those
    // that ran clean with every function tracked (the evidence for stage 4) and those that ran
    // clean with a function the tracker could not follow (not evidence).
    let sh_counts = Arc::new([
        AtomicU64::new(0),
        AtomicU64::new(0),
        AtomicU64::new(0),
        AtomicU64::new(0),
        AtomicU64::new(0),
        AtomicU64::new(0),
        AtomicU64::new(0),
    ]);
    // Programs that ran with a function the loan tracker could not follow, and how many such
    // functions (`onuri_fuzz_borrow::take_untracked`).
    let untracked = Arc::new([AtomicU64::new(0), AtomicU64::new(0)]);
    let start = Instant::now();
    std::thread::scope(|s| {
        for _ in 0..threads {
            let (next, counts, seen, out, sh_counts, untracked) = (
                next.clone(),
                counts.clone(),
                seen.clone(),
                out.clone(),
                sh_counts.clone(),
                untracked.clone(),
            );
            std::thread::Builder::new()
                .stack_size(256 << 20)
                .spawn_scoped(s, move || {
                    loop {
                        if deadline.is_some_and(|d| Instant::now() >= d) {
                            break;
                        }
                        let seed = next.fetch_add(1, Ordering::Relaxed);
                        if end.is_some_and(|e| seed >= e) {
                            break;
                        }
                        let src = generate(seed, c);
                        onuri_fuzz_borrow::take_untracked();
                        let mut ir_only_clean = false;
                        if reference
                            && let Some(why) = onuri_fuzz_borrow::reference_mismatch(&src)
                        {
                            sh_counts[4].fetch_add(1, Ordering::Relaxed);
                            let _ = std::fs::write(
                                format!("{out}/ir-reference-{seed}.onu"),
                                format!("{src}/*\n{why}\n*/\n"),
                            );
                            println!("{{\"seed\": {seed}, \"class\": \"ir-reference\"}}");
                        }
                        let v = if shadow_mode {
                            match onuri_fuzz_borrow::shadow(&src) {
                                Shadow::BothAccept => run_source(&src),
                                Shadow::OldAcceptsIrRejects { run, ir_msg, .. } => {
                                    sh_counts[0].fetch_add(1, Ordering::Relaxed);
                                    if matches!(run, Verdict::Clean)
                                        && sh_counts[0].load(Ordering::Relaxed) <= 20
                                    {
                                        let _ = std::fs::write(
                                            format!("{out}/ir-strict-{seed}.onu"),
                                            format!("{src}// IR check: {ir_msg}\n"),
                                        );
                                    }
                                    run
                                }
                                // An internal failure of a run with the old checker off
                                // is reported like any other, not dropped.
                                Shadow::OldRejectsIrAccepts {
                                    run: run @ Verdict::Internal { .. },
                                    ..
                                } => {
                                    sh_counts[1].fetch_add(1, Ordering::Relaxed);
                                    run
                                }
                                Shadow::OldRejectsIrAccepts { run, .. } => {
                                    sh_counts[1].fetch_add(1, Ordering::Relaxed);
                                    ir_only_clean = matches!(run, Verdict::Clean);
                                    if let Verdict::Hole { class, .. } = &run {
                                        sh_counts[2].fetch_add(1, Ordering::Relaxed);
                                        let class = class.replace(' ', "-");
                                        let keep = |s: &str| {
                                            matches!(onuri_fuzz_borrow::shadow(s),
                                                Shadow::OldRejectsIrAccepts { run: Verdict::Hole { class: c, .. }, .. }
                                                if c.replace(' ', "-") == class)
                                        };
                                        let m = minimize(&src, &keep);
                                        let _ = std::fs::write(
                                            format!("{out}/ir-hole-{class}-{seed}.orig.onu"),
                                            &src,
                                        );
                                        let _ = std::fs::write(
                                            format!("{out}/ir-hole-{class}-{seed}.onu"),
                                            format!("{m}// {run:?}\n"),
                                        );
                                        println!(
                                            "{{\"seed\": {seed}, \"class\": \"ir-hole-{class}\"}}"
                                        );
                                    }
                                    Verdict::Rejected("old checker".into())
                                }
                                Shadow::BothReject { .. } => {
                                    sh_counts[3].fetch_add(1, Ordering::Relaxed);
                                    Verdict::Rejected("both".into())
                                }
                                Shadow::NotLowered { .. } => Verdict::Rejected("old checker".into()),
                            }
                        } else {
                            run_source(&src)
                        };
                        counts[0].fetch_add(1, Ordering::Relaxed);
                        // A program with a function the tracker could not follow is counted
                        // and kept; if only the IR check accepts it, its clean run is counted
                        // apart and is not evidence.
                        let un = onuri_fuzz_borrow::take_untracked();
                        if !un.is_empty() {
                            untracked[0].fetch_add(1, Ordering::Relaxed);
                            untracked[1].fetch_add(un.len() as u64, Ordering::Relaxed);
                            let _ = std::fs::write(
                                format!("{out}/untracked-{seed}.onu"),
                                format!("{src}// untracked: {}\n", un.join(", ")),
                            );
                            println!(
                                "{{\"seed\": {seed}, \"class\": \"untracked\", \"functions\": {:?}, \"ir_only_acceptance\": {ir_only_clean}}}",
                                un
                            );
                        }
                        if ir_only_clean {
                            sh_counts[if un.is_empty() { 5 } else { 6 }]
                                .fetch_add(1, Ordering::Relaxed);
                        }
                        match &v {
                            Verdict::Rejected(_) => continue,
                            Verdict::Clean => {
                                counts[1].fetch_add(1, Ordering::Relaxed);
                                continue;
                            }
                            Verdict::Hole { .. } => {
                                counts[1].fetch_add(1, Ordering::Relaxed);
                                counts[2].fetch_add(1, Ordering::Relaxed);
                            }
                            Verdict::Internal { .. } => {
                                counts[1].fetch_add(1, Ordering::Relaxed);
                                counts[3].fetch_add(1, Ordering::Relaxed);
                            }
                        }
                        let class = class_of(&v);
                        // Minimize the first failure of each class and faulting source line
                        // (names and numbers erased), so distinct holes of one class show up.
                        let key = format!("{class} {}", fault_line(&v, &src));
                        let first = seen.lock().unwrap().insert(key);
                        let t = start.elapsed().as_secs_f64();
                        println!(
                            "{{\"seed\": {seed}, \"class\": \"{class}\", \"first\": {first}, \"t_s\": {t:.1}}}"
                        );
                        let _ = std::fs::write(format!("{out}/{class}-{seed}.orig.onu"), &src);
                        if first || all {
                            let keep = same_failure(&v);
                            let m = minimize(&src, &keep);
                            let mv = run_source(&m);
                            let _ = std::fs::write(
                                format!("{out}/{class}-{seed}.onu"),
                                format!("{m}// {mv:?}\n"),
                            );
                        }
                    }
                })
                .unwrap();
        }
    });
    let n: Vec<u64> = counts.iter().map(|c| c.load(Ordering::Relaxed)).collect();
    if shadow_mode {
        let m: Vec<u64> = sh_counts
            .iter()
            .map(|c| c.load(Ordering::Relaxed))
            .collect();
        println!(
            "{{\"shadow\": {{\"old_accepts_ir_rejects\": {}, \"old_rejects_ir_accepts\": {}, \"ir_holes\": {}, \"both_reject\": {}, \"reference_mismatches\": {}, \"ir_only_clean_tracked\": {}, \"ir_only_clean_untracked_not_evidence\": {}}}}}",
            m[0], m[1], m[2], m[3], m[4], m[5], m[6]
        );
    }
    println!(
        "{{\"programs\": {}, \"accepted\": {}, \"holes\": {}, \"internal\": {}, \"untracked_programs\": {}, \"untracked_functions\": {}, \"classes\": {:?}, \"secs\": {:.1}}}",
        n[0],
        n[1],
        n[2],
        n[3],
        untracked[0].load(Ordering::Relaxed),
        untracked[1].load(Ordering::Relaxed),
        seen.lock().unwrap().iter().collect::<Vec<_>>(),
        start.elapsed().as_secs_f64()
    );
    // A campaign that found anything fails: a hole, an internal error, a function the tracker
    // could not follow, and in shadow mode a hole of the IR check or a summary that differs
    // from the reference's.
    let shadow_bad = shadow_mode
        && [2, 4]
            .iter()
            .any(|&i| sh_counts[i].load(Ordering::Relaxed) != 0);
    if n[2] != 0 || n[3] != 0 || untracked[0].load(Ordering::Relaxed) != 0 || shadow_bad {
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
