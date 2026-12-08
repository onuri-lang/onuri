//! The borrow-checker soundness fuzzer (`onuri_fuzz_borrow`, `oir-fuzz-borrow`) and the
//! interpreter's debug checks it relies on (`onuri_interp::interp::dbg`).
//!
//! The checks must fire on unsound programs and stay silent on sound ones. A program the
//! checker accepts never faults them, so the unsound programs here are built from accepted
//! ones by editing their IR: a call to a harmless function is redirected to one that changes
//! the borrowed memory, which is exactly what the checker would have rejected in the source.

use onuri_fuzz_borrow::{self as fuzz, GenCfg, Verdict};
use onuri_interp::front::{Candidate, borrowck, compile_with, ref_params};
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

/// #187: a global `FixedVec` of resources assigned over whole is dropped in place by glue that
/// read the length first. A destructor that clears that global during the drop (here by an IR
/// edit; the frontend rejects the source form as `global_reentrant_drop`) has the glue drop
/// elements a second time. The debug checks see the second destructor call on a value (issue
/// #201; before the drop accounting they saw the glue read past the new length).
#[test]
fn a_destructor_that_clears_the_global_being_assigned_over_is_a_double_drop() {
    fault(
        "#[drop(close)] resource struct Conn { id: u32 }
global var GD: FixedVec<Conn, 4> = FixedVec::new();
fn wipe() { GD.clear(); }
fn close(c: Conn) { output(c.id); if c.id == 1u32 { nop(); } }
#[entry] fn main() { let _ = GD.push(Conn { id: 1u32 }); let _ = GD.push(Conn { id: 2u32 }); let _ = GD.push(Conn { id: 3u32 }); GD = FixedVec::new(); }",
        "@close",
        "@nop",
        "@wipe",
        "debug check: double drop",
        // Six destructor calls for three values.
        &[1, 3, 2, 1, 2, 3],
    );
}

