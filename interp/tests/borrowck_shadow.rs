//! RFC-0013 stage 2 (§12; migration step M1 of §10): the IR borrow check in shadow mode.
//!
//! The old checker still decides every program; the IR check runs beside it and these tests
//! pin what it says:
//! - the attack list written before the code (`tests/borrowck/shadow/`, one `// ir:` verdict
//!   per file) gets its verdicts from the IR check alone, with the frontend's syntactic loan
//!   pass off (§11.10, B F12);
//! - the review probes of §11.10 get their recorded IR verdicts (`probes/expect.txt`);
//! - on the corpora (`interp/tests/data`, the adversarial corpus, the borrow fuzzer's
//!   reproducers, the probes and the attack list) every program on which the two checkers
//!   disagree is listed in `tests/borrowck/disagree.txt` with its direction and reason, and
//!   every listed program still disagrees (§10, "Disagreement is a test failure");
//! - on the same corpora, the IR check reports no error inside a generated function (a
//!   collection method, drop glue, the text library; §5.6, stage 3).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use onuri_interp::Diag;
use onuri_interp::front::Candidate;
use onuri_interp::front::borrowck::{self, Shadow};
use onuri_interp::front::loans::{self, Summary};

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
}

/// A corpus program is built as a C library when it says so (`// lib`, the fuzzer's
/// `// c-library`).
fn is_library(src: &str) -> bool {
    src.starts_with("// c-library") || src.contains("// lib")
}

fn shadow(src: &str) -> Shadow {
    borrowck::shadow(src, Candidate::A, is_library(src))
}

fn rule(d: &Diag) -> String {
    d.extra
        .iter()
        .find(|(k, _)| *k == "rule")
        .map_or_else(|| d.msg.clone(), |(_, v)| v.clone())
}

#[test]
fn the_attack_list_gets_its_verdicts_from_the_ir_check_alone() {
    let dir = repo().join("interp/tests/borrowck/shadow");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "onu"))
        .collect();
    files.sort();
    assert!(files.len() >= 28, "{} attack programs", files.len());
    let mut bad = Vec::new();
    for f in &files {
        let src = std::fs::read_to_string(f).unwrap();
        let want = src
            .lines()
            .next()
            .and_then(|l| l.split("ir: ").nth(1))
            .and_then(|r| r.split_whitespace().next())
            .unwrap_or_else(|| panic!("{}: no `// ir:` verdict", f.display()));
        let sh = shadow(&src);
        let got = match &sh.ir {
            None => format!(
                "not lowered ({})",
                sh.old_off
                    .as_ref()
                    .and_then(|r| r.as_ref().err())
                    .map_or(String::new(), Diag::to_json)
            ),
            Some(e) if e.is_empty() => "accept".into(),
            Some(_) => "reject".into(),
        };
        if got != want {
            bad.push(format!(
                "{}: want {want}, got {got} {:?}",
                f.file_name().unwrap().to_string_lossy(),
                sh.ir
            ));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn the_review_probes_get_their_ir_verdicts() {
    let dir = repo().join("interp/tests/borrowck/probes");
    let manifest = std::fs::read_to_string(dir.join("expect.txt")).unwrap();
    let mut checked = 0;
    for line in manifest.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let cols: Vec<&str> = line.split_whitespace().collect();
        let [file, _main, ir, ..] = cols.as_slice() else {
            panic!("bad line `{line}`");
        };
        let src = std::fs::read_to_string(dir.join(file)).unwrap();
        let sh = shadow(&src);
        match (&sh.ir, *ir) {
            (Some(e), "accept") => assert!(e.is_empty(), "{file}: {e:?}"),
            (Some(e), "reject") => assert!(!e.is_empty(), "{file}: the IR check accepts"),
            // A v0 type rule or RFC-0007 §11 rejects it before there is IR to check, in every
            // phase (§8.3.2): the probe stays rejected whatever the IR check would say.
            (None, "reject") => {
                let d = sh.old_off.unwrap().unwrap_err();
                assert!(
                    [
                        "cannot assign over this &mut[]",
                        "a resource that holds a view cannot be stored",
                        "a view field takes a borrow",
                        "has no `as_slice` in stage 1",
                    ]
                    .iter()
                    .any(|m| d.msg.contains(m)),
                    "{file}: not lowered with the loan pass off: {}",
                    d.to_json()
                );
                continue;
            }
            (ir, want) => panic!("{file}: want {want}, IR check {ir:?}"),
        }
        checked += 1;
    }
    assert!(checked >= 6, "{checked} probes checked on IR");
}

/// Every program of the corpora the shadow comparison runs on, relative to the repository: the
/// stage-1 corpus of §11.2 (the oracle programs, the litmus programs, the module packages, the
/// pilot and benchmark attempts, every `.onu` file of the interpreter's tests) and the attack
/// corpora (the adversarial corpus, the borrow fuzzer's reproducers, the §11.10 probes and the
/// stage-2 attack list). A package directory (with a `main.onu`) is one program.
fn corpus() -> Vec<String> {
    let root = repo();
    let mut out = Vec::new();
    for top in [
        "interp/tests",
        "tests/adversarial",
        "fuzz-borrow/tests/data",
        "cg-x64/tests",
        "litmus",
        "pilot",
        "bench/results",
        "selfhost",
    ] {
        let mut stack = vec![root.join(top)];
        while let Some(d) = stack.pop() {
            if d.join("main.onu").is_file() {
                out.push(d.strip_prefix(&root).unwrap().to_string_lossy().to_string());
                continue;
            }
            for e in std::fs::read_dir(&d).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                } else if p.extension().is_some_and(|x| x == "onu") {
                    out.push(p.strip_prefix(&root).unwrap().to_string_lossy().to_string());
                }
            }
        }
    }
    out.sort();
    out
}

