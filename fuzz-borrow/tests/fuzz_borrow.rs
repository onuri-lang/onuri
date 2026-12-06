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

/// `data/fuzz_borrow/`: minimized findings, all rejected now. The `pre100_*` programs are
/// holes PR #100 closed (the fuzzer rediscovers them on the frontend before it); the
/// `fixed139_*` programs are the holes it found on main, closed by #139 (#141, #142, #143,
/// #145); `fixed161_*` is #161 (a callback handed to foreign code re-enters during an extern
/// call, under the host's `register`). An open hole's repro would be named otherwise, fault under the debug checks and be
/// covered by an entry of [`KNOWN_HOLES`].
#[test]
fn minimized_findings() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/fuzz_borrow");
    let mut n = 0;
    for e in std::fs::read_dir(&dir).unwrap() {
        let p = e.unwrap().path();
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        let src = std::fs::read_to_string(&p).unwrap();
        let v = fuzz::run_source(&src);
        if name.starts_with("pre100_")
            || name.starts_with("fixed139_")
            || name.starts_with("fixed161_")
        {
            assert!(matches!(v, Verdict::Rejected(_)), "{name}: {v:?}");
        } else {
            assert!(
                matches!(v, Verdict::Hole { .. }) && known_hole(&src, &v),
                "{name} no longer faults (fixed?): {v:?}"
            );
        }
        n += 1;
    }
    assert_eq!(n, 11);
}

/// An open hole the smoke test tolerates until it is fixed: its tracking issue, the fault
/// classes it shows, and its shape on one line of a minimized program.
struct KnownHole {
    #[allow(dead_code)]
    issue: &'static str,
    classes: &'static [&'static str],
    shape: fn(&str) -> bool,
}

/// Open holes the fuzzer finds on `main` today (tracked; ADR-0007 principle 2). None: #139
/// closed the four it found (#141, #142, #143, #145). When the fuzzer finds a hole that is
/// tracked but not fixed yet, add an entry with its issue, its classes and its shape (see
/// [`EXAMPLE_HOLES`]), and its minimized repro to `data/fuzz_borrow`; remove both with the fix.
const KNOWN_HOLES: &[KnownHole] = &[];

const STALE: &[&str] = &["stale read", "stale read through a shared view"];

/// The four holes #139 closed, kept as entries the matcher's own tests use.
const EXAMPLE_HOLES: &[KnownHole] = &[
    KnownHole {
        issue: "#141",
        classes: STALE,
        shape: for_value_scope,
    },
    KnownHole {
        issue: "#142",
        classes: STALE,
        shape: call_of_value_scope,
    },
    KnownHole {
        issue: "#143",
        classes: STALE,
        shape: changing_bound,
    },
    KnownHole {
        issue: "#145",
        classes: STALE,
        shape: reslice_value_scope,
    },
];

/// Whether a failure is a known open hole ([`KNOWN_HOLES`]).
fn known_hole(src: &str, v: &Verdict) -> bool {
    known_hole_in(src, v, KNOWN_HOLES)
}

/// Whether a failure is one of `holes`: its class is one of the hole's, and the hole's shape is
/// on a statement that leads to the fault. Matched on a *minimized* program and only on the
/// faulting line and the statements before it in its function and, for a fault inside a
/// function, the same for each call of that function (transitively). Attribute lines and
/// comments are never matched.
fn known_hole_in(src: &str, v: &Verdict, holes: &[KnownHole]) -> bool {
    let Verdict::Hole { class, diag, .. } = v else {
        return false;
    };
    let lines: Vec<&str> = src.lines().collect();
    let Some(fault) = diag
        .split("\"line\": ")
        .nth(1)
        .and_then(|s| s.split(|c: char| !c.is_ascii_digit()).next())
        .and_then(|s| s.parse::<usize>().ok())
        .filter(|&l| l >= 1 && l <= lines.len())
    else {
        return false;
    };
    let path: Vec<&str> = related_lines(&lines, fault - 1)
        .into_iter()
        .map(|i| lines[i].trim_start())
        .filter(|t| !t.starts_with("#[") && !t.starts_with("//"))
        .map(|t| t.split("//").next().unwrap_or(t))
        .collect();
    holes
        .iter()
        .any(|h| h.classes.contains(&class.as_str()) && path.iter().any(|t| (h.shape)(t)))
}

