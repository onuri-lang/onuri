//! The borrow-checker soundness fuzzer (`onuri_fuzz_borrow`, `oir-fuzz-borrow`) and the
//! interpreter's debug checks it relies on (`onuri_interp::interp::dbg`).
//!
//! The checks must fire on unsound programs and stay silent on sound ones. A program the
//! checker accepts never faults them, so the unsound programs here are built from accepted
//! ones by editing their IR: a call to a harmless function is redirected to one that changes
//! the borrowed memory, which is exactly what the checker would have rejected in the source.

use onuri_fuzz_borrow::{self as fuzz, GenCfg, Verdict};
use onuri_interp::front::{Candidate, compile_with, ref_params};
use onuri_interp::interp::{DebugChecks, Ext, Host, Machine, Memory, Val};
use onuri_interp::ir::{Module, Op, Ty};
use onuri_interp::parse::parse;

struct Out(Vec<u64>);

impl Host for Out {
    fn call(&mut self, name: &str, args: &[Val], _mem: &mut Memory) -> Result<Ext, String> {
        match (name, args) {
            ("output", [Val::Int { v, .. }]) => {
                self.0.push(*v);
                Ok(Ext::Ret(Val::Unit))
            }
            _ => Err(format!("unknown extern `{name}`")),
        }
    }
    fn mmio_read(&mut self, _addr: u64, _bits: u8) -> u64 {
        0
    }
    fn mmio_write(&mut self, _addr: u64, _value: u64) {}
}

const PRELUDE: &str = "extern fn output(v: u32);
global var G: FixedVec<u32, 4> = FixedVec::new();
fn fill() { let _ = G.push(1u32); let _ = G.push(2u32); let _ = G.push(3u32); let _ = G.push(4u32); }
fn shrink() { G.clear(); let _ = G.push(9u32); }
fn refill() { G.clear(); let _ = G.push(9u32); let _ = G.push(9u32); let _ = G.push(9u32); let _ = G.push(9u32); }
fn peek() -> u32 { return G[0]; }
fn nop() { }
fn zero() -> u32 { return 0u32; }
";

/// `src` (after the prelude), accepted, with each call `@from` inside `@in_fn` made a call to `@to`.
fn edited(src: &str, in_fn: &str, from: &str, to: &str) -> (Module, String) {
    let src = format!("{PRELUDE}{src}");
    let mut m = compile_with(&src, Candidate::A).unwrap_or_else(|d| panic!("{}", d.to_json()));
    let f = m.fns.iter_mut().find(|f| f.name == in_fn).unwrap();
    let mut n = 0;
    for b in &mut f.blocks {
        for i in &mut b.insts {
            if let Op::Call(g, _) = &mut i.op
                && g == from
            {
                *g = to.to_string();
                n += 1;
            }
        }
    }
    assert!(n > 0, "no call to {from} in {in_fn}");
    (m, src)
}

/// Run `m`'s entry: with the debug checks for `src`'s reference parameters, or without.
fn run(m: &Module, checks: Option<DebugChecks>) -> Result<Vec<u64>, String> {
    let mut vm = Machine::new(m, Out(Vec::new())).unwrap();
    if let Some(c) = checks {
        vm.enable_debug_checks(c);
    }
    vm.run_entry().map_err(|d| d.msg)?;
    Ok(vm.host.0)
}

fn fault(src: &str, in_fn: &str, from: &str, to: &str, want: &str, plain: &[u64]) {
    let (m, src) = edited(src, in_fn, from, to);
    // Without the checks nothing changes: the stale value is read silently.
    assert_eq!(run(&m, None).as_deref(), Ok(plain));
    let e = run(&m, Some(ref_params(&src).unwrap())).unwrap_err();
    assert!(e.contains(want), "want `{want}`, got `{e}`");
    // The unedited program is clean under the checks.
    let ok = compile_with(&src, Candidate::A).unwrap();
    run(&ok, Some(ref_params(&src).unwrap())).unwrap();
}

#[test]
fn a_view_read_after_its_collection_shrank_is_a_stale_read() {
    // `fn f(s: &[u32]) { bump(); return s[3]; }`: the pre-#100 `global_loan_across_call` hole.
    fault(
        "fn rd(s: &[u32]) -> u32 { nop(); return s[3]; }
#[entry] fn main() { fill(); output(rd(G.as_slice())); }",
        "@rd",
        "@nop",
        "@shrink",
        "debug check: stale read: the slot is past",
        &[4],
    );
}