fn shadow_of(rel: &str) -> Shadow {
    let p = repo().join(rel);
    if p.is_dir() {
        borrowck::shadow_dir(&p, Candidate::A)
    } else {
        shadow(&std::fs::read_to_string(p).unwrap())
    }
}

/// The disagreement file: program → (direction, reason).
fn recorded() -> BTreeMap<String, String> {
    let text = std::fs::read_to_string(repo().join("interp/tests/borrowck/disagree.txt")).unwrap();
    let mut out = BTreeMap::new();
    for line in text.lines() {
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        assert_eq!(cols.len(), 3, "`{line}`");
        assert!(
            out.insert(cols[0].to_string(), cols[1].to_string())
                .is_none(),
            "`{}` is listed twice",
            cols[0]
        );
    }
    out
}

/// §14.4 item 13: the check (summaries bottom-up over the call graph's components, one
/// dataflow per function for its summary and its errors) against the first version's
/// pipeline (every function analysed again each round, then a fresh analysis per function for
/// its errors). The errors must be the same, message for message. The summaries must be the
/// same except for a stale read the first version may keep (`loans::summaries`): a global it
/// reads that this check does not is one it writes.
fn differs_from_reference(sh: &Shadow) -> Option<String> {
    let (Some(ir), Some(mk)) = (&sh.ir, &sh.marked) else {
        return None;
    };
    let fast: Vec<String> = ir.iter().map(Diag::to_json).collect();
    let reference = loans::reference_check(mk);
    // The first version stopped after 256 rounds and failed closed (a 300-function chain or
    // cycle, §14.4 item 13); the worklist reaches the fixpoint there.
    if reference.iter().any(|d| rule(d) == "internal_no_fixpoint") {
        return None;
    }
    let slow: Vec<String> = reference.iter().map(Diag::to_json).collect();
    if fast != slow {
        return Some(format!("errors {fast:?}, the reference's {slow:?}"));
    }
    let new: BTreeMap<String, Summary> = loans::summaries_of(mk).into_iter().collect();
    let old: BTreeMap<String, Summary> = loans::reference_summaries_of(mk).into_iter().collect();
    for (f, o) in &old {
        let Some(n) = new.get(f) else {
            return Some(format!("{f}: no summary"));
        };
        let same = n.writes == o.writes
            && n.stores_borrowed == o.stores_borrowed
            && n.ties == o.ties
            && n.writes_through == o.writes_through
            && n.reads.is_subset(&o.reads)
            && o.reads.difference(&n.reads).all(|g| n.writes.contains(g));
        if !same {
            return Some(format!("{f}: summary {n:?}, the reference's {o:?}"));
        }
    }
    (new.len() != old.len()).then(|| "a different set of functions".into())
}