/// #187: the issue's program and its neighbours are rejected, and the fuzzer's generator
/// writes the shapes of the class (whole-global assignment, a local moved into the global,
/// element overwrite, a destructor that uses the global), so campaigns exercise it.
#[test]
fn the_generator_assigns_over_global_collections_of_resources() {
    let v = fuzz::run_source(
        "extern fn output(v: u32);
#[drop(close)] resource struct Conn { id: u32 }
global var G: FixedVec<Conn, 8> = FixedVec::new();
fn close(c: Conn) { output(c.id); if c.id == 1 { critical { G.clear(); } } }
fn fill(k: u32) { critical { for i in 1..k + 1 { match G.push(Conn { id: i }) { Ok(_) => { } Err(x) => { let _ = x; } } } } }
#[entry] fn main() { fill(4); critical { G = FixedVec::new(); } }",
    );
    assert!(
        matches!(&v, Verdict::Rejected(d) if d.contains("assigning over the `global var` `G` drops")),
        "{v:?}"
    );
    // The assignment's drop under a live view of another global (found by the fuzzer).
    let v = fuzz::run_source(
        "extern fn output(v: u32);
#[drop(close)] resource struct Conn { id: u32 }
global var G: FixedVec<u32, 8> = FixedVec::new();
global var GD: FixedVec<Conn, 4> = FixedVec::new();
fn close(c: Conn) { G.clear(); }
#[entry] fn main() { let _ = G.push(5); let _ = GD.push(Conn { id: 1 }); for e in G.as_slice() { output(e); GD = FixedVec::new(); } }",
    );
    assert!(
        matches!(&v, Verdict::Rejected(d) if d.contains("`G` is borrowed by this `for` loop")),
        "{v:?}"
    );
    let shapes = [
        "GD = FixedVec::new();",
        "GDM = FixedMap::new();",
        "GD = gw",
        "] = D { id:",
        "GD.truncate(1u32);",
        "let _ = GDM.insert(",
    ];
    let mut seen = [0u32; 6];
    // Accepted programs that assign over `GD` whole: with a destructor that leaves `GD` alone.
    let (mut dtor, mut accepted_assign, mut rejected_by_rule) = (0, 0, 0);
    for seed in 0..600 {
        let src = fuzz::generate(seed, GenCfg::current());
        for (k, s) in shapes.iter().enumerate() {
            seen[k] += u32::from(src.contains(s));
        }
        let d = src.lines().find(|l| l.starts_with("fn dd(")).unwrap();
        dtor += u32::from(d.contains("GD"));
        if src.contains("GD = ") {
            match fuzz::run_source(&src) {
                Verdict::Rejected(d) => {
                    rejected_by_rule +=
                        u32::from(d.contains("assigning over the `global var` `GD`"))
                }
                Verdict::Clean => accepted_assign += 1,
                v => panic!("seed {seed}: {v:?}\n{src}"),
            }
        }
        assert!(!fuzz::generate(seed, GenCfg::legacy()).contains("GD"));
    }
    for (k, s) in shapes.iter().enumerate() {
        assert!(seen[k] >= 5, "`{s}` in only {} of 600 programs", seen[k]);
    }
    assert!(
        dtor >= 60,
        "the destructor uses `GD` in only {dtor} programs"
    );
    assert!(
        accepted_assign >= 5,
        "{accepted_assign} accepted assignments"
    );
    assert!(
        rejected_by_rule >= 5,
        "{rejected_by_rule} rejected by #187's rule"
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
    // A normal run gives the object back when `@f` returns too (#211): the load is the
    // interpreter's own `use after return`, where it used to read the dead object's 7.
    let mut vm = Machine::new(&m, Out(Vec::new())).unwrap();
    assert_eq!(
        vm.run_entry().unwrap_err().msg,
        "use after return (a stack object of a call that returned)"
    );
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
            || name.starts_with("fixed187_")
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
    assert_eq!(n, 13);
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
    let (mut programs, mut accepted, mut untracked) = (0, 0, 0);
    for (st, found) in results {
        programs += st.programs;
        accepted += st.accepted;
        untracked += st.untracked;
        for (f, min, mv) in found {
            match &f.verdict {
                Verdict::Hole { .. } if known_hole(&min, &mv) => {}
                v => panic!("seed {}: {v:?}\nminimized ({mv:?}):\n{min}", f.seed),
            }
        }
    }
    assert_eq!(programs, N);
    // Every function of every program ran under the loan tracker as its marked IR: a clean
    // run with a function the tracker could not follow would be no evidence (review of #182).
    assert_eq!(untracked, 0, "programs with an untracked function");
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
/// Since the review of #182 the directory also holds the programs that review found running
/// clean ([`REVIEW_182`]): a stale `&mut` loan whose first use is a call argument, and the
/// classes above inside a task's poll function and inside a function with an indirect call.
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
    for want in REVIEW_182.iter().chain(REVIEW_182_ROUND_2) {
        assert!(
            files.iter().any(|f| f.file_name().unwrap() == *want),
            "{want} is missing"
        );
    }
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
        fuzz::take_untracked();
        let tracked = fuzz::run_source_without_old_checker(&src);
        let untracked = fuzz::take_untracked();
        if !untracked.is_empty() {
            bad.push(format!("{name}: ran untracked: {untracked:?}"));
        }
        match &tracked {
            Verdict::Hole { class, .. }
                if class == "dynamic loan violation"
                    || (class == "stale read"
                        && !REVIEW_182.contains(&name.as_str())
                        && !REVIEW_182_ROUND_2.contains(&name.as_str())) =>
            {
                faults += 1
            }
            _ => bad.push(format!("{name}: the loan tracker gives {tracked:?}")),
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
    assert!(faults >= 26, "{faults} faults");
}

/// The programs of `tests/data/tracker` that the review of #182 found running clean under the
/// first tracker; each must give a `dynamic loan violation`.
const REVIEW_182: &[&str] = &[
    // A stale `&mut` loan whose first use is a call argument.
    "mut_view_arg_stale_other_slot.onu",
    "fixedvec_mut_view_arg_stale.onu",
    "mut_vec_ref_arg_stale_buffer.onu",
    "mut_vec_ref_method_stale_buffer.onu",
    "mut_struct_view_arg_stale_field.onu",
    // Their controls, which the first tracker caught: the write is to the view's first slot;
    // the stale view is read directly.
    "mut_view_arg_stale_first_slot.onu",
    "mut_view_read_stale_other_slot.onu",
    // Inside a task's poll function.
    "async_view_after_move.onu",
    "async_mut_view_then_push.onu",
    // Inside a function with an indirect call.
    "indirect_holder_view_remove_then_push.onu",
    "indirect_view_after_move.onu",
    "indirect_mut_view_then_push.onu",
    "indirect_holder_view_write_by_name.onu",
];

fn tracker_program(name: &str) -> String {
    std::fs::read_to_string(repo().join("fuzz-borrow/tests/data/tracker").join(name)).unwrap()
}

/// The diagnostic of the loan tracker's fault on `src`, run with the loan pass off.
fn tracker_fault(src: &str) -> String {
    match fuzz::run_source_without_old_checker(src) {
        Verdict::Hole { class, diag, .. } if class == "dynamic loan violation" => diag,
        v => panic!("no dynamic loan violation: {v:?}\n{src}"),
    }
}

/// Review of #182, finding 1. Handing a `&mut` view or reference to a call is a deep write
/// through its loan (RFC-0013 §5.4), so the loan must still be valid for **everything** under
/// the pointer: the whole extent of a view, and the buffers of the `Vec`s the value owns. The
/// first tracker checked only the slots the pointer itself points at and then stamped the
/// rest as written through the loan, which erased the record of the earlier conflicting
/// write. Each program is rejected by both checkers and now faults at the call; the same
/// program with the write by name moved before the borrow is accepted and runs clean.
#[test]
fn a_stale_mut_loan_is_caught_when_its_first_use_is_a_call_argument() {
    for name in &REVIEW_182[..5] {
        let src = tracker_program(name);
        let diag = tracker_fault(&src);
        assert!(
            diag.contains("a reborrow or a call argument through a stale pointer")
                && diag.contains("unique loan made at line")
                && diag.contains("written through another path"),
            "{name}: {diag}"
        );
    }
    // The controls fault too: at the call when the first slot was written, at the read when
    // there is no call.
    assert!(
        tracker_fault(&tracker_program(REVIEW_182[5])).contains("a reborrow or a call argument")
    );
    assert!(tracker_fault(&tracker_program(REVIEW_182[6])).contains("a read through"));
    // No false fault: the write by name comes first, or the loan has ended before it.
    for (name, from, to) in [
        (
            "mut_view_arg_stale_other_slot.onu",
            "    let s = &mut a[0..4];\n    a[2] = 7;\n",
            "    a[2] = 7;\n    let s = &mut a[0..4];\n",
        ),
        (
            "fixedvec_mut_view_arg_stale.onu",
            "    let s = fv.as_mut_slice();\n    fv[2] = 7;\n",
            "    fv[2] = 7;\n    let s = fv.as_mut_slice();\n",
        ),
        (
            "mut_vec_ref_arg_stale_buffer.onu",
            "    let r = &mut v;\n    v[1] = 7;\n",
            "    v[1] = 7;\n    let r = &mut v;\n",
        ),
        (
            "mut_vec_ref_method_stale_buffer.onu",
            "    let r = &mut v;\n    v[1] = 7;\n",
            "    v[1] = 7;\n    let r = &mut v;\n",
        ),
        (
            "mut_struct_view_arg_stale_field.onu",
            "    let s = &mut a[0..2];\n    a[1].y = 9;\n",
            "    a[1].y = 9;\n    let s = &mut a[0..2];\n",
        ),
        (
            "mut_view_arg_stale_other_slot.onu",
            "    a[2] = 7;\n    let x = touch(s);\n    return x + s[2];\n",
            "    let x = touch(s);\n    a[2] = 7;\n    return x + a[2];\n",
        ),
    ] {
        let src = tracker_program(name);
        assert!(src.contains(from), "{name}");
        let ok = src.replace(from, to);
        assert_eq!(fuzz::run_source(&ok), Verdict::Clean, "{name}:\n{ok}");
    }
}

/// Review of #182, finding 2. A task's poll function and a function with a `call_indirect`
/// used to run as plain IR, where the tracker sees no `borrow.*` loan, no `move` and no deep
/// write of a call, and a view stored in a holder loses its tag. They now run as marked IR
/// like every other source function, so the classes of
/// `the_loan_tracker_catches_the_stale_views_the_physical_checks_miss` fault there too, and
/// the fault names the loan the marker made in that function.
#[test]
fn the_tracker_follows_a_poll_function_and_a_function_with_an_indirect_call() {
    for (name, func, how) in [
        ("async_view_after_move.onu", "@t.poll", "moved out"),
        ("async_mut_view_then_push.onu", "@t.poll", "lent to a call"),
        (
            "indirect_holder_view_remove_then_push.onu",
            "@main",
            "written through another path",
        ),
        ("indirect_view_after_move.onu", "@main", "moved out"),
        ("indirect_mut_view_then_push.onu", "@main", "lent to a call"),
        (
            "indirect_holder_view_write_by_name.onu",
            "@main",
            "written through another path",
        ),
    ] {
        let src = tracker_program(name);
        let diag = tracker_fault(&src);
        assert!(
            diag.contains(&format!("of `{func}`")) && diag.contains(how),
            "{name}: {diag}"
        );
        // The function runs as marked IR, and the indirect call in it still works.
        let mk = borrowck::test_only_without_old_checker(|| {
            borrowck::compile_marked(&src, Candidate::A)
        })
        .unwrap();
        let lf = borrowck::loan_funcs(&mk);
        assert!(lf.untracked.is_empty(), "{name}: {:?}", lf.untracked);
        assert!(lf.funcs.contains_key(func), "{name}");
    }
    // No false fault: the same functions with the conflict taken out are accepted and run
    // clean, the indirect call and the `await` included.
    for (name, from, to) in [
        (
            "async_view_after_move.onu",
            "    let w = fv;\n    output(s[1] + w.len() + x);",
            "    output(s[1] + x);\n    let w = fv;\n    output(w.len());",
        ),
        (
            "async_mut_view_then_push.onu",
            "    let _ = fv.push(5);\n    s[0] = 3;",
            "    s[0] = 3;\n    let _ = fv.push(5);",
        ),
        (
            "indirect_holder_view_write_by_name.onu",
            "    let h = H { d: &a[0..4], at: 0u32 };\n    a[2] = 7;",
            "    a[2] = 7;\n    let h = H { d: &a[0..4], at: 0u32 };",
        ),
        (
            "indirect_mut_view_then_push.onu",
            "    let _ = fv.push(5);\n    s[0] = 3;",
            "    s[0] = 3;\n    let _ = fv.push(5);",
        ),
    ] {
        let src = tracker_program(name);
        assert!(src.contains(from), "{name}");
        let ok = src.replace(from, to);
        assert_eq!(fuzz::run_source(&ok), Verdict::Clean, "{name}:\n{ok}");
    }
}

/// The frontend rewrites some functions after their marked IR is captured: when a global is
/// borrowed across a foreign call that only an entry the compiler cannot see could re-enter
/// under, the call is bracketed and each root (the entry, an export) that may change the
/// global gets a guard in front of its body; an export's function-pointer parameters get a
/// null check. Each splits the entry block or inserts instructions. Such a
/// function used to run as plain IR (`borrowck::loan_funcs` left it out without a word);
/// its markers are now put back.
///
/// What this test shows: with both checkers on, `@main` and `@go` are rewritten, every marker
/// is in the function the tracker runs, nothing is untracked and the program runs clean. Its
/// last part shows that a stale view in this `@main` faults, but that run is with the old
/// checker off, where `@main` gets no guard: it is not a fault inside a rewritten function.
/// That is `a_loan_stays_on_its_store_when_a_spill_shares_its_line` (a poll function).
#[test]
fn the_tracker_follows_a_guarded_root() {
    let program = |stale: &str| {
        format!(
            "extern fn output(v: u32);
extern fn ext_call();
global var G: FixedVec<u32, 4> = FixedVec::new();
#[export(\"ex\")] pub fn ex() {{ var a = [1u32; 4]; a[0] = 2; }}
#[export(\"go\")] pub fn go(cb: unsafe fn()) {{
    var a = [1u32, 2, 3, 4];
    let s = &a[0..2];
    output(s[1]);
}}
#[entry] fn main() {{
    let _ = G.push(1u32);
    let g = G.as_slice();
    ext_call();
    output(g[0]);
    var fv: FixedVec<u32, 4> = FixedVec::new();
    let _ = fv.push(1); let _ = fv.push(2);
    let s = fv.as_slice();
{stale}}}
"
        )
    };
    let ok = program("    output(s[1]);\n    let w = fv;\n    output(w.len());\n");
    let mk =
        borrowck::compile_marked(&ok, Candidate::A).unwrap_or_else(|d| panic!("{}", d.to_json()));
    let lf = borrowck::loan_funcs(&mk);
    assert!(lf.untracked.is_empty(), "{:?}", lf.untracked);
    // The functions the frontend rewrote after the capture have more blocks than their marked
    // IR, and are run with every marker in place.
    for f in ["@main", "@go"] {
        let (marked, run) = (&mk.func(f).unwrap().func, &lf.funcs[f].func);
        assert!(
            run.blocks.len() > marked.blocks.len(),
            "{f} was not rewritten"
        );
        let mut plain = run.clone();
        borrowck::erase(&mut plain);
        assert_eq!(mk.module.func(f), Some(&plain), "{f}");
    }
    assert_eq!(fuzz::run_source(&ok), Verdict::Clean);
    let diag = tracker_fault(&program("    let w = fv;\n    output(s[1] + w.len());\n"));
    assert!(
        diag.contains("of `@main`") && diag.contains("moved out"),
        "{diag}"
    );
}