#[test]
fn a_shared_view_that_sees_a_later_write_is_stale() {
    // The length is back to 4, so only the alias stamp sees it.
    fault(
        "fn rd(s: &[u32]) -> u32 { nop(); return s[1]; }
#[entry] fn main() { fill(); output(rd(G.as_slice())); }",
        "@rd",
        "@nop",
        "@refill",
        "stale read through a shared view (`&` parameter of `@rd`)",
        &[9],
    );
}

#[test]
fn memory_lent_to_a_mut_parameter_is_not_read_through_another_path() {
    fault(
        "global var A: [u32; 4] = [1u32; 4];
fn peeka() -> u32 { return A[0]; }
fn wr(s: &mut [u32]) -> u32 { s[0] = 7u32; return zero(); }
#[entry] fn main() { output(wr(&mut A)); output(A[0]); }",
        "@wr",
        "@zero",
        "@peeka",
        "alias of a unique borrow",
        &[7, 7],
    );
}

#[test]
fn a_shared_view_is_never_written() {
    fault(
        "fn put(s: &mut [u32]) { s[0] = 5u32; }
fn keep(s: &[u32]) { }
fn rd(s: &[u32]) -> u32 { keep(s); return s[0]; }
#[entry] fn main() { fill(); output(rd(G.as_slice())); }",
        "@rd",
        "@keep",
        "@put",
        "write through a shared view",
        &[5],
    );
}

#[test]
fn a_stack_object_is_freed_when_its_call_returns() {
    let m = parse(
        "onuri.ir 0
fn @f() -> ptr<u32, private> {
^entry:
    %a = stack.alloc u32
    %k = const u32 7
    store %a, %k
    ret %a
}
entry
fn @main() -> u32 {
^entry:
    %p = call @f()
    %v = load %p
    ret %v
}
",
    )
    .unwrap();
    let mut vm = Machine::new(&m, Out(Vec::new())).unwrap();
    assert!(vm.run_entry().is_ok());
    let mut vm = Machine::new(&m, Out(Vec::new())).unwrap();
    vm.enable_debug_checks(DebugChecks::default());
    let e = vm.run_entry().unwrap_err();
    assert!(e.msg.contains("use after scope end"), "{}", e.to_json());
}

#[test]
fn reference_parameters_come_from_the_parser() {
    let c = ref_params(
        "fn a(s: &[u32], n: u32, v: &mut FixedVec<u32, 4>) -> u32 { return 0u32; }\n\
         fn b(t: &mut [u32]) { }\nfn c(x: u32) { }\n\
         // fn c(x: &mut [u32]) is not a signature\n",
    )
    .unwrap();
    let a = &c.protect["@a"];
    assert_eq!(a.len(), 2);
    assert_eq!(
        (a[0].ptr.as_str(), a[0].len.as_deref(), a[0].unique),
        ("%arg.s", Some("%arg.s.len"), false)
    );
    assert_eq!(
        (a[1].ptr.as_str(), a[1].len.as_deref(), a[1].unique),
        ("%arg.v", None, true)
    );
    assert!(c.protect["@b"][0].unique);
    assert!(!c.protect.contains_key("@c"));
}

/// A signature in a comment is not one: with a text scanner, `rd`'s `s` would be taken for a
/// `&mut` parameter, and reading `G` while `rd` runs would be a false alias.
#[test]
fn a_signature_in_a_comment_is_ignored() {
    let src = "extern fn output(v: u32);
global var G: FixedVec<u32, 4> = FixedVec::new();
fn peek() -> u32 { return G[0]; }
fn rd(s: &[u32]) -> u32 { return s[0] + peek(); } // an older version was: fn rd(s: &mut [u32])
#[entry] fn main() { let _ = G.push(1u32); output(rd(G.as_slice())); }
";
    assert_eq!(fuzz::run_source(src), Verdict::Clean);
}