#[test]
fn every_disagreement_on_the_corpora_is_recorded() {
    let files = corpus();
    assert!(files.len() > 2000, "{} corpus programs", files.len());
    let next = AtomicUsize::new(0);
    let found: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());
    let reference: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let generated: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let counts: Mutex<BTreeMap<&'static str, usize>> = Mutex::new(BTreeMap::new());
    std::thread::scope(|s| {
        for _ in 0..3 {
            std::thread::Builder::new()
                .stack_size(256 << 20)
                .spawn_scoped(s, || {
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        let Some(f) = files.get(i) else { break };
                        let sh = shadow_of(f);
                        if let Some(why) = differs_from_reference(&sh) {
                            reference.lock().unwrap().push(format!("{f}: {why}"));
                        }
                        // §5.6, "Generated code is checked" (stage 3): no error inside a
                        // function lowering generated, whatever the program's own verdict.
                        for d in sh.ir.iter().flatten() {
                            if d.extra.iter().any(|(k, _)| *k == "generated") {
                                generated
                                    .lock()
                                    .unwrap()
                                    .push(format!("{f}: {}", d.to_json()));
                            }
                        }
                        let class = match (&sh.old, &sh.ir) {
                            (Ok(()), Some(e)) if e.is_empty() => "both accept",
                            (Ok(()), Some(e)) => {
                                found.lock().unwrap().insert(
                                    f.clone(),
                                    format!("old-accepts-new-rejects\t{}", rule(&e[0])),
                                );
                                "old accepts, new rejects"
                            }
                            (Err(_), None) => "not lowered with the loan pass off",
                            (Err(d), Some(e)) if e.is_empty() => {
                                found.lock().unwrap().insert(
                                    f.clone(),
                                    format!("old-rejects-new-accepts\t{}", rule(d)),
                                );
                                "old rejects, new accepts"
                            }
                            (Err(_), Some(_)) => "both reject",
                            (Ok(()), None) => unreachable!(),
                        };
                        *counts.lock().unwrap().entry(class).or_default() += 1;
                    }
                })
                .unwrap();
        }
    });
    let found = found.into_inner().unwrap();
    let counts = counts.into_inner().unwrap();
    let reference = reference.into_inner().unwrap();
    assert!(reference.is_empty(), "{}", reference.join("\n"));
    let generated = generated.into_inner().unwrap();
    assert!(generated.is_empty(), "{}", generated.join("\n"));
    eprintln!(
        "RFC-0013 M1 shadow comparison over {} programs: {counts:?}",
        files.len()
    );
    let rec = recorded();
    let mut bad = Vec::new();
    for (f, what) in &found {
        let dir = what.split('\t').next().unwrap();
        match rec.get(f) {
            Some(d) if d == dir => {}
            Some(d) => bad.push(format!("{f}: recorded as {d}, now {what}")),
            None => bad.push(format!("{f}: new disagreement, {what}")),
        }
    }
    for (f, d) in &rec {
        if f.starts_with("test:") {
            continue;
        }
        if !found.contains_key(f) {
            bad.push(format!("{f}: recorded as {d}, but the checkers now agree"));
        }
    }
    // The IR check never rejects a program the old checker accepts on these corpora: each
    // such difference must be fixed or shown unsafe by a run before it is recorded (§10).
    assert!(
        !found.values().any(|w| w.starts_with("old-accepts")) || bad.is_empty(),
        "{}",
        bad.join("\n")
    );
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn summaries_read_what_a_callee_writes_through_its_parameters() {
    // §5.6: drop glue frees through its parameter, so a call of it with no side-table entry
    // stays a deep write; `peek` only reads, so a call of it with no entry is a deep read.
    let src = "extern fn output(v: u32);
#[drop(close)] resource struct Tok { id: u32 }
fn close(t: Tok) { output(t.id); }
fn peek(v: &Vec<u32>) -> u32 { return v.len(); }
#[entry] fn main() { var v: Vec<u32> = Vec::new(); v.push(1); output(peek(&v)); let t = Tok { id: 1 }; }";
    let mk = borrowck::compile_marked(src, Candidate::A).unwrap();
    let sums: BTreeMap<String, onuri_interp::front::loans::Summary> =
        onuri_interp::front::loans::summaries_of(&mk)
            .into_iter()
            .collect();
    assert!(
        sums["@drop.Vec<u32>"].writes_through.contains(&0),
        "{sums:?}"
    );
    assert!(
        sums["@Vec<u32>.push"].writes_through.contains(&0),
        "{sums:?}"
    );
    assert!(sums["@peek"].writes_through.is_empty(), "{sums:?}");
}

