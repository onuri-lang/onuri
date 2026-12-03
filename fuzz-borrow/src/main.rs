//! `oir-fuzz-borrow`: the borrow-checker soundness fuzzer (the `onuri_fuzz_borrow` library).
//!
//!   oir-fuzz-borrow fuzz [--seed S] [--count N | --secs T] [--threads J] [--legacy]
//!                        [--c-library] [--no-scope-views] [--out DIR]
//!   oir-fuzz-borrow gen SEED [--legacy] [--c-library]   print one program
//!   oir-fuzz-borrow run FILE...                          run programs with the debug checks
//!   oir-fuzz-borrow min FILE                             minimize a failing program
//!
//! `fuzz` generates programs from consecutive seeds, runs every program the frontend accepts
//! with the interpreter's debug checks, minimizes each failure and writes it to `--out`
//! (default `fuzz-out`) as `<class>-<seed>.onu`, with the unminimized program next to it.
//! It prints one JSON line of counts at the end. A failure class seen once is not minimized
//! again (`--all` minimizes every one).

use std::collections::HashSet;
use std::process::ExitCode;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use onuri_fuzz_borrow::{GenCfg, Verdict, generate, minimize, run_source, same_failure};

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
                let v = run_source(&src);
                bad |= matches!(v, Verdict::Hole { .. } | Verdict::Internal { .. });
                println!("{f}: {v:?}");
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
    let start = Instant::now();
    std::thread::scope(|s| {
        for _ in 0..threads {
            let (next, counts, seen, out) =
                (next.clone(), counts.clone(), seen.clone(), out.clone());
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
                        let v = run_source(&src);
                        counts[0].fetch_add(1, Ordering::Relaxed);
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
    println!(
        "{{\"programs\": {}, \"accepted\": {}, \"holes\": {}, \"internal\": {}, \"classes\": {:?}, \"secs\": {:.1}}}",
        n[0],
        n[1],
        n[2],
        n[3],
        seen.lock().unwrap().iter().collect::<Vec<_>>(),
        start.elapsed().as_secs_f64()
    );
    ExitCode::SUCCESS
}
