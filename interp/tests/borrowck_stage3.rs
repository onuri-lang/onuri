//! RFC-0013 stage 3 (§12, "Calls and context"), still in shadow mode (M1): the old checker
//! decides every program.
//!
//! - **The #71 regression suite** (§11.1, `tests/borrowck/pr71/`): each file's first line gives
//!   the verdict on `main` (`main=run=N`: accepted, and the entry returns `N`; `main=reject`)
//!   and the verdict of the IR check alone, with the syntactic loan pass off (`ir=accept`,
//!   `ir=reject`, or `ir=none` when a rule that stays in every phase — a v0 type rule, the move
//!   check, RFC-0007 §11 — rejects the program before there is IR to check).
//! - **The two `a2` checks agree** (§8.1): a pointer `keep_across_await` cannot keep is a loan
//!   the IR check finds live across the `suspend`.
//!
//! The checks of generated functions (§5.6) and E8's exit rule (§8.3.1) are tested on IR text
//! in `front::loans`, and on every program of the corpora in `borrowck_shadow.rs`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use onuri_interp::Diag;
use onuri_interp::check::check;
use onuri_interp::front::borrowck::{self, Lost, Marked};
use onuri_interp::front::{Candidate, compile_with, loans};
use onuri_interp::host::EmbeddedHost;
use onuri_interp::interp::{Machine, Outcome, Val};

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
}

fn rule(d: &Diag) -> String {
    d.extra
        .iter()
        .find(|(k, _)| *k == "rule")
        .map_or_else(|| d.msg.clone(), |(_, v)| v.clone())
}