/// Review of #182, round 3. The tracker's model is per slot (ADR-0035 decision 2), and a
/// `borrow.*` marker checks no slot itself: its operand is the place a view is formed from,
/// before the range is applied, so the marker cannot know which slots the new view covers.
/// It used to check the one slot its operand points at, and for an empty view at the end of
/// an array that slot is the next field: a sound program (the IR check accepts it; the old
/// checker rejects it) faulted at `&mut s[0..0]`.
///
/// Each sentence of the ADR's list is a case here. With `let s = &mut a[0..4]; a[2] = 7;`
/// (rejected by both checkers; every slot stays allocated and filled):
#[test]
fn a_loan_is_checked_at_the_slots_touched_and_a_reborrow_touches_none() {
    let clean = |src: &str| {
        assert_eq!(
            fuzz::run_source_without_old_checker(src),
            Verdict::Clean,
            "{src}"
        )
    };
    // The false fault: an empty view of `p.x` points at `p.y`.
    let empty = |s: &str, q: &str| {
        format!(
            "extern fn output(v: u32);
struct P {{ x: [u32; 2], y: u32 }}
#[entry] fn main() {{
    var p = P {{ x: [1u32, 2], y: 3 }};
    let s = {s};
    p.y = 7;
    let q = {q};
    output(p.y + q.len());
}}
"
        )
    };
    for (s, q) in [
        ("&mut p.x[2..2]", "&mut s[0..0]"),
        ("&p.x[2..2]", "&s[0..0]"),
        ("&mut p.x[2..2]", "s"),
    ] {
        let src = empty(s, q);
        clean(&src);
        // Sound, and the IR check says so.
        let mk = borrowck::test_only_without_old_checker(|| {
            borrowck::compile_marked(&src, Candidate::A)
        })
        .unwrap_or_else(|d| panic!("{}", d.to_json()));
        assert!(
            onuri_interp::front::loans::check(&mk).is_empty(),
            "the IR check rejects:\n{src}"
        );
    }
    // Its twin of length one: the slot is `p.x[1]`, written by name while `s` is live. Both
    // checkers reject it, and the write through the reborrow faults.
    let twin = "extern fn output(v: u32);