/// #141: a `for` over a view made by a value scope (`for e in { G.as_slice() } {`, an `if` or
/// `match` value, or one passed through a call such as `idv({ … })`).
fn for_value_scope(t: &str) -> bool {
    t.starts_with("for ") && t.matches('{').count() > 1
}

/// #142: a value-scope view passed to a call (`idv(if c { G.as_slice() } else { … })`).
fn call_of_value_scope(t: &str) -> bool {
    ["(if ", "(match ", "({"].iter().any(|p| {
        t.match_indices(p)
            .any(|(i, _)| t[..i].chars().last().is_some_and(is_ident))
    })
}

/// #143: an index, range bound or `get` argument that calls something which may change the
/// base (`&v[0u32..pushr(&mut v)]`, `t.get(0u32..pushb(&mut b))`, `G[bumpr()]`).
fn changing_bound(t: &str) -> bool {
    index_args(t).iter().any(|a| changes(a))
}

/// #145: a re-slice of a block value (`&{ G.as_slice() }[0..3]`, `&mut { … }[…]`).
fn reslice_value_scope(t: &str) -> bool {
    ["&{", "&mut {"]
        .iter()
        .any(|p| t.match_indices(p).any(|(i, _)| t[i..].contains("}[")))
}

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The text of each index or slice bracket (`x[…]`, `…)[…]`, `…][…]`, `…}[…]`; not a type
/// such as `&[u32]` or `[u32; 4]`, nor an attribute) and of each `.get(…)` argument.
fn index_args(t: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut inside = |start: usize, open: char, close: char| {
        let mut depth = 1;
        for (j, c) in t[start..].char_indices() {
            if c == open {
                depth += 1;
            } else if c == close {
                depth -= 1;
                if depth == 0 {
                    out.push(&t[start..start + j]);
                    return;
                }
            }
        }
    };
    for (i, _) in t.match_indices('[') {
        if t[..i]
            .chars()
            .last()
            .is_some_and(|c| is_ident(c) || matches!(c, ']' | ')' | '}'))
        {
            inside(i + 1, '[', ']');
        }
    }
    for (i, _) in t.match_indices(".get(") {
        inside(i + 5, '(', ')');
    }
    out
}

/// Whether an argument may change what it indexes: it lends something `&mut` or calls a
/// function that changes globals (`bumpr()`, a generated helper `fK(…)`).
fn changes(a: &str) -> bool {
    a.contains("&mut ")
        || a.contains("bumpr(")
        || a.match_indices('f').any(|(i, _)| {
            let digits: String = a[i + 1..]
                .chars()
                .take_while(char::is_ascii_digit)
                .collect();
            !digits.is_empty()
                && a[i + 1 + digits.len()..].starts_with('(')
                && !a[..i].chars().last().is_some_and(is_ident)
        })
}

/// The lines that lead to a fault at line `fault` (0-based): it and the lines before it in its
/// function, and the same for every call of that function, transitively.
fn related_lines(lines: &[&str], fault: usize) -> Vec<usize> {
    let mut out = Vec::new();
    let mut work = vec![fault];
    let mut seen_fns = std::collections::HashSet::new();
    while let Some(at) = work.pop() {
        let Some(start) = (0..=at).rev().find(|&i| fn_name(lines[i]).is_some()) else {
            out.push(at);
            continue;
        };
        out.extend(start..=at);
        let name = fn_name(lines[start]).unwrap();
        if !seen_fns.insert(name.to_string()) {
            continue;
        }
        let call = format!("{name}(");
        for (i, l) in lines.iter().enumerate() {
            let calls = l.match_indices(&call).any(|(k, _)| {
                !l[..k].chars().last().is_some_and(is_ident) && !l[..k].ends_with("fn ")
            });
            if calls {
                work.push(i);
            }
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// The name of the function a line defines (`fn f(`, `pub fn f(`, `#[…] fn f(`,
/// `#[tasks(1)] async fn f(`).
fn fn_name(l: &str) -> Option<&str> {
    let t = l.trim_start();
    let at = t.find("fn ")?;
    let head = &t[..at];
    if !(head.is_empty()
        || head.ends_with("pub ")
        || head.ends_with("async ")
        || head.ends_with("] "))
    {
        return None;
    }
    let rest = &t[at + 3..];
    let end = rest.find('(')?;
    let name = rest[..end].trim();
    (!name.is_empty() && name.chars().all(is_ident)).then_some(name)
}

/// The matcher looks at the statements that lead to the fault, never at attributes or at
/// unrelated lines: a program whose only brackets are attributes, or whose fault comes from a
/// different shape next to an unrelated `a[input(0u32)]`, is not a known hole.
#[test]
fn known_hole_needs_the_shape_on_the_faulting_path() {
    let hole = |line: usize| Verdict::Hole {
        class: "stale read".into(),
        diag: format!("{{\"error\": \"runtime\", \"msg\": \"debug check\", \"line\": {line}}}"),
        run: String::new(),
    };
    let attrs = "extern fn output(v: u32);
#[drop(dd)] resource struct D { id: u32 }
fn dd(d: D) { }
#[export(\"ex\")] pub fn ex() { }
#[tasks(1)] async fn task(x: u32) { }
#[entry] fn main() {
    var a = [1u32; 4];
    output(a[0]);
}
";
    assert!(!known_hole_in(attrs, &hole(8), EXAMPLE_HOLES));
    let unrelated = "extern fn output(v: u32);
extern fn input(i: u32) -> u32;
fn rd(s: &[u32], i: u32) -> u32 { return s[i]; }
#[entry] fn main() {
    var a = [1u32; 4];
    output(a[input(0u32)]);
    let s = &a[0..2];
    output(rd(s, 1));
}
";
    assert!(!known_hole_in(unrelated, &hole(3), EXAMPLE_HOLES));
    // The same fault through a bound that changes the base is hole 3, also when the fault is
    // reported inside the callee.
    let bound = unrelated.replace("let s = &a[0..2];", "let s = &a[0u32..pusha(&mut a)];");
    assert!(known_hole_in(&bound, &hole(3), EXAMPLE_HOLES));
    // A known shape elsewhere in the program, off the faulting path, does not count.
    let off_path =
        format!("{unrelated}fn other() {{ var b = [1u32; 4]; for e in {{ &b }} {{ }} }}\n");
    assert!(!known_hole_in(&off_path, &hole(3), EXAMPLE_HOLES));
}

/// A known shape on the faulting path does not cover a fault of another class.
#[test]
fn known_hole_needs_a_known_class() {
    let fault = |class: &str, line: usize| Verdict::Hole {
        class: class.into(),
        diag: format!("{{\"error\": \"runtime\", \"msg\": \"debug check\", \"line\": {line}}}"),
        run: String::new(),
    };
    // A use after scope end in `main`, after a harmless hole-2 line.
    let scope_end = "extern fn output(v: u32);
global var G: FixedVec<u32, 4> = FixedVec::new();
fn idv(s: &[u32]) -> &[u32] { return s; }
fn rd2v(s: &[u32], i: u32) -> u32 { if s.len() > i { return s[i]; } return 0u32; }
#[entry] fn main() {
    output(rd2v(idv(if G.len() > 9 { G.as_slice() } else { G.as_slice() }), 0u32));
    output(rd2v(G.as_slice(), 1u32));
}
";
    assert!(known_hole_in(
        scope_end,
        &fault("stale read", 7),
        EXAMPLE_HOLES
    ));
    // No hole is open on main today.
    assert!(!known_hole(scope_end, &fault("stale read", 7)));
    assert!(!known_hole_in(
        scope_end,
        &fault("use after scope end", 7),
        EXAMPLE_HOLES
    ));
    // An alias of a unique borrow in the helper `f0`, with an unrelated value-scope `for`
    // before the call.
    let alias = "extern fn output(v: u32);
global var G: FixedVec<u32, 4> = FixedVec::new();
fn f0(s: &mut [u32]) { let _ = G.push(1u32); s[0] = 2u32; }
#[entry] fn main() {
    var a = [1u32; 4];
    for e in { &a } { output(e); }
    f0(G.as_mut_slice());
}
";
    assert!(known_hole_in(alias, &fault("stale read", 3), EXAMPLE_HOLES));
    assert!(!known_hole_in(
        alias,
        &fault("alias of a unique borrow", 3),
        EXAMPLE_HOLES
    ));
    for c in [
        "write through a shared view",
        "use after free",
        "load from uninitialized memory",
        "out-of-bounds memory access",
    ] {
        assert!(!known_hole_in(alias, &fault(c, 3), EXAMPLE_HOLES), "{c}");
    }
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
                                let mv = fuzz::run_source(&min);
                                (f, min, mv)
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
        for (f, min, mv) in found {
            match &f.verdict {
                Verdict::Hole { .. } if known_hole(&min, &mv) => {}
                v => panic!("seed {}: {v:?}\nminimized ({mv:?}):\n{min}", f.seed),
            }
        }
    }
    assert_eq!(programs, N);
    assert!(
        accepted * 100 >= programs * 15,
        "only {accepted} of {programs} programs are accepted"
    );
}