/// `Memory::dbg_coll` reads the collections' IR layouts directly: the inline array and the
/// length of a `FixedVec`/`FixedString`, the buffer, length and capacity of a `Vec`, and the
/// entry store as a `Map`'s first field. A layout change must update it.
#[test]
fn collection_layouts_are_what_the_debug_checks_read() {
    let m = compile_with(
        "global var G: FixedVec<u32, 4> = FixedVec::new();
global var GS: FixedString<8> = FixedString::new();
global var GV: Vec<u32> = Vec::new();
global var GM: Map<u32, u32> = Map::new();
#[entry] fn main() { let _ = G.push(1u32); let _ = GS.push_str(\"a\"); GV.push(1u32); let _ = GM.insert(1u32, 2u32); }
",
        Candidate::A,
    )
    .unwrap();
    let recv = |f: &str| -> Ty {
        let f = m.func(f).unwrap_or_else(|| panic!("no {f}"));
        match &f.params[0].1 {
            Ty::Ptr { pointee, .. } => (**pointee).clone(),
            t => panic!("{t:?}"),
        }
    };
    let u32t = Ty::Int {
        signed: false,
        bits: 32,
    };
    let fixed = |n: &str, e: Ty, cap: u64| {
        Ty::Struct(n.into(), vec![Ty::Array(Box::new(e), cap), u32t.clone()])
    };
    assert_eq!(
        recv("@FixedVec<u32, 4>.push"),
        fixed("FixedVec<u32, 4>", u32t.clone(), 4)
    );
    let u8t = Ty::Int {
        signed: false,
        bits: 8,
    };
    assert_eq!(
        recv("@FixedString<8>.push_str"),
        fixed("FixedString<8>", u8t, 8)
    );
    match recv("@Vec<u32>.push") {
        Ty::Struct(n, fs) => {
            assert_eq!(n, "Vec<u32>");
            assert!(
                matches!(&fs[0], Ty::Ptr { pointee, .. } if **pointee == u32t),
                "{fs:?}"
            );
            assert_eq!(fs[1..3], [u32t.clone(), u32t.clone()]);
        }
        t => panic!("{t:?}"),
    }
    match recv("@Map<u32, u32>.insert") {
        Ty::Struct(n, fs) => {
            assert_eq!(n, "Map<u32, u32>");
            assert!(
                matches!(&fs[0], Ty::Struct(v, _) if v.starts_with("Vec<")),
                "{fs:?}"
            );
        }
        t => panic!("{t:?}"),
    }
}

#[test]
fn the_minimizer_keeps_the_failure() {
    let src = "a\nkeep {\n    x\n    y\n}\nb\n";
    let m = fuzz::minimize(src, &|s: &str| s.contains('y'));
    assert_eq!(m, "    y\n");
}

/// `data/fuzz_borrow/`: minimized findings. The `pre100_*` programs are holes PR #100 closed
/// (the fuzzer rediscovers them on the frontend before it), so they are rejected now. The
/// others are open holes on `main`: accepted, and they fault under the debug checks. When a
/// fix makes one rejected, rename it and drop its shape from [`known_hole`].
#[test]
fn minimized_findings() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/fuzz_borrow");
    let mut n = 0;
    for e in std::fs::read_dir(&dir).unwrap() {
        let p = e.unwrap().path();
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        let src = std::fs::read_to_string(&p).unwrap();
        let v = fuzz::run_source(&src);
        if name.starts_with("pre100_") {
            assert!(matches!(v, Verdict::Rejected(_)), "{name}: {v:?}");
        } else {
            assert!(
                matches!(v, Verdict::Hole { .. }) && known_hole(&src),
                "{name} no longer faults (fixed?): {v:?}"
            );
        }
        n += 1;
    }
    assert_eq!(n, 10);
}