struct P { x: [u32; 2], y: u32 }
#[entry] fn main() {
    var p = P { x: [1u32, 2], y: 3 };
    let s = &mut p.x[1..2];
    p.x[1] = 7;
    let q = &mut s[0..1];
    q[0] = 4;
    output(p.y + q.len());
}
";
    assert!(matches!(fuzz::run_source(twin), Verdict::Rejected(_)));
    let diag = tracker_fault(twin);
    assert!(diag.contains("written through another path"), "{diag}");

    let stale = |rest: &str| {
        format!(
            "extern fn output(v: u32);
fn touch(s: &mut [u32]) {{ if s.len() > 0 {{ s[0] = 8u32; }} }}
#[entry] fn main() {{
    var a = [1u32, 2, 3, 4];
    let s = &mut a[0..4];
    a[2] = 7;
    {rest}
    output(a[0]);
}}
"
        )
    };
    let faults = |rest: &str, what: &str| {
        let src = stale(rest);
        assert!(
            matches!(fuzz::run_source(&src), Verdict::Rejected(_)),
            "{src}"
        );
        let diag = tracker_fault(&src);
        assert!(diag.contains(what), "{rest}: {diag}");
    };
    // A stale `&mut` used only on slots not written since runs clean, reborrowed or not.
    clean(&stale("s[0] = 1;"));
    clean(&stale("let q = &mut s[0..2]; q[0] = 1;"));
    clean(&stale("let q = s; q[0] = 1;"));
    clean(&stale("let q = &mut s[2..4]; q[1] = 1;"));
    clean(&stale("let q = &mut s[2..4]; output(q.len());"));
    // It faults on the slot that was written: directly, through a reborrow (which carries
    // its parent's loan: nothing is laundered), and at a call (a deep write checks every
    // slot under the view first).
    faults("s[2] = 1;", "written through another path");
    faults(
        "let q = &mut s[0..4]; q[2] = 1;",
        "written through another path",
    );
    faults(
        "let q = &mut s[2..4]; q[0] = 1;",
        "written through another path",
    );
    faults("let q = s; q[2] = 1;", "written through another path");
    faults(
        "touch(s);",
        "a reborrow or a call argument through a stale pointer",
    );
    faults(
        "let q = &mut s[0..2]; let r = &mut s[1..4]; touch(r); let _ = q;",
        "a reborrow or a call argument through a stale pointer",
    );
    faults(
        "let q = &mut s[0..4]; touch(q);",
        "a reborrow or a call argument through a stale pointer",
    );
    // A zero-length view covers no slot: stale, and handed to a call, it is no fault.
    let src = stale("touch(s);").replace("&mut a[0..4]", "&mut a[2..2]");
    assert!(matches!(fuzz::run_source(&src), Verdict::Rejected(_)));
    clean(&src);
}

