//! Runs the adversarial corpus (`docs/process/adversarial-corpus.md`) and compares every
//! program's observation with `expect.txt`. Any change fails: a verdict, a rule id, an output
//! or a backend that stops agreeing with the interpreter.
//!
//! - `ADV_BLESS=1 cargo test -p onuri-adversarial` rewrites `expect.txt` from the current
//!   observations (keeping `known-bug:` and `slow` marks). Review the diff before committing.
//! - `ADV_ONLY=path/to/prog.onu cargo test -p onuri-adversarial -- --nocapture corpus` prints
//!   the observation of one program (anywhere on disk) and checks nothing: use it to see what
//!   a new attack program does before adding it.
//!
//! An entry marked `known-bug: <note>` records a live bug: its observation is the current
//! (wrong) behaviour, so a fix shows up as a failure telling you to re-bless and drop the mark.
//! Entries marked `slow` run only in the ignored `corpus_slow` test.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use onuri_adversarial::{Prog, discover, observe};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf()
}

#[derive(Default, Clone)]
struct Expect {
    known_bug: Option<String>,
    slow: bool,
    obs: String,
}

/// `== topic/file` starts an entry; `known-bug: …` and `slow` lines mark it; the rest is the
/// observation. Lines starting with `#` before the first entry are comments.
fn parse_expect(text: &str) -> BTreeMap<String, Expect> {
    let mut out = BTreeMap::new();
    let mut cur: Option<(String, Expect, Vec<&str>)> = None;
    let flush = |c: Option<(String, Expect, Vec<&str>)>, out: &mut BTreeMap<String, Expect>| {
        if let Some((k, mut e, lines)) = c {
            e.obs = lines.join("\n");
            out.insert(k, e);
        }
    };
    for l in text.lines() {
        if let Some(k) = l.strip_prefix("== ") {
            flush(cur.take(), &mut out);
            cur = Some((k.trim().to_string(), Expect::default(), Vec::new()));
        } else if let Some((_, e, lines)) = cur.as_mut() {
            if let Some(n) = l.strip_prefix("known-bug: ") {
                e.known_bug = Some(n.to_string());
            } else if l == "slow" {
                e.slow = true;
            } else if !l.is_empty() {
                lines.push(l);
            }
        }
    }
    flush(cur, &mut out);
    out
}

const HEADER: &str = "\
# Expected observations of the adversarial corpus (tests/adversarial/run.rs).
# Regenerate with ADV_BLESS=1 and review the diff: never bless away a regression.
# `known-bug:` marks a live bug (the observation is today's wrong behaviour).
";

fn render(entries: &BTreeMap<String, Expect>) -> String {
    let mut s = HEADER.to_string();
    for (k, e) in entries {
        s += &format!("\n== {k}\n");
        if let Some(n) = &e.known_bug {
            s += &format!("known-bug: {n}\n");
        }
        if e.slow {
            s += "slow\n";
        }
        s += &e.obs;
        s += "\n";
    }
    s
}

/// Whether this host runs the x86-64 executables (the `x64` column).
const NATIVE_X64: bool = cfg!(all(target_os = "linux", target_arch = "x86_64"));

/// The observation as this host can check it: elsewhere than Linux x86-64 the `x64` column
/// is not compared, and without Node.js the `wasm` column is not.
fn mask(obs: &str, node: bool) -> String {
    if NATIVE_X64 && node {
        return obs.to_string();
    }
    obs.lines()
        .map(|l| {
            l.split(" | ")
                .map(|p| match p {
                    _ if !NATIVE_X64 && p.starts_with("x64 ") => "x64 ?",
                    _ if !node && p.starts_with("wasm ") => "wasm ?",
                    _ => p,
                })
                .collect::<Vec<_>>()
                .join(" | ")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Observes `progs` on all cores.
fn observe_all(progs: &[&Prog]) -> Vec<String> {
    let next = AtomicUsize::new(0);
    let out = Mutex::new(vec![String::new(); progs.len()]);
    let n = std::thread::available_parallelism().map_or(4, |n| n.get());
    std::thread::scope(|s| {
        for _ in 0..n {
            s.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(p) = progs.get(i) else { break };
                    let o = observe(&p.path);
                    out.lock().unwrap()[i] = o;
                }
            });
        }
    });
    out.into_inner().unwrap()
}

fn run(slow: bool) {
    if let Ok(only) = std::env::var("ADV_ONLY") {
        if !slow {
            for p in only.split(',').filter(|s| !s.is_empty()) {
                println!("== {p}\n{}", observe(Path::new(p)));
            }
        }
        return;
    }
    let file = root().join("expect.txt");
    let expect = parse_expect(&std::fs::read_to_string(&file).unwrap_or_default());
    let all = discover(&root());
    let bless = std::env::var("ADV_BLESS").is_ok_and(|v| v == "1");
    let node = onuri_adversarial::node().is_some();
    assert!(
        !bless || (NATIVE_X64 && node),
        "bless on a Linux x86-64 host with Node.js: elsewhere the x64 or wasm column is not run"
    );
    if !node {
        eprintln!("Node.js not found: the wasm column is not compared");
    }
    let progs: Vec<&Prog> = all
        .iter()
        .filter(|p| bless || expect.get(&p.rel).is_some_and(|e| e.slow) == slow)
        .collect();
    let got = observe_all(&progs);
    if bless {
        if slow {
            return;
        }
        let mut new = BTreeMap::new();
        for (p, o) in progs.iter().zip(got) {
            let mut e = expect.get(&p.rel).cloned().unwrap_or_default();
            e.obs = o;
            new.insert(p.rel.clone(), e);
        }
        std::fs::write(&file, render(&new)).unwrap();
        println!("blessed {} programs", new.len());
        return;
    }
    let mut fails = Vec::new();
    let mut known = 0;
    for (p, o) in progs.iter().zip(&got) {
        match expect.get(&p.rel) {
            None => fails.push(format!(
                "{}: not in expect.txt (run with ADV_BLESS=1 and review)\n{o}",
                p.rel
            )),
            Some(e) if mask(&e.obs, node) != mask(o, node) => {
                let why = match &e.known_bug {
                    Some(n) => format!(
                        "known bug ({n}) changed behaviour: if it is fixed, re-bless and remove the `known-bug:` mark"
                    ),
                    None => "observation changed".into(),
                };
                fails.push(format!(
                    "{}: {why}\n--- expected\n{}\n--- got\n{o}",
                    p.rel, e.obs
                ));
            }
            Some(e) => known += e.known_bug.is_some() as usize,
        }
    }
    if !slow {
        for k in expect.keys() {
            if !all.iter().any(|p| &p.rel == k) {
                fails.push(format!("{k}: in expect.txt but the program is gone"));
            }
        }
    }
    println!(
        "{} programs, {} failures, {known} known bugs unchanged",
        progs.len(),
        fails.len()
    );
    assert!(fails.is_empty(), "\n{}", fails.join("\n\n"));
}

/// Every program not marked `slow`.
#[test]
fn corpus() {
    run(false);
}

/// The programs marked `slow`.
#[test]
#[ignore = "slow programs of the adversarial corpus"]
fn corpus_slow() {
    run(true);
}