/// §14.4 item 13 (review of #159): a 300-function chain and a 300-function cycle, numbered
/// both ways round. The worklist reaches the summaries' fixpoint (the first version gave up
/// after 256 rounds and failed closed): a callee 300 calls away that clears `G` conflicts with
/// the view `main` holds across the call, and one that only prints does not.
#[test]
fn long_chains_and_cycles_reach_their_fixpoint() {
    const N: usize = 300;
    let hdr = "extern fn output(v: u32);\nglobal var G: FixedVec<u32, 4> = FixedVec::new();\n";
    let main = "#[entry] fn main() {\n    let _ = G.push(1);\n    let s = G.as_slice();\n    f0(3);\n    output(s[0]);\n}\n";
    let act = |bad: bool| if bad { "G.clear();" } else { "output(n);" };
    let chain = |bad: bool| {
        let mut s = hdr.to_string();
        for i in 0..N {
            let body = if i == N - 1 {
                act(bad).to_string()
            } else {
                format!("f{}(n);", i + 1)
            };
            s += &format!("fn f{i}(n: u32) {{ {body} }}\n");
        }
        s + main
    };
    let cycle = |bad: bool, reverse: bool| {
        let mut s = hdr.to_string();
        for i in 0..N {
            let (next, writer) = if reverse {
                ((i + N - 1) % N, 1)
            } else {
                ((i + 1) % N, N - 1)
            };
            let a = if i == writer { act(bad) } else { "" };
            s += &format!("fn f{i}(n: u32) {{ {a} if n > 0 {{ f{next}(n - 1); }} }}\n");
        }
        s + main
    };
    let cases = [
        ("chain", chain(true), chain(false)),
        ("forward cycle", cycle(true, false), cycle(false, false)),
        ("reverse cycle", cycle(true, true), cycle(false, true)),
    ];
    for (what, bad, ok) in &cases {
        let e = shadow(bad).ir.unwrap();
        assert!(
            !e.is_empty() && e.iter().all(|d| rule(d) == "borrow_conflict"),
            "{what}: {e:?}"
        );
        assert_eq!(
            shadow(ok).ir_accepts(),
            Some(true),
            "{what}: {:?}",
            shadow(ok).ir
        );
    }
}