/// A marker whose operand has no value when it runs does nothing, so the loan, move or scope
/// end it stands for is not tracked. The machine records the function
/// (`Machine::loan_markers_skipped`) and the harness counts it with the untracked ones, so
/// such a run is never evidence.
#[test]
fn a_marker_the_tracker_skips_makes_its_function_untracked() {
    let src = "extern fn output(v: u32);
resource struct R { v: u32 }
fn take(r: R) -> u32 { return r.v; }
#[entry] fn main() {
    var a = [1u32, 2, 3, 4];
    let r = R { v: 1 };
    let s = &a[0..2];
    output(s[1] + take(r));
}
";
    let mut mk =
        borrowck::compile_marked(src, Candidate::A).unwrap_or_else(|d| panic!("{}", d.to_json()));
    fuzz::take_untracked();
    assert_eq!(
        fuzz::run_marked(&mk, ref_params(src).unwrap(), src),
        Verdict::Clean
    );
    assert!(fuzz::take_untracked().is_empty());
    // Point one `move` or `storage.dead` marker of `@main` at a value that does not exist.
    let main = mk
        .funcs
        .iter_mut()
        .find(|f| f.func.name == "@main")
        .unwrap();
    let m = main
        .func
        .blocks
        .iter_mut()
        .flat_map(|b| &mut b.insts)
        .find(|i| {
            matches!(
                borrowck::marker(&i.op),
                Some((borrowck::Marker::Move | borrowck::Marker::StorageDead, _, _))
            )
        })
        .expect("a move or storage.dead marker");
    let Op::Call(_, args) = &mut m.op else {
        unreachable!()
    };
    args[0] = "%no.such.value".into();
    assert!(borrowck::loan_funcs(&mk).untracked.is_empty());
    let _ = fuzz::run_marked(&mk, ref_params(src).unwrap(), src);
    assert_eq!(fuzz::take_untracked(), ["@main"]);
}

/// Review of #182, round 2. `borrowck::remark` puts the markers back into a function the
/// frontend rewrote after the capture. Its first version matched a marked instruction with
/// the first instruction on the same line that was the same "up to operand names", so in a
/// poll function where `keep_across_await` spills an integer right in front of a marked store
/// on the same source line, the loan's marker was attached to the spill and the real store
/// ran with no loan: a write through a stale `&mut` ran clean, and since erasing the markers
/// still gave the module's function, nothing was counted as untracked.
///
/// Now the match is exact against what the rewrite itself reports
/// (`MarkedFunc::rewrite`), and a post-condition checks that every `%bk.N` is used by exactly
/// the instructions that had it. The reproducer and its two controls fault (they are in
/// `tests/data/tracker`, so the test above also requires both checkers to reject them, the
/// physical checks to run them clean and no function to be untracked); the safe twin, with
/// the write by name before the borrow, is accepted by both checkers and runs clean.
#[test]
fn a_loan_stays_on_its_store_when_a_spill_shares_its_line() {
    for name in REVIEW_182_ROUND_2 {
        let src = tracker_program(name);
        let diag = tracker_fault(&src);
        assert!(
            diag.contains("a write through a stale pointer")
                && diag.contains("unique loan made at line 12 of `@t.poll`")
                && diag.contains("written through another path"),
            "{name}: {diag}"
        );
        let mk = borrowck::test_only_without_old_checker(|| {
            borrowck::compile_marked(&src, Candidate::A)
        })
        .unwrap();
        let lf = borrowck::loan_funcs(&mk);
        assert!(lf.untracked.is_empty(), "{name}: {:?}", lf.untracked);
        // In the function the tracker runs, the loan of `let r = &mut n;` is the address of
        // exactly one store, as in the captured function.
        let stores = |f: &onuri_interp::ir::Func| -> Vec<String> {
            let bk: Vec<&str> = f
                .blocks
                .iter()
                .flat_map(|b| &b.insts)
                .filter(|i| {
                    matches!(
                        borrowck::marker(&i.op),
                        Some((borrowck::Marker::Unique | borrowck::Marker::TwoPhase, ..))
                    )
                })
                .filter_map(|i| i.dest.as_deref())
                .collect();
            f.blocks
                .iter()
                .flat_map(|b| &b.insts)
                .filter_map(|i| match &i.op {
                    Op::Store(p, _) if bk.contains(&p.as_str()) => Some(p.clone()),
                    _ => None,
                })
                .collect()
        };
        let (captured, run) = (
            stores(&mk.func("@t.poll").unwrap().func),
            stores(&lf.funcs["@t.poll"].func),
        );
        assert!(!captured.is_empty(), "{name}");
        assert_eq!(captured, run, "{name}");
    }
    // The poll function of the reproducer is one the rewrite changed: a spill and a renamed
    // operand.
    let src = tracker_program(REVIEW_182_ROUND_2[0]);
    let mk =
        borrowck::test_only_without_old_checker(|| borrowck::compile_marked(&src, Candidate::A))
            .unwrap();
    let rw = &mk.func("@t.poll").unwrap().rewrite;
    assert!(
        rw.inserted
            .iter()
            .any(|i| matches!(&i.op, Op::Store(p, _) if p.starts_with("%keep.slot.")))
            && !rw.renamed.is_empty(),
        "{rw:?}"
    );
    // The safe twin.
    let safe = src.replace(
        "let j = input(1); let r = &mut n; n = 5;",
        "let j = input(1); n = 5; let r = &mut n;",
    );
    assert_ne!(safe, src);
    assert!(
        matches!(fuzz::shadow(&safe), fuzz::Shadow::BothAccept),
        "{:?}",
        fuzz::shadow(&safe)
    );
    fuzz::take_untracked();
    assert_eq!(fuzz::run_source(&safe), Verdict::Clean);
    assert!(fuzz::take_untracked().is_empty());
}