/// RFC-0013 §10: every program that `interp/tests/borrowck/disagree.txt` lists as accepted by
/// the IR check and rejected by the old checker runs clean under the debug checks with the old
/// checker's loan pass off. A hole here is a hole of the IR check; an internal failure means
/// the recorded reason is not shown by a run.
#[test]
fn every_recorded_ir_acceptance_runs_clean() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap();
    let text = std::fs::read_to_string(root.join("interp/tests/borrowck/disagree.txt")).unwrap();
    let mut n = 0;
    let mut bad = Vec::new();
    for line in text.lines() {
        if line.starts_with('#') || line.trim().is_empty() {
            continue;
        }
        let cols: Vec<&str> = line.split('\t').collect();
        if cols.get(1) != Some(&"old-rejects-new-accepts") {
            continue;
        }
        let src = std::fs::read_to_string(root.join(cols[0])).unwrap();
        // With the normal capacities, and with every growth reallocating (§11.4).
        let v = fuzz::ground_truth_without_old_checker(&src);
        if !matches!(v, Verdict::Clean) {
            bad.push(format!("{}: {v:?}", cols[0]));
        }
        n += 1;
    }
    assert!(n >= 25, "{n} entries");
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// RFC-0013 §11.1, §11.4: every program of the #71 regression suite that is accepted
/// (`main=run=N`) runs clean under the debug checks, with the normal capacities and with every
/// growth of a `Vec` reallocating and freeing the old buffer. The four round-1 assignment
/// programs were use after free under the evaluation order before 27524a7; this is the run
/// that shows they are safe under the order stage 1 ships (§14.1 item 2).
#[test]
fn the_accepted_pr71_programs_run_clean_under_the_debug_checks() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("interp/tests/borrowck/pr71");
    let mut n = 0;
    let mut bad = Vec::new();
    for f in fuzz::onu_files(&dir) {
        let src = std::fs::read_to_string(&f).unwrap();
        if !src.starts_with("// pr71: main=run=") {
            continue;
        }
        for (what, v) in [
            ("normal", fuzz::run_source(&src)),
            ("tight", fuzz::run_source_tight(&src, false)),
        ] {
            if !matches!(v, Verdict::Clean) {
                bad.push(format!("{} ({what}): {v:?}", f.display()));
            }
        }
        n += 1;
    }
    assert!(n >= 14, "{n} accepted programs");
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// §11.4's physical mode finds what the normal capacities hide: a pointer into a `Vec`'s
/// buffer held across a `push` that has room is not a use after free, and with every growth
/// reallocating it is. (The IR edit stands for a checker that missed it.)
#[test]
fn tight_growth_turns_a_held_buffer_pointer_into_a_use_after_free() {
    use onuri_interp::front::borrowck;
    let src = "extern fn output(v: u32);
#[entry] fn main() { var v: Vec<u32> = Vec::new(); v.push(1); v.push(2); let a = v[0]; v.push(3); output(a + v[0]); }";
    for tight in [false, true] {
        let mut m = if tight {
            borrowck::test_only_tight_growth(|| compile_with(src, Candidate::A))
        } else {
            compile_with(src, Candidate::A)
        }
        .unwrap();
        // Make the last `v[0]` read through the buffer pointer loaded for the first one.
        let main = m.fns.iter_mut().find(|f| f.name == "@main").unwrap();
        let mut first: Option<String> = None;
        let mut edits = 0;
        for b in &mut main.blocks {
            for i in &mut b.insts {
                if let (Op::ElemAddr(buf, _), Some(_)) = (&mut i.op, &i.dest) {
                    match &first {
                        None => first = Some(buf.clone()),
                        Some(p) => {
                            buf.clone_from(p);
                            edits += 1;
                        }
                    }
                }
            }
        }
        assert_eq!(edits, 1, "the program reads `v[0]` twice");
        let r = run(&m, None);
        if tight {
            let e = r.unwrap_err();
            assert!(e.contains("use after free"), "{e}");
        } else {
            r.unwrap();
        }
    }
}