/// ADR-0030: in a C library, the `Map` generator's seed read (`@rand_seed` called by
/// `@Map<…>.rebuild`) re-enters nothing, while a call of `rand_seed` that the source wrote keeps
/// the foreign summary (the union over the exports, §8.3.3). Outside a C library both are
/// runtime imports.
#[test]
fn only_the_generated_seed_read_is_trusted_in_a_c_library() {
    let src = "extern fn rand_seed() -> u64;
global var G: FixedVec<u32, 4> = FixedVec::new();
global var M: Map<u32, u32> = Map::new();
#[export(\"ex\")] pub fn ex() { G.truncate(0); }
fn seed() -> u64 { return unsafe { rand_seed() }; }
#[export(\"run\")] pub fn run() -> u32 { M.insert(1u32, 2u32); return seed() as u32; }";
    for lib in [true, false] {
        let (m, funcs) = borrowck::with_marked(|| {
            if lib {
                onuri_interp::front::compile_library(src, Candidate::A)
            } else {
                onuri_interp::front::compile_with(src, Candidate::A)
            }
        });
        let mk = borrowck::Marked {
            module: m.unwrap(),
            funcs,
        };
        let sums: BTreeMap<String, Summary> = loans::summaries_of(&mk).into_iter().collect();
        let rebuild = &sums["@Map<u32, u32>.rebuild"];
        assert!(rebuild.writes.is_empty(), "lib {lib}: {rebuild:?}");
        let seed = &sums["@seed"];
        assert_eq!(
            seed.writes.iter().any(|g| g.contains('G')),
            lib,
            "lib {lib}: {seed:?}"
        );
    }
}

/// RFC-0013 §5.9 with no static length rule (issue #174, ADR-0045): the programs of
/// `tests/adversarial/length_loans`. A view used after the collection shrank, a view whose
/// bound is a call that clears the collection, and a view of a global used after a callee
/// cleared it are rejected by both checkers, the IR check by the rules it has: the view is a
/// pointer, and its loan conflicts with the shrinking call whatever integers exist. If the IR
/// check accepted one of them, a safe source program could hold a stale length and ADR-0045's
/// claim would be false. Each must be rejected by the IR check with `borrow_conflict` (the view's
/// loan), and the two Fixed-type forms of §6.3 are among them (`fixed_*`, ADR-0049 entry
/// condition 2). The controls (`*_ok`, `*_traps`) are accepted by both: the view's
/// last use is before the shrink, an index from an old length is checked against the new one,
/// and the generated `truncate` holds no length across a destructor that changes the global.
#[test]
fn a_stale_length_in_source_is_rejected_by_the_pointer_rules_alone() {
    let dir = repo().join("tests/adversarial/length_loans");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    files.sort();
    let (mut rejected, mut accepted, mut fixed) = (0, 0, 0);
    let mut bad = Vec::new();
    for f in files {
        let name = f.file_name().unwrap().to_string_lossy().to_string();
        let sh = shadow(&std::fs::read_to_string(&f).unwrap());
        let control = name.ends_with("_ok.onu") || name.ends_with("_traps.onu");
        if control {
            accepted += 1;
            if sh.old.is_err() || sh.ir_accepts() != Some(true) {
                bad.push(format!(
                    "{name}: a control is rejected: {:?} {:?}",
                    sh.old, sh.ir
                ));
            }
        } else {
            rejected += 1;
            let ir = sh.ir.clone().unwrap_or_default();
            // By the pointer rules: a loan conflict, not some other error that happens to
            // reject the program (ADR-0049 entry condition 2).
            if sh.old.is_ok() || !ir.iter().any(|d| rule(d) == "borrow_conflict") {
                bad.push(format!(
                    "{name}: old {:?}, IR check {:?}",
                    sh.old,
                    ir.iter().map(rule).collect::<Vec<_>>()
                ));
            }
            if name.starts_with("fixed_") {
                fixed += 1;
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    assert!(rejected >= 8 && accepted >= 6, "{rejected} {accepted}");
    // The two Fixed-type forms of RFC-0013 §6.3 (a `for` over a view of a local and of a
    // global `FixedVec`), besides `&f[0..h(&mut f)]` (`view_bound_calls_clear`).
    assert!(fixed >= 2, "{fixed}");
}