/// The programs of `tests/data/tracker` of the second review round of #182: the reproducer
/// and its two controls.
const REVIEW_182_ROUND_2: &[&str] = &[
    "async_stale_mut_store_beside_a_spill.onu",
    "async_stale_mut_store_own_line.onu",
    "async_stale_mut_store_no_spill.onu",
];

/// What the tracker cannot follow is counted, never silently run: a function whose marked IR
/// does not line up with the module's function is named in `LoanFuncs::untracked`, and a run
/// reports it through `take_untracked`.
#[test]
fn a_function_the_tracker_cannot_follow_is_counted() {
    let src = "extern fn output(v: u32);
fn f(a: u32) -> u32 { return a + 1; }
#[entry] fn main() { var a = [1u32, 2]; let s = &a[0..2]; output(s[1] + f(1)); }
";
    let mut mk = borrowck::compile_marked(src, Candidate::A).unwrap();
    assert!(borrowck::loan_funcs(&mk).untracked.is_empty());
    fuzz::take_untracked();
    assert_eq!(
        fuzz::run_marked(&mk, ref_params(src).unwrap(), src),
        Verdict::Clean
    );
    assert!(fuzz::take_untracked().is_empty());
    // The module's `@main` is no longer its marked IR without the markers.
    let main = mk
        .module
        .fns
        .iter_mut()
        .find(|f| f.name == "@main")
        .unwrap();
    let k = main.blocks[0]
        .insts
        .iter()
        .position(|i| matches!(i.op, Op::Call(..)))
        .unwrap();
    main.blocks[0].insts[k].op = Op::Const(
        Ty::Int {
            signed: false,
            bits: 32,
        },
        onuri_interp::ir::Lit::Int(2),
    );
    let lf = borrowck::loan_funcs(&mk);
    assert_eq!(lf.untracked, ["@main"]);
    assert!(!lf.funcs.contains_key("@main") && lf.funcs.contains_key("@f"));
    assert_eq!(
        fuzz::run_marked(&mk, ref_params(src).unwrap(), src),
        Verdict::Clean
    );
    assert_eq!(fuzz::take_untracked(), ["@main"]);
    // The physical-only mode makes no claim about loans and records nothing.
    fuzz::physical_checks_only(|| fuzz::run_marked(&mk, ref_params(src).unwrap(), src));
    assert!(fuzz::take_untracked().is_empty());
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

/// The marked IR the tracker runs is the program's own, and no source function is left out:
/// for every function the frontend lowers from source, in the fuzzer's corpora and in 1,200
/// generated programs (half of them C libraries), erasing the markers of the function the
/// tracker runs gives the function of the module, and none is untracked. That includes the
/// functions the frontend rewrites after the capture (a task's poll function, a guarded root
/// of a C library), whose markers `borrowck::loan_funcs` puts back.
#[test]
fn the_tracker_runs_the_marked_ir_of_every_source_function() {
    let (mut marked_fns, mut run_marked, mut rewritten, mut polls) = (0, 0, 0, 0);
    let mut check = |src: &str, what: &str| {
        let lib = fuzz::is_library(src);
        let (m, funcs) = borrowck::test_only_without_old_checker(|| {
            borrowck::with_marked(|| {
                if lib {
                    onuri_interp::front::compile_library(src, Candidate::A)
                } else {
                    compile_with(src, Candidate::A)
                }
            })
        });
        let Ok(module) = m else {
            return;
        };
        let mk = borrowck::Marked { module, funcs };
        let lf = borrowck::loan_funcs(&mk);
        assert!(lf.untracked.is_empty(), "{what}: {:?}", lf.untracked);
        for mf in &mk.funcs {
            let name = &mf.func.name;
            // A captured function that is not in the module never runs.
            let Some(fin) = mk.module.func(name) else {
                continue;
            };
            marked_fns += 1;
            let l = lf
                .funcs
                .get(name)
                .unwrap_or_else(|| panic!("{what}: {name} is not run as marked IR"));
            run_marked += 1;
            let mut typed = mf.func.clone();
            typed.erase_source_types();
            rewritten += usize::from(l.func != typed);
            polls += usize::from(name.ends_with(".poll"));
            let mut plain = l.func.clone();
            borrowck::erase(&mut plain);
            assert_eq!(fin, &plain, "{what}: {name}");
            // Every marker of the captured function is still there, in order.
            let markers = |f: &onuri_interp::ir::Func| -> Vec<onuri_interp::ir::Inst> {
                f.blocks
                    .iter()
                    .flat_map(|b| &b.insts)
                    .filter(|i| borrowck::marker(&i.op).is_some())
                    .cloned()
                    .collect()
            };
            assert_eq!(markers(&l.func), markers(&typed), "{what}: {name}");
            assert_eq!(l.acts.len(), l.func.blocks.len());
            for (b, a) in l.func.blocks.iter().zip(&l.acts) {
                assert_eq!(b.insts.len(), a.len());
            }
        }
    };
    for top in ["fuzz-borrow/tests/data", "interp/tests/borrowck"] {
        for f in fuzz::onu_files(&repo().join(top)) {
            if let Ok(src) = std::fs::read_to_string(&f) {
                check(&src, &f.display().to_string());
            }
        }
    }
    for seed in 182_000_000..182_000_600u64 {
        for c_library in [false, true] {
            let mut cfg = GenCfg::current();
            cfg.c_library = c_library;
            check(&fuzz::generate(seed, cfg), &format!("seed {seed}"));
        }
    }
    eprintln!(
        "loan tracker: {run_marked} of {marked_fns} source functions run as marked IR; {rewritten} of them rewritten after the capture, {polls} poll functions"
    );
    assert_eq!(run_marked, marked_fns);
    assert!(
        marked_fns >= 300 && rewritten >= 60 && polls >= 50,
        "{marked_fns} {rewritten} {polls}"
    );
}

/// No false fault (issue #175): every program of the corpora that the frontend accepts runs
/// under the loan tracker exactly as under the physical checks alone. The two programs that
/// fault are faults of the physical checks, known before the tracker: `a59` (an atomic `pop`
/// through `&Ring`, the false alarm `interp::dbg` documents) and `att109r_r03`. The second is
/// no hole of the checker: its stale view arises only because this test's host breaks the
/// documented host contract (it enters `ex`, a function the program does not export, from
/// `ext_call` while a destructor runs; `spec/syntax-v0.md`, the runtime imports). No issue or
/// known-hole entry records it, and none is needed.
///
/// Every function of every program is run as marked IR (no untracked function).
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
        fuzz::take_untracked();
        let tracked = fuzz::run_source(&src);
        if matches!(tracked, Verdict::Rejected(_)) {
            continue;
        }
        let untracked = fuzz::take_untracked();
        if !untracked.is_empty() {
            bad.push(format!(
                "{}: ran untracked: {untracked:?}",
                f.strip_prefix(&root).unwrap().display()
            ));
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

/// Mutants of the generated collection functions (module docs of
/// `onuri_fuzz_borrow::mutate`; kept from #186, ADR-0045 decision 4). The source-level fuzzer
/// never produces a wrong generator. Here the IR of the generated methods and drop glue of
/// five programs (a global `FixedVec` whose destructor re-enters it, a local `Vec` through
/// every shrinking method, a `Map` with a destructor, a `Map` read through `&`, a
/// `FixedString`) is changed the way a wrong generator would.
///
/// No static rule judges these mutants (RFC-0013 §5.9 has none in v0): the IR check rejects
/// the few that break a pointer rule, and the others are for the run-time oracle (the debug
/// checks and the loan tracker here, the reference model in `tests/model.rs`). What this test
/// pins is that the mode works: it makes every kind of mutant, many fault under the oracle,
/// and none breaks the tool.
#[test]
fn the_mutation_mode_makes_wrong_generators_and_the_oracle_sees_them() {
    use fuzz::mutate;
    let dir = repo().join("fuzz-borrow/tests/data/mutate");
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    files.sort();
    assert!(files.len() >= 4);
    let mut all = mutate::Stats::default();
    for (n, f) in files.iter().enumerate() {
        let src = std::fs::read_to_string(f).unwrap();
        let (st, _) = mutate::mutate_source(&src, 186_000 + n as u64, 120);
        assert_eq!(st.bases, 1, "{}: not a base", f.display());
        all.add(&st);
    }
    eprintln!("mutation: {}", all.to_json());
    assert_eq!(all.internal, 0);
    assert!(
        all.mutants >= 300 && all.rejected_fault + all.holes >= 60 && all.accepted_clean >= 5,
        "{}",
        all.to_json()
    );
    // Every kind of mutation was made (a dropped re-load has two sites in these programs
    // and is not always in the sample; the campaigns of RFC-0013 §14.7 make it).
    for k in mutate::Kind::ALL {
        if k.name() == "drop_reload" {
            continue;
        }
        assert!(
            all.kinds.get(k.name()).is_some_and(|c| c.0 > 0),
            "no {} mutant: {}",
            k.name(),
            all.to_json()
        );
    }
}

/// Issue #201 items 2 and 3, and the `elem.addr` gap #222's review reported there (ADR-0049
/// entry condition 4). Each script of `tests/data/tracker201` makes one generated function of
/// the program it is named after (`<name>.<program>.ed`) do what the debug checks could not
/// see: a store of one less in a method that moves nothing out, then a read of the old index; a
/// shrinking store in drop glue; `copy.bytes` from slots that were never written, or from a
/// value whose destructor ran; an `elem.addr` past an array into the field after it. Each must
/// fault with the class its `# expect` line names (and the message its `# says` line quotes,
/// where a later check would fault too). The unmutated programs, and `controls.onu`
/// (every method that moves an element out, on one element; a fixed collection with spare
/// capacity moved whole; a view of an array's last elements and an empty view at its end,
/// with a field after it; a `Vec` with spare capacity grown), run clean.
#[test]
fn the_debug_checks_see_the_blind_spots_of_201() {
    tracker_scripts("tracker201", &["fixedvec", "vec", "controls"], 5);
}

/// Issue #251 (follow-ups of #245's review): the array bound of an address crosses a call to a
/// source function, and an inner array indexed in the source is bounded by itself. Each script
/// of `tests/data/tracker251` deletes a bounds check in a source function and makes `main`
/// pass an index past the array the callee indexes, but inside the object that holds it: the
/// field after the array (`p.y`), or the next inner array (`g.m[1][0]`), through a view
/// parameter, a `&[u32; 2]` parameter and a struct parameter, reading and writing. Each ran
/// clean before #251, except `row_past_inner`, which guards the tighter of the two bounds a
/// parameter has (inheriting the caller's alone would give it all of `g.m`). `controls.onu`
/// (nested arrays filled by repeat literals as a field, a local, a global and three deep;
/// inner arrays passed as `&[T; N]`, `&mut [T; N]` and views, and empty views at their ends)
/// runs clean.
#[test]
fn the_debug_checks_bound_arrays_across_calls_and_inner_arrays_251() {
    tracker_scripts("tracker251", &["calls", "grid", "controls"], 6);
}

/// Run the programs `bases` of `tests/data/<dir>`, which must be clean, and each of its `n`
/// edit scripts `<name>.<program>.ed` on its program, which must fault with the class its
/// `# expect` line names (and the message its `# says` line quotes, if any).
fn tracker_scripts(dir: &str, bases: &[&str], n: usize) {
    use fuzz::mutate;
    let dir = repo().join("fuzz-borrow/tests/data").join(dir);
    let run = |base: &str, script: Option<&str>| {
        let src = std::fs::read_to_string(dir.join(format!("{base}.onu"))).unwrap();
        let mut mk = borrowck::compile_marked(&src, Candidate::A)
            .unwrap_or_else(|d| panic!("{base}: {}", d.to_json()));
        if let Some(s) = script {
            mutate::apply_script(&mut mk.module, s).unwrap_or_else(|e| panic!("{base}: {e}"));
        }
        onuri_interp::check::check(&mk.module).unwrap_or_else(|e| panic!("{base}: {e:?}"));
        fuzz::run_marked(&mk, ref_params(&src).unwrap(), &src)
    };
    for base in bases {
        let v = run(base, None);
        assert!(matches!(v, Verdict::Clean), "{base}: {v:?}");
    }
    let mut scripts: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "ed"))
        .collect();
    scripts.sort();
    assert_eq!(scripts.len(), n);
    let mut bad = Vec::new();
    for f in scripts {
        let name = f.file_name().unwrap().to_string_lossy().to_string();
        let text = std::fs::read_to_string(&f).unwrap();
        let expect = text
            .lines()
            .find_map(|l| l.strip_prefix("# expect "))
            .unwrap_or_else(|| panic!("{name}: no `# expect` line"));
        // `# says`: the message, where an earlier check could fault later for another reason.
        let says = text.lines().find_map(|l| l.strip_prefix("# says "));
        match run(name.split('.').nth(1).unwrap(), Some(&text)) {
            Verdict::Hole { class, diag, .. }
                if class == expect && says.is_none_or(|m| diag.contains(m)) =>
            {
                assert!(diag.contains("debug check"), "{name}: {diag}");
            }
            v => bad.push(format!("{name}: expected `{expect}`, got {v:?}")),
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// The run-time oracle on the holes of the two reviews of #186 (issue #201; ADR-0045 decision
/// 5). Each script of `tests/data/holes` makes a wrong generated method of the program it is
/// named after (`<name>.<program>.ed`). The debug checks with the loan tracker fault on every
/// one, and the physical checks alone on the ones named here: a value dropped twice is a
/// fault in both modes (round 2's eighth hole, a `truncate` that walks forward and drops in
/// place, ran clean before the drop accounting).
#[test]
fn the_debug_checks_fault_on_the_holes_of_the_reviews() {
    use fuzz::mutate;
    let dir = repo().join("fuzz-borrow/tests/data/holes");
    let mut scripts: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "ed"))
        .collect();
    scripts.sort();
    assert!(scripts.len() >= 17);
    let mut bad = Vec::new();
    for f in scripts {
        let name = f.file_name().unwrap().to_string_lossy().to_string();
        let base = name.split('.').nth(1).unwrap();
        let src = std::fs::read_to_string(dir.join(format!("{base}.onu"))).unwrap();
        let mut mk =
            onuri_interp::front::borrowck::compile_marked(&src, onuri_interp::front::Candidate::A)
                .unwrap_or_else(|d| panic!("{base}: {}", d.to_json()));
        mutate::apply_script(&mut mk.module, &std::fs::read_to_string(&f).unwrap())
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        onuri_interp::check::check(&mk.module).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        let checks = onuri_interp::front::ref_params(&src).unwrap();
        let class = |v: &fuzz::Verdict| match v {
            fuzz::Verdict::Hole { class, .. } => Some(class.clone()),
            _ => None,
        };
        let tracked = class(&fuzz::run_marked(&mk, checks.clone(), &src));
        let physical = class(&fuzz::physical_checks_only(|| {
            fuzz::run_marked(&mk, checks.clone(), &src)
        }));
        if tracked.is_none() {
            bad.push(format!("{name}: runs clean under the tracker"));
        }
        let double = name.starts_with("r2_8_") || name.starts_with("r1_h1_");
        if double
            && (tracked.as_deref(), physical.as_deref())
                != (Some("double drop"), Some("double drop"))
        {
            bad.push(format!(
                "{name}: {tracked:?} {physical:?}, not a double drop in both modes"
            ));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