fn onu_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().is_some_and(|x| x == "onu") {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

#[test]
fn the_pr71_suite_has_its_expected_verdicts() {
    let dir = repo().join("interp/tests/borrowck/pr71");
    let files = onu_files(&dir);
    assert!(files.len() >= 64, "{} programs", files.len());
    let mut bad = Vec::new();
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for f in &files {
        let name = f.file_name().unwrap().to_string_lossy().to_string();
        let src = std::fs::read_to_string(f).unwrap();
        let head = src.lines().next().unwrap();
        let mut words = head
            .strip_prefix("// pr71: ")
            .unwrap_or_else(|| panic!("{name}: no `// pr71:` line"))
            .split_whitespace();
        let main = words.next().unwrap().strip_prefix("main=").unwrap();
        let ir = words.next().unwrap().strip_prefix("ir=").unwrap();
        let sh = borrowck::shadow(&src, Candidate::A, false);
        // The verdict on `main` (M1: the old checker decides), and the value an accepted
        // program returns.
        let got_main = match &sh.old {
            Err(_) => "reject".to_string(),
            Ok(()) => {
                let m = compile_with(&src, Candidate::A).unwrap();
                match check(&m) {
                    Err(e) => format!("check-reject {}", e[0].to_json()),
                    Ok(_) => {
                        let mut vm = Machine::new(&m, EmbeddedHost::new(0)).unwrap();
                        match vm.run_entry() {
                            Ok(Outcome::Returned(Val::Int { v, .. })) => format!("run={v}"),
                            o => format!("run: {o:?}"),
                        }
                    }
                }
            }
        };
        let got_ir = match &sh.ir {
            None => "none",
            Some(e) if e.is_empty() => "accept",
            Some(_) => "reject",
        };
        if got_main != main || got_ir != ir {
            bad.push(format!(
                "{name}: want main={main} ir={ir}, got main={got_main} ir={got_ir} ({:?})",
                sh.ir
                    .as_ref()
                    .map(|e| e.iter().map(Diag::to_json).collect::<Vec<_>>())
            ));
        }
        // A program `main` accepts is never one the IR check rejects (R4).
        if sh.old.is_ok() && got_ir != "accept" {
            bad.push(format!("{name}: accepted on main, IR check {got_ir}"));
        }
        let class = format!(
            "main={} ir={ir}",
            if main.starts_with("run") { "run" } else { main }
        );
        *counts.entry(class).or_default() += 1;
    }
    eprintln!("RFC-0013 §11.1, the #71 suite: {counts:?}");
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    // What the IR check alone accepts of the programs `main` rejects: only the two forms whose
    // index runs before the buffer pointer is read (`v[h(&mut v)]`, §6.1 "O2 against main");
    // they are safe as lowered, are recorded in `disagree.txt`, and become rejections when
    // stage 4 switches lowering to O2 (§6.3).
    assert_eq!(counts.get("main=reject ir=accept"), Some(&2), "{counts:?}");
    assert!(counts["main=run ir=accept"] >= 14, "{counts:?}");
    assert!(counts["main=reject ir=reject"] >= 18, "{counts:?}");
}

/// Compile `src` for §8.1's agreement test: the loan pass off (so the frontend's own `a2`
/// check of held views does not answer first), `keep_across_await` recording what it cannot
/// keep instead of rejecting, and the marked IR captured.
fn lost_and_marked(src: &str) -> Option<(Marked, Vec<Lost>)> {
    let ((m, funcs), lost) = borrowck::test_only_collect_lost(|| {
        borrowck::test_only_without_old_checker(|| {
            borrowck::with_marked(|| compile_with(src, Candidate::A))
        })
    });
    let module = m.ok()?;
    Some((Marked { module, funcs }, lost))
}

/// A poll function, and each pointer it loses with whether the IR check has its `a2` loan.
type LostPtrs = (String, Vec<(String, bool)>);

/// The pointers among the values `keep_across_await` lost, per poll function, and for each
/// whether the IR check finds that very pointer's loan live across a `suspend`
/// (`a2_borrow_across_await`). Per lost pointer, not per function (issue #181 item 2): a
/// function that loses two pointers needs two loans reported.
fn agreement(src: &str) -> Option<Vec<LostPtrs>> {
    let (mk, lost) = lost_and_marked(src)?;
    let mut by_fn: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for l in lost {
        if loans::pointer_values_of(&mk, &l.func).contains(&l.value) {
            let vs = by_fn.entry(l.func).or_default();
            if !vs.contains(&l.value) {
                vs.push(l.value);
            }
        }
    }
    Some(
        by_fn
            .into_iter()
            .map(|(f, vs)| {
                let a2 = loans::a2_loans_of(&mk, &f);
                let vs = vs.into_iter().map(|v| {
                    let has = a2.contains(&v);
                    (v, has)
                });
                (f, vs.collect())
            })
            .collect(),
    )
}

const TASK: &str = "extern fn output(v: u32);
fn tick(w: Waker) -> Option<u32> { return Some(1); }
fn rd(s: &[u32]) -> u32 { return s[0]; }
fn peek(x: &u32) -> u32 { return *x; }
resource struct H { d: &[u32] }
global var G: FixedVec<u32, 4> = FixedVec::new();
global var A: [u32; 4] = [0u32; 4];
#[entry] fn main() { t::start(0, 1); let _ = t::poll(0, Waker { slot: 0, gen: 1 }); }
";

/// §8.1: "The two checks must agree: a pointer that `keep_across_await` cannot keep must also
/// be a loan that is live across `suspend`." Each body holds a pointer across an `await` in
/// another way; `keep_across_await` loses it, and the IR check, on the poll function as it was
/// before that pass, reports the loan.
#[test]
fn a_pointer_keep_across_await_cannot_keep_is_a_loan_live_across_suspend() {
    let bodies = [
        // A view of a task local.
        (
            "var a = [1u32, 2]; let s = &a[0..2]; let x = await tick(); output(s[0] + x);",
            true,
        ),
        (
            "var v: FixedVec<u32, 4> = FixedVec::new(); let _ = v.push(k); let s = v.as_slice(); let x = await tick(); output(rd(s) + x);",
            true,
        ),
        // A `&mut` view of one.
        (
            "var a = [1u32, 2]; let s = &mut a[0..2]; let x = await tick(); s[0] = x; output(a[0]);",
            true,
        ),
        // A reference to a task local.
        (
            "var n = k; let r = &n; let x = await tick(); output(peek(r) + x);",
            false,
        ),
        // A view of a global (another entry may run during the suspension).
        (
            "let _ = G.push(k); let s = G.as_slice(); let x = await tick(); output(s[0] + x);",
            true,
        ),
        (
            "let s = &A[0..2]; let x = await tick(); output(s[0] + x);",
            true,
        ),
        // Through a call result tied to its argument.
        (
            "var a = [1u32, 2]; let s = idv(&a[0..2]); let x = await tick(); output(s[0] + x);",
            true,
        ),
        // In a loop: the view is formed before the loop and used after each `await`.
        (
            "var a = [1u32, 2]; let s = &a[0..2]; var i = 0u32; while i < 2 { let x = await tick(); output(s[i] + x); i += 1; }",
            true,
        ),
        // On one branch only.
        (
            "var a = [1u32, 2]; let s = &a[0..2]; if k > 0 { let x = await tick(); output(s[0] + x); } else { output(s[1]); }",
            true,
        ),
    ];
    let mut bad = Vec::new();
    for (b, want_lost) in bodies {
        let src = format!(
            "{TASK}fn idv(s: &[u32]) -> &[u32] {{ return s; }}\n#[tasks(1)] async fn t(k: u32) {{ {b} }}"
        );
        // On `main` the program is rejected: `a2`, or rule B's form of it for a global.
        match compile_with(&src, Candidate::A) {
            Err(d) if ["a2_borrow_across_await", "global_borrow_escapes"].contains(&&*rule(&d)) => {
            }
            r => bad.push(format!(
                "{b}: main gives {:?}",
                r.map(|_| ()).map_err(|d| d.to_json())
            )),
        }
        let Some((mk, lost)) = lost_and_marked(&src) else {
            bad.push(format!("{b}: not lowered"));
            continue;
        };
        // The IR check alone reports the loan, whether or not `keep_across_await` lost a
        // pointer (a `&u32` binding is read once where it is bound, so what that pass loses
        // there is the integer; the IR check sees the reference's loan at its later use).
        let e = loans::check(&mk);
        if !e.iter().any(|d| rule(d) == "a2_borrow_across_await") {
            bad.push(format!("{b}: the IR check has no a2: {e:?}"));
        }
        let ag = agreement(&src).unwrap();
        let lost_ptr = !ag.is_empty();
        for (f, vs) in ag {
            for (v, a2) in vs {
                if !a2 {
                    bad.push(format!(
                        "{b}: {f} loses {v}, and the IR check has no a2 for it"
                    ));
                }
            }
        }
        if lost_ptr != want_lost {
            bad.push(format!("{b}: lost {lost:?}"));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    // Two pointers lost in one function: each needs its own loan reported (issue #181 item 2;
    // one `a2` report for the function is not agreement).
    let src = format!(
        "{TASK}#[tasks(1)] async fn t(k: u32) {{ var a = [1u32, 2]; var b = [3u32, 4]; let s = &a[0..2]; let u = &mut b[0..2]; let x = await tick(); u[0] = x; output(s[0] + u[1]); }}"
    );
    let ag = agreement(&src).unwrap();
    let vs: Vec<&(String, bool)> = ag.iter().flat_map(|(_, vs)| vs).collect();
    assert!(vs.len() >= 2 && vs.iter().all(|(_, a2)| *a2), "{ag:?}");
    // What both keep: a view of a text literal, a view that ends before the `await`, and a
    // view formed again after it.
    for b in [
        "let s = \"ab\"; let x = await tick(); output(s.byte_len() + x);",
        "var a = [1u32, 2]; let s = &a[0..2]; output(s[0]); let x = await tick(); output(a[1] + x);",
        "var a = [1u32, 2]; let x = await tick(); let s = &a[0..2]; output(s[0] + x);",
    ] {
        let src = format!("{TASK}#[tasks(1)] async fn t(k: u32) {{ {b} }}");
        compile_with(&src, Candidate::A).unwrap_or_else(|d| panic!("{b}: {}", d.to_json()));
        let (mk, lost) = lost_and_marked(&src).unwrap();
        assert!(lost.is_empty(), "{b}: {lost:?}");
        let e = loans::check(&mk);
        assert!(e.is_empty(), "{b}: {e:?}");
    }
}

/// The same agreement on every program of the corpora that has an `async fn` (§8.1, §11.2).
#[test]
fn the_a2_checks_agree_on_every_async_program_of_the_corpora() {
    let root = repo();
    let mut files = Vec::new();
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
        files.extend(onu_files(&root.join(top)));
    }
    let (mut programs, mut lowered, mut lost_ptrs) = (0, 0, 0);
    let mut bad = Vec::new();
    for f in files {
        let src = std::fs::read_to_string(&f).unwrap();
        if !src.contains("async fn") || src.starts_with("// c-library") || src.contains("// lib") {
            continue;
        }
        programs += 1;
        let Some(a) = agreement(&src) else { continue };
        lowered += 1;
        for (func, vs) in a {
            lost_ptrs += vs.len();
            for (v, a2) in vs {
                if !a2 {
                    bad.push(format!(
                        "{}: {func} loses {v} across an `await`, and the IR check reports no a2 for it",
                        f.strip_prefix(&root).unwrap().display()
                    ));
                }
            }
        }
    }
    eprintln!(
        "RFC-0013 §8.1 agreement: {programs} async programs, {lowered} lowered, {lost_ptrs} lost pointers"
    );
    assert!(programs >= 60 && lowered >= 40, "{programs} {lowered}");
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