fn repo() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
}

/// RFC-0013 §11.4, issue #175: the class plain memory checks miss. Each program of
/// `tests/data/tracker` holds a view (or a `&mut` reborrow) across an action that ends its loan
/// while every slot it then touches is still allocated and holds a value: a slot moved out by
/// `remove`, `swap_remove`, `pop` or `clear` and filled again by `push`; a `push` into spare
/// capacity; the owner moved to another name or into a callee; a destructor that ran on a
/// value whose frame is still live; a write by name under a shared view; a write through the
/// parent of a reborrow. Both checkers reject each, so they run with the loan pass off.
///
/// With the physical checks of #133 alone (what every run used before #175) each runs clean:
/// that is the hole in the ground truth. With the loan tracker each faults.
#[test]
fn the_loan_tracker_catches_the_stale_views_the_physical_checks_miss() {
    let dir = repo().join("fuzz-borrow/tests/data/tracker");
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    files.sort();
    let mut faults = 0;
    let mut bad = Vec::new();
    for f in files {
        let name = f.file_name().unwrap().to_string_lossy().to_string();
        let src = std::fs::read_to_string(&f).unwrap();
        assert!(src.contains("tracker: fault"), "{name}");
        // Both checkers reject it: the frontend, and the IR check on the IR lowered with the
        // loan pass off.
        if !matches!(fuzz::shadow(&src), fuzz::Shadow::BothReject { .. }) {
            bad.push(format!("{name}: not rejected by both checkers"));
        }
        let physical = fuzz::physical_checks_only(|| fuzz::run_source_without_old_checker(&src));
        if physical != Verdict::Clean {
            bad.push(format!(
                "{name}: the physical checks alone give {physical:?}"
            ));
        }
        let tracked = fuzz::run_source_without_old_checker(&src);
        match &tracked {
            Verdict::Hole { class, .. }
                if class == "dynamic loan violation" || class == "stale read" =>
            {
                faults += 1
            }
            _ => bad.push(format!("{name}: the loan tracker gives {tracked:?}")),
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    assert!(faults >= 10, "{faults} faults");
}

/// The same class for a view into a `Vec`, which the frontend does not lower before stage 4
/// (RFC-0013 §14.5 item 5), so the view is an IR edit of an accepted program, as in
/// `tight_growth_turns_a_held_buffer_pointer_into_a_use_after_free`: the program reads
/// `v[0]`, changes `v`, and reads an element again; the edit makes the last read go through
/// the buffer pointer loaded for the first (a checker that missed the view). The buffer has
/// room, so nothing is freed and every slot read holds a value: the physical checks run
/// clean, and the tracker faults. With no change of `v` between the reads it does not.
#[test]
fn the_loan_tracker_catches_a_stale_view_into_a_vec() {
    use onuri_interp::front::borrowck;
    let run = |mid: &str, last: &str, physical: bool| {
        let src = format!(
            "extern fn output(v: u32);
fn take(w: Vec<u32>) -> u32 {{ return w.len(); }}
#[entry] fn main() {{ var v: Vec<u32> = Vec::new(); v.push(1); v.push(2); v.push(3); let a = v[0]; {mid} output(a + {last}); }}"
        );
        let mut mk = borrowck::compile_marked(&src, Candidate::A).unwrap();
        let edit = |f: &mut onuri_interp::ir::Func| {
            let mut first: Option<String> = None;
            let mut edits = 0;
            for b in &mut f.blocks {
                for i in &mut b.insts {
                    if let (Op::ElemAddr(buf, _), Some(_)) = (&mut i.op, &i.dest) {
                        match &first {
                            None => first = Some(buf.clone()),
                            Some(p) => {
                                buf.clone_from(p);
                                edits += 1;
                            }
                        }
                    }
                }
            }
            assert_eq!(edits, 1, "the program indexes twice: {src}");
        };
        edit(
            mk.module
                .fns
                .iter_mut()
                .find(|f| f.name == "@main")
                .unwrap(),
        );
        edit(
            &mut mk
                .funcs
                .iter_mut()
                .find(|f| f.func.name == "@main")
                .unwrap()
                .func,
        );
        let go = || fuzz::run_marked(&mk, ref_params(&src).unwrap(), &src);
        if physical {
            fuzz::physical_checks_only(go)
        } else {
            go()
        }
    };
    let cases = [
        ("let _ = v.remove(0); v.push(9);", "v[2]"),
        ("let _ = v.swap_remove(0); v.push(9);", "v[2]"),
        ("let _ = v.pop(); v.push(9);", "v[2]"),
        ("v.truncate(1); v.push(8); v.push(9);", "v[2]"),
        ("v.clear(); v.push(7); v.push(8); v.push(9);", "v[1]"),
        // In place: three elements in a buffer of four.
        ("v.push(4);", "v[3]"),
        ("let w = v;", "w[1]"),
    ];
    let mut bad = Vec::new();
    for (mid, last) in cases {
        let p = run(mid, last, true);
        if p != Verdict::Clean {
            bad.push(format!("`{mid}`: the physical checks alone give {p:?}"));
        }
        let t = run(mid, last, false);
        if !matches!(&t, Verdict::Hole { class, .. } if class == "dynamic loan violation") {
            bad.push(format!("`{mid}`: the loan tracker gives {t:?}"));
        }
    }
    // The control: the same edit with the view's loan still live.
    for (mid, last) in [("", "v[2]"), ("let n = v.len();", "v[n - 1]")] {
        let t = run(mid, last, false);
        if t != Verdict::Clean {
            bad.push(format!("control `{mid}`: the loan tracker gives {t:?}"));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// The marked IR the tracker runs is the program's own: for every function the frontend lowers
/// from source in the fuzzer's corpora, erasing the markers of the function the tracker runs
/// gives the function of the module, and nearly every source function is run that way (a
/// task's poll function is rewritten after the capture and runs as plain IR).
#[test]
fn the_tracker_runs_the_marked_ir_of_the_source_functions() {
    use onuri_interp::front::borrowck;
    let (mut marked_fns, mut run_marked) = (0, 0);
    for top in ["fuzz-borrow/tests/data", "interp/tests/borrowck"] {
        for f in fuzz::onu_files(&repo().join(top)) {
            let src = std::fs::read_to_string(&f).unwrap();
            let Ok(mk) = borrowck::test_only_without_old_checker(|| {
                borrowck::compile_marked(&src, Candidate::A)
            }) else {
                continue;
            };
            let lf = borrowck::loan_funcs(&mk);
            marked_fns += mk.funcs.len();
            run_marked += lf.funcs.len();
            for (name, l) in &lf.funcs {
                let mut plain = l.func.clone();
                borrowck::erase(&mut plain);
                assert_eq!(
                    mk.module.func(name),
                    Some(&plain),
                    "{}: {name}",
                    f.display()
                );
                assert_eq!(l.acts.len(), l.func.blocks.len());
                for (b, a) in l.func.blocks.iter().zip(&l.acts) {
                    assert_eq!(b.insts.len(), a.len());
                }
            }
        }
    }
    eprintln!("loan tracker: {run_marked} of {marked_fns} source functions run as marked IR");
    assert!(
        marked_fns >= 300 && run_marked * 10 >= marked_fns * 9,
        "{run_marked} of {marked_fns}"
    );
}

/// No false fault (issue #175): every program of the corpora that the frontend accepts runs
/// under the loan tracker exactly as under the physical checks alone. The two programs that
/// fault are faults of the physical checks, known before the tracker: `a59` (an atomic `pop`
/// through `&Ring`, the false alarm `interp::dbg` documents) and `att109r_r03` (a re-entered
/// export that shrinks a global under a view, a recorded known bug).
#[test]
fn the_loan_tracker_raises_no_false_fault_on_the_corpora() {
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
        files.extend(fuzz::onu_files(&root.join(top)));
    }
    let (mut accepted, mut clean) = (0, 0);
    let mut bad = Vec::new();
    for f in &files {
        // A package (a directory with a `main.onu`) is not a single source text.
        let Ok(src) = std::fs::read_to_string(f) else {
            continue;
        };
        let tracked = fuzz::run_source(&src);
        if matches!(tracked, Verdict::Rejected(_)) {
            continue;
        }
        accepted += 1;
        clean += usize::from(tracked == Verdict::Clean);
        if let Verdict::Hole { .. } = &tracked {
            // A fault is allowed only when the physical checks alone raise the same class.
            let physical = fuzz::physical_checks_only(|| fuzz::run_source(&src));
            let same = match (&physical, &tracked) {
                (Verdict::Hole { class: a, .. }, Verdict::Hole { class: b, .. }) => a == b,
                _ => false,
            };
            if !same {
                bad.push(format!(
                    "{}: {tracked:?} (physical checks alone: {physical:?})",
                    f.strip_prefix(&root).unwrap().display()
                ));
            }
        }
    }
    eprintln!(
        "loan tracker on the corpora: {accepted} accepted programs run, {clean} clean to the end"
    );
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    assert!(accepted >= 700 && clean >= 500, "{accepted} {clean}");
}