/// Open holes the fuzzer finds on `main` today (tracked; ADR-0007 principle 2), matched on a
/// *minimized* program. A finding of another shape fails the smoke test. #139 fixes all three:
/// when it lands, remove these entries and the `data/fuzz_borrow` repros that are not
/// `pre100_*` (or rename them `fixed_*` and require them to be rejected).
///
/// - hole 1: #141, a `for` over a value-scope view holds no loan;
/// - hole 2: #142, a value-scope view passed through a view-returning call is not lent to the
///   outer call;
/// - hole 3: #143, a range bound or `get` argument that changes the base runs after the base
///   is viewed;
/// - hole 4: #145, a re-slice of a value-scope view of a global may be lent to a callee that
///   changes it (possibly fixed by #139 too; check there).
fn known_hole(src: &str) -> bool {
    src.lines().any(|l| {
        let t = l.trim_start();
        // Hole 1: a `for` over a view made by a value scope (`for e in { G.as_slice() }
        // { G.clear(); }`, also an `if` or `match` value, or one passed through a call such as
        // `idv({ … })`) holds no loan of what the view borrows.
        let for_value_scope = t.starts_with("for ") && t.matches('{').count() > 1;
        // Hole 2: a value-scope view passed through a call that returns a view, with a later
        // argument that changes the global (`rd(idv(if c { G.as_slice() } else { … }),
        // bumpr())`), is not an overlapping access.
        let call_of_value_scope = ["(if ", "(match ", "({"].iter().any(|p| {
            t.match_indices(p).any(|(i, _)| {
                t[..i]
                    .chars()
                    .last()
                    .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
            })
        });
        // Hole 3: an index, a range bound or
        // a `get(range)` argument that calls a function which changes the base
        // (`&v[0u32..pushr(&mut v)]`, `&v.as_slice()[0..pushr(&mut v)]`,
        // `&{ v.as_slice() }[0..pushr(&mut v)]`, `t.get(0..pushb(&mut b))`) runs after the
        // base's view and length were taken.
        let call_in_bound = bracket_args(t).iter().any(|a| has_call(a));
        // Hole 4: a re-slice of a block value (`&{ G.as_slice() }[0..3]`, `&mut { … }[…]`).
        let reslice_value_scope = ["&{", "&mut {"]
            .iter()
            .any(|p| t.match_indices(p).any(|(i, _)| t[i..].contains("}[")));
        for_value_scope || call_of_value_scope || call_in_bound || reslice_value_scope
    })
}

/// The text inside each `[…]` and `.get(…)` of a line.
fn bracket_args(t: &str) -> Vec<&str> {
    let mut out = Vec::new();
    for (open, close, skip) in [('[', ']', 1), ('(', ')', 5)] {
        for (i, _) in t.match_indices(if open == '[' { "[" } else { ".get(" }) {
            let start = i + skip;
            let mut depth = 1;
            for (j, c) in t[start..].char_indices() {
                if c == open {
                    depth += 1;
                } else if c == close {
                    depth -= 1;
                    if depth == 0 {
                        out.push(&t[start..start + j]);
                        break;
                    }
                }
            }
        }
    }
    out
}

/// Whether `s` calls a function (`name(`) other than `len()`/`byte_len()`.
fn has_call(s: &str) -> bool {
    s.match_indices('(').any(|(i, _)| {
        let name: String = s[..i]
            .chars()
            .rev()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect();
        !name.is_empty() && name != "nel" && name != "nel_etyb"
    })
}

/// CI-sized smoke run: the 2000 programs of seeds `SMOKE..SMOKE + 2000`, split across threads
/// (the same programs on any machine). The generator must reach the checker (a fair share
/// accepted), no accepted program may break the interpreter, and every soundness finding,
/// minimized first, must be a known open hole.
#[test]
fn smoke_2000_programs() {
    const SMOKE: u64 = 7_000_000;
    const N: u64 = 2000;
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get().min(8)) as u64;
    let results: Vec<_> = std::thread::scope(|s| {
        let hs: Vec<_> = (0..threads)
            .map(|t| {
                let (lo, hi) = (SMOKE + N * t / threads, SMOKE + N * (t + 1) / threads);
                std::thread::Builder::new()
                    .stack_size(256 << 20)
                    .spawn_scoped(s, move || {
                        let mut cfg = GenCfg::current();
                        cfg.c_library = true;
                        let (st, found) = fuzz::campaign(lo, hi - lo, cfg);
                        let found: Vec<_> = found
                            .into_iter()
                            .map(|f| {
                                let min = match &f.verdict {
                                    Verdict::Hole { .. } => {
                                        fuzz::minimize(&f.src, &fuzz::same_failure(&f.verdict))
                                    }
                                    _ => f.src.clone(),
                                };
                                (f, min)
                            })
                            .collect();
                        (st, found)
                    })
                    .unwrap()
            })
            .collect();
        hs.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let (mut programs, mut accepted) = (0, 0);
    for (st, found) in results {
        programs += st.programs;
        accepted += st.accepted;
        for (f, min) in found {
            match &f.verdict {
                Verdict::Hole { .. } if known_hole(&min) => {}
                v => panic!("seed {}: {v:?}\nminimized:\n{min}", f.seed),
            }
        }
    }
    assert_eq!(programs, N);
    assert!(
        accepted * 100 >= programs * 15,
        "only {accepted} of {programs} programs are accepted"
    );
}
